// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{AFTER_ENTER, extract};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self> {
        let path =
            std::env::temp_dir().join(format!("velnor-extract-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path)?;
        Ok(Self(std::fs::canonicalize(path)?))
    }

    fn dir(&self, name: &str) -> Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::create_dir_all(&path)?;
        Ok(path)
    }

    fn zip(&self, member: &str) -> Result<PathBuf> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file(member, SimpleFileOptions::default())?;
        writer.write_all(b"payload")?;
        let path = self.0.join("artifact.zip");
        std::fs::write(&path, writer.finish()?.into_inner())?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.0);
    }
}

fn entries(directory: &Path) -> Result<usize> {
    Ok(std::fs::read_dir(directory)?.count())
}

#[test]
fn a_symlink_that_replaces_an_extracted_directory_is_not_followed() -> Result<()> {
    let scratch = Scratch::new("planted")?;
    let destination = scratch.dir("destination")?;
    let outside = scratch.dir("outside")?;
    std::os::unix::fs::symlink(&outside, destination.join("a"))?;
    let archive = scratch.zip("a/b/file.txt")?;

    let result = extract(&archive, &destination, &AtomicBool::new(false));

    let error = result.expect_err("the planted link is refused");
    assert!(
        error
            .to_string()
            .contains("symbolic link outside the destination directory"),
        "{error}"
    );
    assert_eq!(entries(&outside)?, 0);
    Ok(())
}

#[test]
fn a_directory_replaced_between_two_components_cannot_redirect_a_write() -> Result<()> {
    let scratch = Scratch::new("raced")?;
    let destination = scratch.dir("destination")?;
    let outside = scratch.dir("outside")?;
    let archive = scratch.zip("a/b/file.txt")?;
    let (swapped, moved, target) = (
        destination.join("a"),
        destination.join("a-moved"),
        outside.clone(),
    );
    AFTER_ENTER.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |entered: &Path| {
            if entered == Path::new("a") {
                std::fs::rename(&swapped, &moved).expect("move the verified directory away");
                std::os::unix::fs::symlink(&target, &swapped).expect("plant the link");
            }
        }));
    });

    let result = extract(&archive, &destination, &AtomicBool::new(false));

    AFTER_ENTER.with_borrow_mut(|hook| *hook = None);
    result?;
    assert_eq!(entries(&outside)?, 0);
    assert_eq!(
        std::fs::read(destination.join("a-moved/b/file.txt"))?,
        b"payload"
    );
    Ok(())
}
