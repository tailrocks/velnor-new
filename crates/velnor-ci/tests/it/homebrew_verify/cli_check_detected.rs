// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};

use super::cli_verified::text;
use crate::support::fresh_dir;

const BREW: &str = "#!/bin/sh
{
  printf 'call\\n'
  printf 'args:%s\\n' \"$*\"
  printf 'url:%s\\n' \"$HOMEBREW_VELNOR_URL\"
  printf 'tag:%s\\n' \"${HOMEBREW_VELNOR_TAG-unset}\"
  printf 'token:%s\\n' \"${GITHUB_TOKEN-unset}\"
} >> \"$BREW_LOG\"
if [ \"${BREW_FAIL-}\" = 1 ]; then
  exit 1
fi
case \"$HOMEBREW_VELNOR_URL\" in
  */v1.2.2026/*) echo 2026-01-02 ;;
  *) echo 1.2.3 ;;
esac
";

const ORDINARY: &str = "widget-1.2.3-x86_64-unknown-linux-musl.tar.gz";
const DATED: &str = "widget-1.2.2026-01-02-aarch64-unknown-linux-musl.tar.gz";

struct Shim {
    scratch: velnor_test_support::ScratchDir,
}

impl Shim {
    fn new(name: &str) -> Self {
        let scratch = fresh_dir("velnor-ci-detected", name);
        let directory = scratch.join("bin");
        fs::create_dir_all(&directory).unwrap_or_else(|e| unreachable!("{e}"));
        let brew = directory.join("brew");
        fs::write(&brew, BREW).unwrap_or_else(|e| unreachable!("{e}"));
        fs::set_permissions(&brew, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
        Self { scratch }
    }

    fn root(&self) -> PathBuf {
        fs::canonicalize(&*self.scratch).unwrap_or_else(|e| unreachable!("{e}"))
    }

    fn log(&self) -> String {
        fs::read_to_string(self.root().join("brew.log")).unwrap_or_default()
    }

    fn run(&self, rows: &Value, fail: bool) -> Output {
        let record = self.root().join("record.json");
        fs::write(&record, rows.to_string()).unwrap_or_else(|e| unreachable!("{e}"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .args(["homebrew", "check-detected-versions", "--record"])
            .arg(&record)
            .env_clear()
            .env("PATH", self.root().join("bin"))
            .env("GITHUB_TOKEN", "recorded-token")
            .env("BREW_LOG", self.root().join("brew.log"));
        if fail {
            command.env("BREW_FAIL", "1");
        }
        command.output().unwrap_or_else(|e| unreachable!("{e}"))
    }
}

fn row(asset: &str, version_dir: &str, expected: &str, tag: &Value) -> Value {
    json!({
        "formula": "widget",
        "asset": asset,
        "url": format!("https://github.com/acme/widget/releases/download/{version_dir}/{asset}"),
        "tag": tag,
        "expected": expected,
    })
}

#[test]
fn cli_check_detected_passes_the_ordinary_linux_row_alone_without_a_token_or_a_hint() {
    let shim = Shim::new("ordinary");
    let rows = json!([row(ORDINARY, "v1.2.3", "1.2.3", &Value::Null)]);
    let output = shim.run(&rows, false);
    assert!(output.status.success(), "{}", text(&output));
    let log = shim.log();
    assert_eq!(log.matches("call\n").count(), 1);
    assert!(log.contains("args:ruby -e "));
    assert!(log.contains(&format!("{ORDINARY}\n")));
    assert!(log.contains("tag:unset\n"));
    assert!(log.contains("token:unset\n"));
}

#[test]
fn cli_check_detected_exits_one_naming_the_dated_arm64_row() {
    let shim = Shim::new("dated");
    let rows = json!([
        row(ORDINARY, "v1.2.3", "1.2.3", &Value::Null),
        row(DATED, "v1.2.2026", "1.2.2026", &Value::Null),
    ]);
    let output = shim.run(&rows, false);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let shown = text(&output);
    for fragment in ["widget", DATED, "2026-01-02", "1.2.2026"] {
        assert!(shown.contains(fragment), "{fragment}: {shown}");
    }
    assert_eq!(shim.log().matches("call\n").count(), 2);
}

#[test]
fn cli_check_detected_passes_the_hint_and_fails_on_a_failed_subprocess() {
    let shim = Shim::new("hint");
    let rows = json!([row(ORDINARY, "v1.2.3", "1.2.3", &json!("1.2.3"))]);
    let output = shim.run(&rows, false);
    assert!(output.status.success(), "{}", text(&output));
    assert!(shim.log().contains("tag:1.2.3\n"));
    let output = shim.run(&rows, true);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("widget"));
}
