// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Assigned,
    WorkspaceReady,
    Prepared,
}

type Hook = Arc<dyn Fn(Stage) + Send + Sync>;

#[derive(Clone, Default)]
pub struct StageHook {
    hook: Option<Hook>,
}

impl StageHook {
    #[cfg(feature = "test-support")]
    pub fn new(hook: impl Fn(Stage) + Send + Sync + 'static) -> Self {
        Self {
            hook: Some(Arc::new(hook)),
        }
    }

    pub(super) fn reached(&self, stage: Stage) {
        if let Some(hook) = &self.hook {
            hook(stage);
        }
    }
}

impl fmt::Debug for StageHook {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StageHook")
            .field("armed", &self.hook.is_some())
            .finish()
    }
}
