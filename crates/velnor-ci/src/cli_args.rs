// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use crate::cli_image::{
    ImageAdvanceArgs, ImageAuthorizeArgs, ImageBuildkitArgs, ImageChangesArgs, ImageGateArgs,
    ImageGhcrArgs, ImagePreflightArgs, ImagePromoteArgs, ImagePublishArgs, ImageStageArgs,
    ImageSysrootArgs, ImageVerifyArgs, ImageVerifyPinnedArgs, ImageWakeArgs,
};
use crate::cli_image_oci::{ImagePushOciArgs, ImageSealArgs};
use clap::{Args, Subcommand, ValueEnum};
use velnor_model::{InvalidId, RepoPath};

#[derive(Debug, Subcommand)]
pub enum QualificationCommand {
    #[command(
        about = "Read the needs context from NEEDS_JSON and exit 1 unless every --lane job succeeded, which is the verdict of the qualification compare job. Fails when NEEDS_JSON is unset or invalid, a lane is missing from needs, or a lane result is missing, skipped, cancelled, failure or unknown. Prints a table and appends it to $GITHUB_STEP_SUMMARY"
    )]
    Compare(QualificationCompareArgs),
}

#[derive(Debug, Args)]
pub struct QualificationCompareArgs {
    #[arg(
        long,
        default_values = ["verify-hosted", "verify-scale-set"],
        help = "Job id of a lane the compare job needs; repeat for each lane"
    )]
    pub lane: Vec<String>,
}

#[derive(Debug, Args)]
pub struct CheckConfigurationsArgs {
    #[arg(
        long,
        default_value = "Cargo.toml",
        help = "Cargo manifest to resolve and check"
    )]
    pub manifest_path: PathBuf,
    #[arg(
        long,
        help = "JSON array of named feature configurations; without a file, check the default configuration"
    )]
    pub configurations: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PlanArgs {
    #[arg(
        long,
        num_args = 1..,
        value_parser = repo_path,
        help = "Changed files, relative to the repository root, instead of the files of the pull request"
    )]
    pub changed: Vec<RepoPath>,
    #[arg(
        long,
        help = "Print each selected package with its reason, and the trigger when a root selects everything, instead of the outputs"
    )]
    pub explain: bool,
    #[arg(
        long,
        help = "Select everything, as a scheduled run does, whatever the event and the changed files"
    )]
    pub full: bool,
    #[arg(
        long,
        value_enum,
        requires = "request",
        help = "Write the plan contract of a plan request instead of the Rust selection: ci for a push or merge_group run, qualification for a qualification run"
    )]
    pub mode: Option<PlanMode>,
    #[arg(
        long,
        value_name = "FILE",
        requires = "mode",
        conflicts_with_all = ["changed", "explain", "full", "base_files"],
        help = "The plan request, as velnor-ci write-request wrote it. Writes plan_id, run_key, not_affected_jobs and the qualification_* values to $GITHUB_OUTPUT, and runs neither cargo nor mise. The run key comes from the request, else from $GITHUB_RUN_ID and $VELNOR_RUN_KEY_ATTEMPT or $GITHUB_RUN_ATTEMPT. A pull_request, fork or local request lists in not_affected_jobs the rust-* and check-* jobs its diff does not reach, read from the git checkout in the working directory, .velnor/config.toml, the manifests and the request's lane inventory (which it requires); when git cannot say what changed every job runs. A qualification phase that has a predecessor is refused"
    )]
    pub request: Option<PathBuf>,
    #[arg(
        long,
        value_name = "BRANCH",
        requires = "request",
        help = "The default branch a qualification run must be on; required with --mode qualification"
    )]
    pub default_branch: Option<String>,
    #[arg(
        long = "base-file",
        value_name = "PATH=FILE",
        value_parser = base_file,
        help = "The text a changed Cargo.lock, Cargo.toml or configuration file had before the change: the repository path, an equals sign, and a file holding the old text. Without it a changed Cargo.lock or root Cargo.toml selects everything, and a changed file that makes a check do less (.velnor/rust-ci.toml, a Cargo.toml, a cargo, mise or nextest configuration) counts as adding every such setting it holds, which the run reports as a warning. Repeat for each file"
    )]
    pub base_files: Vec<BaseFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PlanMode {
    Ci,
    Qualification,
}

#[derive(Debug, Clone)]
pub struct BaseFile {
    pub path: RepoPath,
    pub file: PathBuf,
}

fn repo_path(text: &str) -> Result<RepoPath, InvalidId> {
    RepoPath::new(text)
}

fn base_file(text: &str) -> Result<BaseFile, String> {
    let (path, file) = text
        .split_once('=')
        .ok_or_else(|| "expected PATH=FILE".to_owned())?;
    Ok(BaseFile {
        path: RepoPath::new(path).map_err(|e| e.to_string())?,
        file: PathBuf::from(file),
    })
}

#[derive(Debug, Subcommand)]
pub enum BenchCommand {
    #[command(about = "Turn a workflow run into a metrics file; reads GITHUB_TOKEN")]
    Collect(CollectArgs),
    #[command(about = "Print a markdown table comparing two metrics files")]
    Compare(CompareArgs),
    #[command(
        about = "Compare the speed budget of .velnor/rust-ci.toml with the last passed runs of the generated workflow: read the budget, collect the last --last passed attempt-1 runs of each event (a run passed when it concluded success or failure and every job named by VELNOR_REQUIRED_CHECK, default Required, succeeded; cancelled and timed-out runs are never measured), compare their medians and their latest run with the budget, print the three jobs whose duration is furthest above their median, and exit 1 on a breach or on a measurement the budget needs but the runs do not have. Reads GITHUB_TOKEN, which needs actions: read; run in the checkout"
    )]
    Budget(BudgetArgs),
}

#[derive(Debug, Args)]
pub struct BudgetArgs {
    #[arg(
        long,
        default_value_t = 10,
        help = "How many passed runs of each event to measure"
    )]
    pub last: usize,
    #[arg(long, help = "Repository as owner/name")]
    pub repo: Option<String>,
}

#[derive(Debug, Args)]
pub struct CollectArgs {
    #[arg(help = "Workflow run id")]
    pub run_id: u64,
    #[arg(long, help = "Repository as owner/name")]
    pub repo: String,
    #[arg(short, long, help = "Write the metrics file here")]
    pub output: Option<PathBuf>,
    #[arg(long, help = "Accept a run whose run_attempt is greater than 1")]
    pub allow_rerun: bool,
}

#[derive(Debug, Args)]
pub struct CompareArgs {
    #[arg(help = "Metrics file of the first run")]
    pub a: PathBuf,
    #[arg(help = "Metrics file of the second run")]
    pub b: PathBuf,
    #[arg(
        long,
        help = "Compare runs of different workflows or events and label the output with the workload caveat; runs of different repositories are never compared"
    )]
    pub allow_different_populations: bool,
}

#[derive(Debug, Args)]
pub struct CratesMirrorArgs {
    #[arg(long)]
    pub registry: String,
    #[arg(long)]
    pub cainfo: PathBuf,
}

#[derive(Debug, Args)]
pub struct MisePinArgs {
    /// The tool's key in the `[tools]` table, for example mr-boxington
    pub tool: String,
}

#[derive(Debug, Args)]
pub struct ToolsLocalArgs {
    #[arg(value_enum)]
    pub verb: crate::tools_local::Verb,
    #[arg(long)]
    pub key: Option<String>,
}

#[derive(Debug, Args)]
pub struct ToolsVerifyArgs {
    #[arg(value_enum)]
    pub verb: crate::tools_verify::Verb,
}

#[derive(Debug, Subcommand)]
pub enum ImageCommand {
    #[command(
        about = "Verify a pinned, merged PR artifact and its successful CI evidence, then stage its single verified binary in a new directory"
    )]
    VerifyPinned(ImageVerifyPinnedArgs),
    #[command(
        about = "Check a job image candidate: exit 1 unless the OCI archive is a bounded linux/amd64 image whose blobs, layer DiffIDs and graph match the candidate record, the record's archive hash and size match the archive bytes, the build inputs under --root hash to the recorded values, and the record's source commit, ref and workflow identity equal the current GITHUB_* environment and its Buildx version equals buildx_version in .velnor/runner.lock. Prints PASS on success"
    )]
    VerifyCandidate(VerifyCandidateArgs),
    #[command(
        about = "Build the job image candidate: refuse to start, before it runs anything, when its own environment holds a secret-named variable (a name that contains TOKEN, PASSWORD, SECRET, CREDENTIAL, AUTH or KEY in any case, except GIT_AUTHOR_NAME, GIT_AUTHOR_EMAIL and GIT_AUTHOR_DATE), because build-test.sh can read that environment; check that the worktree under --root is clean at --source-commit and equals GITHUB_SHA, copy the Docker client and check the copy against docker_binary_sha256 (docker_arm64_binary_sha256 on arm64) in .velnor/runner.lock, run build-test.sh, check the Docker Buildx plugin against buildx_version and buildx_sha256, build the Dockerfile for linux/amd64 into an OCI archive with the isolated plugin and no credentials, verify the archive, and write the archive and its candidate record (the format verify-candidate checks) as new files outside --root. It never pushes. Prints PASS on success"
    )]
    Build(BuildArgs),
    #[command(
        about = "Publish the job image candidate to ghcr.io/tailrocks/velnor-job by digest. It runs only for the publishing workflow on refs/heads/main and exits 1 before any registry request unless: GITHUB_* names this repository, ref, event, workflow and one commit; the checkout is at GITHUB_SHA, which is the tip of main; the candidate record and archive verify against --root; the run has one unexpired candidate artifact; the latest canonical ci.yml push run of the commit succeeded; and `gh attestation verify` passes for the archive and the record with the repository, workflow, ref and commit pinned. It then uploads each blob and the platform manifest, checks every object again by digest, and writes velnor.job-image-publication.v1 evidence as a new file. Needs GH_TOKEN, GITHUB_ACTOR and VELNOR_CANDIDATE_ARTIFACT_ID. Prints PASS on success"
    )]
    Publish(ImagePublishArgs),
    #[command(
        about = "Check an OCI archive that the build job wrote and write archive-sha256=<hex> and digest=<root digest> to $GITHUB_OUTPUT. It never opens a connection. Exit 1 unless the archive is a bounded OCI layout whose runtime image is linux/amd64 and carries --revision, whose blobs are exactly the referenced ones with the right digests, and whose BuildKit provenance and SBOM attestations are present exactly when --attestations is set, each in-toto statement is well formed and names no other image, each attestation subject names the runtime manifest with its whole size, each provenance statement records --revision as its build revision label, and each SBOM rides in an attestation manifest whose provenance passes. The revision check binds provenance to the commit, not to this image: a statement copied from another build of the same commit passes, and that same-commit substitution is accepted until signatures land. The checks cannot prove who built the archive: provenance is only as trusted as the producer of the archive, and binding it to a signature is a follow-up"
    )]
    Seal(ImageSealArgs),
    #[command(
        about = "Copy a sealed OCI archive to every --image without changing a byte: the root manifest, each child manifest (runtime and attestations) and every blob keep their digests, and only --tag is written, last. Exit 1 before any request unless the archive has the sha256 given by --archive-sha256 and passes the seal checks. On ghcr.io every blob is read back and hashed before any manifest or the tag is written; Docker Hub blobs are checked by HEAD only, because its blob reads redirect to a CDN host that cannot be pinned. Consumers should pin the digest that digest= reports, not the mutable sha-<revision> tag, which a rerun with another archive moves. Reads GITHUB_TOKEN and GITHUB_ACTOR for ghcr.io, and VELNOR_HUB_USERNAME and VELNOR_HUB_TOKEN for Docker Hub. Writes digest=<root digest> to $GITHUB_OUTPUT after every registry names that digest for the tag"
    )]
    PushOci(ImagePushOciArgs),
    #[command(
        about = "Copy the compiled binaries out of the Cargo target directory, which may be a link, into a real directory, and refuse to stage any that is not an x86-64 dynamic binary whose newest GLIBC_ symbol version is within --glibc, that carries a library search path outside $ORIGIN, or whose libssl and libcrypto dependency does not match --openssl. Stages nothing when any binary is refused"
    )]
    Stage(ImageStageArgs),
    #[command(
        about = "Wait until every required check of the commit has passed, as release-gate judges them, then write ready=true to $GITHUB_OUTPUT. Exit 1 when a check failed, when the checks were not green within --wait-seconds, or at once when the newest ci.yml push run of the commit ended without success and no push run is left to report a missing check. With --require-tip, write ready=false and exit 0 when the commit is no longer the tip of the default branch. Reads GITHUB_TOKEN, which needs actions: read, contents: read and statuses: read"
    )]
    Gate(ImageGateArgs),
    #[command(
        about = "After the required job of a commit passed, restart the image-gate job of that commit's image.yml push run on the default branch when it failed because it asked too early. A gate that has not asked yet is left alone, a gate that asked and is still running is waited for, and nothing is restarted unless the gate is the only job that failed. Reads GITHUB_TOKEN, which needs actions: write"
    )]
    Wake(ImageWakeArgs),
    #[command(
        about = "Write IMAGE=true or IMAGE=false to $GITHUB_OUTPUT for each image named by --match: on a pull_request event an image is true when a file of the pull request, or the path it was renamed from, matches one of its globs; any other event, and a pull request of more than 3000 files, select every image. Reads GITHUB_TOKEN, which needs pull-requests: read"
    )]
    Changes(ImageChangesArgs),
    #[command(
        about = "Check that the downloaded staged binaries are exactly the ones that the build job staged: the directory holds only the files named by --sums, each a regular file with the given sha256, so an artifact that was changed after staging (a swapped file or a link) is refused. Never builds or pushes"
    )]
    Verify(ImageVerifyArgs),
    #[command(
        about = "Exit 1 when RUSTFLAGS, CARGO_ENCODED_RUSTFLAGS, CARGO_BUILD_RUSTFLAGS or CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS in the environment set target-cpu or target-feature (either spelling), because the published binary must run on any x86-64 CPU"
    )]
    CpuFlags,
    #[command(
        about = "Refuse to push to a ghcr.io package that already exists as public, because GitHub cannot make a public package private again; a missing package is fine. Reads GITHUB_TOKEN, which needs packages: read"
    )]
    GhcrPreflight(ImageGhcrArgs),
    #[command(
        about = "Point the default-branch tag of every --image at the image of the tip of the default branch, under the lock that the workflow holds: the digest this run pushed when --commit is the tip, otherwise the digest of sha-<tip> read from each registry (nothing moves when the tip has no image there). Then read the tag back in every registry and exit 1, saying that a re-run repairs it, when any registry names another digest. Reads GITHUB_TOKEN, which needs contents: read, and the docker login of the job"
    )]
    Advance(ImageAdvanceArgs),
    #[command(
        about = "Choose the digest-pinned BuildKit image: ask the --mirror registry for the manifest of --image and write image=<mirror>/<image> to $GITHUB_OUTPUT when it serves it by the same digest, or image=<image> otherwise. A failed or slow mirror never fails the step"
    )]
    Buildkit(ImageBuildkitArgs),
    #[command(
        about = "Refuse to push to a Docker Hub repository that is missing or public: log in with VELNOR_HUB_USERNAME and VELNOR_HUB_TOKEN, exit 1 unless the repository exists and is private. Never prints a credential"
    )]
    Preflight(ImagePreflightArgs),
    #[command(
        about = "Refuse a release tag that no trusted authority created: exit 0 only when --actor is one of the --release-actor logins, or an active tag ruleset (own, organization or enterprise) forbids creating, updating and deleting the tag. Reads GITHUB_TOKEN, which needs only the default read access"
    )]
    Authorize(ImageAuthorizeArgs),
    #[command(
        about = "Tag sha-<commit> as <version> in every --image, after checking all of them: exit 1 when sha-<commit> is missing or when <version> already names a different digest, and create nothing then. A version that already names the same digest is left alone. Uses the docker login of the job"
    )]
    Promote(ImagePromoteArgs),
    #[command(
        about = "Download the Debian packages named in the sysroot lock, check each sha256, unpack them with dpkg-deb into --out, keep only the shared OpenSSL libraries and the merged headers, and append X86_64_UNKNOWN_LINUX_GNU_OPENSSL_LIB_DIR and X86_64_UNKNOWN_LINUX_GNU_OPENSSL_INCLUDE_DIR to $GITHUB_ENV"
    )]
    Sysroot(ImageSysrootArgs),
}

#[derive(Debug, Args)]
pub struct BuildArgs {
    #[arg(
        long,
        default_value = ".",
        help = "Source checkout to build; it must be a clean Git worktree"
    )]
    pub root: PathBuf,
    #[arg(long, help = "The commit the checkout must be at")]
    pub source_commit: String,
    #[arg(long, help = "Where to write the candidate OCI archive (a new file)")]
    pub archive: PathBuf,
    #[arg(long, help = "Where to write the candidate record JSON (a new file)")]
    pub record: PathBuf,
    #[arg(
        long,
        help = "The Docker client file to use, for a host whose docker is not the pinned static binary. Without it, the first docker on PATH. Before build-test.sh runs, the path is resolved to one absolute file, refused when it is under --root, and copied into the staging directory; the copy's SHA-256 is checked against docker_binary_sha256 (docker_arm64_binary_sha256 on arm64) in the .velnor/runner.lock under --root, again before the first Docker command, and only the copy is ever run. Each repository pins its own client in its own runner.lock: the SHA-256 of docker/docker inside the official static Docker archive for each architecture"
    )]
    pub docker: Option<PathBuf>,
    #[arg(
        long,
        help = "The docker-buildx plugin file to use. Without it, the first docker-buildx in $DOCKER_CONFIG/cli-plugins (or $HOME/.docker/cli-plugins) and then the system Docker plugin directories. The file is copied, its SHA-256 is checked against buildx_sha256 in .velnor/runner.lock, and only the copy is ever run"
    )]
    pub buildx: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct VerifyCandidateArgs {
    #[arg(
        long,
        default_value = ".",
        help = "Source checkout the record's inputs hash against"
    )]
    pub root: PathBuf,
    #[arg(long, help = "The candidate OCI archive")]
    pub archive: PathBuf,
    #[arg(long, help = "The candidate record JSON")]
    pub record: PathBuf,
}

#[derive(Debug, Args)]
pub struct PrepareArgs {
    #[arg(
        long = "lock-root",
        value_name = "ROOT",
        conflicts_with = "no_locks",
        help = "Write lock_<ROOT> for this Cargo root only (its directory as velnor-gen names it, root for the repository root); repeat for each root the job restores a Target cache for. Without --lock-root and --no-locks, every root recorded in .velnor/rust-metadata.json gets one. A ROOT that is not recorded is an error"
    )]
    pub lock_roots: Vec<String>,
    #[arg(
        long,
        help = "Write no lock_<root> output, for a job that restores no Target cache"
    )]
    pub no_locks: bool,
}

#[derive(Debug, Args)]
pub struct RunnerDriftArgs {
    #[arg(
        long,
        help = "The latest release tag, for example v2.338.2; skips the lookup"
    )]
    pub latest: Option<String>,
    #[arg(
        long,
        help = "When behind, open a Bug for the latest release, or update the oldest open one with that exact title; reads GITHUB_REPOSITORY and needs issues: write"
    )]
    pub file_bug: bool,
}

#[derive(Debug, Args)]
pub struct LaneGuardArgs {
    #[arg(
        long,
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "Comma-separated features the lane step passes to cargo"
    )]
    pub features: Option<String>,
    #[arg(long, help = "The lane step passes --all-features to cargo")]
    pub all_features: bool,
    #[arg(long, help = "The lane step passes --no-default-features to cargo")]
    pub no_default_features: bool,
    #[arg(
        long,
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "The lane's own nextest filter expression"
    )]
    pub filter: String,
    #[arg(
        long,
        help = "The lane owns its tests: the default test steps exclude the filter. The guard lists only on this runner's platform, so the lane must run on the same OS as the root"
    )]
    pub exclusive: bool,
    #[arg(
        long,
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "Comma-separated features the root's default test steps build with (workspace_features)"
    )]
    pub workspace_features: Option<String>,
    #[arg(
        long,
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "Nextest binary id the lane never lists; repeatable"
    )]
    pub except_binary: Vec<String>,
}
