// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_workflows::{Invoked, invoked};

use crate::job_trust_boundary_exact_scripts::EXACT_DYNAMIC_SCRIPTS;
use crate::job_trust_boundary_helpers::single_shell_invocation;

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

pub(crate) fn safe_dispatch_ref_check(run: &str) -> bool {
    run == "test \"$GITHUB_REF\" = \"refs/heads/$DEFAULT_BRANCH\""
}

pub(crate) fn safe_read_only_test(run: &str) -> bool {
    SAFE_READ_ONLY_TESTS.contains(&run)
}
