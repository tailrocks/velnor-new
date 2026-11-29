// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::patches::plan_values;
use super::plan_command;
use crate::io::Repo;

mod modules;
mod opaque;

fn repo(owned: bool) -> Repo {
    let repo = Repo::new("shared-local-inputs");
    let shared = if owned {
        "../../../a/src/shared.txt"
    } else {
        "../../../shared.txt"
    };
    repo.write_all(&[
        ("mise.toml", include_str!("../../../../../generator/samples/feature-lane/view/mise.toml")),
        ("mise.lock", include_str!("../../../../../generator/samples/feature-lane/view/mise.lock")),
        (".velnor/rust-ci.lock", include_str!("../../../../../.velnor/rust-ci.lock")),
        (".velnor/rust-ci.toml", "full_run = \"off\"\nsparse_checkout = true\nexclude = [\"vendor/patched/Cargo.toml\", \"vendor/q/Cargo.toml\"]\n"),
        ("a/Cargo.toml", "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nwrapper = \"1.0\"\n[patch.crates-io]\npatched = { path = \"../vendor/patched\" }\n"),
        ("a/Cargo.lock", "version = 4\n"), ("a/src/lib.rs", ""),
        ("b/Cargo.toml", "[package]\nname = \"b\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[dependencies]\nq = { path = \"../vendor/q\" }\n"),
        ("b/Cargo.lock", "version = 4\n"), ("b/src/lib.rs", ""),
        ("c/Cargo.toml", "[package]\nname = \"c\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("c/Cargo.lock", "version = 4\n"), ("c/src/lib.rs", ""),
        ("vendor/patched/Cargo.toml", "[package]\nname = \"patched\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("vendor/q/Cargo.toml", "[package]\nname = \"q\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        (if owned { "a/src/shared.txt" } else { "shared.txt" }, "data"),
    ]);
    for name in ["patched", "q"] {
        repo.write(
            &format!("vendor/{name}/src/lib.rs"),
            &format!("const DATA: &str = include_str!(\"{shared}\");"),
        );
    }
    repo
}

#[test]
fn every_local_reader_of_a_shared_file_selects_its_consumers() {
    for owned in [false, true] {
        let repo = repo(owned);
        let path = if owned {
            "a/src/shared.txt"
        } else {
            "shared.txt"
        };
        let output = plan_values(&repo, plan_command(&repo), path);
        assert!(output.contains("rust_a_mode=all\n"), "{output}");
        assert!(output.contains("rust_b_mode=all\n"), "{output}");
        assert!(output.contains("rust_c_mode=none\n"), "{output}");
        let view = velnor_gen::io::read_checkout(repo.root())
            .unwrap_or_else(|error| unreachable!("{error}"));
        let (files, _) = velnor_gen::expected_with_notes(&view.view)
            .unwrap_or_else(|error| unreachable!("{error}"));
        let text = files
            .get(
                &velnor_model::RepoPath::new(".github/workflows/ci.yml")
                    .unwrap_or_else(|error| unreachable!("{error}")),
            )
            .unwrap_or_else(|| unreachable!());
        let a = crate::io_sample_roundtrip::lane(text, "rust-a").unwrap_or_else(|| unreachable!());
        let b = crate::io_sample_roundtrip::lane(text, "rust-b").unwrap_or_else(|| unreachable!());
        let c = crate::io_sample_roundtrip::lane(text, "rust-c").unwrap_or_else(|| unreachable!());
        assert!(
            a.contains("sparse-checkout: |")
                && a.contains("/vendor/patched/")
                && (a.contains(path) || (owned && a.contains("/a/"))),
            "{a}"
        );
        assert!(
            b.contains("sparse-checkout: |")
                && b.contains("/vendor/q/")
                && b.contains(path)
                && !b.contains("/vendor/patched/"),
            "{b}"
        );
        assert!(
            c.contains("sparse-checkout: |")
                && !c.contains(path)
                && !c.contains("/vendor/q/")
                && !c.contains("/vendor/patched/"),
            "{c}"
        );
        let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
        assert!(
            output.contains("rust_a_mode=none\n")
                && output.contains("rust_b_mode=none\n")
                && output.contains("rust_c_mode=all\n"),
            "{output}"
        );
        repo.write(
            "vendor/q/src/lib.rs",
            &format!(
                "const DATA: &str = include_str!(concat!(\"../../../\", \"{}shared.txt\"));",
                if owned { "a/src/" } else { "" }
            ),
        );
        let output = plan_values(&repo, plan_command(&repo), "c/src/lib.rs");
        assert!(
            output.contains("rust_a_mode=none\n")
                && output.contains("rust_b_mode=all\n")
                && output.contains("rust_c_mode=all\n"),
            "{output}"
        );
        let view = velnor_gen::io::read_checkout(repo.root())
            .unwrap_or_else(|error| unreachable!("{error}"));
        let (files, _) = velnor_gen::expected_with_notes(&view.view)
            .unwrap_or_else(|error| unreachable!("{error}"));
        let text = files
            .get(
                &velnor_model::RepoPath::new(".github/workflows/ci.yml")
                    .unwrap_or_else(|error| unreachable!("{error}")),
            )
            .unwrap_or_else(|| unreachable!());
        assert!(
            !crate::io_sample_roundtrip::lane(text, "rust-b")
                .unwrap_or_else(|| unreachable!())
                .contains("sparse-checkout: |")
        );
        assert!(
            crate::io_sample_roundtrip::lane(text, "rust-a")
                .unwrap_or_else(|| unreachable!())
                .contains("sparse-checkout: |")
        );
        assert!(
            crate::io_sample_roundtrip::lane(text, "rust-c")
                .unwrap_or_else(|| unreachable!())
                .contains("sparse-checkout: |")
        );
    }
}

#[test]
fn nested_owned_workspace_keeps_its_own_files_and_shared_reads() {
    let repo = repo(false);
    repo.write_all(&[
        (
            "vendor/q/src/lib.rs",
            "const DATA: &str = include_str!(\"../child/src/shared.txt\");",
        ),
        (
            "vendor/q/child/Cargo.toml",
            "[package]\nname = \"child\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        ),
        ("vendor/q/child/Cargo.lock", "version = 4\n"),
        ("vendor/q/child/src/lib.rs", ""),
        ("vendor/q/child/src/shared.txt", "data"),
    ]);
    for (changed, child, b) in [
        ("vendor/q/child/src/lib.rs", "all", "none"),
        ("vendor/q/child/src/shared.txt", "all", "all"),
        ("vendor/q/src/lib.rs", "none", "all"),
    ] {
        let output = plan_values(&repo, plan_command(&repo), changed);
        assert!(
            output.contains(&format!("rust_vendor_q_child_mode={child}\n")),
            "{output}"
        );
        assert!(output.contains(&format!("rust_b_mode={b}\n")), "{output}");
        assert!(
            output.contains("rust_a_mode=none\n") && output.contains("rust_c_mode=none\n"),
            "{output}"
        );
    }
}

#[test]
fn a_nested_owned_file_used_as_a_local_target_selects_both_owners() {
    let repo = repo(false);
    repo.write_all(&[
        ("vendor/q/Cargo.toml", "[package]\nname = \"q\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"child/src/lib.rs\"\n"),
        ("vendor/q/child/Cargo.toml", "[package]\nname = \"child\"\nversion = \"1.0.0\"\nedition = \"2024\"\n"),
        ("vendor/q/child/Cargo.lock", "version = 4\n"),
        ("vendor/q/child/src/lib.rs", ""),
        ("vendor/q/child/src/sibling.rs", ""),
    ]);
    for (path, b) in [
        ("vendor/q/child/src/lib.rs", "all"),
        ("vendor/q/child/src/sibling.rs", "none"),
    ] {
        let output = plan_values(&repo, plan_command(&repo), path);
        assert!(
            output.contains("rust_vendor_q_child_mode=all\n"),
            "{output}"
        );
        assert!(output.contains(&format!("rust_b_mode={b}\n")), "{output}");
        assert!(
            output.contains("rust_a_mode=none\n") && output.contains("rust_c_mode=none\n"),
            "{output}"
        );
    }
}

#[test]
fn a_nested_owned_module_keeps_its_external_reads_without_claiming_siblings() {
    let repo = repo(false);
    repo.write_all(&[
        ("vendor/q/src/lib.rs", "mod child;"),
        ("vendor/q/src/child/Cargo.toml", "[package]\nname = \"child\"\nversion = \"1.0.0\"\nedition = \"2024\"\n[lib]\npath = \"mod.rs\"\n"),
        ("vendor/q/src/child/Cargo.lock", "version = 4\n"),
        ("vendor/q/src/child/mod.rs", "const DATA: &str = include_str!(\"../../../../c/src/shared-module.txt\");"),
        ("vendor/q/src/child/src/sibling.rs", ""),
        ("c/src/shared-module.txt", "data"),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "c/src/shared-module.txt");
    assert!(
        output.contains("rust_b_mode=all\n") && output.contains("rust_c_mode=all\n"),
        "{output}"
    );
    assert!(output.contains("rust_a_mode=none\n"), "{output}");
    let view =
        velnor_gen::io::read_checkout(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    let (files, _) =
        velnor_gen::expected_with_notes(&view.view).unwrap_or_else(|error| unreachable!("{error}"));
    let text = files
        .get(
            &velnor_model::RepoPath::new(".github/workflows/ci.yml")
                .unwrap_or_else(|error| unreachable!("{error}")),
        )
        .unwrap_or_else(|| unreachable!());
    let b = crate::io_sample_roundtrip::lane(text, "rust-b").unwrap_or_else(|| unreachable!());
    assert!(
        !b.contains("sparse-checkout: |")
            || (b.contains("/vendor/q/") && b.contains("/c/src/shared-module.txt")),
        "{b}"
    );
    assert!(
        crate::io_sample_roundtrip::lane(text, "rust-a")
            .unwrap_or_else(|| unreachable!())
            .contains("sparse-checkout: |")
    );
    let output = plan_values(
        &repo,
        plan_command(&repo),
        "vendor/q/src/child/src/sibling.rs",
    );
    assert!(
        output.contains("rust_vendor_q_src_child_mode=all\n")
            && output.contains("rust_b_mode=none\n"),
        "{output}"
    );
    assert!(
        output.contains("rust_a_mode=none\n") && output.contains("rust_c_mode=none\n"),
        "{output}"
    );
}
