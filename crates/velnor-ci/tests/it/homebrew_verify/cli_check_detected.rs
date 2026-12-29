// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::{Value, json};
use velnor_model::{
    CommitSha, HOMEBREW_CHECK_WORKFLOW_PATH, HelperRelease, HelperVersion, LintSyntax, Platform,
    Sha256,
};
use velnor_release::parse_config;
use velnor_render::render_homebrew;
use velnor_test_support::gh_expr::{Value as ExprValue, evaluate};

use super::cli_verified::text;
use crate::support::fresh_dir;

fn sh_quote(text: &str) -> String {
    text.replace('\'', "'\\''")
}

fn brew_script(log: &std::path::Path, fail: bool) -> String {
    let fail_flag = if fail { "1" } else { "0" };
    format!(
        "#!/bin/sh\n{{\n  printf 'call\\n'\n  printf 'args:%s\\n' \"$*\"\n  printf 'url:%s\\n' \"$HOMEBREW_VELNOR_URL\"\n  printf 'tag:%s\\n' \"${{HOMEBREW_VELNOR_TAG-unset}}\"\n  printf 'token:%s\\n' \"${{GITHUB_TOKEN-unset}}\"\n}} >> '{}'\nif [ '{}' = 1 ]; then\n  exit 1\nfi\ncase \"$HOMEBREW_VELNOR_URL\" in\n  */v1.2.2026/*) echo 2026-01-02 ;;\n  *) echo 1.2.3 ;;\nesac\n",
        sh_quote(&log.to_string_lossy()),
        fail_flag,
    )
}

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
        let shim = Self { scratch };
        shim.write_brew(false);
        shim
    }

    fn write_brew(&self, fail: bool) {
        let brew = self.root().join("bin/brew");
        fs::write(&brew, brew_script(&self.root().join("brew.log"), fail))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::set_permissions(&brew, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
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
        self.write_brew(fail);
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .args(["homebrew", "check-detected-versions", "--record"])
            .arg(&record)
            .env_clear()
            .env("PATH", self.root().join("bin"))
            .env("GITHUB_TOKEN", "recorded-token");
        command.output().unwrap_or_else(|e| unreachable!("{e}"))
    }
}

fn row(asset: &str, version_dir: &str, expected: &str, tag: &Value) -> Value {
    json!({
        "kind": "formula",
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

struct RenderedDetectStep {
    condition: String,
    env: BTreeMap<String, String>,
    run: String,
}

fn unquote_yaml(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .map_or_else(|| trimmed.to_owned(), |inner| inner.replace("''", "'"))
}

fn render_check_detected_step() -> RenderedDetectStep {
    let config = parse_config(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\nbin = \"widget\"\n\n[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let helper = HelperRelease::new(
        HelperVersion::new("0.1.132").unwrap_or_else(|e| unreachable!("{e}")),
        CommitSha::new("a".repeat(40)).unwrap_or_else(|e| unreachable!("{e}")),
        Platform::ALL
            .into_iter()
            .map(|p| {
                (
                    p,
                    Sha256::new("a".repeat(64)).unwrap_or_else(|e| unreachable!("{e}")),
                )
            })
            .collect(),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let files = render_homebrew(&config, &helper, None, LintSyntax::Jactionlint)
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let yaml = files
        .get(&HOMEBREW_CHECK_WORKFLOW_PATH)
        .unwrap_or_else(|| unreachable!("missing formula-check.yml"));
    parse_detect_step(yaml)
}

fn parse_detect_step(yaml: &str) -> RenderedDetectStep {
    let lines: Vec<&str> = yaml.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim() == "- name: Check the detected versions")
        .unwrap_or_else(|| unreachable!("missing Check the detected versions step:\n{yaml}"));
    let indent = lines[start].len() - lines[start].trim_start().len();
    let mut condition = None;
    let mut run = None;
    let mut env = BTreeMap::new();
    let mut in_env = false;
    for line in &lines[start + 1..] {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_indent = line.len() - line.trim_start().len();
        if line_indent <= indent {
            break;
        }
        if in_env && line_indent > indent + 2 {
            let (k, v) = trimmed
                .split_once(':')
                .unwrap_or_else(|| unreachable!("env entry: {line}"));
            env.insert(k.trim().to_owned(), unquote_yaml(v));
            continue;
        }
        in_env = false;
        if trimmed == "env:" {
            in_env = true;
        } else if let Some(val) = trimmed.strip_prefix("if:") {
            condition = Some(unquote_yaml(val));
        } else if let Some(val) = trimmed.strip_prefix("run:") {
            run = Some(unquote_yaml(val));
        }
    }
    RenderedDetectStep {
        condition: condition.unwrap_or_else(|| unreachable!("missing if in detect step")),
        env,
        run: run.unwrap_or_else(|| unreachable!("missing run in detect step")),
    }
}

fn run_rendered_step(shim: &Shim, step: &RenderedDetectStep, rows: &Value) -> Output {
    let bin = shim.root().join("bin");
    let cli_link = bin.join("velnor-ci");
    if !cli_link.exists() {
        symlink(env!("CARGO_BIN_EXE_velnor-ci"), &cli_link).unwrap_or_else(|e| unreachable!("{e}"));
    }
    let record = shim.root().join("detect-record.json");
    fs::write(&record, rows.to_string()).unwrap_or_else(|e| unreachable!("{e}"));
    let mut command = Command::new("/bin/sh");
    command
        .args(["-e", "-c", &step.run])
        .env_clear()
        .env("PATH", &bin);
    for (k, v) in &step.env {
        let resolved = if v == "${{ steps.verify.outputs.detect_record }}" {
            record.display().to_string()
        } else {
            v.clone()
        };
        command.env(k, resolved);
    }
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn rendered_detection_step_runs_velnor_ci_and_catches_a_dated_arm64_row() {
    let step = render_check_detected_step();
    assert!(!step.env.contains_key("GITHUB_TOKEN"));
    assert_eq!(
        step.run,
        "velnor-ci homebrew check-detected-versions --record=\"$DETECT_RECORD\""
    );
    let has_record = evaluate(&step.condition, &|path| {
        Ok(ExprValue::Str(match path {
            "steps.verify.outputs.detect_record" => "/tmp/detect.json".to_owned(),
            _ => String::new(),
        }))
    })
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(has_record.truthy());
    let empty_record = evaluate(&step.condition, &|_| Ok(ExprValue::Str(String::new())))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(!empty_record.truthy());

    let shim = Shim::new("rendered-contract");
    let clean = json!([row(ORDINARY, "v1.2.3", "1.2.3", &Value::Null)]);
    let clean_out = run_rendered_step(&shim, &step, &clean);
    assert!(clean_out.status.success(), "{}", text(&clean_out));

    let with_dated = json!([
        row(ORDINARY, "v1.2.3", "1.2.3", &Value::Null),
        row(DATED, "v1.2.2026", "1.2.2026", &Value::Null),
    ]);
    let dated_out = run_rendered_step(&shim, &step, &with_dated);
    assert_eq!(dated_out.status.code(), Some(1), "{}", text(&dated_out));
    let shown = text(&dated_out);
    for fragment in ["widget", DATED, "2026-01-02", "1.2.2026"] {
        assert!(shown.contains(fragment), "{fragment}: {shown}");
    }
    assert!(shim.log().contains("token:unset\n"));
}
