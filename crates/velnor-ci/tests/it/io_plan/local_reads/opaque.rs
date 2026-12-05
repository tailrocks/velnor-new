// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn opaque_local_builds_select_consumers_and_disable_only_their_sparse_lane() {
    for kind in ["default", "custom", "disabled", "proc-macro"] {
        let repo = repo(false);
        let settings = match kind {
            "custom" => "build = \"script/build.task\"\n",
            "disabled" => "build = false\n",
            "proc-macro" => "[lib]\nproc-macro = true\n",
            _ => "",
        };
        repo.write(
            "vendor/q/Cargo.toml",
            &format!(
                "[package]\nname = \"q\"\nversion = \"1.0.0\"\nedition = \"2024\"\n{settings}"
            ),
        );
        if kind == "proc-macro" {
            repo.write("vendor/q/src/lib.rs", "extern crate proc_macro;");
        } else {
            let script = if kind == "custom" {
                "vendor/q/script/build.task"
            } else {
                "vendor/q/build.rs"
            };
            repo.write(
                script,
                "fn main() { let _ = std::fs::read(\"../../c/src/opaque.txt\"); }",
            );
        }
        repo.write("c/src/opaque.txt", "data");
        let output = plan_values(&repo, plan_command(&repo), "c/src/opaque.txt");
        assert!(
            output.contains(if kind == "disabled" {
                "rust_b_mode=none\n"
            } else {
                "rust_b_mode=all\n"
            }),
            "{kind}: {output}"
        );
        assert!(
            output.contains("rust_a_mode=none\n") && output.contains("rust_c_mode=all\n"),
            "{kind}: {output}"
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
        for (lane, sparse) in [
            ("rust-a", true),
            ("rust-b", kind == "disabled"),
            ("rust-c", true),
        ] {
            let job =
                crate::io_sample_roundtrip::lane(text, lane).unwrap_or_else(|| unreachable!());
            assert_eq!(
                job.contains("sparse-checkout: |"),
                sparse,
                "{kind}: {lane}: {job}"
            );
        }
    }
}

fn crate_type_case(name: &str, edition: &str, setting: &str, opaque: bool) {
    let repo = repo(false);
    repo.write_all(&[
        ("vendor/q/Cargo.toml", &format!("[package]\nname = \"q\"\nversion = \"1.0.0\"\nedition = \"{edition}\"\nbuild = false\n[lib]\n{setting}\n")),
        ("vendor/q/src/lib.rs", "extern crate proc_macro;"),
        ("vendor/q/build.rs", "fn main() { let _ = std::fs::read(\"../../c/src/opaque.txt\"); }"),
        ("c/src/opaque.txt", "data"),
    ]);
    let output = plan_values(&repo, plan_command(&repo), "c/src/opaque.txt");
    assert!(
        output.contains(if opaque {
            "rust_b_mode=all\n"
        } else {
            "rust_b_mode=none\n"
        }),
        "{name}: {output}"
    );
    assert!(
        output.contains("rust_a_mode=none\n") && output.contains("rust_c_mode=all\n"),
        "{name}: {output}"
    );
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
    assert_eq!(b.contains("sparse-checkout: |"), !opaque, "{name}: {b}");
}

#[test]
fn proc_macro_crate_type_is_opaque() {
    crate_type_case("canonical", "2024", "crate-type = [\"proc-macro\"]", true);
}

#[test]
fn legacy_proc_macro_crate_type_is_opaque() {
    crate_type_case("legacy", "2021", "crate_type = [\"proc-macro\"]", true);
}

#[test]
fn proc_macro_crate_type_overrides_false_boolean() {
    crate_type_case(
        "false-flag",
        "2024",
        "proc-macro = false\ncrate-type = [\"proc-macro\"]",
        true,
    );
}

#[test]
fn false_proc_macro_flag_is_bounded() {
    crate_type_case("false-only", "2024", "proc-macro = false", false);
}

#[test]
fn ordinary_rlib_crate_type_is_bounded() {
    crate_type_case("rlib", "2024", "crate-type = [\"rlib\"]", false);
}

#[test]
fn canonical_crate_type_overrides_legacy_crate_type() {
    crate_type_case(
        "type-precedence",
        "2021",
        "crate-type = [\"rlib\"]\ncrate_type = [\"proc-macro\"]",
        false,
    );
}

#[test]
fn canonical_proc_macro_flag_overrides_legacy_flag() {
    crate_type_case(
        "flag-precedence",
        "2021",
        "proc-macro = false\nproc_macro = true",
        false,
    );
}

#[test]
fn explicit_rlib_crate_type_overrides_true_proc_macro_flag() {
    crate_type_case(
        "type-over-flag",
        "2021",
        "proc-macro = true\ncrate-type = [\"rlib\"]",
        false,
    );
}
