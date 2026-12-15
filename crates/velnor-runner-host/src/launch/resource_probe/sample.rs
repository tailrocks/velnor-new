// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod guest_capacity;
pub(in crate::launch::resource_probe) mod pressure;
mod production_profile;
mod recovery;
mod storage_admission;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in crate::launch) use tests::permit_for_test;
#[cfg(test)]
pub(crate) use tests::permit_for_test_with_sample;
mod witness;
pub(crate) use guest_capacity::checked_guest_capacity;
pub(crate) use pressure::FreshPressureSample;
pub(in crate::launch) use production_profile::retained_tmpfs_bytes;
pub(crate) use recovery::RecoveryObservation;
pub(in crate::launch) use storage_admission::{
    FilesystemInstanceDigestInput, filesystem_instance_digest,
};
pub(crate) use witness::StartObservationWitness;

use std::time::{Duration, Instant};

use crate::worker::ResourceBudget;

use super::ProbeStartupEvidence;
use super::record::ProbeRecord;

const MAX_OBSERVATION_AGE: Duration = Duration::from_secs(30);

pub(super) fn required_memory_bytes(budget: &ResourceBudget) -> Option<u64> {
    budget
        .pair()
        .memory_bytes
        .checked_add(retained_tmpfs_bytes()?)?
        .checked_add(budget.admission_reserve().memory_bytes)
}

pub(super) struct Observation {
    record: ProbeRecord,
    cpus: u32,
    effective_cpu_millicores: u64,
    memory_total_bytes: u64,
    engine_id: String,
    docker_root_digest: String,
    sample_generation_id: String,
    observed_at: Instant,
    startup_evidence: ProbeStartupEvidence,
}

pub(super) struct ObservationInput {
    pub(super) record: ProbeRecord,
    pub(super) cpus: u32,
    pub(super) inspected_host_pid: u32,
    pub(super) memory_total_bytes: u64,
    pub(super) engine_id: String,
    pub(super) docker_root_digest: String,
    pub(super) sample_generation_id: String,
    pub(super) observed_at: Instant,
    pub(super) startup_evidence: ProbeStartupEvidence,
}

impl Observation {
    pub(super) fn new(input: ObservationInput) -> Option<Self> {
        let ObservationInput {
            record,
            cpus,
            inspected_host_pid,
            memory_total_bytes,
            engine_id,
            docker_root_digest,
            sample_generation_id,
            observed_at,
            startup_evidence,
        } = input;
        let effective_cpu_millicores = super::record::effective_cpu_millicores(&record, cpus)?;
        (cpus > 0
            && inspected_host_pid > 0
            && record.probe_host_pid == inspected_host_pid
            && record.probe_namespace_pid == inspected_host_pid
            && memory_total_bytes > 0
            && record.memory_available_bytes <= memory_total_bytes
            && !engine_id.is_empty()
            && startup_evidence.cleanup().operation_id() == sample_generation_id
            && startup_evidence.cleanup().engine_id() == engine_id
            && startup_evidence.cleanup().docker_root_digest() == docker_root_digest
            && startup_evidence.cleanup().operation_name()
                == format!("velnor-resource-probe-{sample_generation_id}")
            && !startup_evidence.cleanup().container_id().is_empty()
            && valid_generation_id(&sample_generation_id))
        .then_some(Self {
            record,
            cpus,
            effective_cpu_millicores,
            memory_total_bytes,
            engine_id,
            docker_root_digest,
            sample_generation_id,
            observed_at,
            startup_evidence,
        })
    }

    pub(super) fn startup_evidence(&self) -> &ProbeStartupEvidence {
        &self.startup_evidence
    }

    pub(super) fn engine_id(&self) -> &str {
        &self.engine_id
    }

    pub(super) fn docker_root_digest(&self) -> &str {
        &self.docker_root_digest
    }

    pub(super) fn sample_generation_id(&self) -> &str {
        &self.sample_generation_id
    }

    pub(super) fn effective_cpu_millicores(&self) -> u64 {
        self.effective_cpu_millicores
    }

    pub(super) fn memory_available_bytes(&self) -> u64 {
        self.record.memory_available_bytes
    }

    pub(super) fn has_guest_capacity(&self, cpu_millicores: u64, memory_bytes: u64) -> bool {
        guest_capacity::guest_capacity_fits(
            self.effective_cpu_millicores,
            self.memory_total_bytes,
            cpu_millicores,
            memory_bytes,
        )
    }

    pub(super) const fn memory_total_bytes(&self) -> u64 {
        self.memory_total_bytes
    }

    pub(super) fn is_recent_at(&self, now: Instant) -> bool {
        now.checked_duration_since(self.observed_at)
            .is_some_and(|age| age <= MAX_OBSERVATION_AGE)
    }

    pub(super) fn observed_at(&self) -> Instant {
        self.observed_at
    }

    pub(super) fn doctor_report(&self) -> Option<serde_json::Value> {
        self.is_recent_at(Instant::now()).then(|| {
            serde_json::json!({
                "engine_id": &self.engine_id,
                "docker_root_digest": &self.docker_root_digest,
                "sample_generation_id": &self.sample_generation_id,
                "cpu_count": self.cpus,
                "cpu_millicores": self.effective_cpu_millicores,
                "memory_total_bytes": self.memory_total_bytes,
                "memory_available_bytes": self.record.memory_available_bytes,
                "memory_psi_some_avg10_bps": self.record.memory_psi_some_avg10_bps,
                "docker_root_free_bytes": self.record.docker_root_free_bytes,
                "docker_root_total_bytes": self.record.docker_root_total_bytes,
                "docker_root_available_bytes": self.record.docker_root_available_bytes,
                "docker_root_inode_total": self.record.docker_root_inode_total,
                "docker_root_inode_free": self.record.docker_root_inode_free,
                "docker_root_inode_available": self.record.docker_root_inode_available,
                "docker_root_inode_policy": self.record.docker_root_inode_policy,
                "docker_root_fs_type_name": &self.record.docker_root_fs_type_name,
                "docker_root_filesystem_id": self.record.docker_root_filesystem_id,
                "load_milli": self.record.load_milli,
            })
        })
    }

    pub(super) fn into_start_permit(self, budget: ResourceBudget) -> Option<StartPermit> {
        let pair = budget.pair();
        let reserve = budget.admission_reserve();
        let required_cpu = pair.cpu_millicores.checked_add(reserve.cpu_millicores)?;
        let required_memory = required_memory_bytes(&budget)?;
        let recent = self.is_recent_at(Instant::now());
        (recent
            && self.record.docker_root_free_bytes >= 10 * 1024 * 1024 * 1024
            && self.effective_cpu_millicores >= required_cpu
            && self.record.memory_available_bytes >= required_memory)
            .then_some(StartPermit {
                observation: self,
                cpu_millicores: pair.cpu_millicores,
                memory_bytes: pair.memory_bytes,
                budget,
            })
    }
}

pub(crate) struct StartPermit {
    observation: Observation,
    cpu_millicores: u64,
    memory_bytes: u64,
    budget: ResourceBudget,
}

impl StartPermit {
    pub(crate) fn checked_guest_capacity(
        worker_cpu_millicores: u64,
        worker_memory_bytes: u64,
        operational_cpu_millicores: u64,
        operational_memory_bytes: u64,
    ) -> Option<(u64, u64)> {
        guest_capacity::checked_guest_capacity(
            worker_cpu_millicores,
            worker_memory_bytes,
            operational_cpu_millicores,
            operational_memory_bytes,
        )
    }

    pub(crate) const fn resource_budget(&self) -> ResourceBudget {
        self.budget
    }

    pub(crate) fn has_guest_capacity(
        &self,
        cpu_millicores: u64,
        memory_bytes: u64,
        additional_available_memory_bytes: u64,
    ) -> bool {
        self.observation
            .has_guest_capacity(cpu_millicores, memory_bytes)
            && self.observation.record.memory_available_bytes >= additional_available_memory_bytes
    }

    pub(crate) fn required_available_memory(
        held_memory_bytes: u64,
        request_memory_bytes: u64,
        retained_memory_bytes: u64,
        operational_reserve_bytes: u64,
    ) -> Option<u64> {
        guest_capacity::required_available_memory(
            held_memory_bytes,
            request_memory_bytes,
            retained_memory_bytes,
            operational_reserve_bytes,
        )
    }

    pub(crate) fn storage_profile(
        &self,
        images: &crate::launch::VerifiedWorkerImages,
        budget: ResourceBudget,
        max_jobs: u32,
    ) -> Option<crate::journal::StorageProfile> {
        production_profile::build(&self.observation, images, budget, max_jobs)
            .map(production_profile::StartupStorageProfile::into_profile)
    }

    pub(crate) fn storage_provisioning_admission(
        &self,
        profile: &crate::journal::StorageProfile,
        expected_engine_id: &str,
        expected_docker_root_digest: &str,
    ) -> Option<crate::journal::StorageProvisioningAdmission> {
        let admission = self.observation.storage_provisioning_admission(
            profile,
            expected_engine_id,
            expected_docker_root_digest,
        )?;
        admission
            .validate_for(
                profile,
                self.sample_generation_id(),
                expected_engine_id,
                expected_docker_root_digest,
                self.memory_bytes,
                Instant::now(),
            )
            .ok()?;
        Some(admission)
    }

    pub(super) fn consume(self, current_engine_id: &str, current_root_digest: &str) -> bool {
        self.is_valid_at(current_engine_id, current_root_digest, Instant::now())
    }

    pub(crate) fn consume_for_admission(
        self,
        current_engine_id: &str,
        current_root_digest: &str,
    ) -> bool {
        self.consume(current_engine_id, current_root_digest)
    }

    pub(crate) fn engine_id(&self) -> &str {
        &self.observation.engine_id
    }

    pub(crate) fn docker_root_digest(&self) -> &str {
        &self.observation.docker_root_digest
    }

    pub(crate) fn sample_generation_id(&self) -> &str {
        &self.observation.sample_generation_id
    }

    #[must_use]
    pub(crate) fn observation_witness(&self) -> StartObservationWitness {
        StartObservationWitness::from_observation(
            &self.observation.record,
            self.observation.engine_id.clone(),
            self.observation.docker_root_digest.clone(),
            self.observation.sample_generation_id.clone(),
            self.observation.observed_at,
        )
    }

    pub(crate) const fn charge(&self) -> (u64, u64) {
        (self.cpu_millicores, self.memory_bytes)
    }

    fn is_valid_at(&self, engine_id: &str, root_digest: &str, now: Instant) -> bool {
        self.observation.engine_id == engine_id
            && self.observation.docker_root_digest == root_digest
            && self.observation.is_recent_at(now)
    }
}

fn valid_generation_id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
