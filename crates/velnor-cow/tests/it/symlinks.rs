// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use velnor_cow::{CowEngine, CowPolicy};

use crate::support::{TestResult, sorted_names, write};

#[test]
fn clone_tree_preserves_symlinks_without_following_them() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    let outside = base.join("outside");
    write(&outside, "secret.txt", b"secret")?;
    write(&src, "real.txt", b"real")?;
    write(&src, "dir/inner.txt", b"inner")?;

    let links = [
        ("rel", "real.txt".to_owned()),
        ("abs", "/nonexistent/target/xyz".to_owned()),
        ("dangling", "missing".to_owned()),
        ("dirlink", "dir".to_owned()),
        (
            "outside",
            fs::canonicalize(&outside)?.to_string_lossy().into_owned(),
        ),
    ];
    for (name, target) in &links {
        symlink(target, src.join(name))?;
    }

    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    assert_eq!(report.symlinks, 5);
    assert_eq!(report.files_cloned + report.files_copied, 2);
    assert_eq!(report.dirs, 1);
    assert_eq!(report.sockets_skipped, 0);

    for (name, target) in &links {
        let meta = fs::symlink_metadata(dst.join(name))?;
        assert!(meta.file_type().is_symlink(), "{name}");
        assert!(!meta.is_dir(), "{name} must not become a copied directory");
        assert_eq!(
            fs::read_link(dst.join(name))?,
            std::path::Path::new(target.as_str())
        );
    }
    assert_eq!(
        sorted_names(&dst)?,
        [
            "abs", "dangling", "dir", "dirlink", "outside", "real.txt", "rel"
        ]
    );
    assert_eq!(sorted_names(&dst.join("dir"))?, ["inner.txt"]);
    Ok(())
}
