// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::mbx_reports::{cargo, report, session};
use super::{ResultTest, fixture};
use std::collections::BTreeMap;
use velnor_ci::waste_evidence::{MbxCompilerWork, MbxSession};

const VERSION_6_REPORT: &str = r#"{
  "version": 6,
  "session_duration_ns": 27145500,
  "wrapper_phases_ns": {"lookup": 1200000, "materialize": 300000},
  "lookups": 4,
  "hits": 3,
  "misses": 1,
  "unconsulted": 2,
  "incremental_compilations": 0,
  "compiler_invocations_avoided": 3,
  "estimated_compiler_duration_avoided_ns": 4500000,
  "compiler": {
    "hit": {"invocations": 3, "duration_ns": 1200},
    "miss": {"invocations": 1, "duration_ns": 900}
  },
  "slow_compilations": [{"crate_name": "serde", "duration_ns": 812345}],
  "verifications": 0,
  "divergences": 0,
  "prefetched_actions": 0,
  "predictions_loaded": 6,
  "prefetch_runs": 1,
  "bypasses": {"compiler-query": 2, "unsupported-flag": 1},
  "downloaded_bytes": 0,
  "uploaded_bytes": 0,
  "background_uploads": 0,
  "background_upload_failures": 0,
  "remote_blob_pack_uploads": 0,
  "remote_blob_pack_upload_blobs": 0,
  "upload_drain_duration_ns": 0,
  "stored_bytes": 40960,
  "restored_output_files": 0,
  "restored_output_bytes": 0,
  "reflinked_output_files": 0,
  "reflinked_output_bytes": 0,
  "hardlinked_output_files": 0,
  "hardlinked_output_bytes": 0,
  "copied_output_files": 0,
  "copied_output_bytes": 0,
  "reused_output_files": 0,
  "reused_output_bytes": 0,
  "remote_failures": 0,
  "remote_skipped": 0,
  "remote_manifest_lookups": 0,
  "remote_action_lookups": 0,
  "remote_blob_requests": 0,
  "remote_blob_pack_requests": 0,
  "remote_blob_pack_blobs": 0,
  "remote_manifest_lookup_duration_ns": 0,
  "remote_action_lookup_duration_ns": 0,
  "remote_blob_transfer_duration_ns": 0,
  "local_cas_write_duration_ns": 150000,
  "prefetch_duration_ns": 0,
  "materialization_duration_ns": 0,
  "shared_state_restored_compilations": 0,
  "shared_state_fetched_bytes": 0,
  "shared_state_fetch_duration_ns": 0,
  "shared_state_unpacked_bytes": 0,
  "shared_state_unpack_duration_ns": 0,
  "shared_state_packed_units": 0,
  "shared_state_packed_bytes": 0,
  "shared_state_pack_duration_ns": 0
}"#;

#[test]
fn a_version_6_report_from_mbx_2_is_understood() -> ResultTest {
    understood("mbx-reports-schema-6", VERSION_6_REPORT)
}

#[test]
fn a_real_version_7_report_from_mbx_2_5_is_understood() -> ResultTest {
    let repo = fixture("mbx-reports-schema-7")?;
    cargo(
        &repo,
        "build",
        include_str!("../data/mbx_report/mbx-2.5.1.json"),
        "compiled",
    )?;
    let metrics = report(&repo)?;
    let work = |duration_ns| MbxCompilerWork {
        invocations: 1,
        duration_ns,
    };
    assert_eq!(
        metrics.mbx.sessions,
        [MbxSession {
            bypasses: BTreeMap::from([
                ("compiler-query".to_owned(), 2),
                ("standard-input".to_owned(), 1)
            ]),
            compiler: BTreeMap::from([
                ("miss".to_owned(), work(60_583_792)),
                ("unconsulted".to_owned(), work(202_884_208)),
            ]),
            ..session(1, 1, 3)
        }],
        "{metrics:?}"
    );
    assert_eq!(metrics.mbx.unparsed, 0);
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    Ok(())
}

fn understood(name: &str, body: &str) -> ResultTest {
    let repo = fixture(name)?;
    cargo(&repo, "build", body, "compiled")?;
    let metrics = report(&repo)?;
    let expected = MbxSession {
        bypasses: BTreeMap::from([
            ("compiler-query".to_owned(), 2),
            ("unsupported-flag".to_owned(), 1),
        ]),
        bypassed: 1,
        compiler: BTreeMap::from([
            (
                "hit".to_owned(),
                MbxCompilerWork {
                    invocations: 3,
                    duration_ns: 1200,
                },
            ),
            (
                "miss".to_owned(),
                MbxCompilerWork {
                    invocations: 1,
                    duration_ns: 900,
                },
            ),
        ]),
        ..session(3, 1, 2)
    };
    assert_eq!(metrics.mbx.sessions, [expected], "{metrics:?}");
    assert_eq!(metrics.mbx.unparsed, 0, "{metrics:?}");
    assert!(metrics.verification_errors.is_empty(), "{metrics:?}");
    Ok(())
}
