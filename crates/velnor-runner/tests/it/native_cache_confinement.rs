// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::time::Instant;

use anyhow::Result;
use serde_json::{Value, json};

use super::exec_support::{Scratch, scrub_tool_cache};
use super::job_roots_support::Layout;
use super::native_cache_support::{Run, Store, command, patched, ran_of};

fn run_cache(
    work: Scratch,
    fixture: &str,
    store: &Store,
    edits: &[(&str, &str)],
    job_home: Option<&str>,
) -> Result<Run> {
    let job = patched(fixture, &work, edits)?;
    if let Some(home) = job_home {
        let mut value: Value = serde_json::from_str(&fs::read_to_string(&job)?)?;
        value["EnvironmentVariables"] = json!([{
            "type": 2,
            "map": [{"key": {"type": 0, "lit": "HOME"}, "value": {"type": 0, "lit": home}}],
        }]);
        fs::write(&job, serde_json::to_string(&value)?)?;
    }
    let tool = work.workspace().with_file_name("_tool");
    let mut command = command(&job, &work, store);
    scrub_tool_cache(&mut command);
    command.env("RUNNER_TOOL_CACHE", tool);
    let started = Instant::now();
    let output = command.output()?;
    Ok(Run {
        ran: ran_of(&output, started),
        work,
    })
}

const REFUSED: [(&str, &str, bool); 4] = [
    ("absolute", "{outside}", false),
    ("climb", "../outside", false),
    ("reentry", "missing/../../outside/../{workspace}/new", false),
    ("job home", "~/marker.txt", true),
];

#[test]
fn save_refuses_a_path_outside_the_job_roots() -> Result<()> {
    let mut problems = Vec::new();
    for (tag, path, job_home) in REFUSED {
        let store = Store::new()?;
        let work = Scratch::new()?;
        let layout = Layout::of(&work)?;
        let outside = Layout::text(&layout.outside);
        let declared = layout.expanded(path);
        let home = job_home.then_some(outside.as_str());
        let run = run_cache(work, "cache-save", &store, &[("path", &declared)], home)?;
        problems.extend(layout.refusal_problems(&run.ran, tag, &declared)?);
        if tag == "reentry" {
            problems.extend(Layout::reason_problems(
                &run.ran,
                tag,
                "outside the directories a job may use",
            ));
            problems.extend(layout.absent_problems(tag, "missing"));
        }
        if !store.entries()?.is_empty() {
            problems.push(format!("{tag}: the store holds an entry"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn restore_refuses_a_path_outside_the_job_roots_before_the_lookup() -> Result<()> {
    let mut problems = Vec::new();
    for (tag, path, job_home) in REFUSED {
        let store = Store::new()?;
        let work = Scratch::new()?;
        let layout = Layout::of(&work)?;
        let outside = Layout::text(&layout.outside);
        let declared = layout.expanded(path);
        let home = job_home.then_some(outside.as_str());
        let run = run_cache(
            work,
            "cache-restore-exact",
            &store,
            &[("path", &declared)],
            home,
        )?;
        problems.extend(layout.refusal_problems(&run.ran, tag, &declared)?);
        if tag == "reentry" {
            problems.extend(Layout::reason_problems(
                &run.ran,
                tag,
                "outside the directories a job may use",
            ));
            problems.extend(layout.absent_problems(tag, "missing"));
        }
        if run.ran.stdout.contains("Cache not found") || run.ran.stdout.contains("Cache restored") {
            problems.push(format!("{tag}: cache lookup ran despite refusal"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn save_and_restore_refuse_paths_through_links_and_dotdot_links_pointing_out() -> Result<()> {
    let cases = [
        ("below link", "exit-link/marker.txt"),
        ("dotdot link", "dotdot-link/outside/marker.txt"),
        ("dotdot after link", "out-link/../outside/marker.txt"),
        ("mixed lines", "ok.txt\nexit-link/marker.txt"),
    ];
    let mut problems = Vec::new();
    for (tag, declared) in cases {
        for fixture in ["cache-save", "cache-restore-exact"] {
            let store = Store::new()?;
            let work = Scratch::new()?;
            let layout = Layout::of(&work)?;
            fs::write(layout.workspace.join("ok.txt"), b"ok")?;
            fs::create_dir_all(layout.workspace.join("outside"))?;
            fs::write(layout.workspace.join("outside/marker.txt"), b"inside")?;
            layout.link_out("exit-link")?;
            symlink(&layout.outside, layout.workspace.join("out-link"))?;
            symlink("out-link/..", layout.workspace.join("dotdot-link"))?;
            let run = run_cache(
                work,
                fixture,
                &store,
                &[("path", declared), ("script", "true")],
                None,
            )?;
            let expected = declared.lines().last().unwrap_or(declared);
            problems.extend(layout.refusal_problems(
                &run.ran,
                &format!("{fixture}/{tag}"),
                expected,
            )?);
            if !store.entries()?.is_empty() {
                problems.push(format!("{fixture}/{tag}: the store holds an entry"));
            }
            if run.ran.stdout.contains("Cache not found")
                || run.ran.stdout.contains("Cache restored")
            {
                problems.push(format!("{fixture}/{tag}: cache lookup ran despite refusal"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn a_poisoned_entry_is_not_restored_through_a_link_that_points_out() -> Result<()> {
    let store = Store::new()?;
    let seeding = Scratch::new()?;
    Layout::of(&seeding)?;
    let edits = [
        ("path", "a/marker.txt"),
        ("script", "mkdir -p a && printf poison > a/marker.txt"),
    ];
    let saved = run_cache(seeding, "cache-save", &store, &edits, None)?;
    assert!(saved.succeeded(), "{}", saved.ran.stdout);
    assert_eq!(store.entries()?.len(), 1);
    let work = Scratch::new()?;
    let layout = Layout::of(&work)?;
    layout.link_out("a")?;
    let run = run_cache(
        work,
        "cache-restore-exact",
        &store,
        &[("path", "a/marker.txt")],
        None,
    )?;
    layout.assert_refused(&run.ran, "poisoned", "a/marker.txt")?;
    Ok(())
}

#[test]
fn the_temp_and_tool_cache_roots_save_and_restore() -> Result<()> {
    let store = Store::new()?;
    let work = Scratch::new()?;
    let layout = Layout::of(&work)?;
    for (dir, name) in [(&layout.temp, "t.txt"), (&layout.tool, "k.txt")] {
        fs::create_dir_all(dir.join("deps"))?;
        fs::write(dir.join("deps").join(name), name)?;
    }
    let paths = format!(
        "{}/deps\n{}/deps",
        Layout::text(&layout.temp),
        Layout::text(&layout.tool)
    );
    let edits = [("path", paths.as_str()), ("script", "true")];
    let saved = run_cache(work, "cache-save", &store, &edits, None)?;
    assert!(saved.succeeded(), "{}", saved.ran.stdout);
    fs::remove_dir_all(layout.temp.join("deps"))?;
    fs::remove_dir_all(layout.tool.join("deps"))?;
    let restored = run_cache(
        saved.work,
        "cache-restore-exact",
        &store,
        &[("path", &paths)],
        None,
    )?;
    assert!(restored.succeeded(), "{}", restored.ran.stdout);
    assert!(
        restored.ran.stdout.contains("hit=[true]"),
        "{}",
        restored.ran.stdout
    );
    assert_eq!(fs::read(layout.temp.join("deps/t.txt"))?, b"t.txt");
    assert_eq!(fs::read(layout.tool.join("deps/k.txt"))?, b"k.txt");
    Ok(())
}

#[test]
fn saving_the_workspace_directory_itself_stores_the_cache() -> Result<()> {
    let store = Store::new()?;
    let saved = run_cache(
        Scratch::new()?,
        "cache-save",
        &store,
        &[("path", ".")],
        None,
    )?;
    assert!(saved.succeeded(), "{}", saved.ran.stdout);
    fs::remove_dir_all(saved.workspace_file("data"))?;
    let restored = run_cache(
        saved.work,
        "cache-restore-exact",
        &store,
        &[("path", ".")],
        None,
    )?;
    assert!(restored.succeeded(), "{}", restored.ran.stdout);
    assert_eq!(fs::read(restored.workspace_file("data/a.txt"))?, b"hello");
    Ok(())
}
#[test]
fn nested_paths_under_a_real_root_refuse_a_link_out_before_lookup() -> Result<()> {
    let mut problems = Vec::new();
    for fixture in ["cache-save", "cache-restore-exact"] {
        let store = Store::new()?;
        let work = Scratch::new()?;
        let layout = Layout::of(&work)?;
        fs::create_dir_all(layout.workspace.join("data"))?;
        symlink(&layout.outside, layout.workspace.join("data/link"))?;
        let declared = "data\ndata/link/x";
        let run = run_cache(
            work,
            fixture,
            &store,
            &[("path", declared), ("script", "true")],
            None,
        )?;
        problems.extend(layout.refusal_problems(&run.ran, fixture, "data/link/x")?);
        if !store.entries()?.is_empty() {
            problems.push(format!("{fixture}: the store holds an entry"));
        }
        if run.ran.stdout.contains("Cache not found") || run.ran.stdout.contains("Cache restored") {
            problems.push(format!("{fixture}: cache lookup ran despite refusal"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}
