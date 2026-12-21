// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn a_nested_root_is_restored_below_its_outer_root_after_the_outer_replaced_a_link() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("velnor-restore-{}", uuid::Uuid::new_v4()));
    let _cleanup = Cleanup(dir.clone());
    let source = dir.join("source/data");
    fs::create_dir_all(source.join("sub"))?;
    fs::write(source.join("sub/f"), "inner")?;
    fs::write(source.join("top"), "outer")?;
    let archive = dir.join("in.tar");
    pack(
        &[source.clone(), source.join("sub")],
        &job(),
        File::create(&archive)?,
        None,
    )?;
    let workspace = dir.join("workspace");
    let outside = dir.join("outside");
    fs::create_dir_all(&workspace)?;
    fs::create_dir(&outside)?;
    std::os::unix::fs::symlink(&outside, workspace.join("data"))?;
    let data = workspace.join("data");
    unpack(
        &archive,
        &[data.clone(), data.join("sub")],
        &job(),
        Umask::read(),
        None,
    )?;
    let restored = fs::read_to_string(data.join("sub/f")).ok();
    let leaked = fs::read_dir(&outside)?.count();
    assert!(fs::symlink_metadata(&data)?.is_dir());
    assert_eq!(restored.as_deref(), Some("inner"));
    assert_eq!(leaked, 0);
    Ok(())
}

#[test]
fn a_nested_root_under_an_outer_root_restored_as_a_file_is_refused() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("velnor-restore-{}", uuid::Uuid::new_v4()));
    let _cleanup = Cleanup(dir.clone());
    let workspace = dir.join("workspace");
    fs::create_dir_all(&workspace)?;
    let archive = dir.join("in.tar");
    write_tar(
        &archive,
        &[
            ("0", EntryType::Regular, None),
            ("1/", EntryType::Directory, None),
        ],
    )?;
    let data = workspace.join("data");
    let result = unpack(
        &archive,
        &[data.clone(), data.join("sub")],
        &job(),
        Umask::read(),
        None,
    );
    let error = result.err().map(|error| format!("{error:#}"));
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("was restored as a link or file")),
        "{error:?}"
    );
    assert!(fs::symlink_metadata(&data)?.is_file());
    Ok(())
}
