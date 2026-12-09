// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use crate::error::CiError;
use crate::tools_home::{
    CARGO_BIN, Refusal, clear_stage, copy_tree, locate, locate_stage, roots, stage_dir,
};
use crate::tree_removal::remove_tree;

pub(super) fn refuse_unsupported(home: &Path, temp: &Path) -> Result<(), CiError> {
    let found = roots(home).map_err(|refusal| CiError::new(refusal.to_string()))?;
    let refused = found.found.iter().find_map(|(_, located)| {
        located
            .as_ref()
            .err()
            .filter(|refusal| matches!(refusal, Refusal::Parent(_) | Refusal::Unreadable(..)))
    });
    if let Some(refusal) = refused {
        return Err(CiError::new(refusal.to_string()));
    }
    match locate_stage(temp) {
        Err(refusal @ (Refusal::Parent(_) | Refusal::Unreadable(..))) => {
            Err(CiError::new(refusal.to_string()))
        }
        _ => Ok(()),
    }
}

pub(super) fn discard(home: &Path, temp: &Path) -> Result<(), CiError> {
    clear_stage(temp)
        .map_err(|refusal| CiError::new(format!("cannot discard the staged proxies: {refusal}")))?;
    let Ok(found) = roots(home) else {
        return Ok(());
    };
    for (path, located) in &found.found {
        let (target, unlink) = match located {
            _ if *path == CARGO_BIN => continue,
            Ok(Some(root)) => (root, false),
            Err(Refusal::Leaf(link)) => (link, true),
            _ => continue,
        };
        let removed = if unlink {
            fs::remove_file(target)
        } else {
            remove_tree(target)
        };
        removed.map_err(|error| {
            CiError::new(format!(
                "cannot discard the restored {}: {error}",
                target.display()
            ))
        })?;
    }
    Ok(())
}

pub(super) fn promote_stage(home: &Path, temp: &Path) -> Result<(), CiError> {
    let Ok(Some(stage)) = locate_stage(temp) else {
        return Ok(());
    };
    let target = home.join(CARGO_BIN);
    let fail = |what: &str, error: std::io::Error| {
        CiError::new(format!("cannot {what} {}: {error}", target.display()))
    };
    match locate(home, CARGO_BIN) {
        Ok(Some(existing)) => {
            remove_tree(&existing).map_err(|error| fail("replace", error))?;
        }
        Err(Refusal::Leaf(link)) => {
            fs::remove_file(&link).map_err(|error| fail("replace", error))?;
        }
        Ok(None) => {}
        Err(refusal) => return Err(CiError::new(refusal.to_string())),
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| fail("create the parent of", error))?;
    }
    match fs::rename(&stage, &target) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            if !copy_tree(&stage, &target) {
                return Err(CiError::new(format!(
                    "cannot copy the verified proxies into {}",
                    target.display()
                )));
            }
            remove_tree(&stage).map_err(|error| fail("clear the stage of", error))
        }
        Err(error) => Err(fail("move the verified proxies into", error)),
    }
}

pub(super) fn refresh_stage(home: &Path, temp: &Path) -> Result<(), String> {
    clear_stage(temp).map_err(|refusal| refusal.to_string())?;
    match locate(home, CARGO_BIN).map_err(|refusal| refusal.to_string())? {
        Some(live) if !copy_tree(&live, &stage_dir(temp)) => Err(format!(
            "cannot stage a copy of {} for the cache save",
            live.display()
        )),
        _ => Ok(()),
    }
}
