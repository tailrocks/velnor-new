// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[cfg(test)]
mod tests {
    use super::super::*;

    fn workflow(relay_needs_recipient: bool) -> RenderedWorkflow {
        let recipient = |id: &str| RenderedJob {
            id: id.to_owned(),
            timeout_minutes: 30,
            steps: vec![RenderedStep {
                id: Some(crate::private_handoff::KEY_STEP.to_owned()),
                ..RenderedStep::generated()
            }],
            ..RenderedJob::default()
        };
        let relay = RenderedJob {
            id: "relay".to_owned(),
            needs: relay_needs_recipient
                .then(|| "recipient-one".to_owned())
                .into_iter()
                .collect(),
            ..RenderedJob::default()
        };
        let producer = RenderedJob {
            id: velnor_model::PRIVATE_SOURCES_JOB.to_string(),
            needs: vec!["relay".to_owned()],
            ..RenderedJob::default()
        };
        RenderedWorkflow {
            jobs: vec![
                producer,
                relay,
                recipient("recipient-one"),
                recipient("recipient-two"),
            ],
        }
    }

    #[test]
    fn private_sources_cycle_names_the_recipient_dependency_path() {
        let Err(violations) = check_rules(&workflow(true)) else {
            unreachable!("a producer that needs a recipient must be refused")
        };

        assert!(violations.iter().any(|violation| {
            violation.job == velnor_model::PRIVATE_SOURCES_JOB_NAME
                && violation.rule
                    == Rule::PrivateSourcesCycle(vec![
                        velnor_model::PRIVATE_SOURCES_JOB_NAME.to_owned(),
                        "relay".to_owned(),
                        "recipient-one".to_owned(),
                    ])
        }));
    }

    #[test]
    fn private_sources_without_a_recipient_dependency_passes() {
        let violations = check_rules(&workflow(false)).err().unwrap_or_default();
        assert!(
            !violations
                .iter()
                .any(|violation| matches!(violation.rule, Rule::PrivateSourcesCycle(_))),
            "{violations:?}"
        );
    }

    #[test]
    fn duplicate_job_ids_and_artifact_names_are_refused() {
        let job = |id: &str, art: &str| RenderedJob {
            id: id.to_owned(),
            timeout_minutes: 30,
            steps: vec![RenderedStep {
                name: format!("Upload {art}"),
                uses: Some(crate::steps::UPLOAD_ARTIFACT.to_owned()),
                with: vec![("name".to_owned(), Value::Text(art.to_owned()))],
                ..RenderedStep::generated()
            }],
            ..RenderedJob::default()
        };
        let distinct = RenderedWorkflow {
            jobs: vec![job("build-one", "art-one"), job("build-two", "art-two")],
        };
        assert_eq!(check_rules(&distinct), Ok(()));

        let dup = RenderedWorkflow {
            jobs: vec![
                job("build-one", "shared-art"),
                job("build-one", "shared-art"),
            ],
        };
        let Err(violations) = check_rules(&dup) else {
            unreachable!("duplicate job id and artifact name must be refused");
        };
        assert!(
            violations
                .iter()
                .any(|violation| violation.rule == Rule::DuplicateJobId("build-one".to_owned()))
        );
        assert!(violations.iter().any(|violation| {
            violation.rule == Rule::DuplicateArtifactName("shared-art".to_owned())
        }));

        let case_dup = RenderedWorkflow {
            jobs: vec![job("build-App", "art-a"), job("build-app", "art-b")],
        };
        let Err(case_violations) = check_rules(&case_dup) else {
            unreachable!("case-insensitive duplicate job id must be refused");
        };
        assert!(
            case_violations
                .iter()
                .any(|violation| violation.rule == Rule::DuplicateJobId("build-app".to_owned()))
        );
    }
}
