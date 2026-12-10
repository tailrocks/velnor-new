// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0


use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary_shapes_corpus::{
    BAD_HOLE_VALUES, Corpus, accepted, assert_every_mutant_is_rejected, corpus, family, rejected,
};

fn labelled(label: &str, step: Value) -> (String, Value) {
    (label.to_owned(), step)
}

fn templated_leaf(value: &Value) -> Value {
    match value {
        Value::String(text) => json!(crate::job_trust_boundary_shapes::template(text).unwrap_or_else(|| text.clone())),
        Value::Number(number) => json!(crate::job_trust_boundary_shapes::template(&number.to_string()).unwrap_or_default()),
        other => other.clone(),
    }
}

fn templated(step: &Value) -> Value {
    let mut shape = step.clone();
    for key in ["env", "with"] {
        if let Some(object) = shape[key].as_object_mut() {
            object.values_mut().for_each(|value| *value = templated_leaf(value));
        }
    }
    if !shape["if"].is_null() {
        shape["if"] = templated_leaf(&shape["if"]);
    }
    shape
}

fn changes_a_hole_only(original: &Value, mutant: &Value) -> bool {
    templated(original) == templated(mutant)
}

fn with_env(step: &Value, key: &str) -> Value {
    let mut changed = step.clone();
    if !changed["env"].is_object() {
        changed["env"] = json!({});
    }
    changed["env"][key] = json!("x");
    changed
}

fn with_field(step: &Value, key: &str, value: Value) -> Value {
    let mut changed = step.clone();
    changed[key] = value;
    changed
}

fn extras(corpus: &Corpus) -> Vec<(String, Value)> {
    let mut mutants = Vec::new();
    for step in &corpus.every {
        let name = family(step);
        let carried = |key: &str| corpus.families_with.contains(&(name.clone(), key.to_owned()));
        for key in ["GITHUB_OUTPUT", "FOO", "VELNOR_EXEC", "PATH", "BASH_ENV"] {
            mutants.push(labelled(&format!("{name} + env.{key}"), with_env(step, key)));
        }
        mutants.push(labelled(&format!("{name} + shell bash"), with_field(step, "shell", json!("bash"))));
        mutants.push(labelled(&format!("{name} + shell python"), with_field(step, "shell", json!("python {0}"))));
        mutants.push(labelled(&format!("{name} + unknown key"), with_field(step, "frobnicate", json!("y"))));
        mutants.push(labelled(&format!("{name} + if false"), with_field(step, "if", json!("false"))));
        if !carried("working-directory") {
            mutants.push(labelled(&format!("{name} + working-directory"), with_field(step, "working-directory", json!("subdirectory"))));
        }
        if !carried("continue-on-error") {
            mutants.push(labelled(&format!("{name} + continue-on-error"), with_field(step, "continue-on-error", json!(true))));
        }
        if !carried("timeout-minutes") {
            mutants.push(labelled(&format!("{name} + timeout-minutes"), with_field(step, "timeout-minutes", json!(1))));
        }
        let mut with = step["with"].clone();
        if !with.is_object() {
            with = json!({});
        }
        with["extra-input"] = json!("y");
        mutants.push(labelled(&format!("{name} + with.extra-input"), with_field(step, "with", with)));
    }
    mutants
}

fn changed_value(value: &Value) -> Option<Value> {
    match value {
        Value::String(text) => Some(json!(format!("{text}x"))),
        Value::Bool(flag) => Some(json!(!flag)),
        Value::Number(number) => Some(json!(number.as_i64().unwrap_or_default() + 1)),
        _ => None,
    }
}

fn value_changes(corpus: &Corpus) -> Vec<(String, Value)> {
    let mut mutants = Vec::new();
    for step in &corpus.every {
        let name = family(step);
        for (key, value) in step.as_object().into_iter().flatten() {
            if key == "name" || key == "id" {
                continue;
            }
            if let Some(object) = value.as_object() {
                for (inner, value) in object {
                    if let Some(changed) = changed_value(value) {
                        let mut mutant = step.clone();
                        mutant[key][inner] = changed;
                        if !changes_a_hole_only(step, &mutant) {
                            mutants.push(labelled(&format!("{name}: {key}.{inner}"), mutant));
                        }
                    }
                }
            } else if let Some(changed) = changed_value(value) {
                let mutant = with_field(step, key, changed);
                if !changes_a_hole_only(step, &mutant) {
                    mutants.push(labelled(&format!("{name}: {key}"), mutant));
                }
            }
        }
    }
    mutants
}

#[test]
fn every_plumbing_step_of_the_generated_workflows_is_accepted() -> TestResult {
    let corpus = corpus()?;
    assert!(corpus.plumbing.len() > 100, "the corpus is too small: {}", corpus.plumbing.len());
    let mut refused = Vec::new();
    for step in &corpus.plumbing {
        if !accepted(step)? {
            refused.push(step.to_string());
        }
    }
    assert!(refused.is_empty(), "plumbing steps the classifier calls repository code:\n{refused:#?}");
    Ok(())
}

#[test]
fn a_plumbing_step_with_an_added_key_is_reported() -> TestResult {
    assert_every_mutant_is_rejected("an added key", &extras(&corpus()?))
}

#[test]
fn a_plumbing_step_with_a_changed_value_is_reported() -> TestResult {
    assert_every_mutant_is_rejected("a changed value", &value_changes(&corpus()?))
}

#[test]
fn a_changed_character_in_if_is_reported() -> TestResult {
    let mut mutants = Vec::new();
    for step in corpus()?.every {
        let Some(condition) = step["if"].as_str() else { continue };
        let middle = condition.char_indices().nth(condition.chars().count() / 2).map_or(0, |(at, _)| at);
        let mut replaced = condition.to_owned();
        let width = replaced[middle..].chars().next().map_or(1, char::len_utf8);
        replaced.replace_range(middle..middle + width, if &condition[middle..middle + width] == "Z" { "Y" } else { "Z" });
        for (label, text) in [
            ("appended", format!("{condition}x")),
            ("prepended", format!("x{condition}")),
            ("middle character", replaced),
            ("false", "false".to_owned()),
            ("true", "true".to_owned()),
        ] {
            let mutant = with_field(&step, "if", json!(text));
            if !changes_a_hole_only(&step, &mutant) {
                mutants.push(labelled(&format!("{} if {label}", family(&step)), mutant));
            }
        }
    }
    assert_every_mutant_is_rejected("a changed if", &mutants)
}

#[derive(Clone, Copy)]
enum Hole {
    Identifier,
    Number,
}

fn hole_replaced(text: &str, hole: Hole, value: &str) -> Option<String> {
    let identifier = |character: char| character.is_ascii_alphanumeric() || matches!(character, '_' | '-');
    let (start, end) = match hole {
        Hole::Identifier => {
            let at = ["steps.", "needs.", "matrix."].iter().filter_map(|prefix| text.find(prefix).map(|at| at + prefix.len())).min()?;
            (at, at + text[at..].chars().take_while(|c| identifier(*c)).map(char::len_utf8).sum::<usize>())
        }
        Hole::Number => {
            let at = text.find(|c: char| c.is_ascii_digit())?;
            (at, at + text[at..].chars().take_while(char::is_ascii_digit).count())
        }
    };
    (end > start).then(|| format!("{}{value}{}", &text[..start], &text[end..]))
}

fn hole_mutants(steps: &[Value], values: &[&str]) -> Vec<(String, Value, Hole)> {
    let mut mutants = Vec::new();
    for step in steps {
        for hole in [Hole::Identifier, Hole::Number] {
            for key in ["env", "with"] {
                for (inner, value) in step[key].as_object().into_iter().flatten() {
                    let Some(text) = value.as_str() else { continue };
                    for bad in values {
                        if let Some(replaced) = hole_replaced(text, hole, bad) {
                            let mut mutant = step.clone();
                            mutant[key][inner] = json!(replaced);
                            mutants.push((format!("{} {key}.{inner}", family(step)), mutant, hole));
                        }
                    }
                }
            }
            if let Some(text) = step["if"].as_str() {
                for bad in values {
                    if let Some(replaced) = hole_replaced(text, hole, bad) {
                        mutants.push((format!("{} if", family(step)), with_field(step, "if", json!(replaced)), hole));
                    }
                }
            }
        }
    }
    mutants
}

#[test]
fn a_hole_accepts_only_its_own_characters() -> TestResult {
    let corpus = corpus()?;
    let mutants = hole_mutants(&corpus.every, &BAD_HOLE_VALUES);
    assert!(mutants.iter().any(|(_, _, hole)| matches!(hole, Hole::Identifier)));
    assert!(mutants.iter().any(|(_, _, hole)| matches!(hole, Hole::Number)));
    assert_every_mutant_is_rejected(
        "a hole filled with shell syntax",
        &mutants.into_iter().map(|(label, step, _)| (label, step)).collect::<Vec<_>>(),
    )?;
    let mut dynamic = Vec::new();
    for step in &corpus.every {
        let Some(run) = step["run"].as_str() else { continue };
        for marker in ["${TAG#", "${REF_NAME#", "/mbx-release-"] {
            let Some(at) = run.find(marker) else { continue };
            let from = at + marker.len();
            let to = from + run[from..].find(['}', '"']).unwrap_or(0);
            for bad in BAD_HOLE_VALUES {
                dynamic.push(labelled(&format!("{marker} {bad}"), with_field(step, "run", json!(format!("{}{bad}{}", &run[..from], &run[to..])))));
            }
        }
    }
    assert_every_mutant_is_rejected("a run hole filled with shell syntax", &dynamic)
}

#[test]
fn a_hole_accepts_another_value_of_its_own_kind() -> TestResult {
    let corpus = corpus()?;
    let mut checked = 0;
    for (value, wanted) in [("renamed_step-2", 0), ("7", 1)] {
        for (label, step, hole) in hole_mutants(&corpus.plumbing, &[value]) {
            if usize::from(matches!(hole, Hole::Identifier)) + wanted != 1 {
                continue;
            }
            if !accepted(&step)? {
                return Err(format!("{label}: {step} is not accepted").into());
            }
            checked += 1;
        }
    }
    assert!(checked > 100, "{checked}");
    Ok(())
}

fn pinned_uses(corpus: &Corpus) -> Vec<Value> {
    let mut seen = std::collections::BTreeSet::new();
    corpus
        .every
        .iter()
        .filter(|step| step["uses"].as_str().is_some_and(|uses| uses.contains('@')))
        .filter(|step| seen.insert(step["uses"].to_string()))
        .cloned()
        .collect()
}

#[test]
fn an_external_action_is_plumbing_only_as_an_exact_pinned_step() -> TestResult {
    let corpus = corpus()?;
    let mut mutants = Vec::new();
    for step in pinned_uses(&corpus) {
        let uses = step["uses"].as_str().unwrap_or_default();
        let (name, reference) = uses.split_once('@').ok_or("a pinned action")?;
        let mut other_sha = reference.to_owned();
        other_sha.pop();
        other_sha.push(if reference.ends_with('0') { '1' } else { '0' });
        for (label, text) in [
            ("another sha", format!("{name}@{other_sha}")),
            ("a tag", format!("{name}@v4")),
            ("main", format!("{name}@main")),
            ("another owner", format!("evil/{name}@{reference}")),
            ("no ref", name.to_owned()),
        ] {
            mutants.push(labelled(&format!("{uses}: {label}"), with_field(&step, "uses", json!(text))));
        }
        let mut with = step["with"].clone();
        if !with.is_object() {
            with = json!({});
        }
        with["extra-input"] = json!("y");
        mutants.push(labelled(&format!("{uses}: an extra with key"), with_field(&step, "with", with)));
    }
    mutants.push(labelled(
        "github-script with a script that builds",
        json!({"name": "s", "uses": "actions/github-script@3a2844b7e9c422d3c10d287c895573f7108da1b3",
            "with": {"script": "require('child_process').execSync('cargo build')"}}),
    ));
    mutants.push(labelled(
        "github-script at a branch",
        json!({"name": "s", "uses": "actions/github-script@main", "with": {"script": "console.log('js-pin-ok')"}}),
    ));
    assert_every_mutant_is_rejected("an external action", &mutants)
}

#[test]
fn a_docker_build_is_repository_code_whatever_its_context() -> TestResult {
    let pinned = "docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc";
    for context in [
        Some("."),
        Some("./app"),
        Some("https://example.com/archive.tar.gz"),
        Some("git@github.com:acme/app.git"),
        Some("https://github.com/acme/app.git#refs/heads/main"),
        Some("docker-image://alpine"),
        Some(""),
        None,
    ] {
        let mut step = json!({"name": "s", "uses": pinned, "with": {"push": false}});
        if let Some(context) = context {
            step["with"]["context"] = json!(context);
        }
        assert!(rejected(&step)?, "{context:?}");
    }
    Ok(())
}

#[test]
fn a_plumbing_command_with_anything_chained_to_it_is_reported() -> TestResult {
    let mut mutants = Vec::new();
    for step in corpus()?.every {
        let Some(run) = step["run"].as_str() else { continue };
        for (label, text) in [
            ("semicolon", format!("{run}; x")),
            ("newline", format!("{run}\nx")),
            ("and", format!("{run} && x")),
            ("pipe", format!("{run} | x")),
            ("leading space", format!(" {run}")),
            ("trailing newline", format!("{run}\n")),
            ("substitution", format!("{run} $(x)")),
        ] {
            mutants.push(labelled(&format!("{}: {label}", family(&step)), with_field(&step, "run", json!(text))));
        }
    }
    assert_every_mutant_is_rejected("a chained command", &mutants)
}
