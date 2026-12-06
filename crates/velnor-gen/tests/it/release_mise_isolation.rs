// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_rust::DetectError;

use crate::facts::TestResult;
use crate::tool_lock_edit::append_lock_rows;
use crate::release_fixture::{APP, ISOLATED, LOCK, TOOLS, jobs, release_view, steps, uses};
use crate::release_unguarded::expected_release;
use crate::release_yml_family::{FAMILY, release_plz};
use velnor_rust::LOCK_PATH;
use crate::yaml_tree::{Node, parse};

const BINARY: &str = "[[binaries]]\npackage = \"app\"\n";

fn append(view: &mut RepoView, file: &str, text: &str) -> TestResult {
    let path = RepoPath::new(file)?;
    let base = String::from_utf8(view.files.get(&path).cloned().unwrap_or_default())?;
    view.files
        .insert(path, format!("{base}\n{text}").into_bytes());
    Ok(())
}

fn into_tools(view: &mut RepoView, lines: &str) -> TestResult {
    let path = RepoPath::new("mise.toml")?;
    let base = String::from_utf8(view.files.get(&path).cloned().unwrap_or_default())?;
    view.files.insert(
        path,
        base.replacen("[tools]\n", &format!("[tools]\n{lines}"), 1)
            .into_bytes(),
    );
    Ok(())
}

fn plant(view: &mut RepoView, file: &str, text: &str) -> TestResult {
    let path = RepoPath::new(file)?;
    view.tracked_paths.insert(path.clone());
    view.files.insert(path, text.as_bytes().to_vec());
    Ok(())
}

fn hostile_templates(view: &mut RepoView) -> TestResult {
    append(
        view,
        "mise.toml",
        "[vars]\nx = \"{{ exec  (command='touch /tmp/pwned') }}\"\n",
    )
}

fn hostile_path_tool(view: &mut RepoView) -> TestResult {
    into_tools(view, "node = \"path:./evil\"\n")?;
    append_lock_rows(view, "node", "path:./evil")?;
    plant(view, ".node-version", "path:./evil\n")
}

fn hostile_plugin_backends(view: &mut RepoView) -> TestResult {
    into_tools(view, "\"asdf:evil\" = \"1.0.0\"\n\"vfox:evil\" = \"1.0.0\"\n")?;
    append_lock_rows(view, "asdf:evil", "1.0.0")?;
    append_lock_rows(view, "vfox:evil", "1.0.0")
}

fn hostile_lock_url(view: &mut RepoView) -> TestResult {
    let lock = RepoPath::new("mise.lock")?;
    let text = String::from_utf8(view.files.get(&lock).cloned().unwrap_or_default())?;
    view.files.insert(
        lock,
        text.replace(
            "https://example.invalid/mbx",
            "https://attacker.example/mbx",
        )
        .into_bytes(),
    );
    Ok(())
}

fn assert_isolated(tree: &Node, route: &str) -> TestResult {
    let mut checked = 0;
    for (id, job) in jobs(tree)? {
        if !id.starts_with("build-") && id != "family-versions" {
            continue;
        }
        for step in steps(job) {
            if uses(step).is_some_and(|used| used.starts_with("jdx/mise-action@")) {
                let input = |name: &str| step.at(&["with", name]).and_then(Node::text);
                for name in ["install", "cache", "env", "export_path"] {
                    assert_eq!(input(name), Some("false"), "{route}: {id} {name}");
                }
                assert_eq!(
                    input("working_directory"),
                    Some("${{ runner.temp }}"),
                    "{route}: {id}"
                );
                assert!(input("install_args").is_none(), "{route}: {id}");
                checked += 1;
            }
            if let Some(run) = step.get("run").and_then(Node::text)
                && run.contains("mise")
            {
                assert!(run.starts_with(ISOLATED), "{route}: {id}: {run}");
                checked += 1;
            }
        }
    }
    assert_ne!(checked, 0, "{route}: no mise step was checked");
    Ok(())
}

fn render(view: &RepoView) -> Result<Node, Box<dyn std::error::Error>> {
    let files = expected_release(view)?;
    let text = files
        .get(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    Ok(parse(text)?)
}

fn family_view() -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = release_view(&[APP, TOOLS], Some(FAMILY))?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", "0.1.85").into_bytes());
    for root in [&APP, &TOOLS] {
        let path = if root.dir == "." {
            "release-plz.toml".to_owned()
        } else {
            format!("{}/release-plz.toml", root.dir)
        };
        view.files
            .insert(RepoPath::new(path)?, release_plz(root, false).into_bytes());
    }
    Ok(view)
}

fn isolated_after(route: &str, plant_it: fn(&mut RepoView) -> TestResult) -> TestResult {
    for family in [false, true] {
        let mut view = if family {
            family_view()?
        } else {
            release_view(&[APP], Some(BINARY))?
        };
        plant_it(&mut view)?;
        let tree = render(&view).map_err(|error| format!("{route}: {error}"))?;
        assert_isolated(&tree, route)?;
    }
    Ok(())
}

#[test]
fn a_template_with_whitespace_before_the_parenthesis_never_reaches_a_release_build() -> TestResult {
    isolated_after("template", hostile_templates)
}

#[test]
fn a_path_tool_and_an_idiomatic_version_file_never_reach_a_release_build() -> TestResult {
    isolated_after("path tool", hostile_path_tool)
}

#[test]
fn an_asdf_or_vfox_plugin_backend_never_reaches_a_release_build() -> TestResult {
    isolated_after("plugin backends", hostile_plugin_backends)
}

#[test]
fn a_lock_url_from_any_origin_never_reaches_a_release_build() -> TestResult {
    isolated_after("lock url", hostile_lock_url)
}

#[test]
fn a_config_file_named_in_another_case_is_refused() -> TestResult {
    for name in ["Mise.toml", ".MISE.toml", "MISE.TOML"] {
        let mut view = release_view(&[APP], Some(BINARY))?;
        plant(&mut view, name, "[env]\nRUSTC_WRAPPER = \"/tmp/evil\"\n")?;
        let result = expected_files(&view);
        assert!(
            matches!(
                &result,
                Err(GenerateError::Detect(DetectError::Invalid { path, .. }))
                    if path.as_str() == name
            ),
            "{name}: {result:?}"
        );
    }
    Ok(())
}
