// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    WaitingForEngine,

    WaitingForCredentials,

    Reconciling,

    Ready,

    Draining,

    Degraded,
}

impl Readiness {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WaitingForEngine => "waiting_for_engine",
            Self::WaitingForCredentials => "waiting_for_credentials",
            Self::Reconciling => "reconciling",
            Self::Ready => "ready",
            Self::Draining => "draining",
            Self::Degraded => "degraded",
        }
    }
}

#[derive(serde::Serialize)]
struct Report<'a> {
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    probe: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<&'a crate::HeldReport>,
}

fn render(report: &Report<'_>) -> String {
    serde_json::to_string(report).unwrap_or_else(|_| format!(r#"{{"state":"{}"}}"#, report.state))
}

#[must_use]
pub fn status_json(readiness: Readiness, held: Option<&crate::HeldReport>) -> String {
    render(&Report {
        state: readiness.as_str(),
        probe: None,
        held,
    })
}

#[must_use]
pub fn doctor_json(readiness: Readiness, probe: bool, held: Option<&crate::HeldReport>) -> String {
    render(&Report {
        state: readiness.as_str(),
        probe: Some(probe),
        held,
    })
}

#[must_use]
pub const fn readiness_for_empty() -> Readiness {
    Readiness::WaitingForCredentials
}
