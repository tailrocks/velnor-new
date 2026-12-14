// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

mod app_token;
mod fetch_reports;
pub use crate::cli_inputs::{
    AuditArgs, InputsArgs, InputsBatchArgs, InputsBuildArgs, InputsCommand, InputsReadsCommand,
    InputsReadsExportArgs, InputsSaveArgs, RestoredArgs,
};
mod gate;
mod report;
mod resolve_qualification;
pub use app_token::AppTokenArgs;
pub use fetch_reports::FetchReportsArgs;
mod write_request;
pub use crate::cli_args::{
    BaseFile, BenchCommand, BudgetArgs, BuildArgs, CheckConfigurationsArgs, CollectArgs,
    CompareArgs, CratesMirrorArgs, ImageCommand, LaneGuardArgs, MisePinArgs, PlanArgs, PlanMode,
    PrepareArgs, QualificationCommand, QualificationCompareArgs, RunnerDriftArgs, ToolsLocalArgs,
    ToolsVerifyArgs, VerifyCandidateArgs,
};
pub use crate::cli_cache::{CacheCommand, DecideArgs, DeleteEntryArgs, TrimArgs};
pub use crate::cli_handoff::{
    SourcesBudgetArgs, SourcesKeygenArgs, SourcesOpenArgs, SourcesSealArgs, SourcesStageArgs,
};
pub use crate::cli_homebrew::{
    CheckDetectedArgs, DispatchArgs, HomebrewCommand, ProposeArgs, UpdateArgs, VerifyArgs,
};
pub use crate::cli_image::{ImagePublishArgs, ImageStageArgs, ImageSysrootArgs, OpensslMode};
pub use crate::cli_image_oci::{ImagePushOciArgs, ImageSealArgs};
pub use crate::cli_secrets::ScanSecretsArgs;
pub use crate::cli_test_groups::{GroupFilter, TestGroupsCheckArgs, TestGroupsCommand};
pub use gate::GateArgs;
pub use report::ReportArgs;
pub use resolve_qualification::ResolveQualificationArgs;
pub use write_request::WriteRequestArgs;

#[derive(Debug, Parser)]
#[command(
    name = "velnor-ci",
    about = "Measures CI runs and compares the measurements"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(
        subcommand,
        about = "Restore and stage the PR's cumulative build delta"
    )]
    Delta(crate::delta_cli::DeltaCommand),
    #[command(
        about = "Write ci-metrics.json and the lane summary; --check checks lane artifacts for cache waste"
    )]
    Report(ReportArgs),
    #[command(subcommand, about = "Collect and compare run metrics")]
    Bench(BenchCommand),
    #[command(
        subcommand,
        about = "Keep tracked files' modification times with a cached target directory, and audit the files packages read at compile time"
    )]
    Inputs(InputsCommand),
    #[command(
        about = "Print and write to $GITHUB_OUTPUT ready=true when the commit is on the default branch and all required checks outside the explicit --pr-only-check list passed in push jobs on that branch at the exact commit; ready=false while a check is unfinished; exit 1 on a failed check, invalid exemption or off-branch commit. Reads GITHUB_TOKEN, which needs contents: read, actions: read and statuses: read; PR-only exemptions also need checks: read and visible ruleset bypass_actors metadata"
    )]
    ReleaseGate(ReleaseGateArgs),
    #[command(
        about = "The required check: read the needs context from NEEDS_JSON, and the spec in the variable --spec-env names, and the plan outputs of the plan job the spec names, then exit 1 unless every job the plan scheduled succeeded, no job it did not schedule failed, and every package that listed tests in a selected test job ran at least one. Fails when the plan job failed, a plan output is missing or invalid, a job is missing from needs, or a result is cancelled or unknown. Prints a table and appends it to $GITHUB_STEP_SUMMARY"
    )]
    Gate(GateArgs),
    #[command(
        about = "Download every report artifact the plan expects, all at once from one listing of the run: read the artifact names from matrix.include[].artifact_id of <run-dir>/plan.json, list the run's artifacts, download each expected one over --connections connections and extract it to <run-dir>/reports/<artifact name>; the listing and every download get three attempts, all artifacts together may extract to at most --max-extract-bytes, and two live artifacts with one expected name are an error. Every expected artifact is attempted before the command fails; exit 1 names each one that was never uploaded, expired or could not be downloaded, and a missing, oversized, non-regular, symbolic-link or malformed plan.json (a repeated object key is malformed). Reads GITHUB_TOKEN, which needs actions: read"
    )]
    FetchReports(FetchReportsArgs),
    #[command(
        about = "Exit 1 unless the tag is rust-ci-v or tools-v followed by the version of this program"
    )]
    CheckTag(CheckTagArgs),
    #[command(
        subcommand,
        about = "Record what release-plz released, and publish a release's draft"
    )]
    Release(ReleaseCommand),
    #[command(
        subcommand,
        about = "Update the formulas of a Homebrew tap from releases, verify them, propose them as pull requests and start the update from a release workflow"
    )]
    Homebrew(HomebrewCommand),
    #[command(
        about = "Select the Rust packages the changed files affect, and write rust_<root>_mode, rust_<root>_packages, rust_<root>_test_filter, rust_<root>_package_args (the package selection for cargo doc: --workspace for all, -p <name> for each selected package, empty for none), rust_<root>_doctests and rust_<root>_docs (run or skip; both run when GITHUB_EVENT_NAME is schedule) and rust_<root>_doctests_known (true when a fenced doctest was found, false otherwise) for each Cargo root to $GITHUB_OUTPUT; run in the checkout. Reads .velnor/rust-metadata.json instead of running cargo and fails when a Cargo.toml changed after velnor-gen generate wrote it. Fails when default_branch in .velnor/rust-ci.toml differs from repository.default_branch of the event payload. On a pull_request event, and on a push or merge_group event when on_main is \"affected\", it lists the changed files with git diff between the parents of the merge commit that is checked out (fetch-depth: 2, HEAD must be GITHUB_SHA) and reads the base text of a changed Cargo.lock or root Cargo.toml from the first parent with git show; it needs no token and no network, and selects everything when git cannot tell. Any other event, and a push or merge_group event when on_main is \"everything\", selects everything. --changed replaces the git listing"
    )]
    Plan(PlanArgs),
    #[command(
        about = "On a push, write the step output skip=true to $GITHUB_OUTPUT when a merge_group run of this same workflow (GITHUB_WORKFLOW_REF) already passed on GITHUB_SHA, and skip=false otherwise. A run has passed when every job named by VELNOR_REQUIRED_CHECK (default Required) in the latest attempt of the latest merge_group run of this workflow on GITHUB_SHA succeeded, and there is at least one, whether the run has completed or is still in progress; the conclusion of the run does not decide it. When the skip would apply, it also reads GET /repos/$GITHUB_REPOSITORY/compare/<before>...$GITHUB_SHA, with <before> from the push payload at GITHUB_EVENT_PATH, and writes skip=false when any file of the push, or the previous name of a renamed file, is named Cargo.lock, when before is missing or all zeros, and when the compare fails, is not ahead or lists 300 files or more. Fails safe: any other event, missing variable or API error writes skip=false and exits 0. Reads GITHUB_TOKEN, which needs actions: read and contents: read"
    )]
    MergeGroupPassed,
    #[command(
        about = "On a pull_request run, print a ::warning:: when no active ruleset of the base branch (GITHUB_BASE_REF) has a merge_queue rule, because pr_ci = \"label\" is safe only with a merge queue (one GET /repos/$GITHUB_REPOSITORY/rules/branches/<base>, five pages of 100 rules at most). A failed lookup (403, 404, a bad response) prints a warning that says so. Prints nothing when a queue is required or on any other event, and always exits 0. Reads GITHUB_TOKEN, which needs only the default read access"
    )]
    MergeQueueCheck,
    #[command(
        about = "Write the plan request file the planner reads, from the run's context: the event name and payload, the commit, the repository and, on a workflow_dispatch run, the qualification inputs and the runner's GITHUB_* values. Each context value is an argument that defaults to its GITHUB_* variable. Needs no VELNOR_REQUEST_FILE. The file is written once, under $RUNNER_TEMP, and an existing file is an error"
    )]
    WriteRequest(WriteRequestArgs),
    #[command(
        about = "On a workflow_dispatch qualification run, resolve the predecessor the request names: re-read that run attempt through the GitHub API (default branch, event, conclusion, workflow path, repository), walk its receipt artifacts, derive the source delta from git for useful_delta, and write $RUNNER_TEMP/velnor/qualification-cache-admission.json. Writes nothing for a phase with no predecessor. Reads GH_TOKEN (or GITHUB_TOKEN) and GITHUB_API_URL; run in the checkout"
    )]
    ResolveQualification(ResolveQualificationArgs),
    #[command(
        about = "Run after the tools are installed, in the checkout: exit 1 naming each tool that mise does not report at its pinned version, append RUSTUP_AUTO_INSTALL=0 and the CI build profile to $GITHUB_ENV, and write the step output compat and one step output lock_<root> per Cargo root to $GITHUB_OUTPUT (--lock-root and --no-locks narrow the roots). lock_<root> is the SHA-256 of the root's Cargo.lock without the versions of the workspace's own path packages, which the Target cache key uses. Reads .velnor/rust-metadata.json, which velnor-gen generate writes, and fails when it is missing or unreadable"
    )]
    Prepare(PrepareArgs),
    #[command(
        about = "Write the crates mirror under $RUNNER_TEMP and install a Cargo wrapper for every working directory and Cargo home"
    )]
    CratesMirror(CratesMirrorArgs),
    #[command(
        about = "Run cargo fetch --locked for each manifest (--manifest-path, or --manifests-env naming a variable of JSON [[hex path, fetch]] pairs, which skips a pair whose fetch is false) with the token in VELNOR_PRIVATE_TOKEN given to git for that command only, then revoke the token with DELETE /installation/token on the API in VELNOR_API_URL. Starts cargo and git by absolute path from the tool directories the runner installed, with an environment it builds itself, so that the checkout's configuration cannot redirect the token. Without a token it runs cargo fetch --locked --offline and fails when the restored caches lack a dependency"
    )]
    Fetch(FetchArgs),
    #[command(
        about = "Fetch private GitHub release assets for test fixtures. For each --asset owner/name,tag,asset,sha256,dest: with the token in VELNOR_PRIVATE_TOKEN, look the release up by tag on the API in VELNOR_API_URL, download the asset by id (the token is not sent to the redirect target), check its SHA-256 and only then move it to <dest>/<asset> under the current directory; a digest mismatch, a destination that is absolute, holds .. or passes a symbolic link, or a missing asset fails the command and leaves no file. The token is revoked with DELETE /installation/token afterwards, also when a download fails. Without a token it re-checks the digest of the file that a cache restored and makes no request, and fails when the file is missing or differs, naming the fork case"
    )]
    FetchAssets(FetchAssetsArgs),
    #[command(
        about = "Run before the private-source token step on a merge_group event: read the queue entry from VELNOR_MERGE_GROUP_HEAD_REF (gh-readonly-queue/<base>/pr-<number>-<sha>), look the pull request up with GET /repos/$GITHUB_REPOSITORY/pulls/<number> on the API in VELNOR_API_URL with the job token in GITHUB_TOKEN, and write allowed=true to $GITHUB_OUTPUT only when its head repository is $GITHUB_REPOSITORY, its author's login does not end in [bot], when the live queue ref of that entry still points at $GITHUB_SHA, the commit this run checked out, and when the GraphQL merge queue entry of that pull request (one query on the same API, pullRequest, headCommit, baseCommit) has the base commit that the queue ref names and the head commit that the live queue ref points at. Every other queue entry of the same base whose commit is in that checkout (one GET /repos/$GITHUB_REPOSITORY/compare/<base>...$GITHUB_SHA, at most three pages of 100 commits) must pass the same pull request checks; a queue of 100 entries or more fails. Writes allowed=false and exits 0 for a malformed reference, a failed lookup, a fork or bot entry, a merge queue entry that does not match, a queue that was rebuilt, a bound that is exceeded or anything else, so that no token is created"
    )]
    PrivateTokenAllowed,
    #[command(
        about = "Create a GitHub App installation token for the --repository repositories of --owner with only the --permission permissions (contents:read when none is named), and write it to $GITHUB_OUTPUT as token after an ::add-mask:: line. Signs a JWT of at most ten minutes (iss VELNOR_APP_CLIENT_ID) with the PEM private key in VELNOR_APP_PRIVATE_KEY, which never leaves the process, looks the installation up with GET /repos/<owner>/<first repository>/installation and asks POST /app/installations/<id>/access_tokens on the API in VELNOR_API_URL. A permission that is not <name>:read or <name>:write, or a name given twice, makes no request. Runs no post step: a later step of the job revokes the token"
    )]
    AppToken(AppTokenArgs),
    #[command(
        about = "Revoke the GitHub App installation token in VELNOR_APP_TOKEN with DELETE /installation/token on the API in VELNOR_API_URL, the API that app-token minted it on. An empty or unset VELNOR_APP_TOKEN fails and makes no request"
    )]
    RevokeToken,
    #[command(
        about = "Use the runner's shared MBX store: when VELNOR_MBX_SHARED_DIR names an absolute, existing, symlink-free, writable directory and the event is trusted (a push or schedule on the default branch), append MBX_CACHE_DIR to $GITHUB_ENV. Every other event, and a directory that fails a check (with a warning), keeps the per-job store that the generated `Private mbx store` step sets before this one. Whenever the variable is set, every event appends the same pod-private MBX_SHIMS_DIR under $RUNNER_TEMP, because mbx names its compiler shims in HOST_CC and a different path recompiles build scripts. Always appends MBX_SHARE_OUT_DIR=0, so that build script outputs stay under target/ and a restored target does not depend on the store"
    )]
    MbxStore,
    #[command(
        about = "Keep the mise, rustup and cargo proxy directories on the node's own disk. restore copies ~/.local/share/mise and ~/.rustup from tools/<key> and stages ~/.cargo/bin in $RUNNER_TEMP/velnor-tools/cargo-bin, never in ~/.cargo/bin of the store (VELNOR_MBX_SHARED_DIR on a trusted event, VELNOR_MBX_SEED_DIR otherwise) and writes hit=true or hit=false to $GITHUB_OUTPUT, so the network cache action can be skipped on a hit; save, on a trusted event only, copies them into tools/<key> with an atomic rename, keeping the two newest keys. A missing store, a failed check or a failed copy is a miss, never an error. restore first deletes ~/.local/share/mise, ~/.rustup and ~/.cargo/bin so that the home holds exactly the stored tree, and clear (no --key) deletes the same three directories and the stage before any restore; both refuse, with a warning and nothing deleted, a symlinked tool directory or parent, and (helper 0.1.111 or later) a HOME that is a symlink, dangling or looping included, not absolute or the filesystem root"
    )]
    ToolsLocal(ToolsLocalArgs),
    #[command(
        about = "Print the exact release that the workspace's mise.toml (and .mise.toml) pins for <tool>, with a leading v removed, and fail unless it is one X.Y.Z release that mise.lock, when present, resolves to the same version. A range, latest, a loose or leading-zero version, a missing pin or two different pins fail. Appends version=<release> to $GITHUB_OUTPUT when that variable is set"
    )]
    MisePin(MisePinArgs),
    #[command(
        about = "Verify restored tools against the anchor digest a trusted run recorded. read, in the one job that restores the anchor cache entry, takes $RUNNER_TEMP/velnor-tools-anchor/digest when $VELNOR_ANCHOR_MATCHED names the restored entry and writes anchor=<digest> to $GITHUB_OUTPUT, anchor=malformed when the anchor file is not a digest, or an empty anchor= when there is none; check, after the restores, keeps ~/.local/share/mise, ~/.rustup and the staged ~/.cargo/bin only when their digest equals $VELNOR_TOOLS_ANCHOR, then moves the stage into ~/.cargo/bin, and otherwise deletes the first two and the stage and leaves ~/.cargo/bin alone, writing verified=true or verified=false, and prints the malformed-anchor notice even when nothing was restored; record, after the install, refuses an event that is not a push, schedule or workflow_dispatch on the default branch, writes matches= and recorded= and the digest= of the tools so the saves run only for tools equal to the anchor, and writes a new anchor file when $VELNOR_TOOLS_VERIFIED is not true and the digest differs from $VELNOR_TOOLS_ANCHOR"
    )]
    ToolsVerify(ToolsVerifyArgs),
    #[command(
        about = "Run after the tools are installed, in the directory of a Cargo root: exit 1 unless .velnor/rust-metadata.json is exactly what velnor-gen generate writes for that root, which reads cargo metadata --no-deps --offline"
    )]
    CheckMetadata,
    #[command(
        about = "Resolve every requested feature configuration afresh, then cargo check each distinct full package feature map once, locked; cargo runs offline when CARGO_NET_OFFLINE is set, as in a job with private sources"
    )]
    CheckConfigurations(CheckConfigurationsArgs),
    #[command(
        about = "Run in a checkout: exit 1 when a tracked file outside the --allow paths holds a cak_ key or cat_ access token pattern (cak_ or cat_, 22 base64url characters, an underscore, 43 base64url characters). Prints `match <path>:<line>: <pattern>` for each, never the matched text. Reads the files git ls-files lists, never follows a symbolic link, and fails on a file it cannot read or that is over 32 MiB"
    )]
    ScanSecrets(ScanSecretsArgs),
    #[command(
        about = "Run in the directory of a Cargo root after the feature test lane: exit 1 unless the lane filter selects every test that exists only with the features, as cargo-nextest lists them. Lists the workspace three times (default features, the features, and the features under the filter) with cargo-nextest, so the build is the lane's own; ignored tests are exempt, and a listing error fails the guard"
    )]
    LaneGuard(LaneGuardArgs),
    #[command(
        about = "Compare RUNNER_PROTOCOL_VERSION, the actions/runner release that velnor-runner reports, with the newest release of actions/runner (GET /repos/actions/runner/releases/latest, or the tag --latest names, which makes no request) as three integers. Prints `runner protocol current: <v>` and exits 0, or `runner protocol behind: <reported> < <latest>` and exits 1, both versions without the leading v. With --file-bug, a behind version opens or updates the Bug and exits 0 once it is filed. A failed lookup, an unreadable version or a failed filing exits 2, never 1. Reads GITHUB_TOKEN, which needs only the default read access, or issues: write with --file-bug"
    )]
    RunnerDrift(RunnerDriftArgs),
    #[command(
        subcommand,
        about = "Check the [[test_groups]] of .velnor/rust-ci.toml against the tests cargo-nextest lists"
    )]
    TestGroups(TestGroupsCommand),
    #[command(
        subcommand,
        about = "Guard the files a workflow artifact upload would publish"
    )]
    Artifacts(ArtifactsCommand),
    #[command(
        about = "Run after every cache and after velnor-ci inputs restore: every action that must follow the restores. Gives each tracked file that shares its modification time with another tracked file a distinct time, one microsecond below the time it had and ordered by path, so that cargo, which picks the newest file of a package by time alone, names the same file after every restore. When VELNOR_BASE_MAX_AGE_DAYS is a positive number, first removes every restored target directory whose target/.velnor/born date is more than that many days old, so the run builds cold. Writes the step output expired=true when it removed one (an unreadable born date counts as expired) and expired=false otherwise, so a later step can plan a full run"
    )]
    Restored(RestoredArgs),
    #[command(subcommand, about = "Check job image candidates")]
    Image(ImageCommand),
    #[command(
        subcommand,
        about = "Decide whether the run saves the build directory, and delete the older entries of its family"
    )]
    Cache(CacheCommand),
    #[command(
        about = "Run a command, stream its output unchanged, append it to velnor-run.log in $RUNNER_TEMP, and exit with its exit code"
    )]
    Run(RunArgs),
    #[command(subcommand, about = "Work on the shared Sources cache")]
    Sources(SourcesCommand),
    #[command(
        about = "Write .velnor/rust-ci-timings.json from the last successful runs of the generated workflow on the default branch: the median of at least three ordinary runs, one entry per Cargo root, counting only jobs that ran on the runner in .velnor/rust-ci.toml (default ubuntu-26.04); writes nothing with fewer; reads GITHUB_TOKEN; run in the checkout"
    )]
    Timings(TimingsArgs),
    #[command(
        about = "Exit 1 unless VELNOR_EVIDENCE_ARTIFACT_ID is a canonical positive decimal integer of at most 16 digits that does not exceed 9007199254740991"
    )]
    ValidateArtifactId,
    #[command(
        subcommand,
        about = "Record and reuse the verdict of a green pull request run"
    )]
    Verdict(VerdictCommand),
    #[command(subcommand, about = "Decide the qualification workflow")]
    Qualification(QualificationCommand),
}

#[derive(Debug, Subcommand)]
pub enum VerdictCommand {
    #[command(
        about = "On a pull_request run, write $RUNNER_TEMP/velnor-verdict/verdict.json for the artifact velnor-verdict: GITHUB_RUN_ATTEMPT, the checkout's HEAD^{tree}, and the plan outputs of the run (PLAN_JSON, a JSON object of strings). The file is written to a temporary path and renamed into place"
    )]
    Record,
    #[command(
        about = "On a merge_group run, write the step outputs reuse, reuse_run and reused to $GITHUB_OUTPUT. reuse=true only when the queue entry's pull request (VELNOR_MERGE_GROUP_HEAD_REF) is from this repository, its head commit is not behind VELNOR_MERGE_GROUP_BASE_SHA and has this checkout's tree, the branch the queue entry targets has an active non_fast_forward rule, a pull_request run of this workflow on that head passed the job named by VELNOR_REQUIRED_CHECK (only runs of this pull request are considered: runs that list exactly one pull request of another number, or have another head repository, are ignored, and the newest remaining run must list only this pull request, with its base repository and base sha as the pull request reports them, have a start time, and not share its start time with another run; every job of the run must report the run's run_attempt, a run that is a re-run refuses, and a fork pull request or a head repository other than this one refuses; a blank or missing head repository name is ambiguous and refused, and so is any run of this pull request that is not completed, unless its carry step is running), and that run's velnor-verdict artifact names the run's latest attempt, this tree, and these plan outputs (PLAN_JSON). reused lists, space-delimited, the ids of VELNOR_REUSABLE (a JSON list of id, job and optional step) whose job, or step of that job, concluded success in that run, unless that run's job has more than one step of that name, which refuses the reuse. Fails safe: every error or refusal writes reuse=false and exits 0, printing the first reason. Reads GITHUB_TOKEN, which needs actions: read, contents: read and pull-requests: read"
    )]
    Reuse,
    #[command(
        about = "On a pull_request run of an event that the generated workflow ignores, succeed only when the Required job of the newest real run of this workflow on the commit VELNOR_HEAD_SHA succeeded. A real run is a run of this workflow file (GITHUB_WORKFLOW_REF) and the pull_request event, other than GITHUB_RUN_ID itself, of this pull request, head repository and base (the pull request number, base.repo.full_name, base.sha and head.repo.full_name of the event file GITHUB_EVENT_PATH, matched against the run's pull_requests and head_repository; only runs of this pull request are considered: a run that lists exactly one pull request of another number, or has another head repository, is ignored), whose Required job is not itself a carry (a carry is a Required job whose carry step concluded with anything but skipped (cancelled counts only when every other job skipped), or whose other jobs all skipped and that completed after it failed in the step of the draft guard; a run whose ownership is ambiguous, with a null, empty or blank head repository, no pull request or two, refuses before its class is read, whatever its jobs); real runs are ordered newest first by one key shared with the merge-queue reuse: a run without a start time first, then run_started_at; runs with the same start time fail. The merge-queue reuse refuses on a run listing longer than one page and on a run that lists at least 500 jobs. Waits, after VELNOR_CARRY_POLL_SECONDS (default 15, doubled up to four times that) for at most VELNOR_CARRY_MAX_POLLS polls (default 21), while the newest real run is not completed or has no start time (a run that is not completed is never a draft gate, so it is waited for, unless its carry step is running, which makes it a carry run that is skipped). Fails when no real run of this pull request exists, when any run of this commit is a re-run or lacks run_attempt (a run_attempt other than 1), when a run of this commit is of no single pull request of this one, or of another head repository or base, and never falls back to an older run, when a run has more than one job named like the required check, when a job lists a run_attempt other than its run's, when GITHUB_EVENT_PATH cannot be read or lacks the pull request number, head.sha, head.repo.full_name, base.sha or base.repo.full_name, names a head.sha other than VELNOR_HEAD_SHA or a head repository other than the base repository (a fork), a blank or missing head repository name is ambiguous and refused, or a sha that is not a commit sha, when the run listing has no run_attempt or a start time that is not a UTC time, when it has no Required job or no conclusion, or was cancelled (re-run it), when more than 30 runs only carried a verdict, when a listing is longer than one page, and on an HTTP error or an unreadable answer. Reads GITHUB_TOKEN, which needs actions: read"
    )]
    Carry,
}

#[derive(Debug, Subcommand)]
pub enum SourcesCommand {
    #[command(
        about = "Run cargo fetch --locked in each Cargo root, in order, as velnor-ci run does for one command, so the cache report sees every fetch. Refuses a missing or duplicate root before any fetch, and stops at the first failing fetch, naming its root and exiting with cargo's exit code; after the last fetch it leaves out the hooks, reflogs, remotes, branches, FETCH_HEAD and http-alternates of the saved git databases under $HOME/.cargo and exits 1 when they hold a credential or HOME is not set"
    )]
    Fetch(SourcesFetchArgs),
    #[command(
        about = "Run first in a job that compiles, before any step that runs repository code: generate this job's X25519 key pair, keep the private key in $RUNNER_TEMP/velnor-sources-key with mode 0600, and write only the public key, 43 base64url characters, as the step output public to $GITHUB_OUTPUT (and as public=<key> to stdout), for a next step named velnor-key <public> that binds the key to the job. Never prints the private key; a second run keeps the same key"
    )]
    Keygen(SourcesKeygenArgs),
    #[command(
        about = "Run in the private-sources job: make $RUNNER_TEMP/velnor-sources/<job-key> (refused when it exists or is a link) and copy into it the registry/index, registry/cache and git/db trees of $CARGO_HOME, regular files and directories only (a link fails), unless --empty creates the stage without copying restored trees, so the job's own token fetch runs into it with CARGO_HOME set to it"
    )]
    Stage(SourcesStageArgs),
    #[command(
        about = "Run in the private-sources job, which runs no repository code: for each recipient of the JSON list in --recipients-env, wait with exponential backoff and jitter (5 seconds doubling to 60) for the job named job_name to show one completed, successful step named velnor-key <public key> in the jobs API of this run attempt, and as each key arrives bundle that job's stage directory (git/db, registry/index and registry/cache under $RUNNER_TEMP/velnor-sources/<job_key>; a link fails) and the --asset files it lists, encrypt the bundle to the key (X25519, HKDF-SHA256, AES-256-GCM in 64 KiB STREAM chunks), sign the ciphertext with the Ed25519 key in VELNOR_SOURCES_SIGNING_KEY over the domain tag, job key, run id, run attempt and ciphertext digest, write --into/velnor-sources-<job key>-<run_attempt>/ and upload it with retention-days 1. Two jobs of that name, no key step or two, or an invalid or low-order key fails only that job's copy, as does a job that was skipped, cancelled or completed without a key or whose deadline passed; the command then fails naming those jobs"
    )]
    Seal(SourcesSealArgs),
    #[command(
        about = "Run in a job that compiles, after keygen: wait for at most 15 minutes for this job's sealed copy (and stop early when private-sources ended without one), download it into --from, verify its signature against --public-key and this job's key, run id and attempt before it decrypts anything, decrypt it with the job's private key, check every entry, then replace $CARGO_HOME/git/db, registry/index and registry/cache, refuse a registry or git directory that is a link, remove any restored registry/src and git/checkouts, and place each --asset. It reads VELNOR_CI_TIMEOUT_DIVISOR, which exists for the test harness: a positive integer that divides the per-request, download, connect and per-read stall budgets of the artifact API calls (not the upload budget or the key wait, never below 1 ms) and so only shortens them. A wrong key, a changed byte, a truncated file, a link, a device file, an absolute or .. path, an entry outside those trees and assets/<index>/, a declared asset the bundle lacks or a digest mismatch fails and leaves no file at the destinations; an empty bundle succeeds when no asset is declared"
    )]
    Open(SourcesOpenArgs),
    #[command(
        about = "Run first in the private-sources job: read GET /rate_limit and fail, naming the cause, when the remaining requests are below the polls that the shortest backoff allows in the longest wait (the longest timeout_minutes of --recipients-env plus 15, at most 60 minutes) at 2 requests each, plus 2, plus the 15-minute wait of each recipient as a consumer (one artifact listing per poll, a jobs listing on every 4th poll, the download)"
    )]
    Budget(SourcesBudgetArgs),
}

#[derive(Debug, Args)]
pub struct SourcesFetchArgs {
    #[arg(
        long,
        required = true,
        num_args = 1..,
        value_name = "DIR",
        help = "Cargo root directories, relative to the working directory or absolute, fetched in the order given"
    )]
    pub roots: Vec<PathBuf>,
}

#[derive(Debug, Args)]
pub struct FetchArgs {
    #[arg(
        long,
        help = "Run cargo fetch --locked --offline with the guarded git and cargo environment and no token and no revocation, for a job that compiles: registry crates and git dependencies come from $CARGO_HOME, so one that registry/index, registry/cache and git/db lack fails closed and nothing is downloaded. Refuses a non-empty VELNOR_PRIVATE_TOKEN"
    )]
    pub anonymous: bool,
    #[arg(
        long,
        required_unless_present = "manifests_env",
        conflicts_with = "manifests_env",
        help = "Cargo manifest to fetch; repeat for each Cargo root"
    )]
    pub manifest_path: Vec<PathBuf>,
    #[arg(
        long,
        help = "Environment variable containing JSON [[hex manifest path, fetch]] pairs; a pair whose fetch is false is left out"
    )]
    pub manifests_env: Option<String>,
    #[arg(
        long,
        hide = true,
        help = "An extra absolute directory whose programs and CARGO_HOME count as installed by the runner"
    )]
    pub trusted_dir: Vec<PathBuf>,
    #[arg(
        long,
        hide = true,
        help = "An absolute home directory used in place of the runner account's own"
    )]
    pub home: Option<PathBuf>,
    #[arg(
        long,
        hide = true,
        requires = "trusted_dir",
        help = "Never look for the sealed runner toolchain under /opt/rust; find cargo only through --trusted-dir and the runner's own tool directories, as on a runner without one"
    )]
    pub no_fixed_toolchain: bool,
}

#[derive(Debug, Args)]
pub struct FetchAssetsArgs {
    #[arg(
        long,
        required = true,
        help = "owner/name,tag,asset,sha256,dest of one release asset; repeat for each asset"
    )]
    pub asset: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum ArtifactsCommand {
    #[command(
        about = "Run in the workspace (GITHUB_WORKSPACE, else the current directory) right before an actions/upload-artifact step, which follows symbolic links and so can publish files from outside the workspace, and which reads the workspace later than this step runs. Walks each --path without following links, copies only the regular files that the path selects into a fresh --into directory (any earlier content is removed) with their paths relative to the workspace, and the upload then publishes only that directory. Symbolic links, devices, sockets and pipes are skipped, as is every file whose path has a part that looks like a secret (a .env file, a key, a token, a password, credentials) and, without a warning, every hidden file, printing one ::warning:: per skipped entry, so nothing that changes in the workspace after this step can change what is uploaded; a path that does not exist selects nothing, and an --into directory that cannot be created or a copy that cannot be written fails the step with exit 1"
    )]
    Stage(ArtifactsStageArgs),
}

#[derive(Debug, Args)]
pub struct ArtifactsStageArgs {
    #[arg(
        long,
        required = true,
        allow_hyphen_values = true,
        value_name = "DIR",
        help = "The staging directory, under RUNNER_TEMP; it is emptied first and the upload step names exactly this directory"
    )]
    pub into: std::path::PathBuf,
    #[arg(
        long = "path",
        required = true,
        allow_hyphen_values = true,
        value_name = "PATH",
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "A repository path or glob that the upload names, relative to the workspace; repeat for each path"
    )]
    pub paths: Vec<String>,
}

#[derive(Debug, Args)]
pub struct RunArgs {
    #[arg(
        long,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true",
        default_value = "false",
        value_parser = clap::value_parser!(bool),
        value_name = "BOOL",
        help = "Exit 1 when the command succeeds but its output reports no doctest ran; --require-doctests=false turns the check off"
    )]
    pub require_doctests: bool,
    #[arg(
        last = true,
        required = true,
        num_args = 1..,
        value_name = "COMMAND",
        help = "The command and its arguments, after --"
    )]
    pub command: Vec<String>,
}

#[derive(Debug, Args)]
pub struct TimingsArgs {
    #[arg(long, help = "Repository as owner/name")]
    pub repo: String,
}

#[derive(Debug, Args)]
pub struct CheckTagArgs {
    #[arg(help = "The release tag")]
    pub tag: String,
}

pub use crate::cli_release::{
    AlignArgs, CheckConfigArgs, CheckMachoArgs, FamilyTagArgs, PreflightArgs, PreviewStatusArgs,
    PreviewTagArgs, PreviewVersionArgs, PrunePreviewsArgs, PublishArgs, RecordArgs, ReleaseCommand,
    ReleaseGateArgs, VerifyListedArgs,
};
