// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{JobRoots, PathError};

type Hook = Box<dyn FnMut(&Path)>;

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

pub(super) fn before_component(at: &Path) {
    let taken = HOOK.with(|hook| hook.borrow_mut().take());
    if let Some(mut hook) = taken {
        hook(at);
        HOOK.with(|slot| *slot.borrow_mut() = Some(hook));
    }
}

fn on_first(at: PathBuf, swap: impl FnOnce() + 'static) {
    let mut swap = Some(swap);
    let hook: Hook = Box::new(move |reached| {
        if reached == at
            && let Some(swap) = swap.take()
        {
            swap();
        }
    });
    HOOK.with(|slot| *slot.borrow_mut() = Some(hook));
}

struct Tree {
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn tree() -> Result<Tree> {
    let made = std::env::temp_dir().join(format!("velnor-roots-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&made)?;
    let base = fs::canonicalize(&made)?;
    let root = base.join("root");
    let outside = base.join("outside");
    for at in [root.join("a/b"), root.join("other/b"), outside.join("b")] {
        fs::create_dir_all(at)?;
    }
    Ok(Tree {
        base,
        root,
        outside,
    })
}

fn swap_for_link(at: PathBuf, target: PathBuf) -> impl FnOnce() {
    move || {
        fs::rename(&at, at.with_file_name("moved")).expect("move the directory away");
        symlink(&target, &at).expect("link in its place");
    }
}

#[test]
fn a_link_swapped_in_during_the_walk_is_not_followed_out() -> Result<()> {
    let tree = tree()?;
    let roots = JobRoots::only(&tree.root);
    let a = tree.root.join("a");
    on_first(a.clone(), swap_for_link(a, tree.outside.clone()));
    let reached = roots.directory(&tree.root.join("a/b"), false);
    HOOK.with(|slot| slot.borrow_mut().take());
    assert!(
        matches!(reached, Err(PathError::Outside { .. })),
        "{:?}",
        reached.map(|found| found.map(|(_, real)| real))
    );
    assert!(fs::symlink_metadata(tree.root.join("a"))?.is_symlink());
    Ok(())
}

#[test]
fn a_link_swapped_in_during_the_walk_that_stays_inside_is_followed() -> Result<()> {
    let tree = tree()?;
    let roots = JobRoots::only(&tree.root);
    let a = tree.root.join("a");
    on_first(a.clone(), swap_for_link(a, tree.root.join("other")));
    let reached = roots.directory(&tree.root.join("a/b"), false);
    HOOK.with(|slot| slot.borrow_mut().take());
    let (_, real) = reached?.expect("the directory exists");
    assert_eq!(real, tree.root.join("other/b"));
    Ok(())
}

#[test]
fn a_climb_and_a_link_loop_are_refused() -> Result<()> {
    let tree = tree()?;
    let roots = JobRoots::only(&tree.root);
    let climb = roots.directory(&tree.root.join("../outside/b"), false);
    assert!(matches!(climb, Err(PathError::Outside { .. })));
    symlink(tree.root.join("loop"), tree.root.join("loop"))?;
    let looped = roots.directory(&tree.root.join("loop/x"), false);
    assert!(matches!(looped, Err(PathError::Links { .. })));
    Ok(())
}
