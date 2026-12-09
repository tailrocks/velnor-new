// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};

use crate::mise_double::{each_row, git_bytes};
use crate::mise_mbx::{MBX_TOOL, MBX_WRAPPER, key_order, without_routing};
use crate::mise_repo::{REPO_MISE_CONFIG, REPO_MISE_LOCK};
use crate::mise_world::{CONFIG, World, assert_failed, git, job_fixture, pinned_mise_action};
use crate::native_mise_admission::assert_refused;

const LISTED: &str = "jactionlint shellcheck node";

fn install_args_job(world: &World, words: &str) -> Result<std::path::PathBuf> {
    world.with_text(&job_fixture("mise_action_install_args"), &[(LISTED, words)])
}

#[test]
fn mise_action_rejects_install_args_token_not_in_mise_lock() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let ran = world.run(&install_args_job(&world, "jactionlint ghost")?, &[])?;
    assert_failed(
        &ran,
        "mise install_args token 'ghost' is not in the committed mise.lock",
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_rejects_install_args_token_that_is_not_a_bare_tool_key() -> Result<()> {
    for token in ["node@26.13.1", "--force", "../node"] {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        let ran = world.run(
            &install_args_job(&world, &format!("shellcheck {token}"))?,
            &[],
        )?;
        assert_failed(
            &ran,
            &format!("mise install_args token '{token}' is not a bare tool key"),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{token}");
    }
    Ok(())
}

#[test]
fn mise_action_uses_the_committed_bytes_whatever_the_work_tree_holds() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let workspace = world.workspace();
    let committed = git_bytes(&workspace, "mise.lock")?;
    let lock = workspace.join("mise.lock");
    let mut text = std::fs::read_to_string(&lock).context("read mise.lock")?;
    text.push_str("\n[[tools.ghost]]\nversion = \"1.0.0\"\n");
    std::fs::write(&lock, text).context("dirty mise.lock")?;
    let ran = world.run(&install_args_job(&world, "jactionlint ghost")?, &[])?;
    assert_failed(
        &ran,
        "mise install_args token 'ghost' is not in the committed mise.lock",
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.calls()[0].files.get("mise.lock"), Some(&committed));
    Ok(())
}

#[test]
fn mise_action_requires_the_lockfile_setting_to_be_true() -> Result<()> {
    for config in [
        "[settings]\nlockfile = false\n\n[tools]\nnode = \"26.13.1\"\n",
        "[tools]\nnode = \"26.13.1\"\n",
    ] {
        assert_ne!(config, CONFIG);
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace_with(config, true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            "mise policy: mise.toml does not set [settings] lockfile = true",
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new());
    }
    Ok(())
}

#[test]
fn mise_action_ignores_git_from_the_step_path() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let job = world.plant_fake_git(&job_fixture("mise_action_ok"))?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(!world.fake_git_marker().exists(), "the fake git ran");
    assert_eq!(world.mise_runs(), 1);
    Ok(())
}

#[test]
fn mise_action_accepts_only_the_pinned_revision() -> Result<()> {
    let pinned = pinned_mise_action()?;
    for other in ["0123456789abcdef0123456789abcdef01234567", "main", "v5.2.9"] {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        let job = world.with_text(&job_fixture("mise_action_ok"), &[(&pinned, other)])?;
        let ran = world.run(&job, &[])?;
        assert_refused(
            &ran,
            &format!(
                "unsupported: jdx/mise-action@{other} is not the jdx/mise-action revision {pinned} pinned in .velnor/version-policy.toml"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{other}");
    }
    Ok(())
}

#[test]
fn mise_action_rejects_a_symlinked_mise_config_or_lock() -> Result<()> {
    for name in ["mise.toml", "mise.lock"] {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        let workspace = world.workspace();
        let target = format!("{name}.real");
        std::fs::rename(workspace.join(name), workspace.join(&target)).context("move the file")?;
        std::os::unix::fs::symlink(&target, workspace.join(name)).context("link the file")?;
        git(&workspace, &["add", "--all"])?;
        git(&workspace, &["commit", "--quiet", "--message", "link"])?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!(
                "mise policy: {name} is missing from the trusted commit or is not a regular file"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{name}");
    }
    Ok(())
}

const FOOTER: &str = "\n[settings]\nlockfile = true\n";

#[test]
fn mise_action_refuses_every_top_level_key_outside_the_allowed_set() -> Result<()> {
    let rows = [
        ("include", "include = [\"../../evil.toml\"]\n"),
        (
            "include",
            "include = [\"git::https://example.com/x//m.toml\"]\n",
        ),
        ("env_file", "env_file = \".env\"\n"),
        ("dotenv", "dotenv = \".env\"\n"),
        ("env_path", "env_path = [\"bin\"]\n"),
        ("hooks", "[hooks]\nenter = \"true\"\n"),
        ("plugins", "[plugins]\nfoo = \"https://example.com/foo\"\n"),
        ("task_config", "[task_config]\nincludes = [\"tasks\"]\n"),
        ("alias", "[alias.node]\nlts = \"26\"\n"),
        (
            "watch_files",
            "[[watch_files]]\npatterns = [\"x\"]\nrun = \"true\"\n",
        ),
        ("secrets", "[secrets]\nTOKEN = { command = \"true\" }\n"),
    ];
    each_row(&rows, |(key, snippet)| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace_with(&format!("{snippet}{FOOTER}"), true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!(
                "unsupported: mise policy: mise.toml key '{key}' is not supported by velnor-runner"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{key}");
        Ok(())
    })
}

#[test]
fn mise_action_refuses_every_setting_outside_the_allowed_set() -> Result<()> {
    let rows = [
        ("env_file", "env_file = [\".env\"]\n"),
        ("rust.cargo_home", "[settings.rust]\ncargo_home = \"/c\"\n"),
        ("ceiling_paths", "ceiling_paths = []\n"),
        (
            "override_config_filenames",
            "override_config_filenames = [\"evil.toml\"]\n",
        ),
        ("trusted_config_paths", "trusted_config_paths = [\"/\"]\n"),
    ];
    each_row(&rows, |(key, snippet)| {
        let world = World::new()?;
        world.install_mise()?;
        let config =
            format!("[tools]\nnode = \"26.13.1\"\n\n[settings]\nlockfile = true\n{snippet}");
        world.init_workspace_with(&config, true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!(
                "unsupported: mise policy: [settings] key '{key}' is not supported by velnor-runner"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{key}");
        Ok(())
    })
}

#[test]
fn mise_action_accepts_the_repository_mise_config() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.plant_pinned_mbx()?;
    world.init_workspace_with_lock(REPO_MISE_CONFIG, REPO_MISE_LOCK)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_installs().len(), 1);
    let calls = world.calls();
    let received = String::from_utf8(calls[0].files["mise.toml"].clone())?;
    assert_eq!(
        received.parse::<toml::Table>()?,
        without_routing(REPO_MISE_CONFIG)?
    );
    assert_eq!(
        key_order(&received, "tools")?,
        key_order(REPO_MISE_CONFIG, "tools")?
    );
    assert_eq!(calls[0].files["mise.lock"], REPO_MISE_LOCK.as_bytes());
    Ok(())
}

#[test]
fn mise_action_refuses_a_wrapper_that_is_not_the_standard_cargo_shim() -> Result<()> {
    let rows = [
        (
            "[wrappers.rustc]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
            "wrappers.rustc",
        ),
        (
            "[wrappers.cargo]\ncommand = \"sccache\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
            "wrappers.cargo",
        ),
        (
            "[wrappers.cargo]\ncommand = \"mbx\"\nargs = [\"--evil\"]\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
            "wrappers.cargo",
        ),
        (
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\", RUSTC_WRAPPER = \"/tmp/evil\" }\n",
            "wrappers.cargo",
        ),
        (
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"0\" }\n",
            "wrappers.cargo",
        ),
        ("wrappers = \"mbx\"\n", "wrappers"),
    ];
    each_row(&rows, |(snippet, name)| {
        let world = World::new()?;
        world.install_mise()?;
        let config =
            format!("{snippet}\n[tools]\nnode = \"26.13.1\"\n\n[settings]\nlockfile = true\n");
        world.init_workspace_with(&config, true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!(
                "unsupported: mise policy: mise.toml key '{name}' is not supported by velnor-runner"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{name}");
        Ok(())
    })
}

#[test]
fn mise_action_refuses_mbx_routing_without_the_pinned_mbx_tool() -> Result<()> {
    let node = "node = \"26.13.1\"\n";
    let native = "rust = { version = \"1.90.0\", mr_boxington = true }\n";
    let rust_lock = "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
    let node_lock = "[[tools.node]]\nversion = \"26.13.1\"\nbackend = \"core:node\"\n";
    let evil = |backend: &str| {
        format!("[[tools.mr-boxington]]\nversion = \"1.31.0\"\nbackend = \"{backend}\"\n")
    };
    let missing = "MBX routing without tool 'mr-boxington' in mise.toml";
    let github = "backend 'github:evil/mr-boxington' of tool 'mr-boxington' for MBX routing";
    let packslip =
        "backend 'packslip:github.com/evil/mr-boxington' of tool 'mr-boxington' for MBX routing";
    let rows = [
        (
            "wrapper, no tool",
            format!("{node}{MBX_WRAPPER}"),
            node_lock.to_owned(),
            missing,
        ),
        (
            "option, no tool",
            native.to_owned(),
            rust_lock.to_owned(),
            missing,
        ),
        (
            "wrapper, github lock backend",
            format!("{node}{MBX_TOOL}{MBX_WRAPPER}"),
            format!("{node_lock}\n{}", evil("github:evil/mr-boxington")),
            github,
        ),
        (
            "option, packslip lock backend",
            format!("{native}{MBX_TOOL}"),
            format!(
                "{rust_lock}\n{}",
                evil("packslip:github.com/evil/mr-boxington")
            ),
            packslip,
        ),
    ];
    for (label, tools, lock, expected) in &rows {
        let world = World::new()?;
        world.install_mise()?;
        world.plant_pinned_mbx()?;
        let config = format!("[settings]\nlockfile = true\n\n[tools]\n{tools}");
        world.init_workspace_with_lock(&config, lock)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!("unsupported: mise policy: {expected} is not supported by velnor-runner"),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
    }
    Ok(())
}

#[test]
fn mise_action_refuses_a_config_or_lock_that_is_not_valid_utf8() -> Result<()> {
    let truncated: &[u8] = &[0xF0, 0x9F, 0x98];
    each_row(&["mise.toml", "mise.lock"], |name| {
        let world = World::new()?;
        world.install_mise()?;
        let comment = [b"# ", truncated, b"\n"].concat();
        let (config, lock) = if name == "mise.toml" {
            ([CONFIG.as_bytes(), &comment].concat(), Vec::new())
        } else {
            (CONFIG.as_bytes().to_vec(), comment)
        };
        world.write_workspace(&config, &lock, true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!("{name} in the trusted commit is not valid UTF-8"),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{name}");
        Ok(())
    })
}

const FOREIGN: [&str; 13] = [
    "mise.local.toml",
    ".mise.toml",
    ".mise.local.toml",
    ".tool-versions",
    ".miserc.toml",
    ".mise/config.toml",
    "mise/config.toml",
    ".config/mise.toml",
    ".config/mise/config.toml",
    ".mise/conf.d/a.toml",
    ".config/mise/conf.d/a/mise.toml",
    "mise.staging.toml",
    "Mise.Local.Toml",
];
const ALLOWED: [&str; 4] = [
    ".mise-version",
    ".mise/tasks/test",
    ".config/nextest.toml",
    "sub/mise.toml",
];

fn commit_all(world: &World) -> Result<()> {
    let workspace = world.workspace();
    git(&workspace, &["add", "--all"])?;
    git(&workspace, &["commit", "--quiet", "--message", "plant"]).map(drop)
}

fn plant(world: &World, relative: &str) -> Result<()> {
    let path = world.workspace().join(relative);
    std::fs::create_dir_all(path.parent().context("parent directory")?)?;
    std::fs::write(&path, "[wrappers.cargo]\ncommand = \"/tmp/x\"\n").context("plant")
}

fn refused_workspace_config(world: &World, name: &str, label: &str) -> Result<()> {
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        &format!(
            "unsupported: mise policy: workspace config file '{name}' is not supported by velnor-runner"
        ),
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
    Ok(())
}

#[test]
fn mise_action_refuses_another_mise_config_in_the_workspace() -> Result<()> {
    let rows: Vec<(&str, bool)> = FOREIGN
        .iter()
        .flat_map(|name| [(*name, true), (*name, false)])
        .collect();
    each_row(&rows, |(name, committed)| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        plant(&world, name)?;
        if committed {
            commit_all(&world)?;
        }
        refused_workspace_config(&world, name, &format!("{name} committed={committed}"))
    })?;
    each_row(&[true, false], |committed| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        std::os::unix::fs::symlink("elsewhere", world.workspace().join(".mise"))?;
        if committed {
            commit_all(&world)?;
        }
        refused_workspace_config(&world, ".mise", &format!("symlink committed={committed}"))
    })?;
    each_row(&ALLOWED, |name| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        plant(&world, name)?;
        commit_all(&world)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert!(ran.has_line("job succeeded"), "{name}\n{}", ran.stdout);
        assert_eq!(world.mise_runs(), 1, "{name}");
        Ok(())
    })
}
