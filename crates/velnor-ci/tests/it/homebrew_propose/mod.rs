// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod cases;
mod cask;
mod harness;
mod preview;
mod redaction;
mod refusals;
mod server;
mod server_graphql;

use serde_json::json;
use velnor_ci::homebrew_propose::{
    BotIdentity, CommitMeta, DiffTreeEntry, FormulaBranch, GraphqlAutoMerge, GraphqlPullState,
    check_ordering, git_extraheader_key, git_extraheader_value, mask_lines, parse_diff_tree_raw,
    parse_pull_graphql, pr_body, pr_url, redact_diagnostic, remote_url, require_mutation_field,
    validate_candidate_entries, validate_proposal_commit, validate_server_url,
};
use velnor_release::homebrew::{Decision, Existing, FormulaVersion, Version};
use velnor_release::{FormulaConfig, FormulaName, SourceRepo, TapRepo, parse_config};

use crate::homebrew_update::world::{TASKROCK_IDENTITY, World, document, platforms};

fn taskrock_formula() -> FormulaConfig {
    let config = parse_config(&document(TASKROCK_IDENTITY, &platforms("taskrock")))
        .unwrap_or_else(|e| unreachable!("{e}"));
    config
        .formulas
        .into_iter()
        .next()
        .unwrap_or_else(|| unreachable!("formula"))
}

fn bot() -> BotIdentity {
    BotIdentity {
        slug: "velnor-tap-bot".to_owned(),
        id: 123_456,
    }
}

#[test]
fn formula_branch_ref_validation_accepts_only_velnor_formula_refs() {
    let name = FormulaName::parse("taskrock").unwrap_or_else(|e| unreachable!("{e}"));
    let built = FormulaBranch::for_formula(&name);
    assert_eq!(built.as_ref_name(), "refs/heads/velnor/formula/taskrock");
    assert_eq!(built.branch_name(), "velnor/formula/taskrock");

    let parsed = FormulaBranch::parse_ref("refs/heads/velnor/formula/taskrock")
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(parsed, built);

    for bad in [
        "refs/heads/main",
        "refs/heads/velnor/formula/taskrock/extra",
        "refs/heads/velnor/formula/",
        "refs/heads/velnor/formula/BadName",
        "refs/tags/velnor/formula/taskrock",
        "velnor/formula/taskrock",
    ] {
        assert!(FormulaBranch::parse_ref(bad).is_err(), "{bad}");
    }
}

#[test]
fn bot_identity_formats_login_email_trailer_and_message() {
    let name = FormulaName::parse("taskrock").unwrap_or_else(|e| unreachable!("{e}"));
    let version =
        FormulaVersion::Stable(Version::parse("0.4.1").unwrap_or_else(|| unreachable!("version")));
    let b = bot();
    assert_eq!(b.login(), "velnor-tap-bot[bot]");
    assert_eq!(
        b.email(),
        "123456+velnor-tap-bot[bot]@users.noreply.github.com"
    );
    assert_eq!(
        b.trailer(),
        "Signed-off-by: velnor-tap-bot[bot] <123456+velnor-tap-bot[bot]@users.noreply.github.com>"
    );
    assert_eq!(b.commit_subject(&name, &version), "taskrock 0.4.1");
    assert_eq!(
        b.commit_message(&name, &version),
        "taskrock 0.4.1\n\nSigned-off-by: velnor-tap-bot[bot] <123456+velnor-tap-bot[bot]@users.noreply.github.com>\n"
    );
}

#[test]
fn server_url_and_remote_validation_rejects_unsafe_origins() {
    assert_eq!(
        validate_server_url("https://github.com/").unwrap_or_else(|e| unreachable!("{e}")),
        "https://github.com"
    );
    assert_eq!(
        validate_server_url("file:///tmp/remotes/").unwrap_or_else(|e| unreachable!("{e}")),
        "file:///tmp/remotes"
    );
    let tap = TapRepo::parse("tailrocks/homebrew-tap").unwrap_or_else(|| unreachable!("tap"));
    assert_eq!(
        remote_url("https://github.com", &tap).unwrap_or_else(|e| unreachable!("{e}")),
        "https://github.com/tailrocks/homebrew-tap.git"
    );
    assert_eq!(
        remote_url("file:///tmp/remotes", &tap).unwrap_or_else(|e| unreachable!("{e}")),
        "file:///tmp/remotes/tailrocks/homebrew-tap.git"
    );
    assert_eq!(
        pr_url("https://github.com", &tap, 42).unwrap_or_else(|e| unreachable!("{e}")),
        "https://github.com/tailrocks/homebrew-tap/pull/42"
    );
    assert!(pr_url("https://github.com", &tap, 0).is_err());

    let src = SourceRepo::parse("tailrocks/taskrock").unwrap_or_else(|| unreachable!("source"));
    assert_eq!(
        pr_body(&src, "v0.4.1"),
        "Source release: https://github.com/tailrocks/taskrock/releases/tag/v0.4.1"
    );

    let userinfo_url = ["https://", "user", ":", "pass", "@github.com"].concat();
    for bad in [
        "",
        "http://github.com",
        userinfo_url.as_str(),
        "https://token@github.com",
        "https://github.com/path",
        "https://github.com?a=1",
        "https://github.com#frag",
        "https://github.com ",
        "file://relative/path",
        "file://",
        "ssh://git@github.com",
    ] {
        assert!(validate_server_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn secret_masking_and_redaction_strips_both_raw_and_encoded_tokens() {
    let token = "ghs_short_secret_token_99";
    let (encoded, header) = git_extraheader_value(token);
    assert!(header.starts_with("AUTHORIZATION: basic "));
    assert_eq!(
        git_extraheader_key("https://github.com/a/homebrew-b.git"),
        "http.https://github.com/a/homebrew-b.git.extraheader"
    );
    let masks = mask_lines(token, &encoded);
    assert!(masks.contains(&format!("::add-mask::{encoded}\n")));
    assert!(masks.contains(&format!("::add-mask::{token}\n")));

    let raw_err = format!("fatal: auth {header}\nnext {token}");
    let clean = redact_diagnostic(&raw_err, &[token, &encoded]);
    assert!(!clean.contains(token));
    assert!(!clean.contains(&encoded));
    assert!(!clean.contains('\n'));
}

#[test]
fn diff_tree_and_proposal_commit_validation_enforce_tree_and_identity() {
    let parsed = parse_diff_tree_raw(
        b":100644 100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb A\0Formula/taskrock.rb\0",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        parsed,
        vec![DiffTreeEntry {
            new_mode: "100644".to_owned(),
            status: "A".to_owned(),
            path: "Formula/taskrock.rb".to_owned(),
        }]
    );

    let formula = taskrock_formula();
    let expected = World::taskrock().expected("taskrock");
    let b = bot();
    let version =
        FormulaVersion::Stable(Version::parse("0.4.1").unwrap_or_else(|| unreachable!("version")));
    let msg = b.commit_message(&formula.name, &version);
    let login = b.login();
    let email = b.email();
    let meta = CommitMeta {
        author_name: &login,
        author_email: &email,
        committer_name: &login,
        committer_email: &email,
        message: &msg,
    };
    let diff = b":100644 100644 0000000000000000000000000000000000000000 1111111111111111111111111111111111111111 A\0Formula/taskrock.rb\0";
    let (_, found_ver) = validate_proposal_commit(&formula, diff, &meta, expected.as_bytes(), &b)
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(found_ver, version);

    let extra_file_diff =
        b":100644 100644 0000 1111 A\0Formula/taskrock.rb\0:100644 100644 0000 1111 A\0README.md\0";
    assert!(
        validate_proposal_commit(&formula, extra_file_diff, &meta, expected.as_bytes(), &b)
            .is_err()
    );
}

#[test]
fn candidate_entries_and_graphql_helpers_enforce_contracts() {
    let config = parse_config(&document(TASKROCK_IDENTITY, &platforms("taskrock")))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let expected = World::taskrock().expected("taskrock");
    let candidates = validate_candidate_entries(
        vec![(
            "Formula/taskrock.rb".to_owned(),
            expected.as_bytes().to_vec(),
        )],
        &config,
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].identity.version.to_string(), "0.4.1");

    let formula = &config.formulas[0];
    let older = expected.replace("v0.4.1", "v0.4.0");
    let present_newer =
        Existing::classify(&expected, formula).unwrap_or_else(|e| unreachable!("{e}"));
    let v_older =
        FormulaVersion::Stable(Version::parse("0.4.0").unwrap_or_else(|| unreachable!("version")));
    assert!(check_ordering(&present_newer, &older, formula, &v_older).is_err());

    let present_older = Existing::classify(&older, formula).unwrap_or_else(|e| unreachable!("{e}"));
    let v_newer =
        FormulaVersion::Stable(Version::parse("0.4.1").unwrap_or_else(|| unreachable!("version")));
    assert_eq!(
        check_ordering(&present_older, &expected, formula, &v_newer)
            .unwrap_or_else(|e| unreachable!("{e}")),
        Decision::Write
    );

    let gql_payload = json!({
        "data": {
            "repository": {
                "pullRequest": {
                    "id": "PR_123",
                    "headRefOid": "abc",
                    "mergeStateStatus": "BLOCKED",
                    "autoMergeRequest": {
                        "mergeMethod": "SQUASH",
                        "commitHeadline": "taskrock 0.4.1",
                        "commitBody": "Signed-off-by: x"
                    }
                }
            }
        }
    });
    let state = parse_pull_graphql(&gql_payload).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        state,
        GraphqlPullState {
            id: "PR_123".to_owned(),
            head_ref_oid: "abc".to_owned(),
            merge_state_status: "BLOCKED".to_owned(),
            auto_merge_request: Some(GraphqlAutoMerge {
                merge_method: "SQUASH".to_owned(),
                commit_headline: Some("taskrock 0.4.1".to_owned()),
                commit_body: Some("Signed-off-by: x".to_owned()),
            }),
        }
    );
    assert!(state.matches_request("taskrock 0.4.1", "Signed-off-by: x"));
    assert!(!state.matches_request("taskrock 0.4.2", "Signed-off-by: x"));
    assert!(require_mutation_field(&json!({"data": {"ok": {"id": "1"}}}), "/data/ok/id").is_ok());
    assert!(require_mutation_field(&json!({"data": {"ok": null}}), "/data/ok/id").is_err());
}
