// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Fixture, TestResult, refused, stderr};

#[test]
fn checks_take_an_alias_only_for_the_cargo_subcommand() -> TestResult {
    for (label, alias, run, replaced) in [
        (
            "package",
            "xtask",
            "[\"cargo\", \"check\", \"--package\", \"xtask\"]",
            false,
        ),
        (
            "color",
            "deny",
            "[\"cargo\", \"--color\", \"always\", \"deny\", \"check\"]",
            true,
        ),
        (
            "config",
            "deny",
            "[\"cargo\", \"--config\", \"term.quiet=true\", \"deny\", \"check\"]",
            true,
        ),
        (
            "cluster-directory",
            "deny",
            "[\"cargo\", \"-vC\", \"doc\", \"deny\", \"check\"]",
            true,
        ),
        (
            "cluster-flag",
            "deny",
            "[\"cargo\", \"-qZ\", \"doc\", \"deny\"]",
            true,
        ),
        (
            "cluster-verbose",
            "xtask",
            "[\"cargo\", \"-vv\", \"check\", \"-p\", \"xtask\"]",
            false,
        ),
        (
            "plugin",
            "clippy",
            "[\"cargo\", \"hack\", \"clippy\"]",
            true,
        ),
        (
            "plugin-flag",
            "clippy",
            "[\"cargo\", \"hack\", \"--feature-powerset\", \"clippy\"]",
            true,
        ),
        (
            "plugin-value",
            "clippy",
            "[\"cargo\", \"hack\", \"--features\", \"serde\", \"clippy\"]",
            true,
        ),
        (
            "plugin-other",
            "nextest",
            "[\"cargo\", \"llvm-cov\", \"nextest\"]",
            true,
        ),
        (
            "plugin-package",
            "xtask",
            "[\"cargo\", \"nextest\", \"run\", \"-p\", \"xtask\"]",
            true,
        ),
        (
            "plugin-tool-args",
            "xtask",
            "[\"cargo\", \"nextest\", \"run\", \"--\", \"xtask\"]",
            false,
        ),
    ] {
        let checks = format!("[[check]]\nname = \"one\"\nrun = {run}\n");
        let fixture = Fixture::new(&format!("checks-subcommand-{label}"), &checks)?;
        fixture.fake_cargo("ran-cargo", 0)?;
        fixture.work.write(
            ".cargo/config.toml",
            &format!("[alias]\n{alias} = \"version\"\n"),
        );
        fixture.work.commit();
        let output = fixture.run(&["one"])?;
        let ran = stderr(&output).contains("ran-cargo\n");
        assert_eq!(ran, !replaced, "{label}: {}", stderr(&output));
        if replaced {
            refused(&fixture, &output, "Cargo alias");
        } else {
            assert!(output.status.success(), "{label}: {}", stderr(&output));
        }
    }
    Ok(())
}
