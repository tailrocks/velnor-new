// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::prepared;
use crate::mise_job_home::{double_bytes, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{VERSION, World, job_fixture};

type SwitchRow = (
    &'static str,
    &'static [(&'static str, &'static str)],
    bool,
    bool,
    bool,
);
use crate::native_mise_admission::assert_refused;

#[test]
fn mise_action_rejects_inputs_it_does_not_implement() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    for (name, value) in [("working_directory", "sub"), ("mise_toml", "[tools]")] {
        let job = world.with_input(&job_fixture("mise_action_ok"), name, value)?;
        let ran = world.run(&job, &[])?;
        assert_refused(
            &ran,
            &format!(
                "unsupported: jdx/mise-action input '{name}' is not supported by velnor-runner"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{name}");
    }
    Ok(())
}

#[test]
fn mise_action_treats_an_empty_unsupported_input_as_unset() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let mut job = job_fixture("mise_action_ok");
    for name in [
        "working_directory",
        "mise_toml",
        "log_level",
        "cache_save",
        "cache_save_post",
    ] {
        job = world.with_input(&job, name, "")?;
    }
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_runs(), 1);
    Ok(())
}

#[test]
fn mise_action_fails_an_empty_boolean_input_as_upstream_does() -> Result<()> {
    for name in [
        "install",
        "env",
        "reshim",
        "experimental",
        "add_shims_to_path",
        "Install",
    ] {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        let job = world.with_input(&job_fixture("mise_action_ok"), name, "")?;
        let ran = world.run(&job, &[])?;
        assert!(ran.has_line("job failed"), "{name}\n{}", ran.stdout);
        assert!(
            ran.stdout.contains(&format!(
                "Input does not meet YAML 1.2 \"Core Schema\" specification: {}",
                name.to_ascii_lowercase()
            )),
            "{name}\n{}",
            ran.stdout
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{name}");
    }
    Ok(())
}

#[test]
fn mise_action_matches_input_names_case_insensitively() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let without = world.without_input(&job_fixture("mise_action_ok"), "cache")?;
    let job = world.with_input(&without, "Cache", "false")?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_rejects_a_version_that_is_not_exact() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    for version in ["latest", "2026.11", "../../2026.11.10", "2026.13.1"] {
        let job = world.with_input(&job_fixture("mise_action_ok"), "version", version)?;
        let ran = world.run(&job, &[])?;
        assert_refused(
            &ran,
            &format!("unsupported: mise version '{version}' is not an exact YYYY.M.D version"),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{version}");
    }
    Ok(())
}

#[test]
fn mise_action_refuses_a_mise_version_other_than_the_pinned_one() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    for version in ["2026.11.14", "2026.11.9", "2026.12.1"] {
        let job = world.with_input(&job_fixture("mise_action_ok"), "version", version)?;
        let ran = world.run(&job, &[])?;
        assert_refused(
            &ran,
            &format!(
                "unsupported: mise {version} is not the mise version {VERSION} pinned in .velnor/version-policy.toml"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{version}");
    }
    Ok(())
}

#[test]
fn mise_action_rejects_cache_true() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let ran = world.run(&job_fixture("mise_action_cache_true"), &[])?;
    assert_refused(
        &ran,
        "unsupported: jdx/mise-action input 'cache' must be false",
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_requires_cache_to_be_explicitly_false() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let omitted = world.without_input(&job_fixture("mise_action_ok"), "cache")?;
    let ran = world.run(&omitted, &[])?;
    assert_refused(
        &ran,
        "unsupported: jdx/mise-action input 'cache' must be false",
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_accepts_every_false_spelling_of_cache() -> Result<()> {
    for spelling in ["false", "False", "FALSE"] {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace(true)?;
        let job = world.with_input(&job_fixture("mise_action_ok"), "cache", spelling)?;
        let ran = world.run(&job, &[])?;
        assert!(ran.has_line("job succeeded"), "{spelling}\n{}", ran.stdout);
    }
    Ok(())
}

#[test]
fn mise_action_publishes_cache_hit_false_when_the_install_fails() -> Result<()> {
    let world = unfilled()?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "echo \"hit=${{ steps.mise.outputs.cache-hit }}\"",
    )?;
    let job = world.with_final_condition(&job, "always()")?;
    world.configure_job_double(&[("INSTALL_EXIT", "1")])?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let ran = world.run_downloading(&job, &server)?;
    assert!(ran.has_line("step 1 failed"), "{}", ran.stdout);
    assert!(ran.has_line("hit=false"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_accepts_cache_save_values_in_the_read_only_store() -> Result<()> {
    for value in ["true", "false"] {
        let world = prepared()?;
        let job = world.with_input(&job_fixture("mise_action_ok"), "cache_save", value)?;
        let job = world.with_final_script(&job, "echo cache-save-ok")?;
        let ran = world.run(&job, &[])?;
        assert!(
            ran.has_line("job succeeded") && ran.has_line("cache-save-ok"),
            "{value}\n{}",
            ran.stdout
        );
    }
    Ok(())
}

#[test]
fn mise_action_honors_the_switch_inputs() -> Result<()> {
    let world = prepared()?;
    let mut job = job_fixture("mise_action_ok");
    for (name, value) in [
        ("add_shims_to_path", "false"),
        ("export_path", "false"),
        ("env", "false"),
    ] {
        job = world.with_input(&job, name, value)?;
    }
    let job = world.with_final_script(
        &job,
        "echo \"foo=${FOO-unset}\"; echo \"data=$MISE_DATA_DIR\"; echo \"path=$PATH\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(ran.has_line("foo=unset"), "{}", ran.stdout);
    let data = format!("data={}", world.data_dir().display());
    assert!(ran.has_line(&data), "{data}\n{}", ran.stdout);
    let path = ran
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("path="))
        .unwrap_or_default();
    assert!(!path.contains("mise-shims"), "{path}");
    assert!(
        !path.contains(&world.binary_dir().to_string_lossy().into_owned()),
        "{path}"
    );
    assert_eq!(world.mise_calls(), vec!["argv=config ls --json"]);
    Ok(())
}

#[test]
fn mise_action_can_skip_the_install_step() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let job = world.with_input(&job_fixture("mise_action_ok"), "install", "false")?;
    let job = world.with_final_script(&job, "echo ok")?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let ran = world.run_downloading(&job, &server)?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(world.mise_installs().is_empty(), "{:?}", world.mise_calls());
    assert!(
        world
            .mise_calls()
            .iter()
            .any(|call| call == "argv=config ls --json"),
        "{:?}",
        world.mise_calls()
    );
    Ok(())
}

#[test]
fn mise_action_applies_env_export_path_and_shims_switches_independently() -> Result<()> {
    let rows: [SwitchRow; 4] = [
        ("default", &[], true, true, true),
        ("env off", &[("env", "false")], false, true, true),
        (
            "export_path off",
            &[("export_path", "false")],
            true,
            false,
            false,
        ),
        (
            "shims off",
            &[("add_shims_to_path", "false")],
            true,
            true,
            false,
        ),
    ];
    for (label, inputs, expect_env, expect_path, expect_shims) in rows {
        let world = prepared()?;
        world.configure_double(&[
            ("EXTRA_ENV_NAME", "RUSTUP_TOOLCHAIN"),
            ("EXTRA_ENV_VALUE", "stable"),
        ])?;
        let mut job = job_fixture("mise_action_ok");
        for (name, value) in inputs {
            job = world.with_input(&job, name, value)?;
        }
        let job = world.with_final_script(
            &job,
            "echo \"rustup=${RUSTUP_TOOLCHAIN-unset}\"; echo \"path=$PATH\"",
        )?;
        let ran = world.run(&job, &[])?;
        assert!(ran.has_line("job succeeded"), "{label}\n{}", ran.stdout);
        let field = |name: &str| {
            ran.stdout
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{name}=")))
                .unwrap_or_default()
                .to_owned()
        };
        let rustup = field("rustup");
        assert_eq!(rustup != "unset", expect_env, "{label}\n{}", ran.stdout);
        let path = field("path");
        let bin = world.binary_dir().to_string_lossy().into_owned();
        assert_eq!(path.contains(&bin), expect_path, "{label}: {path}");
        assert_eq!(path.contains("mise-shims"), expect_shims, "{label}: {path}");
    }
    Ok(())
}

#[test]
fn mise_action_rejects_invalid_boolean_switch_values() -> Result<()> {
    let rows = [
        ("env", "yes"),
        ("export_path", "1"),
        ("add_shims_to_path", "maybe"),
        ("cache_save", "maybe"),
        ("install", "2"),
    ];
    for (name, value) in rows {
        let world = prepared()?;
        let job = world.with_input(&job_fixture("mise_action_ok"), name, value)?;
        let ran = world.run(&job, &[])?;
        let expected =
            format!("jdx/mise-action input '{name}' must be true or false, got '{value}'");
        assert!(
            ran.stdout.contains(&expected) && ran.has_line("job failed"),
            "{name}\n{}",
            ran.stdout
        );
        assert!(
            world.mise_calls().is_empty(),
            "{name}: {:?}",
            world.mise_calls()
        );
    }
    Ok(())
}
