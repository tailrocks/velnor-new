// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_double::{each_row, prepared};
use crate::mise_world::{World, job_fixture};

const DROPPED: [&str; 4] = [
    "MISE_TRUSTED_CONFIG_PATHS",
    "MISE_YES",
    "MISE_CACHE_DIR",
    "MISE_SHIMS_DIR",
];

fn script() -> String {
    let mut lines = vec!["echo \"kept_data=${MISE_DATA_DIR:-unset}\"".to_owned()];
    lines.push("echo \"kept_auto=${MISE_AUTO_INSTALL:-unset}\"".to_owned());
    for name in DROPPED {
        lines.push(format!("echo \"dropped_{name}=${{{name}:-unset}}\""));
    }
    lines.join("\n")
}

fn later_step(world: &World, job_env: &[(&str, &str)], process_env: &[(&str, &str)]) -> Result<()> {
    let mut job = world.with_final_script(&job_fixture("mise_action_ok"), &script())?;
    if !job_env.is_empty() {
        job = world.with_job_env(&job, job_env)?;
    }
    let ran = world.run(&job, process_env)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    let data = format!("kept_data={}", world.data_dir().display());
    ensure!(ran.has_line(&data), "{data}\n{}", ran.stdout);
    ensure!(ran.has_line("kept_auto=false"), "{}", ran.stdout);
    for name in DROPPED {
        let expected = format!("dropped_{name}=unset");
        ensure!(ran.has_line(&expected), "{expected}\n{}", ran.stdout);
    }
    Ok(())
}

#[test]
fn mise_action_exports_no_trust_or_settings_name_beyond_the_kept_four() -> Result<()> {
    later_step(&prepared()?, &[], &[])
}

#[test]
fn mise_action_exports_none_of_the_dropped_names_whatever_the_process_sets() -> Result<()> {
    let rows: [&[(&str, &str)]; 3] = [
        &[("MISE_YES", "0"), ("MISE_TRUSTED_CONFIG_PATHS", "/process")],
        &[("MISE_CACHE_DIR", "/process-cache")],
        &[("MISE_SHIMS_DIR", "/process-shims")],
    ];
    each_row(&rows, |process_env| {
        later_step(&prepared()?, &[], process_env)
    })
}

#[test]
fn mise_action_exports_none_of_the_dropped_names_for_an_empty_job_value() -> Result<()> {
    let empty: Vec<(&str, &str)> = DROPPED.iter().map(|name| (*name, "")).collect();
    later_step(&prepared()?, &empty, &[])
}
