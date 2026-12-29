// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_workflows::{Invoked, invoked};

use crate::job_trust_boundary_exact_invocations::EXACT_HELPER_INVOCATIONS;
use crate::job_trust_boundary_exact_scripts::{EXACT_DYNAMIC_SCRIPTS, EXACT_HELPER_DIGESTS};
use crate::job_trust_boundary_helpers::single_shell_invocation;

pub(crate) const INSTALL_TOOLS: &str = "fail() { printf '%s\\n' \"::error title=setup-velnor::$1\"; exit 1; }; resolve_tool() { local path; path=\"$(command -v \"$2\")\" && [[ \"$path\" = /* && -f \"$path\" && -x \"$path\" ]] || fail \"required tool '$2' was not found on PATH\"; printf '%s=%s\\n' \"$1\" \"$path\" >> \"$GITHUB_ENV\"; }; for binding in MKTEMP:mktemp CP:cp CHMOD:chmod MKDIR:mkdir ENV:env; do resolve_tool \"VELNOR_HELPER_${binding%:*}\" \"${binding#*:}\"; done; if command -v sha256sum > /dev/null; then checksum=sha256sum; arguments='--check --status'; else checksum=shasum; arguments='-a 256 --check --status'; fi; resolve_tool VELNOR_HELPER_CHECKSUM \"$checksum\"; printf '%s=%s\\n' VELNOR_HELPER_CHECKSUM_ARGUMENTS \"$arguments\" >> \"$GITHUB_ENV\"";

pub(crate) const INSTALL_LAUNCHER: &str = "directory=\"$RUNNER_TEMP/velnor-trusted-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT-$GITHUB_JOB\" && \"$VELNOR_HELPER_MKDIR\" -m 700 \"$directory\" && \"$VELNOR_HELPER_CP\" \"$RUNNER_TEMP/velnor-ci-bin/velnor-ci\" \"$directory/velnor-ci\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$directory/velnor-ci\" && printf '%s\\n' \"$VELNOR_HELPER_LAUNCHER\" > \"$directory/velnor-ci-exec\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$directory/velnor-ci-exec\" && printf '%s=%s\\n' VELNOR_HELPER \"$directory/velnor-ci\" VELNOR_EXEC \"$directory/velnor-ci-exec\" VELNOR_HELPER_SHA256 \"$VELNOR_HELPER_SHA256\" >> \"$GITHUB_ENV\"";
const INSTALL_LAUNCHER_UNIQUE: &str = "directory=\"$RUNNER_TEMP/velnor-trusted-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT-$GITHUB_JOB\" && \"$VELNOR_HELPER_MKDIR\" -m 700 \"$directory\" && \"$VELNOR_HELPER_CP\" \"$VELNOR_CI_BIN/velnor-ci\" \"$directory/velnor-ci\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$directory/velnor-ci\" && printf '%s\\n' \"$VELNOR_HELPER_LAUNCHER\" > \"$directory/velnor-ci-exec\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$directory/velnor-ci-exec\" && printf '%s=%s\\n' VELNOR_HELPER \"$directory/velnor-ci\" VELNOR_EXEC \"$directory/velnor-ci-exec\" VELNOR_HELPER_SHA256 \"$VELNOR_HELPER_SHA256\" >> \"$GITHUB_ENV\"";
const LAUNCHER: &str = "directory=$(\"$VELNOR_HELPER_MKTEMP\" -d \"$RUNNER_TEMP/velnor-helper.XXXXXXXXXX\") && copy=$(\"$VELNOR_HELPER_MKTEMP\" \"$directory/velnor-ci.XXXXXXXXXX\") && \"$VELNOR_HELPER_CP\" \"$VELNOR_HELPER\" \"$copy\" && \"$VELNOR_HELPER_CHMOD\" 500 \"$copy\" && { \"$VELNOR_HELPER_ENV\" -i PATH=/usr/bin:/bin \"$VELNOR_HELPER_CHECKSUM\" $VELNOR_HELPER_CHECKSUM_ARGUMENTS <<< \"$VELNOR_HELPER_SHA256  $copy\" || { printf '%s\\n' 'velnor-ci integrity check failed' >&2; exit 1; }; } && exec \"$copy\" \"$@\"";

const INSTALL_TOOLS_RUN: &str = "eval \"$VELNOR_HELPER_INSTALL_TOOLS\"";
const INSTALL_LAUNCHER_RUN: &str = "eval \"$VELNOR_HELPER_INSTALL_LAUNCHER\"";
const SAFE_RELEASE_PLZ_SCRIPTS: &[&str] = &[
    r#""$RUNNER_TEMP/release-plz" release-pr --forge github --manifest-path Cargo.toml --config release-plz.toml"#,
    r#""$RUNNER_TEMP/release-plz" release --no-verify --forge github --manifest-path Cargo.toml --config release-plz.toml -o json > "$RUNNER_TEMP/release-0.json""#,
];
pub(crate) const PINNED_GH_PROGRAM: &str = "$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh";
const RELEASE_ATTESTATION_VERIFY_PREFIX: &str =
    "\"$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh\" attestation verify ";
const RELEASE_ATTESTATION_VERIFY_SUFFIX: &str = " --repo \"$GITHUB_REPOSITORY\" --source-digest \"$GITHUB_SHA\" --source-ref \"$GITHUB_REF\" --signer-workflow \"$GITHUB_REPOSITORY/.github/workflows/release.yml\" --signer-digest \"$GITHUB_SHA\" --deny-self-hosted-runners";
const RELEASE_ATTESTATION_PATHS: &[&str] = &[
    "dist/BINARY-SHA256SUMS",
    "dist/COMMIT",
    "dist/SHA256SUMS",
    "dist/app-aarch64-apple-darwin.tar.gz",
    "dist/app-aarch64-unknown-linux-musl.tar.gz",
    "dist/app-macos.zip",
    "dist/app-x86_64-unknown-linux-musl.tar.gz",
    "dist/host-aarch64-apple-darwin.tar.gz",
    "dist/host-aarch64-apple-darwin.tar.gz.sha256",
    "dist/host-aarch64-unknown-linux-musl.tar.gz",
    "dist/host-aarch64-unknown-linux-musl.tar.gz.sha256",
    "dist/host-x86_64-unknown-linux-musl.tar.gz",
    "dist/host-x86_64-unknown-linux-musl.tar.gz.sha256",
    "dist/tablerock-aarch64-apple-darwin.tar.gz",
    "dist/tablerock-aarch64-unknown-linux-musl.tar.gz",
    "dist/tablerock-admin-aarch64-apple-darwin.tar.gz",
    "dist/tablerock-admin-aarch64-unknown-linux-musl.tar.gz",
    "dist/tablerock-admin-x86_64-unknown-linux-musl.tar.gz",
    "dist/tablerock-x86_64-unknown-linux-musl.tar.gz",
    "dist/tools-aarch64-unknown-linux-musl.tar.gz",
    "dist/tools-x86_64-unknown-linux-musl.tar.gz",
    "dist/velnor-ci-aarch64-apple-darwin.tar.gz",
    "dist/velnor-ci-aarch64-unknown-linux-musl.tar.gz",
    "dist/velnor-ci-x86_64-apple-darwin.tar.gz",
    "dist/velnor-ci-x86_64-unknown-linux-musl.tar.gz",
    "dist/velnor-gen-aarch64-apple-darwin.tar.gz",
    "dist/velnor-gen-aarch64-unknown-linux-musl.tar.gz",
    "dist/velnor-gen-x86_64-apple-darwin.tar.gz",
    "dist/velnor-gen-x86_64-unknown-linux-musl.tar.gz",
];
const SAFE_RELEASE_HELPER_SCRIPTS: &[&str] = &[
    "sha256sum --check \"$RUNNER_TEMP/release-plz.sha256\"",
    "rustup toolchain install 1.100.1 --profile minimal --no-self-update",
    "git switch --force-create \"$BRANCH\"",
    r#"gh api "repos/$REPOSITORY/git/ref/heads/$BRANCH" --jq '"newest=\(.object.sha == env.COMMIT)"' >> "$GITHUB_OUTPUT""#,
    r#"gh api "repos/$REPOSITORY/compare/$DEFAULT_BRANCH...$COMMIT" --jq '.status == "behind" or .status == "identical" or error("the tagged commit is not on the default branch")'"#,
];
const SAFE_READ_ONLY_TESTS: &[&str] = &[
    "test \"$GITHUB_REF\" = \"$EXPECTED_REF\"",
    "test \"$GITHUB_RUN_ATTEMPT\" = \"$EXPECTED_ATTEMPT\"",
    "test \"$STATE\" = published -o \"$STATE\" = superseded",
];
const SAFE_RENDERER_SCRIPTS: &[&str] = &[
    "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"",
    "echo \"hash=$SOURCES_LOCKS\" >> \"$GITHUB_OUTPUT\"",
    "printf 'cache-primary-key=%s\\ncache-matched-key=%s\\ncache-hit=%s\\n' \"$CACHE_KEY\" \"${NODE_HIT:+$CACHE_KEY}$MATCHED\" \"$EXACT\" >> \"$GITHUB_OUTPUT\"",
    "echo \"MBX_SHARE_OUT_DIR=0\" >> \"$GITHUB_ENV\"",
    "rustup component add clippy rustfmt",
    "rustup target add x86_64-unknown-linux-gnu",
    "mise --no-config --no-env --no-hooks install gh@2.104.0",
    "echo \"key=$CACHE_KEY\" >> \"$GITHUB_OUTPUT\"",
    "echo 'the build can be saved'",
    "echo 'target cache saved after test failure'",
    "echo \"::error title=Draft::CI is not requested on a draft pull request, so its jobs were skipped and Required fails. Mark the pull request ready\"",
    "echo \"::error title=Image::Image workflows run on github.com only: their artifact actions and ghcr.io do not work on a GitHub Enterprise Server or a custom domain\"",
    "echo \"::error title=Image::The staged binaries contain private dependencies and the artifact of a public or internal repository is downloadable by every signed-in user or enterprise member who can read it, so image builds with private_sources need a private repository\"",
    "echo \"$IMAGE $DIGEST\" >> \"$GITHUB_STEP_SUMMARY\"",
    "echo \"::notice title=Image::the main tag was not moved by this commit because the tip has no image to point it at\"",
    "echo \"The main tag was not moved by this run: the tip of main has no image in every registry, so only sha-$COMMIT was pushed.\" >> \"$GITHUB_STEP_SUMMARY\"",
    "echo \"$COMMIT\" > COMMIT",
    "echo \"$VERSION\" > VERSION",
    "test -n \"$COMMIT\" -a \"$CHECKED_OUT\" = \"$COMMIT\"",
    "test -n \"$VERIFIED\" -a \"$CHECKED_OUT\" = \"$VERIFIED\" -a \"$FAMILY\" = \"$VERIFIED\"",
    "test -n \"$G3_CANARY\"",
    "test -n \"$ARTIFACT_ID\"",
    r#"gh api "repos/$GITHUB_REPOSITORY/actions/workflows/update-formula.yml" --jq '"state=\(.state)"' >> "$GITHUB_OUTPUT""#,
    "gh api --method PUT \"repos/$GITHUB_REPOSITORY/actions/workflows/update-formula.yml/enable\"",
    "sleep 180",
    "chmod 0755 dist/plain-svc",
    "chmod 0755 dist/cluster-svc",
    "chmod 0755 dist/legacy-server dist/legacy-migration",
    "chmod 0755 dist-ops/legacy-server dist-ops/legacy-migration",
    "false",
    "true",
    "exit 1",
];
const RELEASE_PLZ_ARCHIVES: &[&str] = &[
    "tar --extract --gzip --file \"$RUNNER_TEMP/release-plz.tar.gz\" --directory \"$RUNNER_TEMP\" release-plz",
];

pub(crate) fn safe_generated_invocation(step: &Value) -> bool {
    let run = step["run"].as_str().unwrap_or_default();
    if (run == INSTALL_TOOLS_RUN && step["env"]["VELNOR_HELPER_INSTALL_TOOLS"] == INSTALL_TOOLS)
        || (run == INSTALL_LAUNCHER_RUN
            && step["env"]["VELNOR_HELPER_INSTALL_LAUNCHER"]
                .as_str()
                .is_some_and(|script| [INSTALL_LAUNCHER, INSTALL_LAUNCHER_UNIQUE].contains(&script))
            && step["env"]["VELNOR_HELPER_LAUNCHER"] == LAUNCHER
            && step["env"]["VELNOR_HELPER_SHA256"]
                .as_str()
                .is_some_and(|digest| EXACT_HELPER_DIGESTS.contains(&digest)))
    {
        return true;
    }
    EXACT_HELPER_INVOCATIONS.contains(&run)
}

pub(crate) fn safe_release_plz_archive(run: &str) -> bool {
    RELEASE_PLZ_ARCHIVES.contains(&run)
}

pub(crate) fn safe_release_helper_script(run: &str) -> bool {
    SAFE_RELEASE_HELPER_SCRIPTS.contains(&run)
        || safe_release_plz_script(run)
        || safe_release_attestation_verification(run)
        || safe_release_plz_download(run)
        || safe_release_gh_download(run)
        || safe_release_gh_digest_check(run)
        || safe_release_gh_archive(run)
        || (EXACT_DYNAMIC_SCRIPTS.contains(&run)
            && (safe_release_plz_digest_write(run) || safe_release_gh_digest_write(run)))
}

pub(crate) fn safe_renderer_script(run: &str) -> bool {
    SAFE_RENDERER_SCRIPTS.contains(&run)
        || safe_dispatch_ref_check(run)
        || safe_read_only_test(run)
        || safe_run_label_removal(run)
        || (EXACT_DYNAMIC_SCRIPTS.contains(&run)
            && (safe_release_context_mbx_store(run)
                || safe_release_version_record(run)
                || safe_image_version_record(run)
                || safe_image_withheld_notice(run)
                || safe_image_withheld_summary(run)
                || safe_image_version_check(run)
                || safe_release_binary_directory_setup(run)
                || safe_release_binary_unpack(run)))
}

fn safe_release_context_mbx_store(run: &str) -> bool {
    let Some(job) = run
        .strip_prefix("echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx-release-")
        .and_then(|run| run.strip_suffix("\" >> \"$GITHUB_ENV\""))
    else {
        return false;
    };
    safe_identifier(job)
}

fn safe_release_version_record(run: &str) -> bool {
    let Some(prefix) = run
        .strip_prefix("echo \"version=${TAG#")
        .and_then(|run| run.strip_suffix("}\" >> \"$GITHUB_OUTPUT\""))
    else {
        return false;
    };
    safe_tag_prefix(prefix)
}

fn safe_image_version_record(run: &str) -> bool {
    let Some(package) = run
        .strip_prefix("echo \"version=${REF_NAME#")
        .and_then(|run| run.strip_suffix("}\" >> \"$GITHUB_OUTPUT\""))
        .and_then(|prefix| prefix.strip_suffix("-v"))
    else {
        return false;
    };
    safe_identifier(package)
}

fn safe_image_withheld_notice(run: &str) -> bool {
    let Some(branch) = run
        .strip_prefix("echo \"::notice title=Image::the ")
        .and_then(|run| {
            run.strip_suffix(
                " tag was not moved by this commit because the tip has no image to point it at\"",
            )
        })
    else {
        return false;
    };
    safe_identifier(branch)
}

fn safe_image_withheld_summary(run: &str) -> bool {
    let Some(summary) = run.strip_prefix("echo \"The ") else {
        return false;
    };
    let Some((branch, _)) = summary.split_once(" tag was not moved by this run: the tip of ")
    else {
        return false;
    };
    let expected = format!(
        "echo \"The {branch} tag was not moved by this run: the tip of {branch} has no image in every registry, so only sha-$COMMIT was pushed.\" >> \"$GITHUB_STEP_SUMMARY\""
    );
    safe_identifier(branch) && run == expected
}

fn safe_tag_prefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-/".contains(&byte))
}

fn safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte))
}

fn safe_run_label_removal(run: &str) -> bool {
    run == "curl --fail --silent --show-error --request DELETE --header @- --header \"Accept: application/vnd.github+json\" \"$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/issues/$PR_NUMBER/labels/ci%3Arun\" <<<\"Authorization: Bearer $GH_TOKEN\""
}

fn single_command(run: &str) -> Option<Vec<String>> {
    if !single_shell_invocation(run) {
        return None;
    }
    let calls = invoked(run);
    match calls.as_slice() {
        [Invoked::Command(arguments)] => Some(arguments.clone()),
        _ => None,
    }
}

fn safe_image_version_check(run: &str) -> bool {
    let Some(package) = run
        .strip_prefix("[[ \"$REF_NAME\" =~ ^")
        .and_then(|run| run.strip_suffix("-v[0-9]{1,40}[.][0-9]{1,40}[.][0-9]{1,40}$ ]]"))
    else {
        return false;
    };
    !package.is_empty()
        && package
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn safe_release_binary_directory_setup(run: &str) -> bool {
    let Some(arguments) = single_command(run) else {
        return false;
    };
    arguments.len() > 2
        && arguments[0] == "mkdir"
        && arguments[1] == "-p"
        && arguments[2..].iter().all(|path| {
            path.strip_prefix("binary/")
                .is_some_and(safe_release_asset_name)
        })
}

fn safe_release_binary_unpack(run: &str) -> bool {
    let Some(arguments) = single_command(run) else {
        return false;
    };
    let [
        tar,
        option,
        archive,
        directory_option,
        directory,
        members @ ..,
    ] = arguments.as_slice()
    else {
        return false;
    };
    let Some(archive) = archive.strip_prefix("dist/") else {
        return false;
    };
    let Some(unpacked) = directory.strip_prefix("binary/") else {
        return false;
    };
    tar == "tar"
        && option == "-xzf"
        && directory_option == "-C"
        && archive == unpacked
        && safe_release_asset_name(archive)
        && !members.is_empty()
        && members
            .iter()
            .all(|member| !member.starts_with('-') && safe_release_asset_name(member))
}

fn safe_release_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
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

pub(crate) fn is_pinned_gh_program(program: &str) -> bool {
    program == PINNED_GH_PROGRAM
}

fn safe_release_gh_download(run: &str) -> bool {
    run == "curl --fail --silent --show-error --location --output \"$RUNNER_TEMP/gh.tar.gz\" https://github.com/cli/cli/releases/download/v2.104.0/gh_2.104.0_linux_amd64.tar.gz"
}

fn safe_release_gh_digest_check(run: &str) -> bool {
    run == "sha256sum --check \"$RUNNER_TEMP/gh.sha256\""
}

fn safe_release_gh_archive(run: &str) -> bool {
    run == "tar --extract --gzip --file \"$RUNNER_TEMP/gh.tar.gz\" --directory \"$RUNNER_TEMP\" gh_2.104.0_linux_amd64/bin/gh"
}

fn safe_release_gh_digest_write(run: &str) -> bool {
    const PREFIX: &str = "printf '%s  %s/gh.tar.gz\\n' ";
    const SUFFIX: &str = " \"$RUNNER_TEMP\" > \"$RUNNER_TEMP/gh.sha256\"";
    let Some(digest) = run
        .strip_prefix(PREFIX)
        .and_then(|run| run.strip_suffix(SUFFIX))
    else {
        return false;
    };
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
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

pub(crate) fn safe_dispatch_ref_check(run: &str) -> bool {
    run == "test \"$GITHUB_REF\" = \"refs/heads/$DEFAULT_BRANCH\""
}

pub(crate) fn safe_read_only_test(run: &str) -> bool {
    SAFE_READ_ONLY_TESTS.contains(&run)
}

pub(crate) fn safe_checksum_generation(run: &str) -> bool {
    if !EXACT_DYNAMIC_SCRIPTS.contains(&run) {
        return false;
    }
    let Some((command, output)) = run.split_once(" >> ").or_else(|| run.split_once(" > ")) else {
        return false;
    };
    if ![
        "SHA256SUMS",
        "../dist/SHA256SUMS",
        "../dist/BINARY-SHA256SUMS",
    ]
    .contains(&output)
        || !single_shell_invocation(command)
    {
        return false;
    }
    let Some(arguments) = command.strip_prefix("sha256sum ") else {
        return false;
    };
    let arguments: Vec<&str> = arguments.split_whitespace().collect();
    let files = arguments.strip_prefix(&["--"]).unwrap_or(&arguments);
    !files.is_empty()
        && files.iter().all(|argument| {
            *argument == "*.tar.gz"
                || (!argument.starts_with('-')
                    && argument.chars().all(|character| {
                        character.is_ascii_alphanumeric() || "./_-".contains(character)
                    }))
        })
}
