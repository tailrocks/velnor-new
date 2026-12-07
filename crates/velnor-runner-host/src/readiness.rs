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

#[must_use]
pub fn status_json(readiness: Readiness, held: Option<&crate::HeldReport>) -> String {
    match held {
        Some(held) => format!(
            r#"{{"state":"{}","held":{}}}"#,
            readiness.as_str(),
            held_json(held)
        ),
        None => format!(r#"{{"state":"{}"}}"#, readiness.as_str()),
    }
}

#[derive(serde::Serialize)]
struct HeldJson<'a> {
    connection: &'a Option<String>,
    step: &'a str,
    reason: &'a str,
}

#[must_use]
fn held_json(held: &crate::HeldReport) -> String {
    serde_json::to_string(&HeldJson {
        connection: &held.connection,
        step: &held.step,
        reason: &held.reason,
    })
    .unwrap_or_default()
}

#[must_use]
pub fn doctor_json(readiness: Readiness, probe: bool, held: Option<&crate::HeldReport>) -> String {
    let state = readiness.as_str();
    match held {
        Some(held) => format!(
            r#"{{"state":"{state}","probe":{probe},"held":{}}}"#,
            held_json(held)
        ),
        None => format!(r#"{{"state":"{state}","probe":{probe}}}"#),
    }
}

#[must_use]
pub const fn readiness_for_empty() -> Readiness {
    Readiness::WaitingForCredentials
}
