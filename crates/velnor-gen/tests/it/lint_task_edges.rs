// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::GenerateError;
use velnor_rust::{DetectError, LintFault, Reason};

use crate::facts::{TestResult, path};
use crate::lint_task_view::{
    LINT_EDGE, edge_view, executable, fault_is, refusal, task_view, with_gen, with_mise,
};
use crate::pipeline::{pin_helper, workflow};

#[test]
fn a_lint_task_that_runs_a_file_is_refused() -> TestResult {
    let view = edge_view("file = \"scripts/link.sh\"\n")?;
    fault_is(&view, |f| {
        matches!(
            f,
            LintFault::TaskEdge {
                key: "file",
                target: None,
                ..
            }
        )
    })
}

#[test]
fn a_dependency_that_no_task_table_defines_is_refused() -> TestResult {
    for (key, body) in [
        ("depends", "run = \"true\"\ndepends = [\"gen\"]\n"),
        (
            "depends",
            "run = \"true\"\ndepends = [{ task = \"gen\" }]\n",
        ),
        ("depends_post", "run = \"true\"\ndepends_post = [\"gen\"]\n"),
        ("run", "run = { task = \"gen\" }\n"),
        ("run", "run = [{ task = \"gen\" }]\n"),
        ("run", "run = [\"true\", { tasks = [\"gen\"] }]\n"),
    ] {
        fault_is(&edge_view(body)?, |f| {
            matches!(f, LintFault::TaskEdge { key: found, target: Some(target), .. }
                if *found == key && target == "gen")
        })
        .map_err(|error| format!("{body}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_dependency_that_a_task_folder_file_also_provides_is_defined_twice() -> TestResult {
    let mut view = with_gen("run = \"true\"\ndepends = [\"gen\"]\n")?;
    workflow(&view)?;
    executable(&mut view, "mise-tasks/gen")?;
    fault_is(
        &view,
        |f| matches!(f, LintFault::TaskDefinedTwice { task, .. } if task == "gen"),
    )
}

#[test]
fn a_pattern_or_a_tag_in_a_dependency_is_refused() -> TestResult {
    for (key, body, target) in [
        (
            "depends",
            "run = \"true\"\ndepends = [\"gen:*\"]\n",
            "gen:*",
        ),
        (
            "depends",
            "run = \"true\"\ndepends = [\"gen:**\"]\n",
            "gen:**",
        ),
        ("depends", "run = \"true\"\ndepends = [\"a*b*\"]\n", "a*b*"),
        ("depends", "run = \"true\"\ndepends = [\"gen?\"]\n", "gen?"),
        (
            "depends",
            "run = \"true\"\ndepends = [\"g[ab]\"]\n",
            "g[ab]",
        ),
        (
            "depends",
            "run = \"true\"\ndepends = [\"{a,b}\"]\n",
            "{a,b}",
        ),
        (
            "depends_post",
            "run = \"true\"\ndepends_post = [\"gen*\"]\n",
            "gen*",
        ),
        ("run", "run = { task = \"gen*\" }\n", "gen*"),
        (
            "depends",
            "run = \"true\"\ndepends = [{ tag = \"lint\" }]\n",
            "{ tag }",
        ),
        (
            "depends_post",
            "run = \"true\"\ndepends_post = { tag = \"lint\" }\n",
            "{ tag }",
        ),
    ] {
        fault_is(&with_gen(body)?, |f| {
            matches!(f, LintFault::TaskPattern { key: found, target: found_target, .. }
                if *found == key && found_target == target)
        })
        .map_err(|error| format!("{body}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_lint_task_may_depend_on_declared_tasks_and_cycles_end() -> TestResult {
    for body in [
        "run = \"true\"\ndepends = [\"gen\"]\n",
        "run = \"true\"\ndepends = \"gen --flag\"\n",
        "run = \"true\"\ndepends_post = [\"gen\"]\n",
        "run = { task = \"gen\" }\n",
        "run = [\"true\", { tasks = [\"gen\"] }]\n",
        "run = \"true\"\nwait_for = [\"unknown\"]\n",
    ] {
        let mut view = edge_view(body)?;
        let file = path("mise.toml")?;
        let mut text = String::from_utf8(view.files[&file].clone())?;
        text.push_str("\n[tasks.gen]\nrun = \"true\"\ndepends = [\"edge\"]\n");
        view.files.insert(file, text.into_bytes());
        workflow(&view).map_err(|error| format!("{body}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_self_contained_lint_task_is_still_accepted() -> TestResult {
    for body in ["run = \"true\"\n", "run = [\"true\", \"echo done\"]\n"] {
        workflow(&edge_view(body)?)?;
    }
    Ok(())
}

#[test]
fn an_edge_in_any_config_file_refuses_the_task_whichever_config_defines_it_last() -> TestResult {
    let plain = "[tasks.edge]\nrun = \"true\"\n";
    let edged = "[tasks.edge]\nrun = \"true\"\ndepends = [\"gen\"]\n";
    for (first, second) in [(edged, plain), (plain, edged)] {
        let mut view = with_mise(LINT_EDGE, &format!("\n{first}"))?;
        view.files
            .insert(path(".mise.toml")?, second.as_bytes().to_vec());
        fault_is(&view, |f| {
            matches!(f, LintFault::TaskEdge { key: "depends", .. })
        })?;
    }
    Ok(())
}

#[test]
fn task_config_in_a_mise_config_is_refused_so_no_extra_task_folder_is_read() -> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = 'check'\n";
    for extra in [
        "\n[task_config]\nincludes = [\"more-tasks\"]\n",
        "\n[task_config]\ndir = \"x\"\n",
    ] {
        let error = refusal(&with_mise(config, extra)?)?;
        assert!(
            matches!(
                error,
                GenerateError::Detect(DetectError::Invalid {
                    reason: Reason::MiseOverridesFlags(ref key),
                    ..
                }) if key == "task_config"
            ),
            "{error:?}"
        );
    }
    Ok(())
}

#[test]
fn a_file_task_needs_a_helper_that_reads_it_as_a_lint_input() -> TestResult {
    for (version, accepted) in [("0.1.129", false), ("0.1.130", true), ("0.1.131", true)] {
        let mut view = task_view("./scripts/lint.ts", &[("scripts/lint.ts", true)])?;
        pin_helper(&mut view, version)?;
        if accepted {
            workflow(&view).map_err(|error| format!("{version}: {error}"))?;
        } else {
            assert!(
                matches!(refusal(&view)?, GenerateError::FileTaskHelperTooOld(_)),
                "{version}"
            );
        }
    }
    let mut named = task_view("check", &[])?;
    pin_helper(&mut named, "0.1.129")?;
    workflow(&named)?;
    Ok(())
}

#[test]
fn a_task_that_extends_a_template_is_refused_whatever_the_template_carries() -> TestResult {
    let carrying_tools =
        "extends = \"base\"\nrun = \"true\"\n\n[task_templates.base]\ntools = { jq = \"1.8.1\" }\n";
    let carrying_depends =
        "extends = \"base\"\nrun = \"true\"\n\n[task_templates.base]\ndepends = [\"gen\"]\n";
    for body in [carrying_tools, carrying_depends] {
        let view = with_gen(body)?;
        fault_is(
            &view,
            |f| matches!(f, LintFault::TaskExtends(task) if task == "edge"),
        )?;
    }
    let reached =
        "run = \"true\"\ndepends = [\"gen\"]\n\n[tasks.gen]\nextends = \"base\"\nrun = \"true\"\n";
    fault_is(
        &edge_view(reached)?,
        |f| matches!(f, LintFault::TaskExtends(task) if task == "edge"),
    )?;
    workflow(&edge_view("run = \"true\"\n")?)?;
    Ok(())
}
