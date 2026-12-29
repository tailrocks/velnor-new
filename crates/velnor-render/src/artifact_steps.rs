// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Value};
use crate::steps::{DOWNLOAD_ARTIFACT, UPLOAD_ARTIFACT};
use velnor_model::{GroupUpload, RepoPath};

const CARGO_LOG_ARTIFACT: &str = "velnor-cargo-log";
const RUN_LOG_FILE: &str = "velnor-run.log";
const CARGO_LOG_RETENTION_DAYS: u64 = 3;
const ARCHIVE_RETENTION_DAYS: u64 = 7;

pub(crate) fn upload_cargo_log() -> RenderedStep {
    RenderedStep {
        name: "Upload the cargo fingerprint log".to_owned(),
        uses: Some(UPLOAD_ARTIFACT.to_owned()),
        with: vec![
            (
                "name".to_owned(),
                Value::Expr(format!("{CARGO_LOG_ARTIFACT}-${{{{ github.job }}}}")),
            ),
            (
                "path".to_owned(),
                Value::Expr(format!("${{{{ runner.temp }}}}/{RUN_LOG_FILE}")),
            ),
            (
                "if-no-files-found".to_owned(),
                Value::Text("ignore".to_owned()),
            ),
            (
                "retention-days".to_owned(),
                Value::Int(CARGO_LOG_RETENTION_DAYS),
            ),
            ("overwrite".to_owned(), Value::Bool(true)),
        ],
        ..RenderedStep::generated()
    }
}

pub(crate) fn upload_step(name: &str, file: &RepoPath) -> RenderedStep {
    RenderedStep {
        name: "Upload the tests".to_owned(),
        uses: Some(UPLOAD_ARTIFACT.to_owned()),
        with: vec![
            ("name".to_owned(), Value::Text(name.to_owned())),
            ("path".to_owned(), Value::Text(file.to_string())),
            ("compression-level".to_owned(), Value::Int(0)),
            (
                "retention-days".to_owned(),
                Value::Int(ARCHIVE_RETENTION_DAYS),
            ),
            (
                "if-no-files-found".to_owned(),
                Value::Text("error".to_owned()),
            ),
            ("overwrite".to_owned(), Value::Bool(true)),
        ],
        ..RenderedStep::generated()
    }
}

pub(crate) fn download_step(name: &str, into: Option<&RepoPath>) -> RenderedStep {
    let mut with = vec![("name".to_owned(), Value::Text(name.to_owned()))];
    if let Some(into) = into {
        with.push(("path".to_owned(), Value::Text(into.to_string())));
    }
    RenderedStep {
        name: "Download the tests".to_owned(),
        uses: Some(DOWNLOAD_ARTIFACT.to_owned()),
        with,
        ..RenderedStep::generated()
    }
}

pub(crate) fn upload_lint_reads(name: &str, file: &RepoPath) -> RenderedStep {
    RenderedStep {
        id: Some("lint_reads_upload".to_owned()),
        name: "Upload lint-job reads".to_owned(),
        uses: Some(UPLOAD_ARTIFACT.to_owned()),
        with: vec![
            ("name".to_owned(), Value::Expr(name.to_owned())),
            ("path".to_owned(), Value::Text(file.to_string())),
            (
                "if-no-files-found".to_owned(),
                Value::Text("error".to_owned()),
            ),
            ("retention-days".to_owned(), Value::Int(1)),
            ("overwrite".to_owned(), Value::Bool(true)),
        ],
        ..RenderedStep::generated()
    }
}

pub(crate) fn lint_reads_id(lint_job: &velnor_model::JobId) -> String {
    format!("needs.{lint_job}.outputs.lint_reads_artifact_id")
}

pub(crate) fn download_lint_reads(
    lint_job: &velnor_model::JobId,
    directory: &RepoPath,
) -> RenderedStep {
    RenderedStep {
        name: "Download lint-job reads".to_owned(),
        uses: Some(DOWNLOAD_ARTIFACT.to_owned()),
        with: vec![
            (
                "artifact-ids".to_owned(),
                Value::Expr(format!("${{{{ {} }}}}", lint_reads_id(lint_job))),
            ),
            ("path".to_owned(), Value::Text(directory.to_string())),
        ],
        ..RenderedStep::generated()
    }
}

pub(crate) fn require_lint_reads(lint_job: &velnor_model::JobId) -> RenderedStep {
    RenderedStep {
        name: "Require lint-job reads artifact id".to_owned(),
        env: vec![(
            "VELNOR_EVIDENCE_ARTIFACT_ID".to_owned(),
            Value::Expr(format!("${{{{ {} }}}}", lint_reads_id(lint_job))),
        )],
        run: Some("velnor-ci validate-artifact-id".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn group_artifact(upload: &GroupUpload) -> RenderedStep {
    RenderedStep {
        name: format!("Upload {}", upload.name),
        condition: Some(format!(
            "${{{{ steps.{}.outcome == 'success' }}}}",
            stage_id(upload)
        )),
        uses: Some(UPLOAD_ARTIFACT.to_owned()),
        with: vec![
            ("name".to_owned(), Value::Text(upload.name.clone())),
            ("path".to_owned(), Value::Expr(stage_expression(upload))),
            (
                "retention-days".to_owned(),
                Value::Int(u64::from(upload.retention_days)),
            ),
            (
                "if-no-files-found".to_owned(),
                Value::Text("warn".to_owned()),
            ),
            ("overwrite".to_owned(), Value::Bool(true)),
        ],
        ..RenderedStep::generated()
    }
}

fn stage_id(upload: &GroupUpload) -> String {
    format!("artifact_stage_{}", upload.position)
}

fn stage_directory(upload: &GroupUpload) -> String {
    format!("velnor-artifacts/{}", upload.position)
}

fn stage_expression(upload: &GroupUpload) -> String {
    format!("${{{{ runner.temp }}}}/{}", stage_directory(upload))
}

pub(crate) fn group_stage(upload: &GroupUpload) -> RenderedStep {
    let mut run = format!(
        "velnor-ci artifacts stage --into \"$RUNNER_TEMP/{}\"",
        stage_directory(upload)
    );
    for path in &upload.paths {
        run.push_str(" --path ");
        run.push_str(&shell_word(path));
    }
    RenderedStep {
        id: Some(stage_id(upload)),
        name: format!("Stage {} for upload", upload.name),
        run: Some(run),
        ..RenderedStep::generated()
    }
}
