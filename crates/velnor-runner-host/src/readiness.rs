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

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn render(
    state: Readiness,
    probe: Option<bool>,
    version: Option<&str>,
    held: Option<&crate::HeldReport>,
) -> String {
    let probe = probe.map_or_else(String::new, |probe| format!(r#","probe":{probe}"#));
    let version = version.map_or_else(String::new, |version| {
        format!(r#","version":{}"#, quoted(version))
    });
    let held = held.map_or_else(String::new, |held| {
        let connection = held
            .connection
            .as_deref()
            .map_or_else(|| "null".to_owned(), quoted);
        format!(
            r#","held":{{"connection":{connection},"step":{},"reason":{}}}"#,
            quoted(&held.step),
            quoted(&held.reason)
        )
    });
    format!(
        r#"{{"state":{}{probe}{version}{held}}}"#,
        quoted(state.as_str())
    )
}

#[must_use]
pub fn status_json(
    readiness: Readiness,
    version: &str,
    held: Option<&crate::HeldReport>,
) -> String {
    render(readiness, None, Some(version), held)
}

#[must_use]
pub fn doctor_json(readiness: Readiness, probe: bool, held: Option<&crate::HeldReport>) -> String {
    render(readiness, Some(probe), None, held)
}

#[must_use]
pub const fn readiness_for_empty() -> Readiness {
    Readiness::WaitingForCredentials
}
