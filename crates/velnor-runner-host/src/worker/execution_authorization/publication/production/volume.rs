// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{collections::HashMap, time::Instant};

use bollard::{
    Docker,
    models::{Volume, VolumeScopeEnum},
};

use super::helpers::within;
use crate::{
    error::HostError,
    journal::VerifiedMetadataInitialization,
    launch::{SelectedEngineContext, VerifiedWorkerImages},
};

pub(crate) struct VerifiedMetadataVolume {
    name: String,
    id: String,
    mountpoint: String,
}

impl VerifiedMetadataVolume {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn mountpoint(&self) -> &str {
        &self.mountpoint
    }

    #[cfg(test)]
    pub(crate) fn for_test_named(name: &str, mountpoint: &str) -> Self {
        Self {
            name: name.to_owned(),
            id: name.to_owned(),
            mountpoint: mountpoint.to_owned(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(metadata: &VerifiedMetadataInitialization) -> Result<Self, HostError> {
        let volume = Volume {
            name: metadata.metadata_volume_name().to_owned(),
            driver: "local".to_owned(),
            mountpoint: format!(
                "/var/lib/docker/volumes/{}/_data",
                metadata.metadata_volume_name()
            ),
            labels: metadata_labels(metadata),
            scope: Some(VolumeScopeEnum::LOCAL),
            ..Volume::default()
        };
        verified_volume(metadata, volume)
    }
}

pub(crate) async fn inspect_metadata_volume(
    docker: &Docker,
    engine: &SelectedEngineContext,
    images: &VerifiedWorkerImages,
    metadata: &VerifiedMetadataInitialization,
    deadline: Instant,
) -> Result<VerifiedMetadataVolume, HostError> {
    if metadata.layout_version() != 2
        || metadata.reservation_id() <= 0
        || metadata.operation_id() <= 0
        || metadata.connection_id().is_empty()
        || metadata.engine_id() != engine.engine_id()
        || metadata.docker_root_digest() != engine.docker_root_digest()
        || metadata.metadata_volume_name().is_empty()
        || metadata.metadata_volume_id() != metadata.metadata_volume_name()
        || metadata.layout_digest().len() != 64
        || !metadata
            .layout_digest()
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || metadata.operation_key().is_empty()
    {
        return Err(HostError::Identity);
    }
    within(deadline, images.verify_for_engine(docker, engine)).await??;
    let volume = within(
        deadline,
        docker.inspect_volume(metadata.metadata_volume_name()),
    )
    .await?
    .map_err(|_| HostError::Docker)?;
    within(deadline, images.verify_for_engine(docker, engine)).await??;
    verified_volume(metadata, volume)
}

fn metadata_labels(metadata: &VerifiedMetadataInitialization) -> HashMap<String, String> {
    HashMap::from([
        (
            "velnor.connection".to_owned(),
            metadata.connection_id().to_owned(),
        ),
        (
            "velnor.reservation".to_owned(),
            metadata.reservation_id().to_string(),
        ),
        (
            "velnor.operation".to_owned(),
            metadata.operation_id().to_string(),
        ),
        ("velnor.role".to_owned(), "engine-metadata".to_owned()),
    ])
}

fn verified_volume(
    metadata: &VerifiedMetadataInitialization,
    volume: Volume,
) -> Result<VerifiedMetadataVolume, HostError> {
    if volume.name != metadata.metadata_volume_name()
        || volume.driver != "local"
        || volume.options != HashMap::new()
        || volume.labels != metadata_labels(metadata)
        || volume.scope != Some(VolumeScopeEnum::LOCAL)
        || volume.mountpoint.is_empty()
        || !volume.mountpoint.starts_with('/')
        || volume.mountpoint.chars().any(char::is_control)
        || volume.mountpoint.split('/').any(|part| part == "..")
    {
        return Err(HostError::Ownership);
    }
    Ok(VerifiedMetadataVolume {
        name: volume.name,
        id: metadata.metadata_volume_id().to_owned(),
        mountpoint: volume.mountpoint,
    })
}
