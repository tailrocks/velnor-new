// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_helpers::command_layer_only;

const SCRIPT_ACTION: &str = "actions/github-script@3a2844b7e9c422d3c10d287c895573f7108da1b3";

fn script_job(script: &str, after: &str) -> String {
    let indented = format!("            {}\n", script.lines().collect::<Vec<_>>().join("\n            "));
    format!(
        "jobs:\n  j:\n    permissions:\n      contents: read\n    runs-on: ubuntu-latest\n    steps:\n      - name: export\n        if: '${{{{ !cancelled() }}}}'\n        uses: {SCRIPT_ACTION}\n        with:\n          script: |\n{indented}{after}"
    )
}

const RUNTIME_EXPORT: &str = "core.exportVariable('ACTIONS_RESULTS_URL', process.env.ACTIONS_RESULTS_URL);\ncore.exportVariable('ACTIONS_RUNTIME_TOKEN', process.env.ACTIONS_RUNTIME_TOKEN);";
const BUILD: &str = "      - name: build\n        run: cargo build\n";

#[test]
fn the_generated_runtime_token_export_makes_later_repository_code_a_violation() -> TestResult {
    assert_eq!(violations(&script_job(RUNTIME_EXPORT, BUILD))?, vec!["j: \"build\" carries a token".to_owned()]);
    Ok(())
}

#[test]
fn any_token_exported_to_every_later_step_makes_later_repository_code_a_violation() -> TestResult {
    command_layer_only(|| -> TestResult {
        for script in [
            "core.exportVariable('ACTIONS_ID_TOKEN_REQUEST_TOKEN', process.env.ACTIONS_ID_TOKEN_REQUEST_TOKEN);",
            "core.exportVariable('DEPLOY_CREDENTIAL_TOKEN', 'value');",
        ] {
            assert_eq!(violations(&script_job(script, BUILD))?, vec!["j: \"build\" carries a token".to_owned()], "{script}");
        }
        Ok(())
    })
}

#[test]
fn a_secret_written_to_github_env_makes_later_repository_code_a_violation() -> TestResult {
    command_layer_only(|| -> TestResult {
        let export = "      - name: export\n        env:\n          VELNOR_DEPLOY_SECRET: ${{ secrets.DEPLOY }}\n        run: 'echo \"DEPLOY=$VELNOR_DEPLOY_SECRET\" >> \"$GITHUB_ENV\"'\n";
        let workflow = format!("jobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n{export}{BUILD}");
        assert!(violations(&workflow)?.contains(&"j: \"build\" carries a token".to_owned()));
        Ok(())
    })
}

#[test]
fn an_export_that_carries_no_credential_leaves_later_repository_code_alone() -> TestResult {
    command_layer_only(|| -> TestResult {
        let script = "core.exportVariable('ACTIONS_RESULTS_URL', process.env.ACTIONS_RESULTS_URL);";
        assert_eq!(violations(&script_job(script, BUILD))?, Vec::<String>::new());
        let path = "      - name: path\n        run: 'echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"'\n";
        let workflow = format!("jobs:\n  j:\n    runs-on: ubuntu-latest\n    steps:\n{path}{BUILD}");
        assert_eq!(violations(&workflow)?, Vec::<String>::new());
        Ok(())
    })
}

#[test]
fn the_generated_runtime_token_export_with_no_repository_code_after_it_is_not_a_violation() -> TestResult {
    assert_eq!(violations(&script_job(RUNTIME_EXPORT, ""))?, Vec::<String>::new());
    Ok(())
}
