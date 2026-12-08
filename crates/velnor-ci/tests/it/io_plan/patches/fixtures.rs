// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::io::Repo;

pub(super) fn record_metadata(repo: Repo) -> Repo {
    velnor_gen::io::write_metadata(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    repo
}

pub(super) fn helper_pin(version: &str) -> String {
    include_str!("../../../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock")
        .replace("0.1.81", version)
}

pub(super) fn patch_repo(name: &str, lock: Option<&str>, pin: &str) -> Repo {
    let repo = Repo::new(name);
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", pin),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\", \"direct\", \"patched\", \"unrelated\", \"spare1\", \"spare2\", \"spare3\", \"other\"]\nexclude = [\"independent\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"patched\" }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n",
        ),
        (
            "direct/Cargo.toml",
            "[package]\nname = \"direct\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatched = \"1.0\"\n",
        ),
        (
            "patched/Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "unrelated/Cargo.toml",
            "[package]\nname = \"unrelated\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "spare1/Cargo.toml",
            "[package]\nname = \"spare1\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "spare2/Cargo.toml",
            "[package]\nname = \"spare2\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "spare3/Cargo.toml",
            "[package]\nname = \"spare3\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "other/Cargo.toml",
            "[package]\nname = \"other\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "independent/Cargo.toml",
            "[package]\nname = \"independent\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("independent/Cargo.lock", "version = 4\n"),
    ]);
    for member in [
        "app",
        "direct",
        "patched",
        "unrelated",
        "spare1",
        "spare2",
        "spare3",
        "other",
        "independent",
    ] {
        repo.write(&format!("{member}/src/lib.rs"), "");
    }
    if let Some(lock) = lock {
        repo.write("Cargo.lock", lock);
    }
    record_metadata(repo)
}

pub(super) fn stale_patch_consumer_repo(name: &str, lock: &str) -> Repo {
    let repo = Repo::new(name);
    let helper = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &helper),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\", \"lib-consumer\", \"patched-dep\"]\nexclude = [\"independent\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched-dep = { path = \"patched-dep\" }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "lib-consumer/Cargo.toml",
            "[package]\nname = \"lib-consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n",
        ),
        (
            "patched-dep/Cargo.toml",
            "[package]\nname = \"patched-dep\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("Cargo.lock", lock),
        ("app/src/lib.rs", ""),
        ("lib-consumer/src/lib.rs", ""),
        ("patched-dep/src/lib.rs", ""),
        (
            "independent/Cargo.toml",
            "[package]\nname = \"independent\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("independent/Cargo.lock", "version = 4\n"),
        ("independent/src/lib.rs", ""),
    ]);
    record_metadata(repo)
}

pub(super) fn transitive_lock() -> &'static str {
    r#"version = 4

[[package]]
name = "app"
version = "1.0.0"
dependencies = ["wrapper"]

[[package]]
name = "direct"
version = "1.0.0"
dependencies = ["patched 1.0.0"]

[[package]]
name = "patched"
version = "1.0.0"

[[package]]
name = "patched"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "unrelated"
version = "1.0.0"

[[package]]
name = "spare1"
version = "1.0.0"

[[package]]
name = "spare2"
version = "1.0.0"

[[package]]
name = "spare3"
version = "1.0.0"

[[package]]
name = "other"
version = "1.0.0"
dependencies = ["patched 2.0.0 (registry+https://github.com/rust-lang/crates.io-index)"]

[[package]]
name = "wrapper"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = ["patched 1.0.0"]
"#
}

pub(super) fn root_patch_repo(name: &str) -> Repo {
    let repo = Repo::new(name);
    let pin = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            "Cargo.toml",
            "[package]\nname = \"lib\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[workspace]\nmembers = [\"app\", \"unrelated\"]\nresolver = \"3\"\n\n[patch.crates-io]\nlib = { path = \".\" }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n",
        ),
        (
            "unrelated/Cargo.toml",
            "[package]\nname = \"unrelated\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"wrapper\"]\n\n[[package]]\nname = \"lib\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"lib\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"unrelated\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"wrapper\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\"lib 1.0.0\"]\n",
        ),
        ("src/lib.rs", ""),
        ("app/src/lib.rs", ""),
        ("unrelated/src/lib.rs", ""),
    ]);
    record_metadata(repo)
}

pub(super) fn transitive_excluded_patch_repo(name: &str) -> Repo {
    let repo = Repo::new(name);
    let pin = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            ".velnor/rust-ci.toml",
            "exclude = [\"vendor/patched/Cargo.toml\"]\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\"]\nexclude = [\"vendor/patched\", \"independent\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"vendor/patched\" }\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\nwrapper = \"1.0\"\n",
        ),
        (
            "vendor/patched/Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "independent/Cargo.toml",
            "[package]\nname = \"independent\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"wrapper\"]\n\n[[package]]\nname = \"patched\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"patched\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"wrapper\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\ndependencies = [\"patched 1.0.0\"]\n",
        ),
        ("independent/Cargo.lock", "version = 4\n"),
        ("app/src/lib.rs", ""),
        ("vendor/patched/src/lib.rs", ""),
        ("vendor/patched/README.md", ""),
        ("independent/src/lib.rs", ""),
    ]);
    record_metadata(repo)
}

pub(super) fn direct_excluded_patch_repo(name: &str) -> Repo {
    let repo = transitive_excluded_patch_repo(name);
    repo.write_all(&[
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatched = \"1.0\"\n",
        ),
        (
            "vendor/patched/src/lib.rs",
            "const README: &str = include_str!(\"../README.md\");\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"patched 1.0.0\"]\n\n[[package]]\nname = \"patched\"\nversion = \"1.0.0\"\n",
        ),
    ]);
    record_metadata(repo)
}

pub(super) fn patch_configurations_repo(name: &str) -> Repo {
    let repo = Repo::new(name);
    let pin = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            ".velnor/rust-ci.toml",
            "[[check_configurations]]\nroot = \".\"\nconfigurations = \"tools/vendor/patched/checks.json\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\"]\nexclude = [\"tools\"]\nresolver = \"3\"\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        ("app/src/lib.rs", ""),
        (
            "tools/Cargo.toml",
            "[workspace]\nmembers = [\"consumer\"]\nexclude = [\"vendor/patched\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"vendor/patched\" }\n",
        ),
        (
            "tools/consumer/Cargo.toml",
            "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatched = \"1.0\"\n",
        ),
        (
            "tools/vendor/patched/Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("tools/vendor/patched/Cargo.lock", "version = 4\n"),
        (
            "tools/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"consumer\"\nversion = \"1.0.0\"\ndependencies = [\"patched 1.0.0\"]\n\n[[package]]\nname = \"patched\"\nversion = \"1.0.0\"\n",
        ),
        ("tools/consumer/src/lib.rs", ""),
        ("tools/vendor/patched/src/lib.rs", ""),
        ("tools/vendor/patched/checks.json", "[]\n"),
    ]);
    repo.git(&["add", "tools/vendor/patched/Cargo.lock"]);
    repo.commit();
    record_metadata(repo)
}

pub(super) fn nested_patch_configurations_repo(name: &str) -> Repo {
    let repo = Repo::new(name);
    let pin = helper_pin("0.1.126");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.100.0\"\n"),
        (".velnor/rust-ci.lock", &pin),
        (
            ".velnor/rust-ci.toml",
            "exclude = [\"tools/vendor/patched/Cargo.toml\"]\n\n[[check_configurations]]\nroot = \"tools\"\nconfigurations = \"vendor/patched/checks.json\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\"]\nexclude = [\"tools\"]\nresolver = \"3\"\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        ("app/src/lib.rs", ""),
        (
            "tools/Cargo.toml",
            "[workspace]\nmembers = [\"consumer\"]\nexclude = [\"vendor/patched\"]\nresolver = \"3\"\n\n[patch.crates-io]\npatched = { path = \"vendor/patched\" }\n",
        ),
        (
            "tools/consumer/Cargo.toml",
            "[package]\nname = \"consumer\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\n[dependencies]\npatched = \"1.0\"\n",
        ),
        (
            "tools/vendor/patched/Cargo.toml",
            "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        (
            "tools/vendor/patched/nested/Cargo.toml",
            "[workspace]\nmembers = [\".\"]\nresolver = \"3\"\n\n[package]\nname = \"nested\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("tools/vendor/patched/nested/Cargo.lock", "version = 4\n"),
        (
            "tools/Cargo.lock",
            "version = 4\n\n[[package]]\nname = \"consumer\"\nversion = \"1.0.0\"\ndependencies = [\"patched 1.0.0\"]\n\n[[package]]\nname = \"patched\"\nversion = \"1.0.0\"\n",
        ),
        ("tools/consumer/src/lib.rs", ""),
        ("tools/vendor/patched/src/lib.rs", ""),
        ("tools/vendor/patched/nested/src/lib.rs", ""),
        ("tools/vendor/patched/checks.json", "[]\n"),
    ]);
    repo.git(&["add", "tools/vendor/patched/nested/Cargo.lock"]);
    repo.commit();
    record_metadata(repo)
}
