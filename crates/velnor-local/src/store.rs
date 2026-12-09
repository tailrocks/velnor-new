// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use velnor_cache_rules::{
    Access, AlreadyExists, Entry, EntryId, Scope, Timestamp, evict, lookup, reserve,
};

pub const RESERVATION_SECONDS: u64 = 60 * 60;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Index {
    pub next_id: u64,
    pub records: Vec<Record>,
    pub pull_request_bases: BTreeMap<u64, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub id: u64,
    pub blob: String,
    pub repository: String,
    pub scope: String,
    pub key: String,
    pub version: String,
    pub size_bytes: u64,
    pub created: u64,
    pub last_access: u64,
    pub committed: bool,
    #[serde(default)]
    pub writer: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lookup<'a> {
    pub repository: &'a str,
    pub access: &'a Access,
    pub key: &'a str,
    pub version: &'a str,
    pub writer: &'a str,
}

impl Record {
    fn entry(&self) -> Entry {
        Entry {
            scope: Scope(self.scope.clone()),
            key: self.key.clone(),
            version: self.version.clone(),
            size_bytes: self.size_bytes,
            created: Timestamp(self.created),
            last_access: Timestamp(self.last_access),
            sequence: self.id,
        }
    }

    fn entry_id(&self) -> EntryId {
        EntryId {
            scope: Scope(self.scope.clone()),
            key: self.key.clone(),
            version: self.version.clone(),
        }
    }

    fn is(&self, repository: &str, id: &EntryId) -> bool {
        self.repository == repository
            && self.scope == id.scope.0
            && self.key == id.key
            && self.version == id.version
    }
}

impl Lookup<'_> {
    fn id(&self) -> EntryId {
        EntryId {
            scope: self.access.write.clone(),
            key: self.key.to_owned(),
            version: self.version.to_owned(),
        }
    }
}

impl Index {
    fn entries(&self, repository: &str, committed_only: bool, now: u64) -> Vec<Entry> {
        let reserving = |record: &Record| {
            !committed_only && now.saturating_sub(record.created) <= RESERVATION_SECONDS
        };
        self.records
            .iter()
            .filter(|record| {
                record.repository == repository && (record.committed || reserving(record))
            })
            .map(Record::entry)
            .collect()
    }

    fn live(&self, repository: &str, committed_only: bool, now: u64) -> Vec<Entry> {
        let mut entries = self.entries(repository, committed_only, now);
        let expired = evict(&entries, Timestamp(now), u64::MAX);
        entries.retain(|entry| !expired.contains(&entry.id()));
        entries
    }

    pub fn restore(
        &mut self,
        at: &Lookup<'_>,
        restore_keys: &[String],
        now: u64,
    ) -> Option<Record> {
        let entries = self.live(at.repository, true, now);
        let found = lookup(&entries, at.access, at.key, restore_keys, at.version)?.id();
        let record = self
            .records
            .iter_mut()
            .find(|record| record.committed && record.is(at.repository, &found))?;
        record.last_access = now;
        Some(record.clone())
    }

    pub fn create(
        &mut self,
        at: &Lookup<'_>,
        blob: String,
        now: u64,
    ) -> Result<(Record, Vec<Record>), AlreadyExists> {
        reserve(
            &self.live(at.repository, false, now),
            at.access,
            at.key,
            at.version,
        )?;
        let id = at.id();
        let (replaced, kept) = std::mem::take(&mut self.records)
            .into_iter()
            .partition(|record| record.is(at.repository, &id));
        self.records = kept;
        self.next_id += 1;
        let record = Record {
            id: self.next_id,
            blob,
            repository: at.repository.to_owned(),
            scope: at.access.write.0.clone(),
            key: at.key.to_owned(),
            version: at.version.to_owned(),
            size_bytes: 0,
            created: now,
            last_access: now,
            committed: false,
            writer: at.writer.to_owned(),
        };
        self.records.push(record.clone());
        Ok((record, replaced))
    }

    #[must_use]
    pub fn pending(&self, at: &Lookup<'_>) -> Option<&Record> {
        let id = at.id();
        self.records.iter().find(|record| {
            !record.committed && record.writer == at.writer && record.is(at.repository, &id)
        })
    }

    #[must_use]
    pub fn blob(&self, blob: &str, committed: bool) -> Option<&Record> {
        self.records
            .iter()
            .find(|record| record.blob == blob && record.committed == committed)
    }

    pub fn commit(&mut self, id: u64, size_bytes: u64, now: u64, limit_bytes: u64) -> Vec<Record> {
        let Some(record) = self.records.iter_mut().find(|record| record.id == id) else {
            return Vec::new();
        };
        record.committed = true;
        record.size_bytes = size_bytes;
        record.last_access = now;
        let repository = record.repository.clone();
        let evicted = evict(
            &self.entries(&repository, true, now),
            Timestamp(now),
            limit_bytes,
        );
        let (gone, kept) = std::mem::take(&mut self.records)
            .into_iter()
            .partition(|record| evicted.iter().any(|id| record.is(&repository, id)));
        self.records = kept;
        gone
    }
}

fn is_pull_request_scope(scope: &str) -> bool {
    scope.starts_with("refs/pull/")
}

impl Index {
    /// Drops what belongs to the run that just ended and keeps the cache
    /// content: the registered pull request bases (pull request numbers
    /// restart at 1 and the next run may use another default branch), the
    /// reservations that were never committed (they are keyed by the old
    /// run's writer and would block the same keys for an hour) and the entries
    /// saved in a pull request's scope (the next run's pull request 2 is
    /// another pull request, and must not restore this one's cache). Returns
    /// the dropped records so the caller can remove their archives.
    pub fn end_run(&mut self) -> Vec<Record> {
        self.pull_request_bases.clear();
        let (dropped, kept) = std::mem::take(&mut self.records)
            .into_iter()
            .partition(|record| !record.committed || is_pull_request_scope(&record.scope));
        self.records = kept;
        dropped
    }

    #[must_use]
    pub fn listed(&self, repository: &str, now: u64) -> Vec<Record> {
        let live: HashSet<EntryId> = self
            .live(repository, true, now)
            .iter()
            .map(Entry::id)
            .collect();
        self.records
            .iter()
            .filter(|record| {
                record.committed
                    && record.repository == repository
                    && live.contains(&record.entry_id())
            })
            .cloned()
            .collect()
    }

    pub fn delete(&mut self, repository: &str, id: u64) -> Option<Record> {
        let at = self.records.iter().position(|record| {
            record.id == id && record.committed && record.repository == repository
        })?;
        Some(self.records.remove(at))
    }
}
