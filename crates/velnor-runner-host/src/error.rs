// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PreparationCause {
    #[error("Docker API failure")]
    Docker,

    #[error("Docker API timeout")]
    DockerTimeout,

    #[error("DinD readiness deadline")]
    DindReadiness,

    #[error("DinD storage mismatch")]
    DindStorage,
}

impl PreparationCause {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::DockerTimeout => "docker_timeout",
            Self::DindReadiness => "dind_readiness",
            Self::DindStorage => "dind_storage",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RustRunnerFailure {
    #[error("orb could not be run")]
    OrbUnavailable,

    #[error("an orb call did not finish before its deadline")]
    OrbTimeout,

    #[error("orb list did not return machine names")]
    MachineList,

    #[error("the existing velnor machine is not an arm64 Ubuntu machine")]
    MachineIncompatible,

    #[error(
        "the velnor machine does not have the required shape (isolated, network-isolated, no ssh agent forwarding, the disk cap on the machine and in its btrfs qgroup, no mounts, no route to the Mac, protected hardlinks and symlinks, a ptrace scope of 1 or more); delete it with orb delete velnor"
    )]
    MachineShape,

    #[error(
        "nft, ip, btrfs or conntrack is missing from the velnor machine and nftables, btrfs-progs and conntrack could not be installed"
    )]
    MachineTools,

    #[error("the velnor machine does not enforce its disk cap; delete it with orb delete velnor")]
    CapProbe,

    #[error("orb could not create the velnor machine")]
    MachineCreate,

    #[error("the host store directories could not be created")]
    HostStore,

    #[error("a command of the velnor machine provisioning failed")]
    MachineProvision,

    #[error(
        "the machine store layout is not made of root-owned directories with the required modes"
    )]
    MachineLayout,

    #[error(
        "the store directory {0} of the velnor machine is owned by another user; delete the machine with orb delete velnor"
    )]
    StoreOwner(ErrorDetail),

    #[error("the machine store or generation directory is not on btrfs")]
    MachineFilesystem,

    #[error(
        "the velnor-job user of the velnor machine is missing or not unprivileged, with its own unshared uid and gid, its own group, the nologin shell, no sudo rights"
    )]
    GuestUser,

    #[error("velnor-runner is missing from the host runner path")]
    BinaryMissing,

    #[error("the velnor-runner copy in the machine is missing or does not match the host runner")]
    BinaryCopy,

    #[error(
        "jobs cannot start: the launch gate stays closed until the integrated rust-runner path is proven"
    )]
    LaunchClosed,

    #[error("the JIT and the trusted facts could not be sent to the sandbox")]
    FrameDelivery,

    #[error("velnor-runner could not be started in the velnor machine")]
    Spawn,

    #[error("velnor-runner could not be waited for or stopped")]
    Wait,

    #[error("the host store is not owned by this user, is writable by others or has an ACL")]
    StoreUnsafe,

    #[error("the host velnor-runner is not an owned, executable regular file closed to others")]
    BinaryUnsafe,

    #[error(
        "the orb named by VELNOR_ORB, or found on PATH, is not an owned executable closed to others"
    )]
    OrbUnsafe,

    #[error("the processes of the velnor machine could not be listed")]
    ProcessList,

    #[error("processes of the velnor machine could not be killed")]
    ProcessKill,

    #[error("runner processes of the velnor machine survived a kill")]
    ProcessesSurvive,

    #[error("GitHub refused to remove a runner of the scale set")]
    RunnerRemovalRefused,

    #[error("a runner is still registered after its removal")]
    RunnerStillRegistered,

    #[error("the job files are still on the host store or in the machine after their removal")]
    JobFilesLeft,

    #[error(
        "the job directories cannot be removed inside the velnor machine; the slot is quarantined until the daemon restarts"
    )]
    JobDirsWedged,

    #[error(
        "the job work tree is deeper or larger than the cleanup bound; the slot stays closed until it is removed by hand"
    )]
    WorkTreeBound,

    #[error("an orb call wrote more output than the capture bound")]
    OrbOutputTooLarge,

    #[error("another controller holds the host store")]
    HostStoreHeld,

    #[error("the velnor machine does not exist")]
    MachineMissing,

    #[error("the controller heartbeat is missing, stale or for another config")]
    HeartbeatNotFresh,

    #[error("GitHub did not complete the scale set teardown")]
    GitHubRefused,

    #[error("the controller did not admit the reconnected connection")]
    ReconnectNotAdmitted,

    #[error("GitHub did not confirm the close of the session")]
    SessionNotClosed,

    #[error("a blocking task of the rust-runner controller did not finish")]
    TaskFailed,

    #[error("the ownership record holds the scale set of the connection")]
    SetHeld,

    #[error("the runtime that loads the credential could not be built")]
    RuntimeUnavailable,
}

#[path = "error/detail.rs"]
mod detail;

pub use detail::ErrorDetail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobAuthorityFile {
    Inventory,
    Policy,
}

impl JobAuthorityFile {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Inventory => "job_authority_inventory_schema",
            Self::Policy => "job_authority_policy_schema",
        }
    }
}

impl std::fmt::Display for JobAuthorityFile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Inventory => "inventory",
            Self::Policy => "policy",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    #[error("invalid config")]
    Config,

    #[error(
        "the repository is public: the host admits a public repository only with --launch-mode rust-runner, a job-authority policy and --source-policy-mode repository"
    )]
    PublicRepositoryNotAdmitted,

    #[error("the host config has more connections than the controller supports (at most {limit})")]
    TooManyConnections { limit: usize },

    #[error(
        "the job-authority {file} is schema {found}, expected {expected}; regenerate the job-authority {file}"
    )]
    JobAuthoritySchema {
        file: JobAuthorityFile,
        found: u32,
        expected: u32,
    },

    #[error(
        "the connection has a job-authority policy at generation {connected}; connect replaces it only with generation {connected} plus one and the same binding, not generation {requested}"
    )]
    JobAuthorityRotation { connected: u64, requested: u64 },

    #[error(
        "a job-authority policy may carry two content digests for a path only while the jobs of that path stay the same as in the connected policy"
    )]
    JobAuthorityChangeover,

    #[error(
        "the host has an unsettled launch decision for this connection, so the controller would keep the connected job-authority policy live; retry connect once the decision settles"
    )]
    JobAuthorityRotationHeld,

    #[error(
        "the journal launch.db holds a job-authority policy of schema {found}, expected {expected}; remove launch.db from the state directory, then reconnect"
    )]
    JournalPolicySchema { found: u32, expected: u32 },

    #[error("scale set selector does not match the runner platform")]
    PlatformSelector,

    #[error("developer images require a binary built without a release identity")]
    DeveloperImages,

    #[error("bad path")]
    Path,

    #[error("daemon lock held")]
    Lock,

    #[error(
        "control socket path {path} is {length} bytes but must be under the {limit}-byte limit; use a shorter --state folder"
    )]
    SocketPathTooLong {
        path: &'static str,
        length: usize,
        limit: usize,
    },

    #[error("cannot bind control socket {path}: {kind}")]
    SocketBind {
        path: &'static str,
        kind: std::io::ErrorKind,
    },

    #[error("journal")]
    Journal,

    #[error("worker helper failed: {0}")]
    Helper(ErrorDetail),

    #[error("poll failed: {0}")]
    Poll(ErrorDetail),

    #[error("forbidden mount")]
    ForbiddenMount,

    #[error("privileged runner")]
    PrivilegedRunner,

    #[error("frame too large")]
    Frame,

    #[error("docker socket")]
    Docker,

    #[error("runner container exited with a failure")]
    RunnerExited,

    #[error("docker operation timed out")]
    DockerTimeout,

    #[error("DinD Docker API was not ready")]
    DindReadiness,

    #[error("DinD storage configuration mismatch")]
    DindStorage,

    #[error("pre-JIT preparation failed with confirmed local cleanup: {0}")]
    PreparationFailedClean(PreparationCause),

    #[error("Docker resource ownership mismatch")]
    Ownership,

    #[error("a runner pair stayed in setup or teardown longer than the allowed time")]
    SettlingTimeout,

    #[error("runner is still active")]
    RunnerActive,

    #[error("Docker resource cleanup failed")]
    Cleanup,

    #[error("container create state is uncertain")]
    ContainerCreateUncertain,

    #[error("container start state is uncertain")]
    ContainerStartUncertain,

    #[error("jit delivery state is uncertain")]
    JitDeliveryUncertain,

    #[error("launch state is uncertain after the deadline")]
    LaunchUncertain,

    #[error("private-volume create state is uncertain")]
    VolumeCreateUncertain,

    #[error("worker identity")]
    Identity,

    #[error("empty jit")]
    EmptyJit,

    #[error("bad endpoint")]
    Endpoint,

    #[error("keychain")]
    Keychain,

    #[error("empty secret")]
    EmptySecret,

    #[error("{0}")]
    RustRunner(RustRunnerFailure),
}

impl HostError {
    #[must_use]
    pub fn poll(cause: &impl std::fmt::Display) -> Self {
        Self::Poll(ErrorDetail::from_bytes(cause.to_string().as_bytes()))
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Config => "config",
            Self::PublicRepositoryNotAdmitted => "public_repository_not_admitted",
            Self::TooManyConnections { .. } => "too_many_connections",
            Self::JobAuthoritySchema { file, .. } => file.code(),
            Self::JobAuthorityRotation { .. } => "job_authority_rotation",
            Self::JobAuthorityChangeover => "job_authority_changeover",
            Self::JobAuthorityRotationHeld => "job_authority_rotation_held",
            Self::JournalPolicySchema { .. } => "journal_policy_schema",
            Self::PlatformSelector => "platform_selector",
            Self::DeveloperImages => "developer_images",
            Self::Path => "path",
            Self::Lock => "lock",
            Self::SocketPathTooLong { .. } => "socket_path_too_long",
            Self::SocketBind { .. } => "socket_bind",
            Self::Journal => "journal",
            Self::Helper(_) => "helper_failed",
            Self::Poll(_) => "poll",
            Self::ForbiddenMount => "forbidden_mount",
            Self::PrivilegedRunner => "privileged_runner",
            Self::Frame => "frame",
            Self::Docker => "docker",
            Self::DockerTimeout => "docker_timeout",
            Self::DindReadiness => "dind_readiness",
            Self::DindStorage => "dind_storage",
            Self::PreparationFailedClean(cause) => cause.code(),
            Self::Ownership => "ownership",
            Self::SettlingTimeout => "settling_timeout",
            Self::RunnerActive => "runner_active",
            Self::Cleanup => "cleanup",
            Self::ContainerCreateUncertain => "container_create_uncertain",
            Self::ContainerStartUncertain => "container_start_uncertain",
            Self::JitDeliveryUncertain => "jit_delivery_uncertain",
            Self::LaunchUncertain => "launch_uncertain",
            Self::VolumeCreateUncertain => "volume_create_uncertain",
            Self::Identity => "identity",
            Self::EmptyJit => "empty_jit",
            Self::Endpoint => "endpoint",
            Self::Keychain => "keychain",
            Self::EmptySecret => "empty_secret",
            Self::RunnerExited => "runner_exited",
            Self::RustRunner(_) => "rust_runner",
        }
    }
}

impl From<velnor_runner_qualification::QualificationError> for HostError {
    fn from(error: velnor_runner_qualification::QualificationError) -> Self {
        use velnor_runner_qualification::QualificationError;
        match error {
            QualificationError::Docker => Self::Docker,
            QualificationError::DockerTimeout => Self::DockerTimeout,
            QualificationError::Identity => Self::Identity,
            QualificationError::Ownership => Self::Ownership,
            QualificationError::Cleanup => Self::Cleanup,
            QualificationError::ContainerCreateUncertain => Self::ContainerCreateUncertain,
            QualificationError::VolumeCreateUncertain => Self::VolumeCreateUncertain,
            QualificationError::DindReadiness => Self::DindReadiness,
            QualificationError::Frame => Self::Frame,
        }
    }
}
