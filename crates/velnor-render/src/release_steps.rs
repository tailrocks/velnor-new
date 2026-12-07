// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, RELEASE_PLZ_FILE};
use velnor_release::{ReleasePlan, RootPlan};

use crate::rules::{APP_TOKEN_ACTION, RenderedJob, RenderedStep, Value};
use crate::steps::{CHECKOUT, MISE};

pub(crate) const RECORD_RECOVERY_HELPER: (u64, u64, u64) = (0, 1, 93);
pub(crate) const RECORD_GROUPS_HELPER: (u64, u64, u64) = (0, 1, 97);
const RELEASE_APP_HELPER_MINT: (u64, u64, u64) = (0, 1, 114);
const APP_STEP: &str = "app";
pub(crate) const COMMIT_OUTPUT_SUFFIX: &str = "_commit";
pub(crate) const APP_TOKEN_COMMIT: &str = "64ab729a6294000f5aa4a4bc0b73d1f32bc45510";
pub(crate) const APP_TOKEN_VERSION: &str = "v3.3.0";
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
        ..RenderedStep::default()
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
        ..RenderedStep::default()
    }
}

pub(crate) const TOOLCHAIN: &str = "stable";

fn run_step(name: &str, run: String, env: Vec<(String, Value)>) -> RenderedStep {
    RenderedStep {
        name: name.to_owned(),
        env,
        run: Some(run),
        ..RenderedStep::default()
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

pub(crate) fn app_token(helper: &HelperRelease, scopes: &[(&str, &str)]) -> RenderedStep {
    let step = RenderedStep {
        id: Some(APP_STEP.to_owned()),
        name: "Create the release App token".to_owned(),
        ..RenderedStep::default()
    };
    if helper.version().at_least(RELEASE_APP_HELPER_MINT) {
        let permissions: Vec<String> = scopes
            .iter()
            .map(|(scope, access)| format!("--permission={}:{access}", scope.replace('-', "_")))
            .collect();
        return RenderedStep {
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
            ..step
        };
    }
    let mut with = variables(&[
        ("client-id", "${{ secrets.RELEASE_APP_ID }}"),
        ("private-key", "${{ secrets.RELEASE_APP_PRIVATE_KEY }}"),
        ("owner", "${{ github.repository_owner }}"),
        ("repositories", "${{ github.event.repository.name }}"),
    ]);
    with.extend(scopes.iter().map(|(scope, access)| {
        (
            format!("permission-{scope}"),
            Value::Text((*access).to_owned()),
        )
    }));
    RenderedStep {
        uses: Some(format!("{APP_TOKEN_ACTION}@{APP_TOKEN_COMMIT}")),
        uses_comment: Some(APP_TOKEN_VERSION.to_owned()),
        with,
        ..step
    }
}

pub(crate) fn revoke_app_token(mut job: RenderedJob) -> RenderedJob {
    if job
        .steps
        .iter()
        .any(|step| step.id.as_deref() == Some(APP_STEP) && step.uses.is_none())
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
            ..RenderedStep::default()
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
        ..RenderedStep::default()
    }
}

pub(crate) fn release_plz_step(name: String, run: &str) -> RenderedStep {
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
        run: Some(format!(
            "{RELEASE_PLZ_BIN} {}",
            run.strip_prefix("release-plz ").unwrap_or(run)
        )),
        ..RenderedStep::default()
    }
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
