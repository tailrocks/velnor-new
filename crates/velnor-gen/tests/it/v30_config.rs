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
    assert!(refusal("mbx = \"required\"\nmbx = \"required\"\n")?.contains("duplicate"));
    Ok(())
}

#[test]
fn the_cache_table_is_refused() -> TestResult {
    for text in ["[cache]\nmbx = true\n", "[cache]\nmbx_remote = \"github-actions\"\n"] {
        let error = refusal(text)?;
        assert!(error.contains("cache"), "{text}: {error}");
    }
    Ok(())
}

#[test]
fn hosted_true_on_a_self_hosted_scale_set_label_is_refused() -> TestResult {
    let error = refusal("runner = \"ubuntu-26.04-scale-set\"\nhosted = true\n")?;
    assert!(error.contains("scale-set"), "{error}");
    assert!(error.contains("hosted"), "{error}");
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
fn a_ci_profile_default_filter_does_not_drop_ignore_default_filter() -> TestResult {
    for profile in [
        "[profile.ci]\ndefault-filter = \"not test(heavy)\"\n",
        "[profile.ci]\nslow-timeout = { period = \"60s\" }\n",
    ] {
        let repo = with_file(
            config_runner("self-hosted")?,
            ".config/nextest.toml",
            profile,
        )?;
        let text = workflow(&repo)?;
        let test_steps: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("--profile ci --no-fail-fast"))
            .collect();
        assert!(!test_steps.is_empty(), "{text}");
        assert!(
            test_steps
                .iter()
                .all(|line| line.contains("--profile ci --no-fail-fast --ignore-default-filter")),
            "{profile}: {test_steps:?}"
        );
    }
    Ok(())
}

fn config_runner(runner: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!("runner = \"{runner}\"\n");
    view(&["Cargo.toml"], Some(config.as_bytes()))
}

#[test]
fn mbx_jobs_export_the_v30_scheduler_and_prefetch_step() -> TestResult {
    let repo = config("runner = \"ubuntu-26.04-scale-set\"\nos = \"linux\"\nself_hosted_only = true\nmbx = \"required\"\nmbx_remote = \"github-actions\"\nlinker = \"wild@0.10.0\"\n")?;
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
        assert!(env["MBX_CARGO_SHIM_MODE"].is_null(), "{id}: {env}");
        assert_eq!(env["MBX_SCHEDULER"], "1", "{id}");
        assert_eq!(env["MBX_SCHEDULER_PRESSURE"], "1", "{id}");
        assert_eq!(env["MBX_LINKER"], "wild@0.10.0", "{id}");
        assert!(env["MBX_REMOTE_MODE"].is_null(), "{id}: {:?}", env["MBX_REMOTE_MODE"]);
        let prefetch = steps.iter().position(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.starts_with("mbx prefetch "))
        });
        let tools = steps.iter().position(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("jdx/mise-action@"))
        });
        let cache = steps
            .iter()
            .position(|step| step["name"].as_str() == Some("Set up the mbx cache"));
        assert!(prefetch.is_some(), "{id}: no prefetch step");
        let prefetch_step = prefetch.and_then(|index| steps.get(index));
        assert_eq!(
            prefetch_step.and_then(|step| step["if"].as_str()),
            tools.and_then(|index| steps.get(index)).and_then(|step| step["if"].as_str()),
            "{id}: prefetch is not gated like tools"
        );
        assert!(
            prefetch_step
                .and_then(|step| step["if"].as_str())
                .is_some_and(|condition| {
                    condition.contains("steps.plan.outputs.rust_root_mode != 'none'")
                }),
            "{id}: prefetch has no Rust selection predicate"
        );
        assert!(
            tools.is_some_and(|tools| prefetch.is_some_and(|prefetch| tools < prefetch)),
            "{id}: prefetch runs before tools"
        );
        assert!(
            cache.is_some_and(|cache| prefetch.is_some_and(|prefetch| cache < prefetch)),
            "{id}: prefetch runs before cache setup"
        );
    }
    assert!(mbx_jobs > 0, "{text}");
    Ok(())
}

#[test]
fn oxlint_mise_task_gets_soundness_env_below_the_v30_helper_gate() -> TestResult {
    let mut repo =
        crate::lint_lane::repo("[[lint]]\njob = 'own'\nkind = 'mise-task'\ntask = 'oxlint'\n")?;
    let mise = RepoPath::new("mise.toml")?;
    let text = String::from_utf8(repo.files.remove(&mise).ok_or("no mise.toml")?)?;
    repo.files.insert(
        mise,
        format!("{text}\n[tasks.oxlint]\nrun = \"oxlint .\"\n").into_bytes(),
    );
    crate::pipeline::pin_helper(&mut repo, "0.1.131")?;
    let text = workflow(&repo)?;
    let yaml = document(&text)?;
    let env = &yaml["jobs"]["lint-oxlint"]["env"];
    assert_eq!(env["TSRS_FAST"], "0");
    assert_eq!(env["OXLINT_THREADS"], "4");
    assert_eq!(env["RAYON_NUM_THREADS"], "4");
    Ok(())
}

#[test]
fn self_hosted_mbx_jobs_default_to_rust_lld() -> TestResult {
    let repo = config("runner = \"ubuntu-26.04-scale-set\"\nos = \"linux\"\nself_hosted_only = true\nmbx = \"required\"\nmbx_remote = \"github-actions\"\n")?;
    let text = workflow(&repo)?;
    assert!(text.contains("MBX_LINKER: rust-lld"), "{text}");
    assert!(!text.contains("MBX_LINKER: mold"), "{text}");
    Ok(())
}

#[test]
fn a_hosted_fork_fallback_keeps_mbx_linker_off_the_job() -> TestResult {
    let repo = config("runner = \"ubuntu-26.04-scale-set\"\nmbx = \"required\"\nlinker = \"wild@0.10.0\"\n")?;
    let text = workflow(&repo)?;
    let yaml = document(&text)?;
    let mut mbx_jobs = 0;
    for job in yaml["jobs"].as_object().ok_or("no jobs")?.values() {
        if job["env"]["MBX_SCHEDULER"].as_str() != Some("1") {
            continue;
        }
        mbx_jobs += 1;
        assert_eq!(job["env"]["MBX_SCHEDULER_PRESSURE"], "1");
        assert!(job["env"]["MBX_LINKER"].is_null(), "{job}");
    }
    assert!(mbx_jobs > 0, "{text}");
    Ok(())
}

#[test]
fn a_hosted_runner_gets_no_native_linker_selection() -> TestResult {
    let repo = view(&["Cargo.toml"], None)?;
    let text = workflow(&repo)?;
    assert!(!text.contains("MBX_LINKER"), "{text}");
    Ok(())
}
