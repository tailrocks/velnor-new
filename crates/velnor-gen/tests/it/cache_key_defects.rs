// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    BaseScope, CacheKey, CacheRoot, Host, JobId, RepoPath, RepoView, SourcesRegistry, ToolsAnchor,
    ToolsTree,
};
use velnor_render::render_key;

use crate::facts::TestResult;
use crate::pipeline::{view, workflow};

pub(crate) fn with_config(view: &mut RepoView, path: &str, text: &str) -> TestResult {
    let path = RepoPath::new(path)?;
    view.tracked_paths.insert(path.clone());
    view.files.insert(path, text.as_bytes().to_vec());
    Ok(())
}

fn target_cache_paths(text: &str) -> Result<Vec<Vec<String>>, Box<dyn std::error::Error>> {
    let workflow: serde_json::Value = serde_saphyr::from_str(text)?;
    let jobs = workflow["jobs"].as_object().ok_or("jobs")?;
    let mut paths = Vec::new();
    for job in jobs.values() {
        for step in job["steps"].as_array().ok_or("steps")? {
            if matches!(
                step["name"].as_str(),
                Some("Restore the target cache" | "Save the target cache")
            ) {
                let path = step["with"]["path"].as_str().ok_or("cache path")?;
                paths.push(path.lines().map(str::to_owned).collect());
            }
        }
    }
    if paths.is_empty() {
        return Err("no target cache paths".into());
    }
    Ok(paths)
}

#[test]
fn a_root_path_with_glob_characters_is_read_literally_by_hash_files() -> TestResult {
    for (manifest, literal) in [
        ("a*b/Cargo.toml", "a[*]b/Cargo.lock"),
        ("a?b/Cargo.toml", "a[?]b/Cargo.lock"),
        ("a[b]/Cargo.toml", "a[[]b]/Cargo.lock"),
        ("!x/Cargo.toml", "./!x/Cargo.lock"),
        ("#h/Cargo.toml", "./#h/Cargo.lock"),
        ("plain/Cargo.toml", "plain/Cargo.lock"),
    ] {
        let hash = crate::shared_sources::locks_hash(&[manifest])?;
        assert_eq!(hash, format!("${{{{ hashFiles('{literal}') }}}}"));
    }
    Ok(())
}

#[test]
fn a_rendered_key_over_512_utf16_units_fails_generation() -> TestResult {
    let long = |letters: usize| format!("{}/Cargo.toml", "d".repeat(letters));
    workflow(&view(&[&long(300)], None)?)?;
    let error = workflow(&view(&[&long(360)], None)?)
        .err()
        .map_or_default(|error| error.to_string());
    assert!(error.contains("512"), "{error}");
    assert!(error.contains("rust"), "{error}");
    Ok(())
}

#[test]
fn no_key_family_carries_the_run_attempt() -> TestResult {
    let root = CacheRoot::new(&RepoPath::new("Cargo.toml")?, RepoPath::new("target")?);
    for key in [
        CacheKey::Tools {
            host: Host,
            anchor: ToolsAnchor::Unanchored,
            tree: ToolsTree::Standard,
        },
        CacheKey::Sources {
            host: Host,
            lane: root.clone(),
            scope: BaseScope::Shared,
            registry: SourcesRegistry::Primary,
        },
        CacheKey::Target {
            job: JobId::new("rust")?,
            root: root.clone(),
            host: Host,
            scope: BaseScope::Shared,
        },
        CacheKey::Delta {
            job: JobId::new("rust")?,
            root,
            host: Host,
        },
    ] {
        let rendered = render_key(&key);
        for line in std::iter::once(&rendered.key).chain(&rendered.restore_keys) {
            assert!(!line.contains("run_attempt"), "{line}");
        }
    }
    Ok(())
}

#[test]
fn the_target_cache_path_follows_build_target_dir() -> TestResult {
    let mut one = view(&["Cargo.toml"], None)?;
    with_config(
        &mut one,
        ".cargo/config.toml",
        "[build]\ntarget-dir = \"out\"\n",
    )?;
    let text = workflow(&one)?;
    assert!(
        target_cache_paths(&text)?
            .iter()
            .all(|paths| { paths == &["out"] })
    );

    let mut nested = view(&["Cargo.toml", "lab/Cargo.toml", "tools/Cargo.toml"], None)?;
    with_config(
        &mut nested,
        ".cargo/config.toml",
        "[build]\ntarget-dir = \"shared\"\n",
    )?;
    with_config(
        &mut nested,
        "lab/.cargo/config.toml",
        "[build]\ntarget-dir = \"../out/lab\"\n",
    )?;
    with_config(
        &mut nested,
        "tools/.cargo/config",
        "[build]\ntarget-dir = \"build\"\n",
    )?;
    with_config(
        &mut nested,
        "tools/.cargo/config.toml",
        "[build]\ntarget-dir = \"ignored\"\n",
    )?;
    let text = workflow(&nested)?;
    let paths = target_cache_paths(&text)?;
    assert!(paths.contains(&vec!["shared".to_owned()]));
    assert!(paths.contains(&vec!["out/lab".to_owned()]));
    assert!(paths.contains(&vec!["tools/build".to_owned()]));
    assert!(!paths.contains(&vec!["lab/target".to_owned()]));

    let plain = workflow(&view(&["lab/Cargo.toml"], None)?)?;
    assert!(
        target_cache_paths(&plain)?
            .iter()
            .all(|paths| paths == &["lab/target"])
    );

    let root_default = workflow(&view(&["Cargo.toml"], None)?)?;
    assert!(
        target_cache_paths(&root_default)?
            .iter()
            .all(|paths| paths == &["target"])
    );
    Ok(())
}

#[test]
fn a_target_dir_outside_the_repository_fails_generation() -> TestResult {
    for value in [
        "\"/tmp/x\"",
        "\"../../x\"",
        "\".\"",
        "\"../lab\"",
        "{ path = \"x\" }",
    ] {
        let mut one = view(&["lab/Cargo.toml"], None)?;
        with_config(
            &mut one,
            "lab/.cargo/config.toml",
            &format!("[build]\ntarget-dir = {value}\n"),
        )?;
        let error = workflow(&one)
            .err()
            .map_or_default(|error| error.to_string());
        assert!(
            error.contains("lab/.cargo/config.toml") && error.contains("target-dir"),
            "{value}: {error}"
        );
    }
    Ok(())
}

fn target_key(manifest: &str) -> Result<String, Box<dyn std::error::Error>> {
    Ok(render_key(&CacheKey::Target {
        job: JobId::new("rust")?,
        root: CacheRoot::new(&RepoPath::new(manifest)?, RepoPath::new("target")?),
        host: Host,
        scope: BaseScope::Shared,
    })
    .key)
}

#[test]
fn brace_paths_are_encoded_outside_hash_files_literals() -> TestResult {
    for (manifest, encoded) in [
        ("a{b/Cargo.toml", "fromJSON('\"\\u007b\"')"),
        ("a}b/Cargo.toml", "fromJSON('\"\\u007d\"')"),
    ] {
        let key = target_key(manifest)?;
        assert!(key.contains("hashFiles(format("), "{key}");
        assert!(key.contains(encoded), "{key}");
        assert!(!key.contains("hashFiles('a{"), "{key}");
        assert!(!key.contains("hashFiles('a}"), "{key}");
    }
    Ok(())
}
