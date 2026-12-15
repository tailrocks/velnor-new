// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::models::{
    ContainerInspectResponse, ContainerState, ContainerStateStatusEnum, MountPoint,
};
use sha2::{Digest, Sha256};
use velnor_resource_probe::{
    execution_channel_wire::ExecutionChannelDirectory,
    execution_publication::ExecutionPublicationKind,
};

use super::projection::PublicationProjection;
use crate::launch::resource_probe::projection::VerifiedProbeImage;
use crate::worker::execution_authorization::VerifiedMetadataVolume;

pub(super) type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(super) const OPERATION_ID: &str = "0123456789abcdef0123456789abcdef";
pub(super) const CONTAINER_ID: &str =
    "abcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcdefabcd";
pub(super) const ENGINE_ID: &str = "engine-test";
pub(super) const ROOT_PATH: &str = "/var/lib/docker";
pub(super) const VOLUME_NAME: &str = "metadata-test";
pub(super) const VOLUME_MOUNTPOINT: &str = "/var/lib/docker/volumes/metadata-test/_data";
const INSTANCE_ID: &str = "fedcba9876543210fedcba9876543210";

pub(super) fn projection() -> TestResult<PublicationProjection> {
    let image = VerifiedProbeImage::from_journal(
        format!("sha256:{}", "3".repeat(64)),
        crate::config::RunnerPlatform::LinuxAmd64,
        "x86_64".to_owned(),
        "2".repeat(40),
        "4".repeat(64),
    )?;
    let payload = b"challenge";
    let request = super::projection::request(
        OPERATION_ID.to_owned(),
        "00000000-0000-0000-0000-000000000001",
        ExecutionPublicationKind::Challenge,
        payload,
        &Sha256::digest(payload)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<Vec<_>>()
            .concat(),
        &ExecutionChannelDirectory {
            target: "/opt/velnor/source-proof/control".to_owned(),
            inode: 256,
            owner_uid: 0,
            owner_gid: 0,
            mode: 0o555,
            mount_id: 7,
            statx_mount_id: 7,
            mount_root: "/".to_owned(),
            mount_source: "/dev/vda1".to_owned(),
            mount_device_major: 0,
            mount_device_minor: 40,
            statx_device_major: 0,
            statx_device_minor: 40,
            filesystem_type_magic: 0x9123_683e,
            filesystem_type_name: "btrfs".to_owned(),
            filesystem_id: 9,
            read_only: false,
            executable_mount: false,
        },
    )?;
    Ok(PublicationProjection::build(
        OPERATION_ID.to_owned(),
        INSTANCE_ID,
        ENGINE_ID,
        ROOT_PATH,
        VOLUME_NAME,
        &image,
        request,
    )?)
}

pub(super) fn volume() -> VerifiedMetadataVolume {
    VerifiedMetadataVolume::for_test_named(VOLUME_NAME, VOLUME_MOUNTPOINT)
}

pub(super) fn response(
    projection: &PublicationProjection,
    status: ContainerStateStatusEnum,
    running: bool,
    exit_code: i64,
    oom_killed: bool,
) -> ContainerInspectResponse {
    ContainerInspectResponse {
        id: Some(CONTAINER_ID.to_owned()),
        name: Some(format!("/{}", projection.name)),
        image: projection.config.image.clone(),
        path: Some("/velnor/resource-probe".to_owned()),
        args: Some(vec!["--mode".to_owned(), projection.publisher_mode.clone()]),
        config: Some(projection.expected_config.clone()),
        host_config: projection.config.host_config.clone(),
        mounts: Some(vec![MountPoint {
            typ: Some("volume".to_owned()),
            name: Some(VOLUME_NAME.to_owned()),
            destination: Some("/opt/velnor".to_owned()),
            source: Some(VOLUME_MOUNTPOINT.to_owned()),
            driver: Some("local".to_owned()),
            rw: Some(true),
            ..Default::default()
        }]),
        state: Some(ContainerState {
            status: Some(status),
            running: Some(running),
            exit_code: Some(exit_code),
            oom_killed: Some(oom_killed),
            ..Default::default()
        }),
        ..Default::default()
    }
}
