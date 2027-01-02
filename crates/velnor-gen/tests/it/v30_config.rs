// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MbxMode, MbxRemote, RepoPath, RepoView};
use velnor_rust::detect;

use crate::facts::TestResult;
use crate::pipeline::{view, workflow};
use crate::yaml_tree::document;

fn config(text: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    view(&["Cargo.toml"], Some(text.as_bytes()))
}

fn refusal(text: &str) -> Result<String, Box<dyn std::error::Error>> {
    let repo = config(text)?;
    match detect(&repo) {
        Ok(_) => Err(format!("config accepted: {text}").into()),
        Err(error) => Ok(error.to_string()),
    }
}

#[test]
fn bun_defaults_are_the_v30_soundness_values() -> TestResult {
    let repo = config("")?;
    let facts = detect(&repo)?;
    assert!(!facts.config.bun.tsrs_fast);
    assert_eq!(facts.config.bun.oxlint_threads, 4);
    assert_eq!(facts.config.bun.test_parallel, 4);
    assert!(facts.config.bun.playwright_cache);
    assert_eq!(facts.config.bun.playwright_shards, 0);
    assert_eq!(facts.config.bun.ci_env(), vec![
        ("TSRS_FAST", "0".to_owned()),
        ("OXLINT_THREADS", "4".to_owned()),
        ("RAYON_NUM_THREADS", "4".to_owned()),
    ]);
    Ok(())
}

#[test]
fn bun_table_overrides_and_refuses_unsound_values() -> TestResult {
    let repo = config(
        "[bun]\ntsrs_fast = false\noxlint_threads = 6\nformatter = \"oxfmt\"\ntest_parallel = 2\nplaywright_cache = false\nplaywright_shards = 4\n",
    )?;
    let facts = detect(&repo)?;
    assert_eq!(facts.config.bun.oxlint_threads, 6);
    assert_eq!(facts.config.bun.test_parallel, 2);
    assert!(!facts.config.bun.playwright_cache);
    assert_eq!(facts.config.bun.playwright_shards, 4);

    assert!(refusal("[bun]\ntsrs_fast = true\n")?.contains("TSRS_FAST=1"));
    assert!(refusal("[bun]\nformatter = \"prettier\"\n")?.contains("prettier"));
    assert!(refusal("[bun]\noxlint_threads = 0\n")?.contains("oxlint_threads"));
    assert!(refusal("[bun]\nplaywright_shards = 99\n")?.contains("playwright_shards"));
    Ok(())
}

#[test]
fn declarative_linker_mbx_gitleaks_and_cancel_fields_parse_with_smart_defaults() -> TestResult {
    let defaults = detect(&config("")?)?;
    assert!(defaults.config.linker.is_none());
    assert!(defaults.config.concurrency_cancel_pr);
    assert_eq!(defaults.config.gitleaks.as_str(), "strict");

    let repo = config(
        "linker = \"wild@0.10.0\"\nmbx = \"required\"\nmbx_remote = \"cluster\"\ngitleaks = \"strict\"\nconcurrency_cancel_pr = true\n",
    )?;
    let facts = detect(&repo)?;
    assert!(facts.config.linker.is_some_and(|linker| linker.as_str() == "wild@0.10.0"));
    assert_eq!(facts.config.mbx, MbxMode::Required);
    assert_eq!(facts.config.mbx_remote, MbxRemote::Cluster);

    for invalid in [
        "mold",
        "wild",
        "ld",
        "mold@latest",
        "path:tools/mold",
        "path:./mold",
    ] {
        let error = refusal(&format!("linker = \"{invalid}\"\n"))?;
        assert!(error.contains("linker"), "{invalid}: {error}");
        assert!(error.contains("rust-lld"), "{invalid}: {error}");
    }
    for valid in [
        "rust-lld",
        "system",
        "mold@2.42.0",
        "wild@0.10.0",
        "path:/opt/bin/mold",
    ] {
        let repo = config(&format!("linker = \"{valid}\"\n"))?;
        let facts = detect(&repo)?;
        assert!(
            facts
                .config
                .linker
                .as_ref()
                .is_some_and(|linker| linker.as_str() == valid),
            "{valid}"
        );
    }
    assert!(refusal("gitleaks = \"off\"\n")?.contains("gitleaks"));
    assert!(refusal("concurrency_cancel_pr = false\n")?.contains("concurrency_cancel_pr"));
    assert!(refusal("mbx = \"sometimes\"\n")?.contains("mbx"));
    assert!(refusal("mbx_remote = \"sometimes\"\n")?.contains("mbx_remote"));
    assert!(refusal("mbx = \"required\"\n[cache]\nmbx = true\n")?.contains("not both"));
    Ok(())
}

#[test]
fn hosted_true_on_a_self_hosted_scale_set_label_is_refused() -> TestResult {
    let error = refusal("runner = \"ubuntu-26.04-scale-set\"\nhosted = true\n")?;
    assert!(error.contains("scale-set"), "{error}");
    assert!(error.contains("hosted"), "{error}");
    // A confined provenance job keeps its GitHub-hosted label open to forks.
    let hosted = config("runner = \"ubuntu-26.04\"\nhosted = true\n")?;
    assert_eq!(detect(&hosted)?.config.runner.as_str(), "ubuntu-26.04");
    Ok(())
}

fn with_file(mut repo: RepoView, path: &str, content: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let path = RepoPath::new(path)?;
    repo.tracked_paths.insert(path.clone());
    repo.files.insert(path, content.as_bytes().to_vec());
    Ok(repo)
}

#[test]
fn a_ci_profile_default_filter_is_honored_instead_of_ignore_default_filter() -> TestResult {
    let repo = with_file(
        config_runner("self-hosted")?,
        ".config/nextest.toml",
        "[profile.ci]\ndefault-filter = \"not test(heavy)\"\n",
    )?;
    let text = workflow(&repo)?;
    let test_steps: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("--profile ci --no-fail-fast"))
        .collect();
    assert!(!test_steps.is_empty(), "{text}");
    assert!(
        test_steps.iter().all(|line| !line.contains("--ignore-default-filter")),
        "{test_steps:?}"
    );

    let plain = with_file(
        config_runner("self-hosted")?,
        ".config/nextest.toml",
        "[profile.ci]\nslow-timeout = { period = \"60s\" }\n",
    )?;
    let text = workflow(&plain)?;
    assert!(
        text.contains("--profile ci --no-fail-fast --ignore-default-filter"),
        "{text}"
    );
    Ok(())
}

fn config_runner(runner: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!("runner = \"{runner}\"\n");
    view(&["Cargo.toml"], Some(config.as_bytes()))
}

#[test]
fn mbx_jobs_export_the_v30_shim_scheduler_linker_and_prefetch_step() -> TestResult {
    let repo = config("runner = \"ubuntu-26.04-scale-set\"\nmbx = \"required\"\nmbx_remote = \"cluster\"\nlinker = \"wild@0.10.0\"\n")?;
    let text = workflow(&repo)?;
    let yaml = document(&text)?;
    let jobs = yaml["jobs"].as_object().ok_or("no jobs")?;
    let mut mbx_jobs = 0;
    for (id, job) in jobs {
        let steps = job["steps"].as_array().cloned().unwrap_or_default();
        let has_mbx_step = steps.iter().any(|step| {
            step["name"].as_str().is_some_and(|name| {
                matches!(
                    name,
                    "Private mbx store"
                        | "velnor-ci mbx-store"
                        | "Set up the mbx cache"
                        | "Use the cluster mbx cache"
                        | "Keep mbx build-script outputs in target"
                        | "Read the mbx release from mise.toml"
                )
            })
        });
        if !has_mbx_step {
            continue;
        }
        mbx_jobs += 1;
        let env = &job["env"];
        assert_eq!(env["MBX_CARGO_SHIM_MODE"], "1", "{id}");
        assert_eq!(env["MBX_SCHEDULER"], "1", "{id}");
        assert_eq!(env["MBX_SCHEDULER_PRESSURE"], "1", "{id}");
        assert_eq!(env["MBX_LINKER"], "wild@0.10.0", "{id}");
        assert!(env["MBX_REMOTE_MODE"].is_null(), "{id}: {:?}", env["MBX_REMOTE_MODE"]);
        assert!(
            steps.iter().any(|step| step["run"]
                .as_str()
                .is_some_and(|run| run.starts_with("mbx prefetch "))),
            "{id}"
        );
    }
    assert!(mbx_jobs > 0, "{text}");
    Ok(())
}

#[test]
fn self_hosted_mbx_jobs_default_to_rust_lld() -> TestResult {
    let repo = config("runner = \"ubuntu-26.04-scale-set\"\nmbx = \"required\"\nmbx_remote = \"cluster\"\n")?;
    let text = workflow(&repo)?;
    assert!(text.contains("MBX_LINKER: rust-lld"), "{text}");
    assert!(!text.contains("MBX_LINKER: mold"), "{text}");
    Ok(())
}

#[test]
fn a_hosted_runner_gets_no_native_linker_selection() -> TestResult {
    let repo = view(&["Cargo.toml"], None)?;
    let text = workflow(&repo)?;
    assert!(!text.contains("MBX_LINKER"), "{text}");
    Ok(())
}
