// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{isolate_mise, links_into_temporary, temporary_mise_links};
use crate::ScratchDir;

#[test]
fn isolate_mise_clears_inherited_activation_state_and_scopes_every_mise_home()
-> Result<(), Box<dyn Error>> {
    let scratch = ScratchDir::new(
        std::env::temp_dir().join(format!("velnor-mise-isolate-{}", std::process::id())),
    );
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            r#"printf '%s\n' "${__MISE_DIFF-unset}" "${__MISE_SESSION-unset}" "${__MISE_ORIG_PATH-unset}" "${__MISE_ACTIVE_WRAPPERS-unset}" "${MISE_SHELL-unset}" "${MISE_DIFF-unset}" "${MISE_DATA_DIR-unset}" "${MISE_CACHE_DIR-unset}" "${MISE_STATE_DIR-unset}" "${MISE_GLOBAL_CONFIG_FILE-unset}" "${MISE_TRUSTED_CONFIG_PATHS-unset}" "${MISE_DISABLE_TOOLS-unset}" "${MISE_OFFLINE-unset}" "${VELNOR_KEEP-unset}""#,
        ])
        .env("__MISE_DIFF", "diff")
        .env("__MISE_SESSION", "session")
        .env("__MISE_ORIG_PATH", "/original")
        .env("__MISE_ACTIVE_WRAPPERS", r#"["cargo"]"#)
        .env("MISE_SHELL", "zsh")
        .env("MISE_DIFF", "legacy-diff")
        .env("VELNOR_KEEP", "kept");
    let output = isolate_mise(&mut command, scratch.path()).output()?;
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout)?;
    let expected = [
        "unset".to_owned(),
        "unset".to_owned(),
        "unset".to_owned(),
        "unset".to_owned(),
        "unset".to_owned(),
        "unset".to_owned(),
        path_text(&scratch.path().join("mise/data"))?,
        path_text(&scratch.path().join("mise/cache"))?,
        path_text(&scratch.path().join("mise/state"))?,
        path_text(&scratch.path().join("mise/global.toml"))?,
        path_text(scratch.path())?,
        "rust".to_owned(),
        "1".to_owned(),
        "kept".to_owned(),
    ];
    let actual: Vec<String> = stdout.lines().map(str::to_owned).collect();
    assert_eq!(actual, expected);
    Ok(())
}

fn path_text(path: &Path) -> Result<String, Box<dyn Error>> {
    Ok(path.to_str().ok_or("path")?.to_owned())
}

#[test]
fn install_links_into_a_temporary_directory_are_listed() -> Result<(), Box<dyn Error>> {
    let run = std::env::temp_dir();
    let scratch = ScratchDir::new(run.join(format!("velnor-mise-links-{}", std::process::id())));
    let data = scratch.path().canonicalize()?.join("data");
    let tool = data.join("installs/rust");
    fs::create_dir_all(tool.join("directory"))?;
    let alias = scratch.path().join("alias");
    symlink("/tmp", &alias)?;
    let dangling_alias = scratch.path().join("dangling-alias");
    symlink("/tmp/velnor-no-such-dir", &dangling_alias)?;

    let empty = scratch.path().join("no-installs");
    assert_eq!(temporary_mise_links(&empty), Vec::new());

    let inside = data.join("installs/rust/directory");
    let other_spelling = inside.to_str().ok_or("path")?;
    let other_spelling = match other_spelling.strip_prefix("/private") {
        Some(rest) => rest.to_owned(),
        None => format!("/private{other_spelling}"),
    };
    for (name, target) in [
        ("relative", "./directory".into()),
        ("elsewhere", "/opt/x".into()),
        ("inside", inside),
        ("inside-spelled", other_spelling.into()),
    ] {
        symlink::<PathBuf, _>(target, tool.join(name))?;
    }
    assert_eq!(temporary_mise_links(&data), Vec::new());

    let gone = "velnor-no-such-target";
    let mut temporary = BTreeSet::new();
    for (name, target) in [
        ("var", PathBuf::from("/var/folders")),
        ("private-var", "/private/var/folders".into()),
        ("tmp", "/tmp".into()),
        ("private-tmp", "/private/tmp".into()),
    ] {
        let target = target.join(gone);
        symlink(&target, tool.join(name))?;
        temporary.insert((tool.join(name), target));
    }
    let tool_link = data.join("installs/whole-tool");
    symlink(run.join(gone), &tool_link)?;
    temporary.insert((tool_link, run.join(gone)));
    let escape = tool.join("relative-escape");
    let escape_target: PathBuf = "../../../../../../../../../../tmp/velnor-no-such-target".into();
    symlink(&escape_target, &escape)?;
    temporary.insert((escape, escape_target));

    let through_alias = tool.join("through-alias");
    let through_alias_target = alias.join("velnor-no-such-target");
    symlink(&through_alias_target, &through_alias)?;
    temporary.insert((through_alias, through_alias_target));

    let through_dangling = tool.join("through-dangling");
    let through_dangling_target = dangling_alias.join("child");
    symlink(&through_dangling_target, &through_dangling)?;
    temporary.insert((through_dangling, through_dangling_target));

    let relative_alias = tool.join("relative-alias");
    let relative_alias_target: PathBuf = "../../../alias/velnor-no-such-target".into();
    symlink(&relative_alias_target, &relative_alias)?;
    temporary.insert((relative_alias, relative_alias_target));

    let relative_dangling = tool.join("relative-dangling");
    let relative_dangling_target: PathBuf = "../../../dangling-alias/child".into();
    symlink(&relative_dangling_target, &relative_dangling)?;
    temporary.insert((relative_dangling, relative_dangling_target));

    let alias_parent = tool.join("alias-parent");
    symlink(alias.join("../velnor-no-such-target"), &alias_parent)?;

    let relative_alias_parent = tool.join("relative-alias-parent");
    symlink(
        "../../../alias/../velnor-no-such-target",
        &relative_alias_parent,
    )?;

    let listed: BTreeSet<_> = temporary_mise_links(&data).into_iter().collect();
    assert_eq!(listed, temporary);
    Ok(())
}

#[test]
fn the_temporary_directory_of_the_run_counts_in_both_of_its_forms() -> Result<(), Box<dyn Error>> {
    let scratch = ScratchDir::new(
        std::env::temp_dir().join(format!("velnor-mise-run-temp-{}", std::process::id())),
    );
    let data = scratch.path().join("data");
    let tool = data.join("installs/rust");
    fs::create_dir_all(&tool)?;
    let plain = Path::new("/srv/velnor-scratch");
    let through_link = scratch.path().join("temp");
    symlink("/usr/local", &through_link)?;
    for (name, run, target) in [
        ("plain", plain, plain.join("gone")),
        ("resolved", &through_link, "/usr/local/gone".into()),
    ] {
        let link = tool.join(name);
        symlink(&target, &link)?;
        assert_eq!(
            links_into_temporary(&data, run),
            vec![(link.clone(), target)],
            "{name}"
        );
        fs::remove_file(link)?;
    }
    let alias = scratch.path().join("alias");
    symlink("/tmp", &alias)?;
    let dangling_alias = scratch.path().join("dangling-alias");
    symlink("/tmp/velnor-no-such-dir", &dangling_alias)?;
    let through_alias_run = alias.join("velnor-run-gone");
    let through_dangling_run = dangling_alias.join("run");
    let through_link_run = through_link.join("velnor-run-gone");
    for (name, run, target) in [
        (
            "ancestor",
            through_alias_run.as_path(),
            PathBuf::from("/tmp/velnor-run-gone/gone"),
        ),
        (
            "intermediate",
            through_dangling_run.as_path(),
            PathBuf::from("/tmp/velnor-no-such-dir/run/gone"),
        ),
        (
            "resolved-suffix",
            through_link_run.as_path(),
            PathBuf::from("/usr/local/velnor-run-gone/gone"),
        ),
    ] {
        let link = tool.join(name);
        symlink(&target, &link)?;
        assert_eq!(
            links_into_temporary(&data, run),
            vec![(link.clone(), target)],
            "{name}"
        );
        fs::remove_file(link)?;
    }
    Ok(())
}

#[test]
fn symlinks_exposed_after_parent_components_are_resolved() -> Result<(), Box<dyn Error>> {
    let scratch = ScratchDir::new(
        std::env::temp_dir().join(format!("velnor-mise-parent-steps-{}", std::process::id())),
    );
    let data = scratch.path().canonicalize()?.join("data");
    let tool = data.join("installs/rust");
    fs::create_dir_all(&tool)?;
    let run = scratch.path().join("fake-tmp");
    let holder = data.join("holder");
    fs::create_dir_all(&holder)?;
    symlink("/tmp", holder.join("alias"))?;
    symlink("/tmp/velnor-no-such-dir", holder.join("dangling-to-tmp"))?;
    let safe_zone = scratch.path().join("safe-zone");
    fs::create_dir_all(&safe_zone)?;
    symlink("/opt/velnor-safe", safe_zone.join("safe-alias"))?;

    let mut expected = BTreeSet::new();
    for (name, target) in [
        ("missing-parent", holder.join("missing/../alias/child")),
        (
            "missing-parents",
            holder.join("missing1/missing2/../../alias/child"),
        ),
        (
            "dangling-parent",
            holder.join("dangling-to-tmp/../velnor-other"),
        ),
    ] {
        let link = tool.join(name);
        symlink(&target, &link)?;
        expected.insert((link, target));
    }
    let safe_link = tool.join("safe-after-missing");
    let safe_target = safe_zone.join("missing/../safe-alias/child");
    symlink(&safe_target, &safe_link)?;

    let listed: BTreeSet<_> = links_into_temporary(&data, &run).into_iter().collect();
    assert_eq!(listed, expected);
    Ok(())
}
