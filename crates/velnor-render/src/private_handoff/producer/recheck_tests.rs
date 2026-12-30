// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{PrivateSources, ReleaseAsset};

use super::{Guards, steps};

#[test]
fn producer_asset_rechecks_fail_closed_when_visibility_is_unavailable() {
    let sources = PrivateSources {
        app_id: "app".to_owned(),
        private_key: "key".to_owned(),
        environment: Some("private".to_owned()),
        signing_public_key: Some("public".to_owned()),
        owner: "acme".to_owned(),
        repositories: vec!["private".to_owned()],
        runner: None,
        hold: None,
    };
    let assets = [ReleaseAsset {
        owner: "acme".to_owned(),
        repo: "private".to_owned(),
        tag: "v1".to_owned(),
        name: "archive.tar".to_owned(),
        sha256: "a".repeat(64),
        dest: "target".to_owned(),
    }];
    let rendered = steps(
        &sources,
        &assets,
        &[],
        None,
        Guards {
            checked: false,
            saves: true,
            hold: None,
            ..Guards::default()
        },
    );
    let recheck = rendered
        .iter()
        .find(|step| step.id.as_deref() == Some("private_asset_producer_recheck_0"))
        .expect("producer recheck exists");
    assert_eq!(
        recheck.run.as_deref(),
        Some("velnor-ci cache private-recheck --fail-unavailable")
    );
    let save = rendered
        .iter()
        .find(|step| step.name == "Save the verified release asset archive.tar")
        .expect("producer save exists");
    assert!(
        save.condition
            .as_deref()
            .is_some_and(|condition| condition.contains("outputs.not_public == 'true'"))
    );
}
