// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{ToolPin, ToolPins, ToolRequest};
use velnor_release::ReleaseError;

use crate::assets::read_plan;
use crate::fixture::{MISE_LOCK, TestResult, locked};

const GNU_HEADER: &str = "family_tag = \"tools-v{{ version }}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\ntarget = \"gnu\"\n";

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

#[test]
fn plans_custom_assets_defaults_and_resolves_pinned_tools() -> TestResult {
    let toml = format!(
        "{GNU_HEADER}\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun --no-env-file --config=/dev/null package.ts\", \"bun --no-env-file --config=/dev/null verify.ts\"]\ntimeout_minutes = 90\n\n[assets.env]\nDEVELOPER_DIR = \"/Applications/Xcode_26.1.app/Contents/Developer\"\n\n[[assets]]\nname = \"docs_bundle\"\nfile = \"docs.tar.gz\"\nruns_on = \"ubuntu-26.04\"\nrun = [\"echo ok\"]\n"
    );
    let extra_mise = "bun = \"1.4.4\"\nrust = \"1.100.1\"\n";
    let extra_lock = format!("{}{}", locked("bun", "1.4.4"), locked("rust", "1.100.1"));
    let plan = read_plan(&toml, extra_mise, &extra_lock)?;
    assert_eq!(plan.assets.len(), 2);
    assert_eq!(plan.assets[0].file_name(), "app-macos.zip");
    assert_eq!(plan.assets[0].timeout_minutes, 90);
    assert_eq!(
        plan.assets[0].env.get("DEVELOPER_DIR").map(String::as_str),
        Some("/Applications/Xcode_26.1.app/Contents/Developer")
    );
    assert_eq!(plan.assets[1].file_name(), "docs.tar.gz");
    assert_eq!(plan.assets[1].timeout_minutes, 60);
    assert_eq!(plan.assets[1].tools, [] as [String; 0]);
    assert!(plan.needs_build_tools());

    let tools = plan
        .build_tools(
            &pins(&[("rust", "1.100.1", None), ("bun", "1.4.4", None)]),
            &format!("{MISE_LOCK}{extra_lock}"),
        )?
        .ok_or("expected build tools")?;
    assert_eq!(tools.asset_tools("macos-app"), &["bun@1.4.4"]);
    assert_eq!(tools.asset_tools("docs_bundle"), &[] as &[String]);
    Ok(())
}

#[test]
fn rejects_unpinned_os_filtered_and_non_exact_asset_tools() -> TestResult {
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
