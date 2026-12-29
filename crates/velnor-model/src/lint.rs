// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::{JobId, PathGlob, RepoPath, RootSlug};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintJob {
    pub id: JobId,
    pub name: String,
    pub timeout_minutes: u16,
    pub inputs: Vec<PathGlob>,
    pub plan_gated: bool,
    pub placement: LintPlacement,
    pub kind: LintKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintPlacement {
    Lane,
    Own,
}

const JOB_PREFIX: &str = "lint-";

impl LintJob {
    #[must_use]
    pub fn planned(&self) -> bool {
        self.plan_gated || !self.inputs.is_empty()
    }

    #[must_use]
    pub fn slug(&self) -> RootSlug {
        let tail = self
            .id
            .as_str()
            .strip_prefix(JOB_PREFIX)
            .unwrap_or(self.id.as_str());
        RootSlug::new(
            tail.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect::<String>(),
        )
        .unwrap_or_else(|_| RootSlug::from_static("lint"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LintKind {
    Arbitre {
        config: Option<RepoPath>,
    },
    Jactionlint {
        config: Option<RepoPath>,
    },
    Alint {
        config: RepoPath,
        probe: Option<RepoPath>,
        tools: Vec<String>,
    },
    MiseTask {
        task: String,
        tools: Vec<String>,
    },
    GeneratedCheck {
        from_source: bool,
    },
    SecretPatterns {
        allow: Vec<RepoPath>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LintSyntax {
    #[default]
    Jactionlint,
    Arbitre,
}

impl LintSyntax {
    #[must_use]
    pub fn ignore(self, rule: &str) -> String {
        let linter = match self {
            Self::Jactionlint => "jactionlint",
            Self::Arbitre => "arbitre",
        };
        format!("{linter} ignore={rule}")
    }
}

impl crate::RustCiConfig {
    #[must_use]
    pub fn lint_syntax(&self) -> LintSyntax {
        let mut arbitre = false;
        for job in &self.lint {
            match job.kind {
                LintKind::Arbitre { .. } => arbitre = true,
                LintKind::Jactionlint { .. } => return LintSyntax::Jactionlint,
                _ => {}
            }
        }
        if arbitre {
            LintSyntax::Arbitre
        } else {
            LintSyntax::Jactionlint
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LintCommand {
    Arbitre {
        config: Option<RepoPath>,
        shellcheck: bool,
    },
    Jactionlint {
        config: Option<RepoPath>,
        shellcheck: bool,
    },
    Alint {
        config: RepoPath,
    },
    Probe(RepoPath),
    MiseTask(String),
    HelperGatesBun,
    HelperGateTests,
    HelperGates,
    SecretScan {
        allow: Vec<RepoPath>,
    },
}
