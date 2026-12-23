// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::mbx_reports::{cargo, report, report_json, report_with_stderr, session};
use super::waste::{primed_store, with_store};
use super::waste_mbx::write_compiled_lane;
use super::{ResultTest, fixture};

#[test]
fn a_report_of_an_unknown_version_is_a_warning_and_never_a_failed_check() -> ResultTest {
    let repo = fixture("mbx-reports-unknown-version")?;
    cargo(&repo, "build", &report_json(5, 2, 1, 0), "compiled")?;
    cargo(&repo, "build", &report_json(8, 4, 0, 0), "compiled")?;
    let (metrics, stderr) = report_with_stderr(&repo)?;
    assert_eq!(metrics.mbx.sessions, [session(2, 1, 0)], "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    assert!(
        metrics.diagnostics.iter().any(|line| line
            .contains("MBX stats report not read (1 report(s))")
            && line.contains("version 8")),
        "{:?}",
        metrics.diagnostics
    );
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("::warning::"))
        .collect();
    assert!(
        matches!(warnings.as_slice(), [line] if line.contains("version 8")),
        "{stderr}"
    );
    velnor_ci::report::check(std::slice::from_ref(&metrics))?;
    Ok(())
}

#[test]
fn a_broken_report_fails_the_check_also_beside_an_unknown_version() -> ResultTest {
    for (name, broken, reason) in [
        ("mbx-reports-not-json", "{", "not JSON"),
        (
            "mbx-reports-no-version",
            r#"{"hits":1}"#,
            "no numeric version",
        ),
        (
            "mbx-reports-no-counts",
            r#"{"version":5,"hits":1}"#,
            "without its counts",
        ),
    ] {
        let repo = fixture(name)?;
        cargo(&repo, "build", broken, "compiled")?;
        cargo(&repo, "build", &report_json(8, 4, 0, 0), "compiled")?;
        let metrics = report(&repo)?;
        assert_eq!(metrics.mbx.unparsed, 2, "{metrics:?}");
        assert!(
            velnor_ci::report::check(std::slice::from_ref(&metrics)).is_err_and(|error| {
                let error = error.to_string();
                error.contains("MBX stats report not understood (1 report(s))")
                    && error.contains(reason)
            }),
            "{metrics:?}"
        );
    }
    Ok(())
}

#[test]
fn a_report_of_an_unknown_version_is_one_unknown_session_not_two() -> ResultTest {
    let repo = fixture("mbx-reports-unknown-once")?;
    cargo(
        &repo,
        "build",
        &report_json(8, 4, 0, 0),
        "mbx[cache]: object cache: 4 hits, 0 misses; 0 B downloaded",
    )?;
    let metrics = report(&repo)?;
    assert!(metrics.mbx.sessions.is_empty(), "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 1);
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    assert_eq!(
        metrics
            .diagnostics
            .iter()
            .filter(|line| line.contains("MBX stats report"))
            .count(),
        1,
        "{metrics:?}"
    );
    Ok(())
}

#[test]
fn a_report_of_an_unknown_version_leaves_the_zero_hit_gate_without_a_verdict() -> ResultTest {
    let lane = |name: &str, versions: &[u64]| -> Result<_, Box<dyn std::error::Error>> {
        let repo = fixture(name)?;
        primed_store(&repo)?;
        for version in versions {
            cargo(&repo, "build", &report_json(*version, 0, 5, 0), "compiled")?;
        }
        write_compiled_lane(&repo, "compiled\n")?;
        with_store(&repo, true)
    };
    let fires = |metrics: &velnor_ci::report::LaneMetrics| {
        metrics
            .violations
            .iter()
            .any(|line| line.contains("MBX object cache: 0 hits"))
    };
    let known = lane("report-mbx-zero-hit-known", &[5])?;
    assert!(fires(&known), "{:?}", known.violations);
    let beside_unknown = lane("report-mbx-zero-hit-unknown", &[5, 8])?;
    assert_eq!(beside_unknown.mbx.unparsed, 1, "{beside_unknown:?}");
    assert!(!fires(&beside_unknown), "{:?}", beside_unknown.violations);
    velnor_ci::report::check(std::slice::from_ref(&beside_unknown))?;
    Ok(())
}
