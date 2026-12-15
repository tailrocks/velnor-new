// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;

fn cargo_commands(steps: &[serde_json::Value]) -> Vec<usize> {
    steps
        .iter()
        .enumerate()
        .filter(|(_, step)| {
            step["run"].as_str().is_some_and(|run| {
                run.contains("\"$VELNOR_EXEC\" run -- cargo")
                    && !run.contains("cargo-fmt")
                    && !run.contains("cargo-deny")
                    && !run.contains("cargo-machete")
            })
        })
        .map(|(index, _)| index)
        .collect()
}

pub(crate) fn assert_phase(
    job: &serde_json::Value,
    steps: &[serde_json::Value],
    token: usize,
    fetches: std::ops::RangeInclusive<usize>,
) -> TestResult {
    let compiling = cargo_commands(steps);
    assert_eq!(token + 1, *fetches.start());
    let check = steps
        .iter()
        .position(|step| step["id"] == "private-check")
        .ok_or("no check step")?;
    assert!(compiling.iter().all(|index| index > fetches.end()), "{job}");
    for (index, step) in steps.iter().enumerate() {
        let rendered = step.to_string();
        assert_eq!(
            rendered.contains("private-token"),
            fetches.contains(&index) || index == token || index == check,
            "{rendered}"
        );
        assert_eq!(
            rendered.contains("DEPS_APP_PRIVATE_KEY"),
            index == token,
            "{rendered}"
        );
    }
    for index in compiling {
        let step = &steps[index];
        assert!(
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains(" --offline")),
            "{step}"
        );
        assert_eq!(step["env"]["CARGO_NET_OFFLINE"], "true", "{step}");
    }
    let fetch_step = &steps[*fetches.start()];
    assert_eq!(
        fetch_step["env"]["VELNOR_PRIVATE_TOKEN"],
        "${{ steps.private-token.outputs.token }}"
    );
    assert_eq!(fetch_step["env"]["VELNOR_API_URL"], "${{ github.api_url }}");
    let run = fetch_step["run"].as_str().ok_or("fetch run missing")?;
    let listed = fetch_step["env"]["VELNOR_FETCH_MANIFESTS"].as_str().unwrap_or_default();
    assert!(
        format!("{run} {listed}").contains("--manifest-path ") && format!("{run} {listed}").contains("Cargo.toml"),
        "{run}"
    );
    let create = &steps[token];
    assert_eq!(
        create["env"]["VELNOR_APP_PRIVATE_KEY"],
        "${{ secrets.DEPS_APP_PRIVATE_KEY }}"
    );
    let mint = create["run"].as_str().ok_or("mint run missing")?;
    assert!(
        mint.ends_with("app-token --owner=acme --repository=shared-lib --repository=other-lib"),
        "{mint}"
    );
    assert!(
        steps.iter().enumerate().all(|(index, step)| {
            !step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("jdx/mise-action@"))
                || index > *fetches.end()
        }),
        "{job}"
    );
    assert!(
        create["if"]
            .as_str()
            .is_some_and(|guard| guard.contains("head.repo.full_name == github.repository"))
    );
    Ok(())
}
