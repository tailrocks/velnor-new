// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::{RELEASE_WORKFLOW_PATH, RepoView};
use velnor_rust::LOCK_PATH;

use crate::release_family_fixture::{generate, tools_like};
use crate::release_fixture::{APP, APP_MINT_FLOOR, LOCK, Root, jobs, release_view};
use crate::release_unguarded::expected_release_nested;
use crate::yaml_tree::{Node, parse};

type TestResult = Result<(), Box<dyn Error>>;

const BELOW: [&str; 2] = [APP_MINT_FLOOR, "0.1.124"];
const AT_OR_ABOVE: [&str; 2] = ["0.1.125", "0.1.200"];
const LINUX: &str = "platforms = [\"linux-x64\", \"linux-arm64\"]\n";
const CHECK: &str = "[[checks]]\nname = \"Lint the repository\"\nrun = \"bash scripts/lint.sh\"\n";

struct Tier {
    hosted: String,
    x64: String,
    arm: String,
}

fn tier(pin: &str) -> Tier {
    if AT_OR_ABOVE.contains(&pin) {
        Tier {
            hosted: "ubuntu-26.04".to_owned(),
            x64: "ubuntu-26.04".to_owned(),
            arm: "ubuntu-26.04-arm".to_owned(),
        }
    } else {
        Tier {
            hosted: format!("ubuntu-{}", "latest"),
            x64: format!("ubuntu-{}", "24.04"),
            arm: format!("ubuntu-{}-arm", "24.04"),
        }
    }
}

fn render(pin: &str, roots: &[Root], config: &str) -> Result<Node, Box<dyn Error>> {
    let mut view: RepoView = release_view(roots, Some(config))?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", pin).into_bytes());
    let text = expected_release_nested(&view)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    Ok(parse(&text)?)
}

fn runs_on(tree: &Node, id: &str) -> Result<String, Box<dyn Error>> {
    Ok(jobs(tree)?
        .into_iter()
        .find(|(name, _)| *name == id)
        .ok_or_else(|| format!("no job {id}"))?
        .1
        .get("runs-on")
        .and_then(Node::text)
        .ok_or("no runs-on")?
        .to_owned())
}

fn assert_gate(tree: &Node, pin: &str, native_macos: bool, listed: &[&str]) -> TestResult {
    let tier = tier(pin);
    for id in listed {
        runs_on(tree, id).map_err(|error| format!("{pin}: {error}"))?;
    }
    for (id, job) in jobs(tree)? {
        let actual = job
            .get("runs-on")
            .and_then(Node::text)
            .ok_or("no runs-on")?;
        let wanted = if id.starts_with("build-") && id.ends_with("linux-arm64") {
            tier.arm.as_str()
        } else if id.starts_with("build-") && id.contains("macos") && native_macos {
            "macos-15"
        } else if id.starts_with("build-") {
            tier.x64.as_str()
        } else {
            tier.hosted.as_str()
        };
        assert_eq!(actual, wanted, "{pin}: {id}");
    }
    Ok(())
}

fn macos(pin: &str) -> &'static str {
    if AT_OR_ABOVE.contains(&pin) {
        "platforms = [\"linux-x64\", \"linux-arm64\", \"macos-arm64\", \"macos-x64\"]\n"
    } else {
        LINUX
    }
}

#[test]
fn the_binary_jobs_follow_the_gate_at_every_pin() -> TestResult {
    let listed = [
        "gate",
        "release-pr",
        "tag",
        "build-app-linux-x64",
        "build-app-linux-arm64",
        "sums-app",
        "verify-app",
        "publish-app",
        "check-lint-the-repository",
    ];
    for pin in BELOW.into_iter().chain(AT_OR_ABOVE) {
        let config = format!(
            "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\n{}attest = true\nchecksum_files = \"sha256\"\n{CHECK}",
            macos(pin)
        );
        let tree = render(pin, &[APP], &config)?;
        assert_gate(&tree, pin, false, &listed)?;
    }
    Ok(())
}

#[test]
fn a_package_without_a_binary_finalizes_on_the_gated_runner() -> TestResult {
    for pin in BELOW.into_iter().chain(AT_OR_ABOVE) {
        let tree = render(pin, &[APP], "roots = [\".\"]\n")?;
        assert_gate(&tree, pin, false, &["gate", "release-pr", "tag", "finalize"])?;
    }
    Ok(())
}

#[test]
fn the_family_jobs_follow_the_gate_at_every_pin() -> TestResult {
    let listed = ["gate", "sums-family", "verify-family", "publish-family"];
    let tag_push = "family_trigger = \"tag_push\"\ncommit_file = true\nattest = true\n";
    for required_checks in ["", "family_required_checks = false\n"] {
        for pin in [APP_MINT_FLOOR, "0.1.124", "0.1.125", "0.1.200"] {
            let (_, tree) = generate(pin, &tools_like(&format!("{required_checks}{tag_push}")))?;
            assert_gate(&tree, pin, false, &listed)?;
        }
    }
    Ok(())
}

#[test]
fn a_native_macos_runner_keeps_macos_15_and_the_linux_jobs_follow_the_gate() -> TestResult {
    for pin in AT_OR_ABOVE {
        let config = format!(
            "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\n{}macos_runner = true\n",
            macos(pin)
        );
        let tree = render(pin, &[APP], &config)?;
        assert_gate(&tree, pin, true, &["build-app-macos-arm64", "build-app-macos-x64"])?;
        assert_eq!(runs_on(&tree, "build-app-macos-arm64")?, "macos-15");
        assert_eq!(runs_on(&tree, "build-app-linux-x64")?, "ubuntu-26.04");
    }
    Ok(())
}

#[test]
fn an_explicit_check_runner_follows_the_gate() -> TestResult {
    let labels: Vec<String> = ["latest", "24.04", "24.04-arm", "22.04", "20.04"]
        .map(|suffix| format!("ubuntu-{suffix}"))
        .to_vec();
    for label in &labels {
        let config = format!(
            "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\n{LINUX}[[checks]]\nname = \"Lint the repository\"\nrun = \"bash scripts/lint.sh\"\nruns_on = \"{label}\"\n"
        );
        for pin in BELOW {
            let tree = render(pin, &[APP], &config)?;
            assert_eq!(&runs_on(&tree, "check-lint-the-repository")?, label, "{pin}");
        }
        for pin in AT_OR_ABOVE {
            let message = render(pin, &[APP], &config)
                .err()
                .ok_or_else(|| format!("{pin} {label}: accepted"))?
                .to_string();
            let (wanted, other) = if label.ends_with("-arm") {
                ("use \"ubuntu-26.04-arm\"", "use \"ubuntu-26.04\"")
            } else {
                ("use \"ubuntu-26.04\"", "use \"ubuntu-26.04-arm\"")
            };
            assert!(message.contains(label.as_str()), "{pin} {label}: {message}");
            assert!(message.contains(wanted), "{pin} {label}: {message}");
            assert!(!message.contains(other), "{pin} {label}: {message}");
        }
    }
    Ok(())
}

#[test]
fn a_check_runner_with_whitespace_or_odd_characters_is_refused_at_every_pin() -> TestResult {
    let latest = format!("ubuntu-{}", "latest");
    let current = "ubuntu-26.04";
    let labels = [
        format!("{latest} "),
        format!(" {latest}"),
        format!("{latest}\t"),
        format!("{current} "),
        format!(" {current}"),
        format!("{current}\t"),
        "ubuntu 26.04".to_owned(),
        "ubuntu-26.04'".to_owned(),
        "ubuntu-26.04$".to_owned(),
    ];
    for label in &labels {
        let config = format!(
            "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\n{LINUX}[[checks]]\nname = \"Lint the repository\"\nrun = \"bash scripts/lint.sh\"\nruns_on = {label:?}\n"
        );
        for pin in BELOW.into_iter().chain(AT_OR_ABOVE) {
            let message = render(pin, &[APP], &config)
                .err()
                .ok_or_else(|| format!("{pin} {label:?}: accepted"))?
                .to_string();
            assert!(
                message.contains("letters, digits, dashes, underscores and dots"),
                "{pin} {label:?}: {message}"
            );
        }
    }
    Ok(())
}

#[test]
fn macos_runner_is_refused_below_the_gate() {
    let config = "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\nmacos_runner = true\n";
    for pin in BELOW {
        assert!(render(pin, &[APP], config).is_err(), "{pin}");
    }
}
