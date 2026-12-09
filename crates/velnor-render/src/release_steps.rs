// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, RELEASE_PLZ_FILE};
use velnor_release::{ReleasePlan, RootPlan};

use crate::rules::{RenderedJob, RenderedStep, Rule, RuleViolation, Value};
use crate::steps::{CHECKOUT, MISE};

pub(crate) const RECORD_RECOVERY_HELPER: (u64, u64, u64) = (0, 1, 93);
pub(crate) const RECORD_GROUPS_HELPER: (u64, u64, u64) = (0, 1, 97);
pub(crate) const RELEASE_APP_HELPER_MINT: (u64, u64, u64) = (0, 1, 114);
pub(crate) const APP_STEP: &str = "app";
pub(crate) const COMMIT_OUTPUT_SUFFIX: &str = "_commit";
pub(crate) const APP_TOKEN_COMMIT: &str = "f418cff399f7aef4c2f0ad47e25ca7a6abbdd6fc";
pub(crate) const APP_TOKEN_VERSION: &str = "v3.4.0";
pub(crate) const APP_TOKEN_OUTPUT: &str = "${{ steps.app.outputs.token }}";

pub(crate) fn expression(condition: &str) -> String {
    format!("${{{{ {condition} }}}}")
}

pub(crate) fn permissions(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(scope, access)| ((*scope).to_owned(), (*access).to_owned()))
        .collect()
}

pub(crate) fn variables(items: &[(&str, &str)]) -> Vec<(String, Value)> {
    items
        .iter()
        .map(|(key, value)| ((*key).to_owned(), Value::Expr((*value).to_owned())))
        .collect()
}

pub(crate) fn checkout(reference: &str, depth: u64) -> RenderedStep {
    RenderedStep {
        name: "Check out".to_owned(),
        uses: Some(CHECKOUT.to_owned()),
        with: vec![
            ("ref".to_owned(), Value::Expr(reference.to_owned())),
            ("fetch-depth".to_owned(), Value::Int(depth)),
            ("persist-credentials".to_owned(), Value::Bool(false)),
        ],
        ..RenderedStep::generated()
    }
}

pub(crate) fn install_tool(tool: &str) -> RenderedStep {
    RenderedStep {
        name: format!("Install {tool}"),
        uses: Some(MISE.to_owned()),
        with: vec![
            (
                "version".to_owned(),
                Value::Text(velnor_model::MISE_VERSION.to_owned()),
            ),
            ("sha256".to_owned(), crate::mise_digest::pinned_sha256()),
            ("install_args".to_owned(), Value::Text(tool.to_owned())),
            ("cache".to_owned(), Value::Bool(false)),
        ],
        ..RenderedStep::configured()
    }
}

pub(crate) const TOOLCHAIN: &str = "1.100.1";

pub(crate) fn run_step(name: &str, run: String, env: Vec<(String, Value)>) -> RenderedStep {
    RenderedStep {
        name: name.to_owned(),
        env,
        run: Some(run),
        ..RenderedStep::generated()
    }
}

pub(crate) const RELEASE_PLZ_BIN: &str = "\"$RUNNER_TEMP/release-plz\"";
const RELEASE_PLZ_ARCHIVE: &str = "\"$RUNNER_TEMP/release-plz.tar.gz\"";

pub(crate) fn install_release_plz(plan: &ReleasePlan) -> Vec<RenderedStep> {
    vec![
        run_step(
            "Download release-plz",
            format!(
                "curl --fail --silent --show-error --location --output {RELEASE_PLZ_ARCHIVE} {}",
                shell_word(&plan.release_plz_url)
            ),
            Vec::new(),
        ),
        run_step(
            "Write the release-plz digest",
            format!(
                "printf '%s  %s/release-plz.tar.gz\\n' {} \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/release-plz.sha256\"",
                plan.release_plz_sha256
            ),
            Vec::new(),
        ),
        run_step(
            "Verify the release-plz digest",
            "sha256sum --check \"$RUNNER_TEMP/release-plz.sha256\"".to_owned(),
            Vec::new(),
        ),
        run_step(
            "Unpack release-plz",
            format!(
                "tar --extract --gzip --file {RELEASE_PLZ_ARCHIVE} --directory \"$RUNNER_TEMP\" release-plz"
            ),
            Vec::new(),
        ),
        run_step(
            "Install the Rust toolchain",
            format!("rustup toolchain install {TOOLCHAIN} --profile minimal --no-self-update"),
            Vec::new(),
        ),
    ]
}

const NO_PROGRAM_VARIABLES: &[(&str, &str)] = &[
    ("RUSTC_WRAPPER", ""),
    ("RUSTC_WORKSPACE_WRAPPER", ""),
    ("CARGO_BUILD_RUSTC_WRAPPER", ""),
    ("CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", ""),
    ("CARGO_BUILD_RUSTC", "rustc"),
    ("RUSTC", "rustc"),
];

pub(crate) fn app_token(scopes: &[(&str, &str)]) -> RenderedStep {
    let permissions: Vec<String> = scopes
        .iter()
        .map(|(scope, access)| format!("--permission={}:{access}", scope.replace('-', "_")))
        .collect();
    RenderedStep {
        id: Some(APP_STEP.to_owned()),
        name: "Create the release App token".to_owned(),
        env: variables(&[
            ("VELNOR_APP_CLIENT_ID", "${{ secrets.RELEASE_APP_ID }}"),
            (
                "VELNOR_APP_PRIVATE_KEY",
                "${{ secrets.RELEASE_APP_PRIVATE_KEY }}",
            ),
            ("VELNOR_API_URL", "${{ github.api_url }}"),
            ("OWNER", "${{ github.repository_owner }}"),
            ("REPOSITORY", "${{ github.event.repository.name }}"),
        ]),
        run: Some(format!(
            "velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPOSITORY\" {}",
            permissions.join(" ")
        )),
        ..RenderedStep::generated()
    }
}

pub(crate) fn require_app_token_helper(
    jobs: &[RenderedJob],
    helper: &HelperRelease,
) -> Result<(), Vec<RuleViolation>> {
    let holds_key = jobs
        .iter()
        .flat_map(|job| &job.steps)
        .any(|step| step.id.as_deref() == Some(APP_STEP));
    if holds_key && !helper.version().at_least(RELEASE_APP_HELPER_MINT) {
        return Err(vec![RuleViolation {
            job: String::new(),
            step: 0,
            rule: Rule::ReleaseAppKeyHelperTooOld(helper.version().to_string()),
        }]);
    }
    Ok(())
}

pub(crate) fn revoke_app_token(mut job: RenderedJob) -> RenderedJob {
    if job
        .steps
        .iter()
        .any(|step| step.id.as_deref() == Some(APP_STEP))
    {
        job.steps.push(RenderedStep {
            name: "Revoke the release App token".to_owned(),
            condition: Some(expression("always() && steps.app.outputs.token != ''")),
            continue_on_error: true,
            env: variables(&[
                ("VELNOR_APP_TOKEN", APP_TOKEN_OUTPUT),
                ("VELNOR_API_URL", "${{ github.api_url }}"),
            ]),
            run: Some("velnor-ci revoke-token".to_owned()),
            ..RenderedStep::generated()
        });
    }
    job
}

pub(crate) fn refuse_commands(roots: &[RootPlan], tag_job: bool) -> RenderedStep {
    let files: Vec<String> = roots
        .iter()
        .map(|root| shell_word(&join(&root.root, RELEASE_PLZ_FILE)))
        .collect();
    let tags: Vec<String> = roots
        .iter()
        .flat_map(|root| {
            let file = join(&root.root, RELEASE_PLZ_FILE);
            root.packages
                .iter()
                .map(|(_, pattern)| pattern)
                .chain(&root.workspace_tags)
                .map(move |pattern| {
                    format!(
                        "--tag-pattern {} {}",
                        shell_word(&file),
                        shell_word(pattern.as_str())
                    )
                })
        })
        .collect();
    let prefixes: Vec<String> = roots
        .iter()
        .filter(|_| tag_job)
        .map(|root| {
            format!(
                "--branch-prefix {} {}",
                shell_word(&join(&root.root, RELEASE_PLZ_FILE)),
                shell_word(&root.pr_branch_prefix)
            )
        })
        .collect();
    let mut env = variables(&[
        ("GITHUB_TOKEN", "${{ github.token }}"),
        ("REPOSITORY", "${{ github.repository }}"),
    ]);
    env.push((
        "RUSTUP_TOOLCHAIN".to_owned(),
        Value::Text(TOOLCHAIN.to_owned()),
    ));
    env.extend(
        NO_PROGRAM_VARIABLES
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Value::Text((*value).to_owned()))),
    );
    let name = if prefixes.is_empty() {
        "Refuse a release-plz config that runs commands, changes the tag patterns or names another registry"
    } else {
        "Refuse a release-plz config that runs commands, changes the tag patterns or the branch prefixes or names another registry"
    };
    RenderedStep {
        name: name.to_owned(),
        env,
        run: Some(
            std::iter::once(format!(
                "velnor-ci release check-config {}",
                files.join(" ")
            ))
            .chain(tags)
            .chain(prefixes)
            .chain(["--repo=\"$REPOSITORY\" --manifests".to_owned()])
            .chain(tag_job.then(|| "--released-versions".to_owned()))
            .collect::<Vec<_>>()
            .join(" "),
        ),
        ..RenderedStep::generated()
    }
}

pub(crate) const NO_VERIFY: &str = "--no-verify";
fn release_plz_step(name: String, run: String) -> RenderedStep {
    let mut env = variables(&[
        ("GITHUB_TOKEN", APP_TOKEN_OUTPUT),
        ("GIT_TOKEN", APP_TOKEN_OUTPUT),
    ]);
    env.push((
        "RUSTUP_TOOLCHAIN".to_owned(),
        Value::Text(TOOLCHAIN.to_owned()),
    ));
    env.extend(
        NO_PROGRAM_VARIABLES
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Value::Text((*value).to_owned()))),
    );
    RenderedStep {
        name,
        env,
        run: Some(run),
        ..RenderedStep::third_party()
    }
}

pub(crate) fn open_release_pr_step(name: String, arguments: &str) -> RenderedStep {
    release_plz_step(name, format!("{RELEASE_PLZ_BIN} release-pr {arguments}"))
}

pub(crate) fn tag_releases_step(name: String, arguments: &str, output: &str) -> RenderedStep {
    release_plz_step(
        name,
        format!("{RELEASE_PLZ_BIN} release {NO_VERIFY} {arguments} -o json > {output}"),
    )
}

pub(crate) fn release_plz_arguments(root: &RootPlan) -> String {
    format!(
        "--forge github --manifest-path {} --config {}",
        shell_word(&join(&root.root, "Cargo.toml")),
        shell_word(&join(&root.root, RELEASE_PLZ_FILE))
    )
}

pub(crate) fn label(root: &RootPlan) -> &str {
    if root.root == "." {
        "the repository root"
    } else {
        &root.root
    }
}

pub(crate) fn join(root: &str, file: &str) -> String {
    if root == "." {
        file.to_owned()
    } else {
        format!("{root}/{file}")
    }
}

pub(crate) fn shell_word(word: &str) -> String {
    if word
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/'))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}
