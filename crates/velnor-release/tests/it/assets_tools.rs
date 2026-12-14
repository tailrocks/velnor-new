// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{ToolPin, ToolPins, ToolRequest};
use velnor_release::{AssetProblem, ReleaseError};

use crate::assets::read_plan;
use crate::fixture::{MISE_LOCK, TestResult, locked};

const GNU_HEADER: &str = "family_tag = \"tools-v{{ version }}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\ntarget = \"gnu\"\n";
const BUN_MAC_SHA: &str = "c240d7f0ccb90c263a849fcdb09b7ee62630d921348ed6aafda86b9d577bc510";
const BUN_MAC_URL: &str =
    "https://github.com/oven-sh/bun/releases/download/bun-v1.4.4/bun-darwin-aarch64.zip";

fn pins(entries: &[(&str, &str, Option<Vec<&str>>)]) -> ToolPins {
    let tools = entries
        .iter()
        .map(|(name, version, os)| {
            (
                (*name).to_owned(),
                ToolPin {
                    requested: vec![ToolRequest {
                        version: (*version).to_owned(),
                        os: os
                            .as_ref()
                            .map(|v| v.iter().map(|s| (*s).to_owned()).collect()),
                        options: BTreeMap::new(),
                    }],
                    locked: Vec::new(),
                },
            )
        })
        .collect();
    ToolPins {
        lockfile_disabled: Vec::new(),
        configs: Vec::new(),
        locked_file: true,
        tools,
    }
}

fn asset_lock_row(key: &str, version: &str, backend: &str, platform: &str, extra: &str) -> String {
    format!(
        "[[tools.\"{key}\"]]\nversion = \"{version}\"\nbackend = \"{backend}\"\nspecifiers = [\"{version}\"]\n\n[tools.\"{key}\".\"platforms.{platform}\"]\nchecksum = \"sha256:{BUN_MAC_SHA}\"\nurl = \"{BUN_MAC_URL}\"\n{extra}"
    )
}

#[test]
fn plans_custom_assets_defaults_and_resolves_locked_tools() -> TestResult {
    let toml = format!(
        "{GNU_HEADER}\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun --no-env-file --config=/dev/null package.ts\", \"bun --no-env-file --config=/dev/null verify.ts\"]\ntimeout_minutes = 90\n\n[assets.env]\nDEVELOPER_DIR = \"/Applications/Xcode_26.1.app/Contents/Developer\"\n\n[[assets]]\nname = \"aqua_app\"\nfile = \"dist/aqua.zip\"\nruns_on = \"macos-26\"\ntools = [\"aqua:oven-sh/bun\"]\nrun = [\"echo ok\"]\n\n[[assets]]\nname = \"docs_bundle\"\nfile = \"docs.tar.gz\"\nruns_on = \"ubuntu-26.04\"\nrun = [\"echo ok\"]\n"
    );
    let extra_mise = "bun = \"1.4.4\"\n\"aqua:oven-sh/bun\" = \"1.4.4\"\nrust = \"1.100.1\"\n";
    let extra_lock = format!(
        "{}{}{}",
        asset_lock_row(
            "bun",
            "1.4.4",
            "core:bun",
            "macos-arm64",
            "checksum_source = \"mise-versions\"\n",
        ),
        asset_lock_row(
            "aqua:oven-sh/bun",
            "1.4.4",
            "aqua:oven-sh/bun",
            "macos-arm64",
            "url_api = \"https://api.github.com/repos/oven-sh/bun/releases/assets/12345\"\nprovenance = \"github-attestations\"\nsigner = \"sigstore-oidc:https://github.com/oven-sh/bun/.github/workflows/release.yml\"\nrepository_ids = { repository = \"42\" }\n",
        ),
        locked("rust", "1.100.1")
    );
    let plan = read_plan(&toml, extra_mise, &extra_lock)?;
    assert_eq!(plan.assets.len(), 3);
    assert_eq!(plan.assets[0].file_name(), "app-macos.zip");
    assert_eq!(plan.assets[0].timeout_minutes, 90);
    assert_eq!(plan.assets[2].timeout_minutes, 60);
    assert!(plan.needs_build_tools());

    let tools = plan
        .build_tools(
            &pins(&[
                ("rust", "1.100.1", None),
                ("bun", "1.4.4", None),
                ("aqua:oven-sh/bun", "1.4.4", None),
            ]),
            &format!("{MISE_LOCK}{extra_lock}"),
        )?
        .ok_or("expected build tools")?;
    assert_eq!(tools.asset_tools("macos-app"), &["bun@1.4.4"]);
    assert_eq!(tools.asset_tools("aqua_app"), &["aqua:oven-sh/bun@1.4.4"]);
    assert_eq!(tools.asset_tools("docs_bundle"), &[] as &[String]);
    let files = tools
        .asset_tool_files("macos-app")
        .ok_or("expected asset tool files")?;
    assert_eq!(files.config, "tools = { \"bun\" = \"1.4.4\" }");
    assert!(files.lock.contains("platforms.macos-arm64"));
    assert!(files.lock.contains(BUN_MAC_SHA));
    assert!(files.lock.contains(BUN_MAC_URL));
    assert!(!files.lock.contains("rust") && !files.lock.contains("mr-boxington"));
    assert!(tools.asset_tool_files("docs_bundle").is_none());
    Ok(())
}

#[test]
fn rejects_unpinned_os_filtered_non_exact_and_unlocked_asset_tools() -> TestResult {
    let plan = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun x.ts\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    assert_eq!(
        plan.build_tools(&pins(&[("rust", "1.100.1", None)]), MISE_LOCK),
        Err(ReleaseError::BuildToolNotPinned {
            tool: "bun".to_owned()
        })
    );
    assert_eq!(
        plan.build_tools(
            &pins(&[("rust", "1.100.1", None), ("bun", "1.4", None)]),
            MISE_LOCK
        ),
        Err(ReleaseError::BuildToolNotExact {
            tool: "bun".to_owned(),
            version: "1.4".to_owned()
        })
    );
    assert_eq!(
        plan.build_tools(
            &pins(&[
                ("rust", "1.100.1", None),
                ("bun", "1.4.4", Some(vec!["macos"]))
            ]),
            MISE_LOCK
        ),
        Err(ReleaseError::BuildToolNotPinned {
            tool: "bun".to_owned()
        })
    );
    Ok(())
}

#[test]
fn rejects_missing_platform_version_mismatch_and_unknown_runner_locks() -> TestResult {
    let plan = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun x.ts\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    let linux_only = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row("bun", "1.4.4", "core:bun", "linux-x64", "")
    );
    assert_eq!(
        plan.build_tools(
            &pins(&[("rust", "1.100.1", None), ("bun", "1.4.4", None)]),
            &linux_only
        ),
        Err(ReleaseError::BuildToolNotLocked {
            tool: "bun".to_owned(),
            runner: "macos-26".to_owned(),
        })
    );

    let mismatch = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row("bun", "1.4.3", "core:bun", "macos-arm64", "")
    );
    assert_eq!(
        plan.build_tools(
            &pins(&[("rust", "1.100.1", None), ("bun", "1.4.4", None)]),
            &mismatch
        ),
        Err(ReleaseError::BuildToolNotLocked {
            tool: "bun".to_owned(),
            runner: "macos-26".to_owned(),
        })
    );

    let custom_runner = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"custom-box\"\ntools = [\"bun\"]\nrun = [\"bun x.ts\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    assert_eq!(
        custom_runner.build_tools(
            &pins(&[("rust", "1.100.1", None), ("bun", "1.4.4", None)]),
            &format!(
                "{MISE_LOCK}{}{}",
                locked("rust", "1.100.1"),
                asset_lock_row("bun", "1.4.4", "core:bun", "macos-arm64", "")
            )
        ),
        Err(ReleaseError::BuildToolNotLocked {
            tool: "bun".to_owned(),
            runner: "custom-box".to_owned(),
        })
    );
    Ok(())
}

#[test]
fn rejects_untrusted_asset_lock_origins_and_post_exec_length() -> TestResult {
    let plan = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun x.ts\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    let tool_pins = pins(&[("rust", "1.100.1", None), ("bun", "1.4.4", None)]);
    for bad_backend in [
        "npm:bun",
        "pipx:bun",
        "asdf:bun",
        "http:bun",
        "aqua:other[0]",
    ] {
        let bad_lock = format!(
            "{MISE_LOCK}{}{}",
            locked("rust", "1.100.1"),
            asset_lock_row("bun", "1.4.4", bad_backend, "macos-arm64", "")
        );
        assert!(matches!(
            plan.build_tools(&tool_pins, &bad_lock),
            Err(ReleaseError::BuildToolOrigin { field, .. }) if field == "backend"
        ));
    }

    let aqua_plan = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\ntools = [\"aqua:oven-sh/bun\"]\nrun = [\"bun x.ts\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    let aqua_mismatch = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row(
            "aqua:oven-sh/bun",
            "1.4.4",
            "github:oven-sh/bun",
            "macos-arm64",
            ""
        )
    );
    assert!(matches!(
        aqua_plan.build_tools(
            &pins(&[
                ("rust", "1.100.1", None),
                ("aqua:oven-sh/bun", "1.4.4", None)
            ]),
            &aqua_mismatch
        ),
        Err(ReleaseError::BuildToolOrigin { field, .. }) if field == "backend"
    ));

    let bad_sha = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row("bun", "1.4.4", "core:bun", "macos-arm64", "").replace(BUN_MAC_SHA, "dead")
    );
    assert!(matches!(
        plan.build_tools(&tool_pins, &bad_sha),
        Err(ReleaseError::BuildToolOrigin { field, .. }) if field == "checksum"
    ));

    let bad_url = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row("bun", "1.4.4", "core:bun", "macos-arm64", "")
            .replace("https://github.com", "http://github.com")
    );
    assert!(matches!(
        plan.build_tools(&tool_pins, &bad_url),
        Err(ReleaseError::BuildToolOrigin { field, .. }) if field == "url"
    ));

    let bad_api = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row(
            "bun",
            "1.4.4",
            "core:bun",
            "macos-arm64",
            "url_api = \"https://evil.example/repos/a/b\"\n"
        )
    );
    assert!(matches!(
        plan.build_tools(&tool_pins, &bad_api),
        Err(ReleaseError::BuildToolOrigin { field, .. }) if field == "url_api"
    ));
    Ok(())
}

#[test]
fn enforces_post_mise_exec_command_length_limit() -> TestResult {
    let tool_pins = pins(&[("rust", "1.100.1", None), ("bun", "1.4.4", None)]);
    let prefix_len = "mise --no-config --no-env --no-hooks exec 'bun@1.4.4' -- ".len();
    let ok_cmd = "x".repeat(2_000 - prefix_len);
    let ok_plan = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"{ok_cmd}\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    let good_lock = format!(
        "{MISE_LOCK}{}{}",
        locked("rust", "1.100.1"),
        asset_lock_row("bun", "1.4.4", "core:bun", "macos-arm64", "")
    );
    assert!(ok_plan.build_tools(&tool_pins, &good_lock)?.is_some());

    let too_long_cmd = "x".repeat(2_001 - prefix_len);
    let long_plan = read_plan(
        &format!(
            "{GNU_HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"{too_long_cmd}\"]\n"
        ),
        "rust = \"1.100.1\"\n",
        &locked("rust", "1.100.1"),
    )?;
    assert_eq!(
        long_plan.build_tools(&tool_pins, &good_lock),
        Err(ReleaseError::InvalidAsset(
            "a".to_owned(),
            AssetProblem::RunTooLong
        ))
    );
    Ok(())
}
