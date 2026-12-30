use std::path::PathBuf;

use clap::Args;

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
pub struct ChecksArgs {
    #[arg(
        long,
        value_name = "SHA",
        help = "Full SHA of the trusted base commit, an ancestor of HEAD; the checks are read from it, never from the checkout"
    )]
    pub base: String,
    #[arg(
        required = true,
        value_name = "NAME",
        help = "Names of the checks to run"
    )]
    pub names: Vec<String>,
}

#[derive(Debug, Args)]
pub struct FetchArgs {
    #[arg(
        long,
        help = "Run cargo fetch --locked with the guarded git and cargo environment, no token, no revocation and no credential: a fresh CARGO_HOME and HOME that share only registry/ and git/ of the job's Cargo home. For a job that compiles: private dependencies come from that home and fail closed when it lacks them, public ones may be downloaded. Refuses a non-empty VELNOR_PRIVATE_TOKEN"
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

#[derive(Debug, Args)]
pub struct ArtifactsStageArgs {
    #[arg(
        long,
        required = true,
        allow_hyphen_values = true,
        value_name = "DIR",
        help = "The staging directory, under RUNNER_TEMP; it is emptied first and the upload step names exactly this directory"
    )]
    pub into: PathBuf,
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
