// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::crates_mirror_receipt::{Slot, audit::AuditGroup};
use crate::provenance::{MirrorIdentity, Pending};
use std::path::Path;

pub(super) enum Receipt {
    Direct(Slot),
    Audited(AuditGroup),
}

pub(super) fn start(
    pending: Option<&Pending>,
    outer: &[String],
    argv: &[String],
    cwd: &Path,
    temp: Option<&Path>,
) -> Option<Receipt> {
    let (identity, _, _) = pending?.managed_context()?;
    let temp = temp?;
    if outer == argv && crate::provenance::direct_named_check(argv) {
        return Slot::start(temp).map(Receipt::Direct);
    }
    if outer.len() != argv.len() + 4
        || outer.get(1..4)? != ["inputs", "build", "--"]
        || outer.get(4..)? != argv
        || Path::new(outer.first()?).file_name()? != "velnor-ci"
    {
        return None;
    }
    crate::provenance::native_argv(argv)?;
    AuditGroup::start(temp, cwd, argv, identity).map(Receipt::Audited)
}

impl Receipt {
    pub(super) fn direct(&self) -> Option<&Slot> {
        match self {
            Self::Direct(slot) => Some(slot),
            Self::Audited(_) => None,
        }
    }

    pub(super) fn verify(
        self,
        pid: u32,
        identity: &MirrorIdentity,
        cwd: &Path,
        home: &Path,
        argv: &[String],
    ) -> Option<()> {
        let observations = match self {
            Self::Direct(slot) => vec![slot.finish()?],
            Self::Audited(group) => group.finish(pid)?,
        };
        let native = crate::provenance::native_argv(argv)?;
        observations
            .into_iter()
            .all(|observation| {
                super::super::managed_provenance::matches_native(
                    observation,
                    identity,
                    cwd,
                    home,
                    &native,
                )
            })
            .then_some(())
    }
}
