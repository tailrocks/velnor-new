// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::{MACHO_HELPER, VERDICT_RECORD_HELPER};
use std::collections::BTreeSet;
use std::error::Error;

use crate::release_unguarded::expected_release;
use velnor_model::{
    PackageName,
    RELEASE_CONFIG_PATH,
    RELEASE_WORKFLOW_PATH,
    RepoPath,
    RepoView,
    Target,
    TargetKind,
    TargetName,
};
use velnor_rust::LOCK_PATH;

use crate::pipeline::view;
use crate::yaml_tree::{Node, parse};

pub(crate) const LOCK: &str =
    include_str!("../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock");
pub(crate) const READY: &str = "needs.gate.outputs.ready == 'true'";
pub(crate) const PUSH: &str = "github.event.workflow_run.event == 'push'";
pub(crate) const NOT_CANCELLED: &str = "github.event.workflow_run.conclusion != 'cancelled'";
pub(crate) const DEFAULT_BRANCH: &str =
    "github.event.workflow_run.head_branch == github.event.repository.default_branch";
pub(crate) const APP_MINT_FLOOR: &str = "0.1.114";
pub(crate) const RELEASE_HELPER_FLOOR: &str = "0.1.143";

pub(crate) struct Root {
    pub(crate) dir: &'static str,
    pub(crate) package: &'static str,
    pub(crate) prefix: &'static str,
    pub(crate) publishes: bool,
}

pub(crate) const APP: Root = Root {
    dir: ".",
    package: "app",
    prefix: "release-plz-app-",
    publishes: false,
};
pub(crate) const TOOLS: Root = Root {
    dir: "tools",
    package: "tools",
    prefix: "release-plz-tools-",
    publishes: false,
};

pub(crate) const DASHED: Root = Root {
    dir: ".",
    package: "my-app",
    prefix: "release-plz-my-app-",
    publishes: false,
};
pub(crate) const SPACED: Root = Root {
    dir: "my tools",
    package: "tools",
    prefix: "release-plz-tools-",
    publishes: false,
};

pub(crate) const ISOLATED: &str = "mise --no-config --no-env --no-hooks";
pub(crate) const MBX_REQUESTS: &str = "'rust[mr_boxington=true]@1.99.1' 'mr-boxington@v1.30.0'";
pub(crate) const ZIGBUILD_REQUESTS: &str = "'rust[mr_boxington=true]@1.99.1' 'mr-boxington@v1.30.0' 'zig@0.17.1' 'aqua:rust-cross/cargo-zigbuild@0.24.1'";

pub(crate) const FOLDER_STEP: &str = "mkdir \"$RUNNER_TEMP/mise-release\"";
pub(crate) const EMPTY_STEP: &str = ": > \"$RUNNER_TEMP/mise-release/empty.toml\"";
pub(crate) const CONFIG_STEP: &str =
    "printf '%s\\n' \"$VELNOR_MISE_CONFIG\" > \"$RUNNER_TEMP/mise-release/mise.toml\"";
pub(crate) const LOCK_STEP: &str = "printf 'lockfile_version = 3\\n%s\\n' \"$VELNOR_MISE_LOCK\" > \"$RUNNER_TEMP/mise-release/mise.lock\"";
pub(crate) const INSTALL_STEP: &str =
    "mise -C \"$RUNNER_TEMP/mise-release\" --no-env --no-hooks install --locked";

pub(crate) fn executed(requests: &str, command: &str) -> String {
    format!("{ISOLATED} exec {requests} -- {command}")
}

pub(crate) fn dashed() -> Result<(String, Node), Box<dyn Error>> {
    render(&[DASHED], Some("[[binaries]]\npackage = \"my-app\"\n"))
}

pub(crate) fn release_plz(root: &Root) -> String {
    let publishing = if root.publishes {
        "publish_no_verify = true\npublish_timeout = \"5m\""
    } else {
        "git_only = true"
    };
    format!(
        "[workspace]\ngit_tag_name = \"{{{{ package }}}}-v{{{{ version }}}}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npr_branch_prefix = \"{}\"\n{publishing}\n\n[[package]]\nname = \"{}\"\n",
        root.prefix, root.package
    )
}

fn join_manifest(dir: &str) -> String {
    if dir == "." {
        "Cargo.toml".to_owned()
    } else {
        format!("{dir}/Cargo.toml")
    }
}

pub(crate) fn release_view(
    roots: &[Root],
    release_toml: Option<&str>,
) -> Result<RepoView, Box<dyn Error>> {
    let manifests: Vec<String> = if roots.is_empty() {
        vec!["Cargo.toml".to_owned()]
    } else {
        roots.iter().map(|root| join_manifest(root.dir)).collect()
    };
    let refs: Vec<&str> = manifests.iter().map(String::as_str).collect();
    let mut view = view(&refs, Some(b"full_run = \"off\"\n"))?;
    for (root, manifest) in roots.iter().zip(&manifests) {
        let metadata = view
            .rust_metadata
            .get_mut(&RepoPath::new(manifest.as_str())?)
            .ok_or("no metadata for the root")?;
        metadata.members[0].name = PackageName::new(root.package)?;
        for name in [root.package, "rg"] {
            metadata.members[0].targets.push(Target {
                name: TargetName::new(name)?,
                kinds: vec![TargetKind::Bin],
                tests: false,
                doctest: false,
                source: None,
                requires_features: false,
                required_features: Vec::new(),
            });
        }
    }
    view.tracked_paths.insert(LOCK_PATH);
    view.files.insert(LOCK_PATH, LOCK.as_bytes().to_vec());
    view.files.insert(
        RepoPath::new("mise.toml")?,
        b"[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n[tools]\nzig = \"0.17.1\"\n\"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\"\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n\"aqua:release-plz/release-plz\" = \"0.4.3\"\n".to_vec(),
    );
    view.files.insert(
        RepoPath::new("mise.lock")?,
        b"[[tools.mr-boxington]]\nversion = \"1.30.0\"\nspecifiers = [\"v1.30.0\"]\n\n[tools.mr-boxington.\"platforms.linux-arm64\"]\nchecksum = \"sha256:1111111111111111111111111111111111111111111111111111111111111111\"\nurl = \"https://github.com/jdx/mr-boxington/releases/download/v1.30.0/mbx-aarch64-unknown-linux-gnu.tar.gz\"\nsigner = \"sigstore-oidc:https://github.com/jdx/mr-boxington/.github/workflows/release.yml\"\n\n[tools.mr-boxington.\"platforms.linux-x64\"]\nchecksum = \"sha256:2222222222222222222222222222222222222222222222222222222222222222\"\nurl = \"https://github.com/jdx/mr-boxington/releases/download/v1.30.0/mbx-x86_64-unknown-linux-gnu.tar.gz\"\nsigner = \"sigstore-oidc:https://github.com/jdx/mr-boxington/.github/workflows/release.yml\"\n\n[tools.mr-boxington.\"platforms.macos-arm64\"]\nchecksum = \"sha256:3333333333333333333333333333333333333333333333333333333333333333\"\nurl = \"https://github.com/jdx/mr-boxington/releases/download/v1.30.0/mbx-aarch64-apple-darwin.tar.gz\"\nsigner = \"sigstore-oidc:https://github.com/jdx/mr-boxington/.github/workflows/release.yml\"\n\n[[tools.\"aqua:nextest-rs/nextest/cargo-nextest\"]]\nversion = \"0.9.151\"\n\n[tools.\"aqua:nextest-rs/nextest/cargo-nextest\".\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n\n[tools.\"aqua:nextest-rs/nextest/cargo-nextest\".\"platforms.linux-x64\"]\nchecksum = \"sha256:abcd\"\nurl = \"https://example.invalid/nextest\"\n\n[[tools.\"aqua:release-plz/release-plz\"]]\nversion = \"0.4.3\"\n\n[tools.\"aqua:release-plz/release-plz\".\"platforms.linux-arm64\"]\nurl = \"https://github.com/release-plz/release-plz/releases/download/release-plz-v0.4.3/release-plz-aarch64-unknown-linux-gnu.tar.gz\"\nchecksum = \"sha256:abcd\"\n\n[tools.\"aqua:release-plz/release-plz\".\"platforms.linux-x64\"]\nchecksum = \"sha256:a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90\"\nurl = \"https://github.com/release-plz/release-plz/releases/download/release-plz-v0.4.3/release-plz-x86_64-unknown-linux-gnu.tar.gz\"\n[[tools.zig]]\nversion = \"0.17.1\"\n\n[tools.zig.\"platforms.linux-x64\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz\"\nchecksum = \"sha256:4444444444444444444444444444444444444444444444444444444444444444\"\n\n[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-aarch64-linux-0.17.1.tar.xz\"\nchecksum = \"sha256:5555555555555555555555555555555555555555555555555555555555555555\"\n\n\n[[tools.\"aqua:rust-cross/cargo-zigbuild\"]]\nversion = \"0.24.1\"\n\n[tools.\"aqua:rust-cross/cargo-zigbuild\".\"platforms.linux-x64\"]\nurl = \"https://github.com/rust-cross/cargo-zigbuild/releases/download/v0.24.1/cargo-zigbuild-x86_64-unknown-linux-gnu.tar.xz\"\nchecksum = \"sha256:6666666666666666666666666666666666666666666666666666666666666666\"\n\n[tools.\"aqua:rust-cross/cargo-zigbuild\".\"platforms.linux-arm64\"]\nurl = \"https://github.com/rust-cross/cargo-zigbuild/releases/download/v0.24.1/cargo-zigbuild-aarch64-unknown-linux-gnu.tar.xz\"\nchecksum = \"sha256:7777777777777777777777777777777777777777777777777777777777777777\"\n\n\n".to_vec(),
    );
    view.files.insert(
        RepoPath::new(".github/workflows/lint.yml")?,
        b"name: Lint\non: pull_request\n".to_vec(),
    );
    if let Some(text) = release_toml {
        view.files
            .insert(RELEASE_CONFIG_PATH, text.as_bytes().to_vec());
        crate::pipeline::pin_for_keys(&mut view)?;
        pin_at_least(&mut view, RELEASE_HELPER_FLOOR)?;
        if builds_for_macos(text) {
            pin_at_least(&mut view, &macho_pin())?;
        }
    }
    for root in roots {
        let manifest = RepoPath::new(if root.dir == "." {
            "Cargo.toml".to_owned()
        } else {
            format!("{}/Cargo.toml", root.dir)
        })?;
        if let Some(metadata) = view.rust_metadata.get_mut(&manifest) {
            metadata.members[0].name = PackageName::new(root.package)?;
        }
        view.files.entry(manifest).or_insert_with(|| {
            format!(
                "[package]\nname = \"{}\"\nversion = \"0.1.0\"\n",
                root.package
            )
            .into_bytes()
        });
        let path = if root.dir == "." {
            "release-plz.toml".to_owned()
        } else {
            format!("{}/release-plz.toml", root.dir)
        };
        view.files
            .insert(RepoPath::new(path)?, release_plz(root).into_bytes());
    }
    Ok(view)
}

pub(crate) fn render(
    roots: &[Root],
    release_toml: Option<&str>,
) -> Result<(String, Node), Box<dyn Error>> {
    let mut files = expected_release(&release_view(roots, release_toml)?)?;
    let text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    let tree = parse(&text)?;
    Ok((text, tree))
}

fn builds_for_macos(release_toml: &str) -> bool {
    release_toml.contains("[[binaries]]")
        && (!release_toml.contains("platforms") || release_toml.contains("macos"))
}

pub(crate) fn macho_pin() -> String {
    format!("0.1.{}", MACHO_HELPER.patch().max(VERDICT_RECORD_HELPER.patch()))
}

/// Raises the pin to `minimum` when the view pins an older release, and keeps a newer one.
pub(crate) fn pin_at_least(view: &mut RepoView, minimum: &str) -> Result<(), Box<dyn Error>> {
    let patch = |version: &str| {
        version
            .rsplit('.')
            .next()
            .and_then(|n| n.parse::<u64>().ok())
    };
    let lock = String::from_utf8(view.files.get(&LOCK_PATH).ok_or("no helper lock")?.clone())?;
    let current = lock
        .lines()
        .find(|line| line.starts_with("version = "))
        .and_then(|line| line.split('"').nth(1))
        .ok_or("no version in the helper lock")?
        .to_owned();
    if patch(&current) < patch(minimum) {
        view.files
            .insert(LOCK_PATH, lock.replace(&current, minimum).into_bytes());
    }
    Ok(())
}

/// Like `render`, with the helper pinned to `version` so two configs compare byte for byte.
pub(crate) fn render_pinned(
    roots: &[Root],
    release_toml: Option<&str>,
    version: &str,
) -> Result<(String, Node), Box<dyn Error>> {
    let mut view = release_view(roots, release_toml)?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", version).into_bytes());
    let mut files = expected_release(&view)?;
    let text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    let tree = parse(&text)?;
    Ok((text, tree))
}

pub(crate) fn app() -> Result<(String, Node), Box<dyn Error>> {
    render(&[APP], Some("[[binaries]]\npackage = \"app\"\n"))
}

pub(crate) fn two_roots() -> Result<(String, Node), Box<dyn Error>> {
    render(
        &[APP, TOOLS],
        Some("roots = [\".\", \"tools\"]\nafter = [\"CI\", \"Lint\"]\n"),
    )
}

pub(crate) const TWO_BINARIES: &str = "roots = [\".\", \"tools\"]\n[[binaries]]\npackage = \"app\"\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\n";

pub(crate) const LINUX_BINARIES: &str = "roots = [\".\", \"tools\"]\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\"]\n";

pub(crate) fn two_binaries() -> Result<(String, Node), Box<dyn Error>> {
    render(&[APP, TOOLS], Some(TWO_BINARIES))
}

pub(crate) fn jobs(tree: &Node) -> Result<Vec<(&str, &Node)>, Box<dyn Error>> {
    let jobs = tree.get("jobs").ok_or("no jobs")?;
    jobs.keys()
        .into_iter()
        .map(|id| Ok((id, jobs.get(id).ok_or("job vanished")?)))
        .collect()
}

pub(crate) fn steps(job: &Node) -> &[Node] {
    job.get("steps").map_or(&[], Node::items)
}

pub(crate) fn uses(step: &Node) -> Option<&str> {
    step.get("uses").and_then(Node::text)
}

pub(crate) fn conjuncts(job: &Node) -> BTreeSet<String> {
    job.get("if").and_then(Node::text).map_or_default(|text| {
        text.trim_start_matches("${{ ")
            .trim_end_matches(" }}")
            .split(" && ")
            .map(str::to_owned)
            .collect()
    })
}

pub(crate) fn below_app_mint(error: &velnor_gen::GenerateError) -> bool {
    matches!(
        error,
        velnor_gen::GenerateError::Rules(violations)
            if violations.iter().all(|violation| {
                matches!(violation.rule, velnor_render::Rule::ReleaseAppKeyHelperTooOld(_))
            })
    )
}

pub(crate) fn is_app_token(step: &Node) -> bool {
    step.get("run").and_then(Node::text).is_some_and(crate::token_identity::mints_run)
        || step.get("uses").and_then(Node::text).is_some_and(crate::token_identity::mints_uses)
}

pub(crate) fn app_steps(job: &Node) -> Vec<&Node> {
    steps(job).iter().filter(|step| is_app_token(step)).collect()
}
