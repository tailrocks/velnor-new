// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoView;

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};

const AT_OR_ABOVE: [&str; 2] = ["0.1.125", "0.1.126"];
const PATH_DIRS: [&str; 3] = ["~/.cargo/bin", "~/.local/bin", "~/.local/share/mise/shims"];
const SELF_HOSTED: &[u8] = b"runner = 'ubuntu-26.04-scale-set'\n";

fn fixtures() -> Result<Vec<(&'static str, RepoView)>, Box<dyn std::error::Error>> {
    Ok(vec![
        ("default", view(&["Cargo.toml", "lab/Cargo.toml"], None)?),
        ("self-hosted", view(&["Cargo.toml"], Some(SELF_HOSTED))?),
    ])
}

fn on_path(line: &str) -> bool {
    PATH_DIRS
        .iter()
        .any(|dir| line == *dir || line.starts_with(&format!("{dir}/")))
}

#[test]
fn from_0_1_125_no_restored_path_is_on_the_runners_path_before_the_verify_step() -> TestResult {
    let mut restores = 0;
    for (name, base) in fixtures()? {
        for pin in AT_OR_ABOVE {
            let mut repo = base.clone();
            pin_helper(&mut repo, pin)?;
            let yaml = crate::yaml_tree::document(&workflow(&repo)?)?;
            for (job, body) in yaml["jobs"].as_object().ok_or("jobs missing")? {
                let steps = body["steps"].as_array().cloned().unwrap_or_default();
                let Some(verify) = steps.iter().position(|step| step["id"] == "toolsverify")
                else {
                    continue;
                };
                for step in &steps[..verify] {
                    let key = step["with"]["key"].as_str().unwrap_or_default();
                    let cache = step["uses"].as_str().unwrap_or_default().starts_with("actions/cache/");
                    if cache && key.starts_with("velnor-tools-") && !key.starts_with("velnor-tools-anchor-") {
                        restores += 1;
                        for line in step["with"]["path"].as_str().unwrap_or_default().lines() {
                            assert!(!on_path(line.trim()), "{name} {pin} {job}: {line}");
                        }
                    }
                    let text = format!("{} {}", step["run"], step["env"]);
                    assert!(!text.contains("GITHUB_PATH"), "{name} {pin} {job}: {text}");
                    assert!(
                        !step["uses"].as_str().unwrap_or_default().starts_with("jdx/mise-action"),
                        "{name} {pin} {job}"
                    );
                }
            }
        }
    }
    assert!(restores > 0);
    Ok(())
}
