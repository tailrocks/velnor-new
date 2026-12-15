// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::JobId;

pub const MBX_GRANT_JOB: JobId = JobId::from_static("mbx-grant");
pub const MBX_TICKET_OUTPUT: &str = "ticket";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MbxMode {
    Default,
    Required,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MbxRemote {
    Off,
    GithubActions,
    Cluster,
}

impl MbxMode {
    #[must_use]
    pub const fn routed(self) -> bool {
        !matches!(self, Self::Off)
    }

    #[must_use]
    pub const fn written(self) -> bool {
        !matches!(self, Self::Default)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MbxStats {
    #[default]
    Summary,
    Reports,
}
