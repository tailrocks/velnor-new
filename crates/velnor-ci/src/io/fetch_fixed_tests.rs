// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use super::super::fetch_home::Scratch;
use super::*;

fn me() -> u32 {
    nix::unistd::Uid::current().as_raw()
}

fn script(path: &Path) {
    fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
        .and_then(|()| fs::write(path, "#!/bin/sh\n"))
        .and_then(|()| fs::set_permissions(path, fs::Permissions::from_mode(0o755)))
        .unwrap_or_else(|e| unreachable!("{e}"));
}

fn sealed_tree(name: &str) -> (PathBuf, Fixed) {
    let root = std::env::temp_dir().join(format!("velnor-fixed-{name}-{}", std::process::id()));
    drop(fs::remove_dir_all(&root));
    let root = {
        fs::create_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        fs::canonicalize(&root).unwrap_or_else(|e| unreachable!("{e}"))
    };
    let base = root.join("opt/rust");
    script(&base.join("cargo/bin/cargo"));
    fs::create_dir_all(base.join("rustup")).unwrap_or_else(|e| unreachable!("{e}"));
    for dir in [&root, &root.join("opt"), &base] {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    let fixed = Fixed {
        base,
        owner: me(),
        ceiling: root.clone(),
    };
    (root, fixed)
}

#[test]
fn a_sealed_toolchain_is_found_with_its_rustup_home_adopted() {
    let (_, fixed) = sealed_tree("sealed");
    let found = fixed.find().unwrap_or_else(|| unreachable!("not found"));
    assert_eq!(found.cargo, fixed.base.join("cargo/bin/cargo"));
    let adopted = found.adopt(Path::new("/scratch"));
    assert_eq!(adopted.rustup_home, Some(fixed.base.join("rustup").into()));
    assert_eq!(adopted.cargo_home, Some("/scratch".into()));
}

fn runner_host() -> String {
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-gnu"
    };
    format!("{}-{system}", std::env::consts::ARCH)
}

fn installed(fixed: &Fixed, toolchains: &[&str]) -> Located {
    for toolchain in toolchains {
        fs::create_dir_all(fixed.base.join("rustup/toolchains").join(toolchain))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    fixed.find().unwrap_or_else(|| unreachable!("not found"))
}

fn proxied(name: &str, toolchains: &[&str]) -> Located {
    let (_, fixed) = sealed_tree(name);
    script(&fixed.base.join("cargo/bin/rustup"));
    installed(&fixed, toolchains)
}

fn keeps(found: &Located, pin: &str) -> bool {
    found.serves(Access::Anonymous, Some(OsStr::new(pin)))
}

#[test]
fn a_pinned_anonymous_fetch_keeps_the_sealed_toolchain_for_that_name_or_its_host_build() {
    let build = format!("1.100.0-{}", runner_host());
    let found = proxied("pin", &[&build, "linked"]);
    assert!(found.serves(Access::Anonymous, None));
    for pin in ["1.100.0", &build, "linked"] {
        assert!(keeps(&found, pin), "{pin}");
    }
    for pin in ["1.100.1", "1.100"] {
        assert!(!keeps(&found, pin), "{pin}");
    }
    assert!(found.serves(Access::Token("t"), Some(OsStr::new("1.100.1"))));
}

#[test]
fn a_channel_does_not_match_a_dated_toolchain() {
    let found = proxied("dated", &[&format!("nightly-2026-11-01-{}", runner_host())]);
    assert!(!keeps(&found, "nightly"));
    assert!(keeps(&found, "nightly-2026-11-01"));
}

#[test]
fn a_partial_host_triple_does_not_match_an_installed_toolchain() {
    let build = format!("1.100.0-{}", runner_host());
    let found = proxied("partial", &[&build]);
    let partial = build.rsplit_once('-').map_or("", |(partial, _)| partial);
    assert!(!keeps(&found, partial), "{partial}");
}

#[test]
fn the_host_triple_the_sealed_rustup_home_records_names_its_builds() {
    let found = proxied("recorded", &["1.100.0-x86_64-unknown-linux-musl"]);
    fs::write(
        found.roots()[1].join("settings.toml"),
        "default_host_triple = \"x86_64-unknown-linux-musl\"\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(keeps(&found, "1.100.0"));
}

#[test]
fn a_sealed_cargo_without_rustup_serves_no_named_toolchain() {
    let (_, fixed) = sealed_tree("pin-no-rustup");
    let found = installed(&fixed, &["1.100.0"]);
    assert!(found.serves(Access::Anonymous, None));
    assert!(!keeps(&found, "1.100.0"));
    assert!(found.serves(Access::Token("t"), Some(OsStr::new("1.100.0"))));
}

#[test]
fn without_a_job_cargo_home_the_sealed_toolchain_fetches_into_a_writable_home() {
    let (root, fixed) = sealed_tree("writable");
    let found = fixed.find().unwrap_or_else(|| unreachable!("not found"));
    let home = root.join("home");
    let temp = root.join("tmp");
    fs::create_dir_all(&temp).unwrap_or_else(|e| unreachable!("{e}"));
    let scratch =
        Scratch::create(&home.join(".cargo"), &temp, true).unwrap_or_else(|e| unreachable!("{e}"));
    let adopted = found.adopt(scratch.path());
    let chosen = PathBuf::from(adopted.cargo_home.unwrap_or_default());
    assert!(
        !chosen.starts_with(root.join("opt")),
        "{}",
        chosen.display()
    );
    fs::write(chosen.join(".package-cache"), "").unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(chosen.join("registry/index"), "").unwrap_or_else(|e| unreachable!("{e}"));
    assert!(home.join(".cargo/registry/index").is_file());
}

fn beside_cargo(fixed: &Fixed, found: &Located) -> Option<PathBuf> {
    let trusted = Trusted::new(&fixed.base, &found.roots());
    let cargo = fs::canonicalize(&found.cargo).unwrap_or_else(|e| unreachable!("{e}"));
    super::super::fetch_toolchain::beside(&found.cargo, &cargo, &trusted, Some(found))
}

#[test]
fn a_rustup_next_to_the_sealed_cargo_is_used_only_when_it_is_sealed_too() {
    let (_, fixed) = sealed_tree("rustup");
    let rustup = fixed.base.join("cargo/bin/rustup");
    script(&rustup);
    let found = fixed.find().unwrap_or_else(|| unreachable!("not found"));
    let sealed = fs::canonicalize(&rustup).ok();
    assert_eq!(beside_cargo(&fixed, &found), sealed);
    for mode in [0o775, 0o757] {
        fs::set_permissions(&rustup, fs::Permissions::from_mode(mode))
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(beside_cargo(&fixed, &found), None, "{mode:o}");
    }
}

#[test]
fn a_rustup_link_from_the_sealed_toolchain_to_a_writable_place_is_not_used() {
    let (root, fixed) = sealed_tree("rustup-link");
    let elsewhere = root.join("home/.cargo/bin/rustup");
    script(&elsewhere);
    fs::set_permissions(
        root.join("home/.cargo/bin"),
        fs::Permissions::from_mode(0o775),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&elsewhere, fixed.base.join("cargo/bin/rustup"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let found = fixed.find().unwrap_or_else(|| unreachable!("not found"));
    let trusted = Trusted::new(&root.join("home"), &found.roots());
    let cargo = fs::canonicalize(&found.cargo).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        super::super::fetch_toolchain::beside(&found.cargo, &cargo, &trusted, Some(&found)),
        None
    );
}

#[test]
fn a_toolchain_with_a_group_writable_ancestor_is_refused() {
    let (_, fixed) = sealed_tree("group");
    fs::set_permissions(fixed.base.join("cargo"), fs::Permissions::from_mode(0o775))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(fixed.find().is_none());
}

#[test]
fn a_world_writable_cargo_file_is_refused() {
    let (_, fixed) = sealed_tree("world");
    let cargo = fixed.base.join("cargo/bin/cargo");
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o757))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(fixed.find().is_none());
}

#[test]
fn a_toolchain_owned_by_someone_else_is_refused() {
    let (_, mut fixed) = sealed_tree("owner");
    fixed.owner = me() + 1;
    assert!(fixed.find().is_none());
}

#[test]
fn a_cargo_link_that_leaves_the_toolchain_is_refused() {
    let (root, fixed) = sealed_tree("escape");
    script(&root.join("elsewhere/cargo"));
    let cargo = fixed.base.join("cargo/bin/cargo");
    fs::remove_file(&cargo).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(root.join("elsewhere/cargo"), &cargo).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(fixed.find().is_none());
}

#[test]
fn the_sealed_toolchain_wins_over_the_home_and_the_home_is_tried_when_the_path_has_no_cargo() {
    let (root, fixed) = sealed_tree("select");
    let home = root.join("home");
    script(&home.join(".cargo/bin/cargo"));
    let found = fixed.find();
    let trusted = Trusted::new(
        &home,
        &found.iter().flat_map(Located::roots).collect::<Vec<_>>(),
    );
    let chosen =
        cargo(found.as_ref(), &trusted, &home, &[]).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(chosen, fixed.base.join("cargo/bin/cargo"));
    let chosen = cargo(None, &trusted, &home, &[]).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        chosen,
        fs::canonicalize(&home)
            .unwrap_or_default()
            .join(".cargo/bin/cargo")
    );
}

fn named_toolchain(name: &str) -> (PathBuf, Fixed, PathBuf) {
    let (root, fixed) = sealed_tree(name);
    let rustup = fixed.base.join("cargo/bin/rustup");
    fs::write(
        &rustup,
        "#!/bin/sh\ncase \"$1\" in\nshow) echo 't (default)';;\nwhich) echo \"$RUSTUP_HOME/toolchains/t/bin/cargo\";;\nesac\n",
    )
    .and_then(|()| fs::set_permissions(&rustup, fs::Permissions::from_mode(0o755)))
    .unwrap_or_else(|e| unreachable!("{e}"));
    let bin = fixed.base.join("rustup/toolchains/t/bin");
    script(&bin.join("cargo"));
    script(&bin.join("rustc"));
    fs::write(bin.join("cargo"), "#!/bin/sh\necho real\n").unwrap_or_else(|e| unreachable!("{e}"));
    (root, fixed, bin)
}

fn resolve_named(
    root: &Path,
    fixed: &Fixed,
) -> Result<super::super::fetch_toolchain::Resolved, CiError> {
    let neutral = root.join("neutral");
    fs::create_dir_all(&neutral).unwrap_or_else(|e| unreachable!("{e}"));
    let found = fixed.find().unwrap_or_else(|| unreachable!("not found"));
    let home = root.join("home");
    let trusted = Trusted::new(&home, &found.roots());
    super::super::fetch_toolchain::resolve(
        &found.cargo,
        &home,
        &fixed.base.join("rustup"),
        &neutral,
        &trusted,
        Some(&found),
    )
}

#[test]
fn a_toolchain_cargo_that_rustup_names_outside_the_seal_never_receives_the_token() {
    let (root, fixed, bin) = named_toolchain("returned");
    let sealed = resolve_named(&root, &fixed).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(sealed.cargo, bin.join("cargo"));
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o775))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let refused = resolve_named(&root, &fixed).err().map(|e| e.to_string());
    assert!(
        refused.is_some_and(|e| e.contains("outside the sealed toolchain")),
        "group-writable bin"
    );
}

#[test]
fn the_token_fetch_runs_the_sealed_rustc_by_absolute_path_and_refuses_a_writable_one() {
    let (root, fixed, bin) = named_toolchain("rustc");
    let sealed = resolve_named(&root, &fixed).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(sealed.rustc, Some(bin.join("rustc")));
    fs::set_permissions(bin.join("rustc"), fs::Permissions::from_mode(0o666))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let refused = resolve_named(&root, &fixed).err().map(|e| e.to_string());
    assert!(
        refused.is_some_and(|e| e.contains("rustc") && e.contains("sealed")),
        "writable rustc"
    );
}

#[test]
fn a_sealed_cargo_without_rustup_runs_the_sealed_rustc_and_refuses_a_writable_one() {
    let (root, fixed) = sealed_tree("no-rustup");
    let rustc = fixed.base.join("cargo/bin/rustc");
    script(&rustc);
    let sealed = resolve_named(&root, &fixed).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(sealed.rustc, fs::canonicalize(&rustc).ok());
    fs::set_permissions(&rustc, fs::Permissions::from_mode(0o666))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let refused = resolve_named(&root, &fixed).err().map(|e| e.to_string());
    assert!(
        refused.is_some_and(|e| e.contains("rustc") && e.contains("sealed")),
        "writable rustc"
    );
}
