use super::{ErrorDetail, HostError};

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
            Self::JobAuthorityPolicySchema { .. } => "job_authority_policy_schema",
            Self::JobAuthorityInventorySchema { .. } => "job_authority_inventory_schema",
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
