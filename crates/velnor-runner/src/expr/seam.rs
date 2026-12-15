// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Hook = Arc<dyn Fn(&Path) + Send + Sync>;
#[cfg(feature = "test-support")]
type Canonicalized = Arc<dyn Fn(&Path, io::Result<PathBuf>) -> io::Result<PathBuf> + Send + Sync>;

#[derive(Clone, Default)]
pub(crate) struct Seam {
    hook: Option<Hook>,
    #[cfg(feature = "test-support")]
    canonicalized: Option<Canonicalized>,
}

impl Seam {
    #[cfg(feature = "test-support")]
    pub(crate) fn new(hook: impl Fn(&Path) + Send + Sync + 'static) -> Self {
        Self {
            hook: Some(Arc::new(hook)),
            canonicalized: None,
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn with_canonicalized(
        mut self,
        hook: impl Fn(&Path, io::Result<PathBuf>) -> io::Result<PathBuf> + Send + Sync + 'static,
    ) -> Self {
        self.canonicalized = Some(Arc::new(hook));
        self
    }

    pub(super) const fn unhooked() -> Self {
        Self {
            hook: None,
            #[cfg(feature = "test-support")]
            canonicalized: None,
        }
    }

    pub(super) fn following() -> Self {
        #[cfg(feature = "test-support")]
        if let Some(target) = std::env::var_os("VELNOR_TEST_REMOVE_BEFORE_OPEN") {
            let target = std::path::PathBuf::from(target);
            return Self::new(move |path| {
                if path == target {
                    std::fs::remove_file(path).ok();
                }
            });
        }
        #[cfg(feature = "test-support")]
        if let Some(gate) = std::env::var_os("VELNOR_TEST_BLOCK_BEFORE_OPEN") {
            let gate = std::path::PathBuf::from(gate);
            return Self::new(move |_| {
                let mut reached = gate.clone().into_os_string();
                reached.push(".reached");
                std::fs::write(reached, b"").ok();
                std::fs::File::open(&gate).ok();
            });
        }
        Self::unhooked()
    }

    pub(super) fn recording() -> Self {
        #[cfg(feature = "test-support")]
        if let Some(log) = std::env::var_os("VELNOR_TEST_RECORD_OPENS") {
            let log = std::path::PathBuf::from(log);
            return Self::new(move |path| {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&log)
                {
                    writeln!(file, "{}", path.display()).ok();
                }
            });
        }
        Self::unhooked()
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn hold_before_open(path: &Path) {
        Self::following().before_open(path);
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn retarget_planted_link() {
        retarget_at(None);
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn retarget_planted_link_at(path: &Path) {
        retarget_at(Some(path));
    }

    pub(crate) fn before_open(&self, path: &Path) {
        if let Some(hook) = &self.hook {
            hook(path);
        }
    }

    #[cfg_attr(
        not(feature = "test-support"),
        expect(
            clippy::unused_self,
            reason = "self is read only by the test-support canonicalize hook"
        )
    )]
    pub(crate) fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        let result = std::fs::canonicalize(path);
        #[cfg(feature = "test-support")]
        if let Some(hook) = &self.canonicalized {
            return hook(path, result);
        }
        result
    }
}

#[cfg(feature = "test-support")]
fn retarget_at(opened: Option<&Path>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DONE: AtomicBool = AtomicBool::new(false);
    let Some(link) = std::env::var_os("VELNOR_TEST_RETARGET_AFTER_OPEN") else {
        return;
    };
    let link = PathBuf::from(link);
    if opened.is_some_and(|path| path != link) {
        return;
    }
    let Some(target) = std::env::var_os("VELNOR_TEST_RETARGET_TO") else {
        return;
    };
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(target, &link);
}

impl fmt::Debug for Seam {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Seam")
            .field("armed", &self.hook.is_some())
            .finish_non_exhaustive()
    }
}
