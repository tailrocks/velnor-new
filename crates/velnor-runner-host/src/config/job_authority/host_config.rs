// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{ApprovedJobAuthorityPolicy, ConnectionId, ContentDigests};

use crate::error::HostError;

impl super::super::HostConfig {
    pub fn with_job_authority_policy_json(
        &self,
        connection_id: &ConnectionId,
        policy_json: &str,
    ) -> Result<Self, HostError> {
        self.validate()?;
        if policy_json.is_empty()
            || policy_json.len() > super::MAX_POLICY_BYTES
            || !self
                .connections
                .iter()
                .any(|item| &item.connection_id == connection_id)
        {
            return Err(HostError::Config);
        }

        super::require_current_json_policy(policy_json.as_bytes())?;
        let mut policy: ApprovedJobAuthorityPolicy =
            serde_json::from_str(policy_json).map_err(|_| HostError::Config)?;
        policy.canonicalize();
        if policy.connection_id() != connection_id {
            return Err(HostError::Config);
        }
        let mut candidate = self.clone();
        if let Some(stored) = candidate
            .job_authority_policies
            .iter_mut()
            .find(|stored| stored.connection_id() == connection_id)
        {
            if *stored == policy {
                return Ok(candidate);
            }
            if stored.generation().checked_add(1) != Some(policy.generation())
                || stored.binding_sha256() != policy.binding_sha256()
            {
                return Err(HostError::JobAuthorityRotation {
                    connected: stored.generation(),
                    requested: policy.generation(),
                });
            }
            if !keeps_jobs_under_two_digests(stored, &policy) {
                return Err(HostError::JobAuthorityChangeover);
            }
            *stored = policy;
        } else {
            candidate.job_authority_policies.push(policy);
        }
        candidate.validate()?;
        Ok(candidate)
    }

    pub fn ensure_job_authority_rotation_settled(
        &self,
        next: &Self,
        state: &std::path::Path,
        connection_id: &ConnectionId,
    ) -> Result<(), HostError> {
        let digest = |config: &Self| {
            config
                .job_authority_policies
                .iter()
                .find(|policy| policy.connection_id() == connection_id)
                .map(|policy| policy.policy_sha256().to_owned())
        };
        match (digest(self), digest(next)) {
            (Some(connected), Some(requested)) if connected != requested => {
                super::rotation_gate::ensure_settled(state, connection_id)
            }
            _ => Ok(()),
        }
    }

    pub fn with_job_authority_inventory(
        &self,
        connection_id: &ConnectionId,
        inventory_json: &str,
        generator_source_sha: &str,
        generator_artifact_sha256: &str,
        generation: u64,
    ) -> Result<Self, HostError> {
        let connection = self
            .connections
            .iter()
            .find(|connection| &connection.connection_id == connection_id)
            .ok_or(HostError::Config)?;
        let policy_json = super::inventory_bridge::policy_json_from_inventory(
            connection,
            inventory_json,
            generator_source_sha,
            generator_artifact_sha256,
            generation,
        )?;
        self.with_job_authority_policy_json(connection_id, &policy_json)
    }

    pub fn remove_connection(&mut self, id: &ConnectionId) -> Result<bool, HostError> {
        self.validate()?;
        let Some(index) = self
            .connections
            .iter()
            .position(|connection| &connection.connection_id == id)
        else {
            return Ok(false);
        };
        let connection = self.connections.remove(index);
        let policy_index = self
            .job_authority_policies
            .iter()
            .position(|policy| policy.connection_id() == id);
        let policy =
            policy_index.map(|policy_index| self.job_authority_policies.remove(policy_index));
        if let Err(error) = self.validate() {
            self.connections.insert(index, connection);
            if let (Some(policy_index), Some(policy)) = (policy_index, policy) {
                self.job_authority_policies.insert(policy_index, policy);
            }
            return Err(error);
        }
        Ok(true)
    }
}

fn keeps_jobs_under_two_digests(
    stored: &ApprovedJobAuthorityPolicy,
    next: &ApprovedJobAuthorityPolicy,
) -> bool {
    next.workflows.iter().all(|workflow| {
        matches!(workflow.content_sha256, ContentDigests::One(_))
            || stored
                .workflows
                .iter()
                .find(|old| {
                    old.repository_id == workflow.repository_id && old.path == workflow.path
                })
                .is_none_or(|old| old.jobs == workflow.jobs)
    })
}
