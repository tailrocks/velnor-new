// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use velnor_gen::io::check_repository_policy;
use velnor_model::{RepoPath, RepoView};
use velnor_test_support::ScratchDir;

type TestResult = Result<(), Box<dyn Error>>;

fn view(files: &[(&str, &str)]) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = RepoView::default();
    for (name, content) in files {
        let path = RepoPath::new(*name)?;
        repo.tracked_paths.insert(path.clone());
        repo.files.insert(path, content.as_bytes().to_vec());
    }
    Ok(repo)
}

fn verdict(root: &Path, repo: &RepoView) -> Result<(), String> {
    check_repository_policy(root, repo).map_err(|error| error.to_string())
}

fn refused_in(root: &Path, repo: &RepoView) -> Result<String, Box<dyn Error>> {
    match verdict(root, repo) {
        Ok(()) => Err("accepted".into()),
        Err(error) => Ok(error),
    }
}

fn refused(files: &[(&str, &str)]) -> Result<String, Box<dyn Error>> {
    let repo = view(files)?;
    refused_in(Path::new("."), &repo)
}

fn accepted(files: &[(&str, &str)]) -> TestResult {
    let repo = view(files)?;
    if let Err(error) = verdict(Path::new("."), &repo) {
        return Err(error.into());
    }
    Ok(())
}

fn scratch(name: &str) -> ScratchDir {
    ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-gen-policy-{}-{name}",
        crate::io::unique_id()
    )))
}

#[test]
fn sccache_cargo_configs_are_refused_in_every_spelling() -> TestResult {
    for config in [
        "[build]\nrustc-wrapper = \"sccache\"\n",
        "[build]\nrustc-workspace-wrapper = \"/usr/bin/sccache\"\n",
        "[env]\nRUSTC_WRAPPER = \"sccache\"\n",
        "[env]\nRUSTC_WRAPPER = { value = \"sccache\", relative = true }\n",
    ] {
        let error = refused(&[(".cargo/config.toml", config)])?;
        assert!(error.contains("sccache"), "{config}: {error}");
    }
    accepted(&[(".cargo/config.toml", "[build]\njobs = 8\n")])
}

#[test]
fn mbx_below_the_floor_and_old_tsrs_pins_are_refused() -> TestResult {
    assert!(refused(&[("mise.toml", "[tools]\nmr-boxington = \"2.5.1\"\n")]).is_ok());
    accepted(&[("mise.toml", "[tools]\nmr-boxington = \"v2.7.1\"\n")])?;
    assert!(refused(&[("mise.toml", "[tools]\ntsrs = \"7.1.1\"\n")]).is_ok());
    accepted(&[(
        "mise.toml",
        "[tools]\ntsrs = \"7.1.2\"\n\"oxlint-tsgolint\" = \"7.1.2000\"\n",
    )])
}

#[test]
fn tsrs_fast_one_and_prettier_in_workflows_are_refused() -> TestResult {
    let fast = "jobs:\n  lint:\n    timeout-minutes: 10\n    env:\n      TSRS_FAST: \"1\"\n    steps:\n      - run: bunx tsrs lint\n";
    assert!(refused(&[(".github/workflows/ci.yml", fast)])?.contains("TSRS_FAST"));
    let pretty = "jobs:\n  fmt:\n    timeout-minutes: 10\n    steps:\n      - run: bunx prettier --check .\n";
    assert!(refused(&[(".github/workflows/ci.yml", pretty)])?.contains("prettier"));
    let sccache = "jobs:\n  test:\n    timeout-minutes: 10\n    env:\n      RUSTC_WRAPPER: sccache\n    steps:\n      - run: cargo test\n";
    assert!(refused(&[(".github/workflows/ci.yml", sccache)])?.contains("sccache"));
    let inline = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: TSRS_FAST=1 bunx tsrs lint\n";
    assert!(refused(&[(".github/workflows/ci.yml", inline)])?.contains("TSRS_FAST"));
    Ok(())
}

#[test]
fn oxlint_jobs_need_soundness_env_and_gitleaks_needs_ignore_allow() -> TestResult {
    let missing = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: bunx oxlint --threads=4 .\n";
    assert!(refused(&[(".github/workflows/ci.yml", missing)])?.contains("OXLINT_THREADS"));
    let good = "jobs:\n  lint:\n    timeout-minutes: 10\n    env:\n      TSRS_FAST: \"0\"\n      OXLINT_THREADS: \"4\"\n      RAYON_NUM_THREADS: \"4\"\n    steps:\n      - run: bunx oxlint --threads=4 .\n";
    accepted(&[(".github/workflows/ci.yml", good)])?;
    let diff_gitleaks = "jobs:\n  scan:\n    timeout-minutes: 10\n    steps:\n      - run: gitleaks git --diff HEAD~1 --ignore-gitleaks-allow\n";
    assert!(refused(&[(".github/workflows/ci.yml", diff_gitleaks)])?.contains("gitleaks"));
    let chained = "jobs:\n  scan:\n    timeout-minutes: 10\n    steps:\n      - run: gitleaks version && gitleaks git .\n";
    assert!(refused(&[(".github/workflows/ci.yml", chained)])?.contains("gitleaks"));
    let disabled = "jobs:\n  scan:\n    timeout-minutes: 10\n    steps:\n      - run: gitleaks git . --ignore-gitleaks-allow=false\n";
    assert!(refused(&[(".github/workflows/ci.yml", disabled)])?.contains("gitleaks"));
    let hardened = "jobs:\n  scan:\n    timeout-minutes: 10\n    steps:\n      - run: gitleaks git . --ignore-gitleaks-allow\n";
    accepted(&[(".github/workflows/ci.yml", hardened)])?;
    let comment_only = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: |\n          # oxlint is installed separately\n          true\n";
    accepted(&[(".github/workflows/ci.yml", comment_only)])?;
    let inert_string = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: echo 'oxlint --threads=64 is installed separately'\n";
    accepted(&[(".github/workflows/ci.yml", inert_string)])?;
    let inert_script = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: bash -c 'echo oxlint .'\n";
    accepted(&[(".github/workflows/ci.yml", inert_script)])
}

#[test]
fn oxc_threads_are_validated_against_the_configured_cap() -> TestResult {
    let config = ".velnor/rust-ci.toml";
    let workflow = |env: &str, run: &str| {
        format!(
            "jobs:\n  lint:\n    timeout-minutes: 10\n    env:\n{env}\n    steps:\n      - run: {run}\n"
        )
    };
    let env = "      TSRS_FAST: \"0\"\n      OXLINT_THREADS: \"6\"\n      RAYON_NUM_THREADS: \"4\"";
    let cap = "[bun]\noxlint_threads = 6\n";
    let ok = workflow(env, "bunx oxlint --threads=6 .");
    accepted(&[(config, cap), (".github/workflows/ci.yml", &ok)])?;
    let above = workflow(env, "bunx oxlint --threads=7 .");
    assert!(
        refused(&[(config, cap), (".github/workflows/ci.yml", &above)])?
            .contains("above the configured cap of 6")
    );
    let wider = workflow(env, "bunx oxlint --threads=4 .");
    accepted(&[(config, cap), (".github/workflows/ci.yml", &wider)])?;
    let default_cap = workflow(env, "bunx oxlint --threads=6 .");
    assert!(
        refused(&[(".github/workflows/ci.yml", &default_cap)])?.contains("oxlint_threads of 4")
    );
    let wrong_env = workflow(
        "      TSRS_FAST: \"0\"\n      OXLINT_THREADS: \"7\"\n      RAYON_NUM_THREADS: \"4\"",
        "bunx oxlint --threads=4 .",
    );
    assert!(
        refused(&[(config, cap), (".github/workflows/ci.yml", &wrong_env)])?
            .contains("OXLINT_THREADS")
    );
    let inline = workflow(env, "OXLINT_THREADS=64 bunx tsrs-lint");
    assert!(
        refused(&[(config, cap), (".github/workflows/ci.yml", &inline)])?
            .contains("OXLINT_THREADS")
    );
    let exported = format!(
        "jobs:\n  lint:\n    timeout-minutes: 10\n    env:\n{env}\n    steps:\n      - run: |\n          export RAYON_NUM_THREADS=64\n          bunx tsrs lint\n"
    );
    assert!(
        refused(&[(config, cap), (".github/workflows/ci.yml", &exported)])?
            .contains("RAYON_NUM_THREADS")
    );
    let prefixed = workflow(
        "      TSRS_FAST: \"0\"\n      OXLINT_THREADS: \"6\"\n      RAYON_NUM_THREADS: \"4\"",
        "bunx oxlint-plugin run",
    );
    accepted(&[(config, cap), (".github/workflows/ci.yml", &prefixed)])
}

#[test]
fn backslash_continued_oxc_env_and_oxlint_workflows_are_checked() -> TestResult {
    let exported = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: |\n          export TSRS_FAST=0 \\\n            OXLINT_THREADS=4 \\\n            RAYON_NUM_THREADS=4\n          bunx oxlint --threads=4 .\n";
    accepted(&[(".github/workflows/ci.yml", exported)])
        .map_err(|error| format!("exported: {error}"))?;
    let inline = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: |\n          TSRS_FAST=0 \\\n            OXLINT_THREADS=4 \\\n            RAYON_NUM_THREADS=4 \\\n            bunx oxlint --threads=4 .\n";
    accepted(&[(".github/workflows/ci.yml", inline)])
        .map_err(|error| format!("inline: {error}"))?;
    let missing_export = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: |\n          export TSRS_FAST=0 \\\n            OXLINT_THREADS=4\n          bunx oxlint --threads=4 .\n";
    let error = refused(&[(".github/workflows/ci.yml", missing_export)])
        .map_err(|error| format!("missing_export: {error}"))?;
    assert!(error.contains("RAYON_NUM_THREADS"), "missing_export: {error}");
    let missing_inline = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: |\n          TSRS_FAST=0 \\\n            OXLINT_THREADS=4 \\\n            bunx oxlint --threads=4 .\n";
    let error = refused(&[(".github/workflows/ci.yml", missing_inline)])
        .map_err(|error| format!("missing_inline: {error}"))?;
    assert!(error.contains("RAYON_NUM_THREADS"), "missing_inline: {error}");
    Ok(())
}

#[test]
fn mbx_linker_default_and_oxlint_parity_are_refused() -> TestResult {
    let old = "[env]\nMBX_LINKER_DEFAULT = \"mold\"\n";
    assert!(refused(&[("mise.toml", old)])?.contains("MBX_LINKER"));
    let workflow = "jobs:\n  j:\n    timeout-minutes: 10\n    env:\n      MBX_LINKER_DEFAULT: mold\n    steps:\n      - run: cargo test\n";
    assert!(refused(&[(".github/workflows/ci.yml", workflow)])?.contains("MBX_LINKER"));
    for invalid in ["mold@abc", "path:/opt/../bin/mold", "mold@"] {
        let env = format!("    env:\n      MBX_LINKER: \"{invalid}\"\n");
        let workflow = format!(
            "jobs:\n  j:\n    timeout-minutes: 10\n{env}    steps:\n      - run: cargo test\n"
        );
        assert!(
            refused(&[(".github/workflows/ci.yml", &workflow)])?.contains("MBX_LINKER"),
            "{invalid}"
        );
    }
    for valid in ["rust-lld", "mold@2.42.0", "path:/opt/bin/mold"] {
        let workflow = format!(
            "jobs:\n  j:\n    timeout-minutes: 10\n    env:\n      MBX_LINKER: \"{valid}\"\n    steps:\n      - run: cargo test\n"
        );
        accepted(&[(".github/workflows/ci.yml", &workflow)])?;
    }
    let root = scratch("oxlint-parity");
    let mut repo = view(&[("mise.toml", "[tools]\noxlint = \"1.90.0\"\n")])?;
    let package = RepoPath::new("package.json")?;
    repo.tracked_paths.insert(package);
    fs::write(
        root.path().join("package.json"),
        r#"{"devDependencies":{"oxlint":"1.93.0"}}"#,
    )?;
    assert!(refused_in(root.path(), &repo)?.contains("oxlint"));
    Ok(())
}

#[test]
fn minimum_timeout_rules_apply_to_jobs_and_steps() -> TestResult {
    let missing = "jobs:\n  build:\n    steps:\n      - run: cargo build\n";
    assert!(refused(&[(".github/workflows/ci.yml", missing)])?.contains("timeout-minutes"));
    let excessive =
        "jobs:\n  build:\n    timeout-minutes: 1441\n    steps:\n      - run: cargo build\n";
    assert!(refused(&[(".github/workflows/ci.yml", excessive)])?.contains("timeout-minutes"));
    let step = "jobs:\n  build:\n    timeout-minutes: 10\n    steps:\n      - timeout-minutes: 0\n        run: cargo build\n";
    assert!(refused(&[(".github/workflows/ci.yml", step)])?.contains("timeout-minutes"));
    let good = "jobs:\n  build:\n    timeout-minutes: 10\n    steps:\n      - timeout-minutes: 5\n        run: cargo build\n";
    accepted(&[(".github/workflows/ci.yml", good)])
}

#[test]
fn anchors_and_folded_scalars_are_evaluated_structurally() -> TestResult {
    let anchored = "env: &shared\n  TSRS_FAST: \"1\"\njobs:\n  lint:\n    timeout-minutes: 10\n    env: *shared\n    steps:\n      - run: bunx tsrs lint\n";
    assert!(refused(&[(".github/workflows/ci.yml", anchored)])?.contains("TSRS_FAST"));
    let folded = "jobs:\n  fmt:\n    timeout-minutes: 10\n    steps:\n      - run: >-\n          bunx\n          prettier --check .\n";
    assert!(refused(&[(".github/workflows/ci.yml", folded)])?.contains("prettier"));
    let merged = "jobs:\n  lint:\n    timeout-minutes: 10\n    steps:\n      - run: bunx oxlint --threads=4 .\n        env:\n          TSRS_FAST: \"0\"\n          OXLINT_THREADS: \"4\"\n          RAYON_NUM_THREADS: \"4\"\n";
    accepted(&[(".github/workflows/ci.yml", merged)])
}

#[test]
fn sccache_in_commands_and_cargo_config_flags_is_refused() -> TestResult {
    for run in [
        "cargo test --config build.rustc-wrapper=sccache",
        "cargo test --config='build.rustc-wrapper=\"sccache\"'",
        "cargo build --config build.rustc-workspace-wrapper=/usr/bin/sccache",
    ] {
        let workflow =
            format!("jobs:\n  test:\n    timeout-minutes: 10\n    steps:\n      - run: {run}\n");
        assert!(
            refused(&[(".github/workflows/ci.yml", &workflow)])?.contains("sccache"),
            "{run}"
        );
    }
    for key in [
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_BUILD_RUSTC_WRAPPER",
    ] {
        let workflow = format!(
            "jobs:\n  test:\n    timeout-minutes: 10\n    env:\n      {key}: /usr/bin/sccache\n    steps:\n      - run: cargo test\n"
        );
        assert!(
            refused(&[(".github/workflows/ci.yml", &workflow)])?.contains("sccache"),
            "{key}"
        );
    }
    Ok(())
}

#[test]
fn mise_env_overrides_are_checked() -> TestResult {
    for (config, env) in [
        ("[env]\nTSRS_FAST = \"1\"\n", "TSRS_FAST"),
        ("[env]\nOXLINT_THREADS = 64\n", "OXLINT_THREADS"),
        ("[env]\nRAYON_NUM_THREADS = 64\n", "RAYON_NUM_THREADS"),
        ("[env]\nRUSTC_WRAPPER = \"sccache\"\n", "sccache"),
        (
            "[env]\nMBX_LINKER = \"path:/opt/../bin/mold\"\n",
            "MBX_LINKER",
        ),
    ] {
        let error = refused(&[("mise.toml", config)])?;
        assert!(error.contains(env), "{config}: {error}");
    }
    accepted(&[
        (".velnor/rust-ci.toml", "[bun]\noxlint_threads = 6\n"),
        ("mise.toml", "[env]\nOXLINT_THREADS = 6\n"),
    ])
}

#[test]
fn cargo_config_accepts_comments_and_paths_and_refuses_real_wrappers() -> TestResult {
    accepted(&[(
        ".cargo/config.toml",
        "# sccache is not used here\n[build]\ntarget-dir = \"/tmp/sccache-project/target\"\n",
    )])?;
    accepted(&[(
        ".cargo/config.toml",
        "[target.x86_64-unknown-linux-gnu]\nlinker = \"clang\"\n",
    )])?;
    for config in [
        "[target.x86_64-unknown-linux-gnu]\nrustc-wrapper = \"sccache\"\n",
        "[target.x86_64-unknown-linux-gnu]\nlinker = \"/usr/bin/sccache\"\n",
        "[env]\nCARGO_BUILD_RUSTC_WRAPPER = \"sccache\"\n",
        "[env]\nRUSTC_WORKSPACE_WRAPPER = { value = \"/usr/bin/sccache\", relative = false }\n",
    ] {
        let error = refused(&[(".cargo/config.toml", config)])?;
        assert!(error.contains("sccache"), "{config}: {error}");
    }
    let broken = "[build\nrustc-wrapper = \"sccache\"\n";
    assert!(refused(&[(".cargo/config.toml", broken)])?.contains("sccache"));
    Ok(())
}

#[test]
fn reusable_workflow_caller_jobs_are_exempt_from_job_timeouts() -> TestResult {
    let caller = "jobs:\n  call:\n    uses: ./.github/workflows/leaf.yml\n    with:\n      x: 1\n";
    accepted(&[(".github/workflows/ci.yml", caller)])?;
    let leaf = "jobs:\n  leaf:\n    steps:\n      - run: echo ok\n";
    assert!(refused(&[(".github/workflows/leaf.yml", leaf)])?.contains("timeout-minutes"));
    Ok(())
}

#[test]
fn prettier_package_dependency_is_refused() -> TestResult {
    let root = scratch("package");
    let mut repo = RepoView::default();
    repo.tracked_paths.insert(RepoPath::new("package.json")?);
    fs::write(
        root.path().join("package.json"),
        r#"{"devDependencies":{"prettier":"3.6.0"}}"#,
    )?;
    assert!(refused_in(root.path(), &repo)?.contains("prettier"));
    fs::write(
        root.path().join("package.json"),
        r#"{"scripts":{"format":"prettier --write ."}}"#,
    )?;
    assert!(refused_in(root.path(), &repo)?.contains("prettier"));
    fs::write(
        root.path().join("package.json"),
        r#"{"devDependencies":{"oxfmt":"0.1.0"}}"#,
    )?;
    if let Err(error) = verdict(root.path(), &repo) {
        return Err(error.into());
    }
    Ok(())
}

mod gitleaks;
mod gitleaks_dynamic;
mod gitleaks_pflag;
mod samples;
