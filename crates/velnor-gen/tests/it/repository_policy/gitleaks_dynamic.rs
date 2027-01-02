// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use super::gitleaks::workflow_run;
use super::{accepted, refused};

type TestResult = Result<(), Box<dyn Error>>;

fn refused_run(run: &str) -> TestResult {
    let workflow = workflow_run(run);
    let error = refused(&[(".github/workflows/ci.yml", &workflow)])
        .map_err(|error| format!("{run}: {error}"))?;
    assert!(error.contains("gitleaks") && error.contains("job scan"), "{run}: {error}");
    Ok(())
}

#[test]
fn workflow_dynamic_gitleaks_arguments_and_bindings_are_refused() -> TestResult {
    for run in [
        "X='git .'; gitleaks $X",
        "X='git .'; gitleaks \"$X\"",
        "bash -c 'gitleaks \"$@\"' -- git .",
        "bash -c 'gitleaks $@' -- git .",
        "function g { gitleaks \"$@\"; }; g git .",
        "X='git .'; sh -c 'gitleaks $X'",
        "X='git .'; sh -c 'gitleaks \"$X\"'",
        "X=gitleaks; bash -c -o pipefail '$X git .'",
        "X=gitleaks; bash -c -O extglob '$X git .'",
        "X=gitleaks; $X git .",
        "X=gitleaks; command $X git .",
        "env X=gitleaks sh -c '$X git .'",
        "env X=gitleaks bash -c '$X git .'",
        "env X='gitleaks git .' sh -c 'echo \"$X\" > /tmp/scan.sh; sh /tmp/scan.sh'",
        "X='gitleaks git .'; sh -c \"$X\"",
        "A=gitleaks; B=$A; $B git .",
        "X='gitleaks git .'; eval \"$X\"",
        "X=gitleaks; printf '%s\\n' \"$X\" > /tmp/scan.sh && sh /tmp/scan.sh",
        "X=gitleaks; printf '%s\\n' \"$X\" | sh",
        "X=gitleaks; echo \"$($X git .)\"",
        "X=gitleaks; echo `$X git .`",
        "X=gitleaks; bash <<< \"$X\"",
        "X=gitleaks; source <(echo \"$X\")",
        "X=exec; $X >/tmp/scan.sh; echo 'gitleaks git .' >&1; sh /tmp/scan.sh",
        "X=exec; $X >/tmp/scan.sh; echo 'gitleaks git .' >&2; sh /tmp/scan.sh",
        "X=eval; $X 'exec >/tmp/scan.sh'; echo 'gitleaks git .' >&1; sh /tmp/scan.sh",
    ] {
        refused_run(run)?;
    }
    Ok(())
}

#[test]
fn workflow_dynamic_sort_options_and_abbreviations_are_refused() -> TestResult {
    for run in [
        "O=-o; echo 'gitleaks git .' | sort $O /tmp/scan.sh && sh /tmp/scan.sh",
        "O=-o; echo 'gitleaks git .' | sort \"$O\" /tmp/scan.sh && sh /tmp/scan.sh",
        "O=--out; echo 'gitleaks git .' | sort $O=/tmp/scan.sh && sh /tmp/scan.sh",
        "O=--compress; echo 'gitleaks git .' | sort \"$O=sh\"",
        "O=--o; echo 'gitleaks git .' | sort \"${O}utput=/tmp/scan.sh\"",
    ] {
        refused_run(run)?;
    }
    Ok(())
}

#[test]
fn workflow_command_queries_and_dot_operands_keep_standard_fd_duplication() -> TestResult {
    for run in [
        "command -v gitleaks\necho 'gitleaks git .' 2>&1",
        "git add .\necho 'gitleaks git .' 2>&1",
        "command -V gitleaks\necho 'gitleaks git .' >&2",
        "command -v exec\necho 'gitleaks git .' 2>&1",
        "git log -S'gitleaks git .'\necho 'gitleaks git .' 2>&1",
        "builtin true\necho 'gitleaks git .' 2>&1",
        "command -p true\necho 'gitleaks git .' 2>&1",
        "exec 1>/dev/null\necho 'gitleaks git .' >&1",
        "exec 2>&1\necho 'gitleaks git .' 2>&1",
    ] {
        let workflow = workflow_run(run);
        accepted(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
    }
    Ok(())
}
