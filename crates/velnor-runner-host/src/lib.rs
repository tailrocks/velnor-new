// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![allow(
    missing_docs,
    reason = "documentation comments are intentionally absent from this codebase"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "documentation comments are intentionally absent from this codebase"
)]
pub(crate) mod artifact_admission;
mod assign;
mod compile_identity;
mod completion_admin;
mod config;
mod connect;
mod controller_ipc;
mod credential_file;
pub mod curl_config;
mod daemon_lock;
mod digest_hex;
mod docker_client;
mod docker_spec;
mod error;
#[cfg(test)]
mod error_tests;
mod helper_supervisor;
mod host_controller;
mod https;
mod ipc;
mod journal;
mod journal_assignment;
mod journal_identity;
mod journal_schema;
mod journal_show;
mod journal_sql;
mod keychain;
mod launch;
mod launch_blocking;
mod launch_identity;
mod listen;
#[cfg(feature = "local-mode")]
pub mod local;
mod path_trust;
mod plist;
mod readiness;
mod readiness_scan;
mod reconcile;
mod repository_lookup;
pub mod resource_probe_release;
mod rust_runner;
mod scale_set;
mod shutdown_signals;
mod stage;
mod worker;

pub use assign::{Offer, offer};
pub use completion_admin::{CompletionAdminClient, CompletionAdminSession};
pub use config::{
    ApprovedJobAuthorityPolicy, ConnectionId, DeveloperImages, DockerConfig, HostConfig,
    HostLimits, JobAuthorityRole, KeychainReference, LaunchMode, MAX_CONNECTIONS,
    MAX_HOST_TOML_BYTES, MachineDisk, PullRequestRule, RepositoryConnection, RunnerPlatform,
    ScaleSetSelector, SourcePolicy, SourcePolicyMode, WorkflowEvent,
    build_job_authority_policy_json,
};
pub use connect::{ConnectPlan, DisconnectEffect, SetOwnership, connect_plan, disconnect_effects};
pub use controller_ipc::{
    ConnectionCensus, ConnectionSetupReceipt, CreatedSetDeletion, RunnerGroupReceipt,
    SelectedSetReceipt, SessionObservation, SessionObservationStatistics,
    controller_readiness_status, delete_created_scale_set, reactivate_connection_if_drained,
    run_doctor_probe, wait_for_connection_census, wait_for_connection_detached,
    wait_for_connection_drain, wait_for_connection_setup_receipt, wait_for_drain,
    wait_for_session_observation,
};
pub use daemon_lock::DaemonLock;
pub use docker_client::connect_unix;
pub use docker_spec::{
    ContainerPlan, DeleteDecision, audit_plan, delete_decision, plan_contains, runner_plan,
};
pub use error::{ErrorDetail, HostError, PreparationCause, RustRunnerFailure};
pub use host_controller::run_host_blocking;
pub use https::HttpsTransport;
pub use ipc::{MAX_FRAME, SOCKET_DIR_MODE, decode_frame, encode_frame};
pub use journal::pr_source_transition::{
    EffectClaim, PrSourceTransitionJournal, TransitionEffect, TransitionError, TransitionPlan,
    TransitionPlanInput, TransitionRecovery, TransitionResponseDisposition, TransitionSnapshot,
    TransitionStage, UncertaintyReason,
};
pub use journal::{IntentState, Journal, Outcome};
pub use journal_show::{ReservationRow, show_reservations};
pub use keychain::{
    NormalizedSecret, SecretSource, SecretStore, import_secret, install_secret_source, load_secret,
    read_secret, store_secret,
};
pub use launch::{
    AcquiredRegistryImage, BootstrapContainerRole, CompletionWorker, DaemonSelection,
    ImageObservation, ImageReference, ImageSession, ObservedContainerCgroup,
    RegistryImageSpecification, RegistryProjection, WorkerImage, acquire_registry_image,
    observed_cgroups, resume_deferred_offer_acquire_with_transport, runner_pair_environment,
    verify_persisted_execution_source_role, verify_worker_attestation_manifest,
    verify_worker_build_source, verify_worker_runtime_config,
};
pub use launch_blocking::ListenFault;
pub use listen::queue_path;
pub use path_trust::{untrusted_launch_environment, untrusted_path};
pub use plist::{is_plist_text, keychain_import_argv, launch_agent_plist};
pub use readiness::{Readiness, doctor_json, readiness_for_empty, status_json};
pub use readiness_scan::{READINESS_BUDGET, controller_readiness};
pub use reconcile::{
    IntentRow, LaunchPhase, Reconcile, ReleaseFact, before_advertise, occupies, release_permitted,
};
pub use repository_lookup::lookup_repository_visibility;
pub use rust_runner::{
    CONTROLLER_STOP_BUDGET, ConnectionPats, GuestUser, Handover, HostHold, MachineProcess,
    PatSource, ReservationId, RunningJob, RustRunnerExit, RustRunnerLauncher, ShutdownSignal,
    TrustedFacts, detach_rust_runner_connection, host_toml_sha256, install_rust_runner_launcher,
    load_connection_pat, parse_marker_token, run_rust_runner_doctor_probe, run_rust_runner_host,
    supervise_rust_runner_host, wait_for_rust_runner_connection_admitted,
    wait_for_rust_runner_connection_drain, wait_for_rust_runner_drain,
};
pub use rust_runner::{HeldReport, controller_held};
pub use scale_set::{EnsureError, EnsuredSet, product_runner_groups};
pub use stage::remove_recorded;
pub use velnor_runner_github::workflow_run::RepositoryVisibility;
pub use worker::{
    BindMount, BollardCreate, CreateProjection, ProofChannelBindingInput, ProofChannelMount,
    ResourceBudget, Started, VerifiedProofChannelBinding, bollard_create, dind_create,
    runner_create,
};
