// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn only_a_manifest_anchored_concat_is_a_file_read() {
    let repo = fresh_dir("velnor-ci-forced", "concat");
    git(&repo, &["init", "-q", "-b", "main"]);
    let mut files = files();
    files.insert(
        "crates/other/src/lib.rs".to_owned(),
        "pub const GREETING: &str = concat!(\"hello\", \"world\");\n".to_owned(),
    );
    files.insert(
        "crates/loose/tests/t.rs".to_owned(),
        "fn tail() -> &'static str {\n    \"/x\"\n}\nfn path() -> String {\n    concat!(env!(\"CARGO_MANIFEST_DIR\"), tail()).to_owned()\n}\n".to_owned(),
    );
    for (path, text) in files {
        let file = repo.join(&path);
        fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(file, text).unwrap_or_else(|e| unreachable!("{e}"));
    }
    git(&repo, &["add", "-A"]);
    let base = commit(&repo, "base");
    fs::write(repo.join("crates/leaf/src/lib.rs"), "changed\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    git(&repo, &["add", "-A"]);
    let head = commit(&repo, "change");
    let planned = planned(&repo, &request(&packages(), &base, &head));
    assert!(planned.skips("other"), "{}", planned.stderr);
    assert!(!planned.skips("loose"), "{}", planned.stderr);
}
