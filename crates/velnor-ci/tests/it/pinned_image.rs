// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::support::fresh_dir;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use velnor_ci::error::CiError;
use velnor_ci::github::GitHub;
use velnor_ci::image_candidate::hashing::sha256_hex;
use velnor_ci::image_deploy::verify_pinned::{ImageVerifyPinnedArgs, binary, evidence, verify};
use velnor_ci::io::image_deploy::pinned::stage;

const SOURCE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CHECKOUT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const BASE: &str = "cccccccccccccccccccccccccccccccccccccccc";
const TREE: &str = "dddddddddddddddddddddddddddddddddddddddd";
const ROOT: &str = "/repos/owner/repo";
fn digest(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}
fn zip(name: &str, content: &[u8]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .write_all(content)
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner()
}
struct Fake(BTreeMap<String, Value>);
impl GitHub for Fake {
    fn get(&self, path: &str) -> Result<String, CiError> {
        self.0
            .get(path)
            .map(Value::to_string)
            .ok_or_else(|| CiError::new(format!("missing {path}")))
    }
}
fn fixture(out: std::path::PathBuf, archive: &[u8]) -> (ImageVerifyPinnedArgs, Fake) {
    let args = ImageVerifyPinnedArgs {
        repo: "owner/repo".into(),
        source_sha: SOURCE.into(),
        checkout_sha: CHECKOUT.into(),
        tree_sha: TREE.into(),
        pull_request: 3,
        image_run_id: 4,
        ci_run_id: 5,
        image_attempt: 1,
        ci_attempt: 1,
        image_workflow: ".github/workflows/image.yml".into(),
        ci_workflow: ".github/workflows/ci.yml".into(),
        image_build_job: "build".into(),
        image_check_job: "image check".into(),
        required_job: "Required".into(),
        artifact_id: 6,
        artifact_name: "image".into(),
        archive_sha256: digest(archive),
        binary: "app".into(),
        binary_sha256: digest(b"verified binary"),
        out,
    };
    let run = |id, path: &str| json!({"id":id,"run_attempt":1,"repository":{"id":7},"head_repository":{"id":7},"event":"pull_request","head_sha":SOURCE,"path":path,"status":"completed","conclusion":"success"});
    let job = |name| json!({"name":name,"status":"completed","conclusion":"success"});
    let map = BTreeMap::from([
        (ROOT.into(), json!({"id":7})),
        (
            format!("{ROOT}/pulls/3"),
            json!({"number":3,"merged_at":"2026-01-01T00:00:00Z","merge_commit_sha":SOURCE,"head":{"sha":SOURCE,"repo":{"id":7}},"base":{"sha":BASE,"repo":{"id":7}}}),
        ),
        (
            format!("{ROOT}/commits/{SOURCE}"),
            json!({"sha":SOURCE,"commit":{"tree":{"sha":TREE}}}),
        ),
        (
            format!("{ROOT}/commits/{CHECKOUT}"),
            json!({"sha":CHECKOUT,"commit":{"tree":{"sha":TREE}},"parents":[{"sha":BASE},{"sha":SOURCE}]}),
        ),
        (
            format!("{ROOT}/actions/runs/4"),
            run(4, ".github/workflows/image.yml"),
        ),
        (
            format!("{ROOT}/actions/runs/5"),
            run(5, ".github/workflows/ci.yml"),
        ),
        (
            format!("{ROOT}/actions/runs/4/attempts/1/jobs?per_page=100&page=1"),
            json!({"total_count":2,"jobs":[job("build"),job("image check")]}),
        ),
        (
            format!("{ROOT}/actions/runs/5/attempts/1/jobs?per_page=100&page=1"),
            json!({"total_count":1,"jobs":[job("Required")]}),
        ),
        (
            format!("{ROOT}/actions/artifacts/6"),
            json!({"id":6,"name":"image","size_in_bytes":archive.len(),"digest":format!("sha256:{}",digest(archive)),"expired":false,"workflow_run":{"id":4,"repository_id":7,"head_repository_id":7,"head_sha":SOURCE}}),
        ),
    ]);
    (args, Fake(map))
}
fn field<'a>(fake: &'a mut Fake, path: &str) -> &'a mut Value {
    fake.0
        .get_mut(&format!("{ROOT}{path}"))
        .unwrap_or_else(|| unreachable!())
}
#[test]
fn pinned_evidence_and_artifact_stage_the_exact_binary() {
    let dir = fresh_dir("pinned-image", "verified");
    let archive = zip("app", b"verified binary");
    let (args, fake) = fixture(dir.join("out"), &archive);
    let bytes = verify(&fake, &args, |_| Ok(archive)).unwrap_or_else(|e| unreachable!("{e}"));
    stage(&args.out, &args.binary, &bytes).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        std::fs::read(args.out.join("app")).unwrap_or_else(|e| unreachable!("{e}")),
        b"verified binary"
    );
}
#[test]
fn refuses_mismatched_source_run_job_or_artifact_evidence() {
    let dir = fresh_dir("pinned-image", "evidence");
    let archive = zip("app", b"verified binary");
    for (path, pointer, value) in [
        ("/pulls/3", "/merged_at", Value::Null),
        ("/pulls/3", "/merge_commit_sha", json!(BASE)),
        ("/pulls/3", "/head/sha", json!(BASE)),
        ("/pulls/3", "/head/repo/id", json!(8)),
        (
            "/commits/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "/parents/0/sha",
            json!(SOURCE),
        ),
        (
            "/commits/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "/commit/tree/sha",
            json!(BASE),
        ),
        ("/actions/runs/4", "/repository/id", json!(8)),
        ("/actions/runs/4", "/event", json!("push")),
        ("/actions/runs/4", "/head_sha", json!(BASE)),
        ("/actions/runs/4", "/path", json!("other")),
        ("/actions/runs/4", "/run_attempt", json!(2)),
        ("/actions/runs/5", "/conclusion", json!("failure")),
        (
            "/actions/runs/4/attempts/1/jobs?per_page=100&page=1",
            "/jobs/1/conclusion",
            json!("failure"),
        ),
        ("/actions/artifacts/6", "/name", json!("other")),
        ("/actions/artifacts/6", "/expired", json!(true)),
        ("/actions/artifacts/6", "/digest", json!("sha256:wrong")),
        ("/actions/artifacts/6", "/workflow_run/id", json!(5)),
        (
            "/actions/artifacts/6",
            "/workflow_run/repository_id",
            json!(8),
        ),
    ] {
        let (args, mut fake) = fixture(dir.join("out"), &archive);
        *field(&mut fake, path)
            .pointer_mut(pointer)
            .unwrap_or_else(|| unreachable!()) = value;
        let downloaded = std::cell::Cell::new(false);
        assert!(
            verify(&fake, &args, |_| {
                downloaded.set(true);
                Ok(archive.clone())
            })
            .is_err(),
            "accepted {path} {pointer}"
        );
        assert!(!downloaded.get());
        assert!(!args.out.exists());
    }
}
#[test]
fn refuses_bad_archives_and_preserves_existing_destination() {
    let dir = fresh_dir("pinned-image", "archive");
    let archive = zip("app", b"verified binary");
    let (mut args, _) = fixture(dir.join("out"), &archive);
    let mut corrupted = archive.clone();
    corrupted[0] ^= 1;
    assert!(binary(&args, &corrupted, archive.len() as u64).is_err());
    assert!(!args.out.exists());
    let wrong_name = zip("../app", b"verified binary");
    args.archive_sha256 = digest(&wrong_name);
    assert!(binary(&args, &wrong_name, wrong_name.len() as u64).is_err());
    assert!(!args.out.exists());
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink(
            "app",
            "verified binary",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let symlink = writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner();
    args.archive_sha256 = digest(&symlink);
    assert!(binary(&args, &symlink, symlink.len() as u64).is_err());
    assert!(!args.out.exists());
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["app", "extra"] {
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(b"verified binary")
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    let multiple = writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner();
    args.archive_sha256 = digest(&multiple);
    assert!(binary(&args, &multiple, multiple.len() as u64).is_err());
    assert!(!args.out.exists());
    args.archive_sha256 = digest(&archive);
    args.binary_sha256 = digest(b"other");
    assert!(binary(&args, &archive, archive.len() as u64).is_err());
    assert!(!args.out.exists());
    args.binary_sha256 = digest(b"verified binary");
    std::fs::create_dir(&args.out).unwrap_or_else(|e| unreachable!("{e}"));
    std::fs::write(args.out.join("existing"), b"keep").unwrap_or_else(|e| unreachable!("{e}"));
    assert!(stage(&args.out, &args.binary, b"verified binary").is_err());
    assert_eq!(
        std::fs::read(args.out.join("existing")).unwrap_or_else(|e| unreachable!("{e}")),
        b"keep"
    );
}

#[test]
fn reads_all_job_pages_before_accepting_evidence() {
    let dir = fresh_dir("pinned-image", "pagination");
    let archive = zip("app", b"verified binary");
    let (args, mut fake) = fixture(dir.join("out"), &archive);
    let mut first = vec![json!({"name":"build","status":"completed","conclusion":"success"})];
    first.extend((0..99).map(
        |n| json!({"name":format!("unrelated-{n}"),"status":"completed","conclusion":"success"}),
    ));
    *field(
        &mut fake,
        "/actions/runs/4/attempts/1/jobs?per_page=100&page=1",
    ) = json!({"total_count":101,"jobs":first});
    let path = "/actions/runs/4/attempts/1/jobs?per_page=100&page=2";
    fake.0.insert(format!("{ROOT}{path}"), json!({"total_count":101,"jobs":[{"name":"image check","status":"completed","conclusion":"success"}]}));
    assert!(evidence(&fake, &args).is_ok());
    field(&mut fake, path)["jobs"][0]["conclusion"] = json!("failure");
    assert!(evidence(&fake, &args).is_err());
}
