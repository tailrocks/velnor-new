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

struct HookGuard;

impl Drop for HookGuard {
    fn drop(&mut self) {
        HOOK.with(|slot| slot.borrow_mut().take());
    }
}

fn on_first(at: PathBuf, swap: impl FnOnce() + 'static) -> HookGuard {
    let mut swap = Some(swap);
    let hook: Hook = Box::new(move |reached| {
        if reached == at
            && let Some(swap) = swap.take()
        {
            swap();
        }
    });
    HOOK.with(|slot| *slot.borrow_mut() = Some(hook));
    HookGuard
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
    let _guard = on_first(a.clone(), swap_for_link(a, tree.outside.clone()));
    let reached = roots.directory(&tree.root.join("a/b"), false);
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
    let _guard = on_first(a.clone(), swap_for_link(a, tree.root.join("other")));
    let reached = roots.directory(&tree.root.join("a/b"), false);
    let (_, real) = reached?.expect("the directory exists");
    assert_eq!(real, tree.root.join("other/b"));
    Ok(())
}

#[test]
fn a_link_swapped_in_during_file_open_is_not_followed_out() -> Result<()> {
    let tree = tree()?;
    fs::write(tree.root.join("a/b/file.txt"), b"inside")?;
    fs::write(tree.outside.join("secret.txt"), b"secret")?;
    let roots = JobRoots::only(&tree.root);
    let file = tree.root.join("a/b/file.txt");
    let outside = tree.outside.join("secret.txt");
    let _guard = on_first(file.clone(), move || {
        fs::remove_file(&file).expect("remove inside file");
        symlink(&outside, &file).expect("link outside file");
    });
    let opened = roots.file(&tree.root.join("a/b/file.txt"));
    assert!(
        matches!(opened, Err(PathError::Outside { .. })),
        "{opened:?}"
    );
    Ok(())
}

#[test]
fn a_climb_dotdot_link_and_link_loop_are_refused() -> Result<()> {
    let tree = tree()?;
    let roots = JobRoots::only(&tree.root);
    let climb = roots.directory(&tree.root.join("../outside/b"), false);
    assert!(matches!(climb, Err(PathError::Outside { .. })));
    symlink(tree.outside.join("b"), tree.root.join("out"))?;
    symlink("out/..", tree.root.join("via"))?;
    assert!(matches!(
        roots.directory(&tree.root.join("via"), false),
        Err(PathError::Outside { .. })
    ));
    assert!(matches!(
        roots.directory(&tree.root.join("out/../b"), false),
        Err(PathError::Outside { .. })
    ));
    symlink("missing", tree.root.join("dangling"))?;
    assert!(matches!(
        roots.directory(&tree.root.join("dangling/sub"), true),
        Err(PathError::BehindLink { .. })
    ));
    symlink(tree.root.join("a"), tree.root.join("abs_in"))?;
    symlink("abs_in/missing", tree.root.join("chained"))?;
    assert!(matches!(
        roots.directory(&tree.root.join("chained/sub"), true),
        Err(PathError::BehindLink { .. })
    ));
    assert!(!tree.root.join("a/missing").exists());
    assert!(matches!(
        roots.directory(&tree.root.join("no_such/../../outside/b"), false),
        Err(PathError::Outside { .. })
    ));
    assert!(matches!(
        roots.directory(&tree.root.join("no_such/../../outside/b"), true),
        Err(PathError::Outside { .. })
    ));
    assert!(matches!(
        roots.directory(&tree.root.join("no_such/../../outside/../root"), false),
        Err(PathError::Outside { .. })
    ));
    assert!(!tree.root.join("no_such").exists());
    let nested_home = tree.root.join("a/b/home");
    fs::create_dir_all(&nested_home)?;
    symlink("../missing", nested_home.join("lnk"))?;
    let nested_roots = JobRoots::open(&tree.root, &nested_home, &nested_home)?;
    assert!(matches!(
        nested_roots.directory(&nested_home.join("lnk/sub"), true),
        Err(PathError::BehindLink { .. })
    ));
    assert!(!tree.root.join("a/b/missing").exists());
    symlink(tree.root.join("loop"), tree.root.join("loop"))?;
    let looped = roots.directory(&tree.root.join("loop/x"), false);
    assert!(matches!(looped, Err(PathError::Links { .. })));
    Ok(())
}
