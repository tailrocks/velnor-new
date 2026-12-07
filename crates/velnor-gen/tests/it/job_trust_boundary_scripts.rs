// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_workflows::{Invoked, invoked};

use crate::job_trust_boundary_helpers::{
    SAFE_HELPER_INVOCATIONS, helper_arguments_are_safe, single_shell_invocation,
};

pub(crate) const INSTALL_TOOLS: &str = "fail() { printf '%s\\n' \"::error title=setup-velnor::$1\"; exit 1; }; resolve_tool() { local path; path=\"$(command -v \"$2\")\" && [[ \"$path\" = /* && -f \"$path\" && -x \"$path\" ]] || fail \"required tool '$2' was not found on PATH\"; printf '%s=%s\\n' \"$1\" \"$path\" >> \"$GITHUB_ENV\"; }; for binding in MKTEMP:mktemp CP:cp CHMOD:chmod MKDIR:mkdir ENV:env; do resolve_tool \"VELNOR_HELPER_${binding%:*}\" \"${binding#*:}\"; done; if command -v sha256sum > /dev/null; then checksum=sha256sum; arguments='--check --status'; else checksum=shasum; arguments='-a 256 --check --status'; fi; resolve_tool VELNOR_HELPER_CHECKSUM \"$checksum\"; printf '%s=%s\\n' VELNOR_HELPER_CHECKSUM_ARGUMENTS \"$arguments\" >> \"$GITHUB_ENV\"";

pub(crate) const INSTALL_LAUNCHER: &str = "directory=\"$RUNNER_TEMP/velnor-trusted-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT-$GITHUB_JOB\" && \"$VELNOR_HELPER_MKDIR\" -m 700 \"$directory\" && \"$VELNOR_HELPER_CP\" \"$RUNNER_TEMP/velnor-ci-bin/velnor-ci\" \"$directory/velnor-ci\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$directory/velnor-ci\" && printf '%s\\n' \"$VELNOR_HELPER_LAUNCHER\" > \"$directory/velnor-ci-exec\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$directory/velnor-ci-exec\" && printf '%s=%s\\n' VELNOR_HELPER \"$directory/velnor-ci\" VELNOR_EXEC \"$directory/velnor-ci-exec\" VELNOR_HELPER_SHA256 \"$VELNOR_HELPER_SHA256\" >> \"$GITHUB_ENV\"";

const INSTALL_TOOLS_RUN: &str = "eval \"$VELNOR_HELPER_INSTALL_TOOLS\"";
const INSTALL_LAUNCHER_RUN: &str = "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"";
const SOURCED_HELPER: &str = ". \"$VELNOR_EXEC\" ";
const SAFE_RELEASE_PLZ_SCRIPTS: &[&str] = &[
    r#""$RUNNER_TEMP/release-plz" release-pr --forge github --manifest-path Cargo.toml --config release-plz.toml"#,
    r#""$RUNNER_TEMP/release-plz" release --forge github --manifest-path Cargo.toml --config release-plz.toml -o json > "$RUNNER_TEMP/release-0.json""#,
];
const RELEASE_ATTESTATION_VERIFY_PREFIX: &str =
    "mise --no-config --no-env --no-hooks exec gh@2.104.0 -- gh attestation verify ";
const RELEASE_ATTESTATION_VERIFY_SUFFIX: &str = " --repo \"$GITHUB_REPOSITORY\" --source-digest \"$GITHUB_SHA\" --source-ref \"$GITHUB_REF\" --signer-workflow \"$GITHUB_REPOSITORY/.github/workflows/release.yml\" --signer-digest \"$GITHUB_SHA\" --deny-self-hosted-runners";
const RELEASE_ATTESTATION_PATHS: &[&str] = &[
    "dist/BINARY-SHA256SUMS",
    "dist/COMMIT",
    "dist/SHA256SUMS",
    "dist/app-aarch64-apple-darwin.tar.gz",
    "dist/app-aarch64-unknown-linux-musl.tar.gz",
    "dist/app-x86_64-unknown-linux-musl.tar.gz",
    "dist/host-aarch64-apple-darwin.tar.gz",
    "dist/host-aarch64-apple-darwin.tar.gz.sha256",
    "dist/host-aarch64-unknown-linux-musl.tar.gz",
    "dist/host-aarch64-unknown-linux-musl.tar.gz.sha256",
    "dist/host-x86_64-unknown-linux-musl.tar.gz",
    "dist/host-x86_64-unknown-linux-musl.tar.gz.sha256",
    "dist/tools-aarch64-unknown-linux-musl.tar.gz",
    "dist/tools-x86_64-unknown-linux-musl.tar.gz",
    "dist/velnor-ci-aarch64-unknown-linux-musl.tar.gz",
    "dist/velnor-ci-x86_64-unknown-linux-musl.tar.gz",
    "dist/velnor-gen-aarch64-unknown-linux-musl.tar.gz",
    "dist/velnor-gen-x86_64-unknown-linux-musl.tar.gz",
];
const SAFE_RELEASE_HELPER_SCRIPTS: &[&str] = &[
    "sha256sum --check \"$RUNNER_TEMP/release-plz.sha256\"",
    "rustup toolchain install stable --profile minimal --no-self-update",
    "git switch --force-create \"$BRANCH\"",
    r#"gh api "repos/$REPOSITORY/git/ref/heads/$BRANCH" --jq '"newest=\(.object.sha == env.COMMIT)"' >> "$GITHUB_OUTPUT""#,
    r#"gh api "repos/$REPOSITORY/compare/$DEFAULT_BRANCH...$COMMIT" --jq '.status == "behind" or .status == "identical" or error("the tagged commit is not on the default branch")'"#,
];
const RELEASE_PLZ_ARCHIVES: &[&str] = &[
    "tar --extract --file \"$RUNNER_TEMP/release-plz.tar.gz\" release-plz",
    "tar --extract --gzip --file \"$RUNNER_TEMP/release-plz.tar.gz\" --directory \"$RUNNER_TEMP\" release-plz",
];

pub(crate) fn safe_generated_invocation(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    if (run == INSTALL_TOOLS_RUN && step["env"]["VELNOR_HELPER_INSTALL_TOOLS"] == INSTALL_TOOLS)
        || (run == INSTALL_LAUNCHER_RUN
            && step["env"]["VELNOR_HELPER_INSTALL_LAUNCHER"] == INSTALL_LAUNCHER)
    {
        return true;
    }
    if !single_shell_invocation(run) {
        return false;
    }
    let sourced = run.strip_prefix(SOURCED_HELPER);
    let invocation = sourced.unwrap_or(run);
    let known_command = SAFE_HELPER_INVOCATIONS.iter().any(|(command, _, _)| {
        let command = command
            .strip_prefix(". $VELNOR_EXEC ")
            .unwrap_or(command);
        invocation == command
            || invocation
                .strip_prefix(command)
                .is_some_and(|rest| rest.starts_with(' '))
    });
    if !known_command {
        return false;
    }
    let calls = invoked(invocation);
    let [Invoked::Command(arguments)] = calls.as_slice() else {
        return false;
    };
    let mut words = arguments.clone();
    if sourced.is_some() {
        words.insert(0, "$VELNOR_EXEC".to_owned());
        words.insert(0, ".".to_owned());
    }
    SAFE_HELPER_INVOCATIONS.iter().any(|(command, options, positional)| {
        let command: Vec<&str> = command.split_whitespace().collect();
        words.len() >= command.len()
            && command.iter().zip(&words).all(|(expected, actual)| *expected == actual)
            && helper_arguments_are_safe(&words[command.len()..], options, *positional)
    })
}

pub(crate) fn safe_release_plz_archive(run: &str) -> bool {
    RELEASE_PLZ_ARCHIVES.contains(&run)
}

pub(crate) fn safe_release_helper_script(run: &str) -> bool {
    SAFE_RELEASE_HELPER_SCRIPTS.contains(&run)
        || safe_release_plz_script(run)
        || safe_release_attestation_verification(run)
        || safe_release_plz_download(run)
        || safe_release_plz_digest_write(run)
}

pub(crate) fn safe_release_plz_script(run: &str) -> bool {
    SAFE_RELEASE_PLZ_SCRIPTS.contains(&run)
}

fn safe_release_attestation_verification(run: &str) -> bool {
    let Some(path) = run
        .strip_prefix(RELEASE_ATTESTATION_VERIFY_PREFIX)
        .and_then(|run| run.strip_suffix(RELEASE_ATTESTATION_VERIFY_SUFFIX))
    else {
        return false;
    };
    RELEASE_ATTESTATION_PATHS.contains(&path)
}

fn safe_release_plz_download(run: &str) -> bool {
    const PREFIX: &str = "curl --fail --silent --show-error --location --output \"$RUNNER_TEMP/release-plz.tar.gz\" 'https://github.com/release-plz/release-plz/releases/download/release-plz-v0.4.3/";
    const SUFFIX: &str = "'";
    run.strip_prefix(PREFIX)
        .and_then(|asset| asset.strip_suffix(SUFFIX))
        == Some("release-plz-x86_64-unknown-linux-gnu.tar.gz")
}

fn safe_release_plz_digest_write(run: &str) -> bool {
    const PREFIX: &str = "printf '%s  %s/release-plz.tar.gz\\n' ";
    const SUFFIX: &str = " \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/release-plz.sha256\"";
    let Some(digest) = run
        .strip_prefix(PREFIX)
        .and_then(|run| run.strip_suffix(SUFFIX))
    else {
        return false;
    };
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn safe_echo(run: &str) -> bool {
    run == "echo"
}

pub(crate) fn safe_checksum_generation(run: &str) -> bool {
    let Some((command, output)) = run
        .split_once(" >> ")
        .or_else(|| run.split_once(" > "))
    else {
        return false;
    };
    if !["SHA256SUMS", "../dist/SHA256SUMS", "../dist/BINARY-SHA256SUMS"]
        .contains(&output)
        || !single_shell_invocation(command)
    {
        return false;
    }
    let Some(arguments) = command.strip_prefix("sha256sum ") else {
        return false;
    };
    let arguments: Vec<&str> = arguments.split_whitespace().collect();
    !arguments.is_empty()
        && arguments.iter().all(|argument| {
            !argument.starts_with('-')
                && argument
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || "./_-".contains(character))
        })
}
