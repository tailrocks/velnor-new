use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use velnor_test_support::ScratchDir;

use super::{TestResult, carries_test_only_flag};
use crate::golden::samples;

fn read_text(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()).into())
}

fn files_below(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    if fs::symlink_metadata(root)?.file_type().is_symlink() {
        return Err(format!("{} is a symbolic link", root.display()).into());
    }
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_symlink() {
                return Err(format!("{} is a symbolic link", entry.path().display()).into());
            } else if kind.is_file() {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

#[test]
fn a_symbolic_link_in_a_scanned_root_fails_the_scan() -> TestResult {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-flag-scan-{}-{nanos}",
        std::process::id()
    )));
    fs::create_dir_all(root.path().join("view"))?;
    fs::write(root.path().join("view/a.txt"), "plain")?;
    assert_eq!(files_below(root.path())?.len(), 1);
    symlink("a.txt", root.path().join("view/b.txt"))?;
    assert!(files_below(root.path()).is_err());
    fs::remove_file(root.path().join("view/b.txt"))?;
    symlink("view", root.path().join("linked"))?;
    assert!(files_below(root.path()).is_err());
    Ok(())
}

#[test]
fn a_symbolic_link_as_a_scan_root_fails_the_scan() -> TestResult {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-flag-root-{}-{nanos}",
        std::process::id()
    )));
    fs::create_dir_all(root.path().join("real"))?;
    fs::write(root.path().join("real/a.txt"), "plain")?;
    assert_eq!(files_below(&root.path().join("real"))?.len(), 1);
    symlink("real", root.path().join("link"))?;
    assert!(files_below(&root.path().join("link")).is_err());
    Ok(())
}

#[test]
fn a_file_that_is_not_utf8_text_fails_the_scan() -> TestResult {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-flag-text-{}-{nanos}",
        std::process::id()
    )));
    fs::write(root.path().join("text.txt"), "plain")?;
    fs::write(root.path().join("binary.bin"), [0xff, 0xfe, 0x00])?;
    assert_eq!(read_text(&root.path().join("text.txt"))?, "plain");
    assert!(read_text(&root.path().join("binary.bin")).is_err());
    assert!(read_text(&root.path().join("missing.txt")).is_err());
    Ok(())
}

#[test]
fn no_checked_in_sample_or_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = files_below(&samples())?;
    paths.extend(files_below(&repository.join(".github/workflows"))?);
    assert!(!paths.is_empty(), "nothing to scan");
    let mut found = Vec::new();
    for path in paths {
        if carries_test_only_flag(&path, &read_text(&path)?) {
            found.push(path.display().to_string());
        }
    }
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}
