// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use super::gitleaks::{declaration, hk_refusal, workflow_run};
use super::{accepted, refused};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn pflag_true_valued_diff_flags_are_refused_and_false_forms_accepted() -> TestResult {
    for run in [
        "gitleaks git . --staged=true --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=true --ignore-gitleaks-allow",
        "gitleaks git . --staged=1 --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=1 --ignore-gitleaks-allow",
        "gitleaks git . --staged=t --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=T --ignore-gitleaks-allow",
        "gitleaks git . --staged=TRUE --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=True --ignore-gitleaks-allow",
        "gitleaks git . --staged=yes --ignore-gitleaks-allow",
        "gitleaks git . # --ignore-gitleaks-allow",
    ] {
        let workflow = workflow_run(run);
        let error = refused(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
        assert!(error.contains("gitleaks") && error.contains("job scan"), "{run}");
    }
    for run in [
        "gitleaks git . --staged=false --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=F --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=f --ignore-gitleaks-allow",
        "gitleaks git . --staged=0 --ignore-gitleaks-allow",
    ] {
        let workflow = workflow_run(run);
        accepted(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
    }
    for command in [
        "gitleaks git . --ignore-gitleaks-allow --staged=true",
        "gitleaks git . --ignore-gitleaks-allow --pre-commit=true",
        "gitleaks git . --ignore-gitleaks-allow --staged=1",
        "gitleaks git . --ignore-gitleaks-allow --pre-commit=T",
        "gitleaks git . # --ignore-gitleaks-allow",
    ] {
        let content = declaration(command);
        let error = hk_refusal("hk-pflag", &content)
            .map_err(|error| format!("{command}: {error}"))?;
        assert!(error.contains("gitleaks"), "{command}: {error}");
    }
    for command in [
        "gitleaks git . --staged=false --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit=F --ignore-gitleaks-allow",
        "gitleaks git . --staged=0 --ignore-gitleaks-allow",
    ] {
        super::gitleaks::hk_accepted("hk-pflag-false", &declaration(command))
            .map_err(|error| format!("{command}: {error}"))?;
    }
    Ok(())
}

#[test]
fn hk_pkl_multiline_closing_quotes_do_not_hide_later_checks() -> TestResult {
    let content = "hooks {\n  [\"security-audit\"] {\n    steps {\n      [\"first\"] {\n        check = \"\"\"\n          true\n        \"\"\"\n      }\n      [\"gitleaks-history\"] {\n        check = \"gitleaks git .\"\n      }\n    }\n  }\n}\n";
    assert!(hk_refusal("hk-after-multiline", content)?.contains("gitleaks"));
    let hardened = content.replace("gitleaks git .\"", "gitleaks git . --ignore-gitleaks-allow\"");
    super::gitleaks::hk_accepted("hk-after-multiline-hardened", &hardened)?;
    Ok(())
}
