// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn isolation() -> Isolation {
    Isolation {
        root: PathBuf::from("/velnor-test-root"),
        workspace: PathBuf::from("/velnor-test-workspace"),
    }
}

#[test]
fn rewrites_the_private_prefix_only_at_a_path_boundary() {
    let private = text(&isolation().config_dir());
    let workspace = "/velnor-test-workspace";
    let rows = [
        (format!("{private}/ok"), format!("{workspace}/ok")),
        (format!("pre{private}-post"), format!("pre{private}-post")),
        (format!("{private}2/x"), format!("{private}2/x")),
        (
            format!("-I{private}/include -L{private}/lib"),
            format!("-I{workspace}/include -L{workspace}/lib"),
        ),
        (
            format!("{private}:{private}/x:/other"),
            format!("{workspace}:{workspace}/x:/other"),
        ),
    ];
    for (value, expected) in rows {
        assert_eq!(isolation().to_workspace(&value), expected, "{value}");
    }
}
