// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{HANDOFF_SECTION, PRODUCER, ci, runs, steps};
use crate::facts::TestResult;

#[test]
fn generated_check_private_fetch_stages_an_empty_cargo_home() -> TestResult {
    let config = format!(
        "{HANDOFF_SECTION}[[lint]]\nkind = 'generated-check'\nfrom_source = true\n"
    );
    let tree = ci(&["Cargo.toml"], &config)?;
    let producer = &tree["jobs"][PRODUCER];
    let stage = steps(producer)
        .iter()
        .find(|step| runs(step, "sources stage --job-key lint-generated-check"))
        .ok_or("generated-check has no staged source directory")?;
    assert_eq!(
        stage["run"],
        "velnor-ci sources stage --job-key lint-generated-check --empty"
    );
    let fetch = steps(producer)
        .iter()
        .find(|step| {
            step["env"]["CARGO_HOME"]
                .as_str()
                .is_some_and(|home| home.ends_with("/velnor-sources/lint-generated-check"))
                && runs(step, "fetch ")
        })
        .ok_or("generated-check has no redirected private fetch")?;
    assert_eq!(
        fetch["env"]["CARGO_HOME"],
        "${{ runner.temp }}/velnor-sources/lint-generated-check"
    );
    let recipient = &tree["jobs"]["lint-generated-check"];
    assert!(
        steps(recipient)
            .iter()
            .any(|step| runs(step, "fetch --anonymous")),
        "{recipient}"
    );
    Ok(())
}
