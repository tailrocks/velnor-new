// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};
use crate::yaml_tree::document;

const ON: &[u8] = b"[cache]\nmbx_remote = \"github-actions\"\n";
const ACTION: &str = "jdx/mr-boxington-action@";

#[test]
fn the_generated_remote_cache_disables_generated_file_restoration_at_helper_0_1_132() -> TestResult {
    for (helper, pin, has_lock) in [
        (
            "0.1.131",
            "88acf2bb50552c7c508cbac13e5f8c576b95b1de",
            false,
        ),
        (
            "0.1.132",
            "b150db08a5c8bee93ac1dd6a04088a542b425718",
            true,
        ),
    ] {
        let mut repo = view(&["Cargo.toml"], Some(ON))?;
        pin_helper(&mut repo, helper)?;
        let yaml = document(&workflow(&repo)?)?;
        let mut seen = 0;
        for job in yaml["jobs"].as_object().ok_or("no jobs")?.values() {
            for step in job["steps"].as_array().ok_or("no steps")? {
                let Some(uses) = step["uses"].as_str().and_then(|u| u.strip_prefix(ACTION)) else {
                    continue;
                };
                seen += 1;
                assert_eq!(uses, pin, "helper {helper}");
                let with = &step["with"];
                if has_lock {
                    assert_eq!(
                        with["restore-generated-files"], "false",
                        "helper {helper}"
                    );
                } else {
                    assert!(
                        with.get("restore-generated-files").is_none(),
                        "helper {helper}: {with}"
                    );
                }
            }
        }
        assert!(seen > 0, "helper {helper}: no mr-boxington steps");
    }
    Ok(())
}
