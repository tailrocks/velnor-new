// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_ci::github::{release_by_tag_path, tag_ref_path};
use velnor_ci::release::PlainName;
use velnor_ci::release_recover::{DraftListing, recover};

use crate::support::{FakeGitHub, repo};

const SHA: &str = "2222222222222222222222222222222222222222";
const RELEASES: &str = "/repos/tailrocks/velnor-new/releases?per_page=100&page=1";

fn name(text: &str) -> PlainName {
    PlainName::new("package", text).unwrap_or_else(|e| unreachable!("{e}"))
}

fn tag(text: &str) -> PlainName {
    PlainName::tag(text).unwrap_or_else(|e| unreachable!("{e}"))
}

fn expected() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("app".to_owned(), "app-v1.0.0".to_owned()),
        ("tools".to_owned(), "tools-v2.0.0".to_owned()),
    ])
}

fn release(tag: &str, draft: bool, login: &str, kind: &str) -> String {
    format!(
        r#"{{"id":7,"tag_name":"{tag}","draft":{draft},"author":{{"login":"{login}","type":"{kind}"}},"upload_url":"https://uploads.github.com/repos/tailrocks/velnor-new/releases/7/assets{{?name,label}}"}}"#
    )
}

fn tagged(fake: &mut FakeGitHub, tag: &str) {
    fake.respond(
        tag_ref_path(&repo(), tag),
        &format!(r#"{{"object":{{"type":"commit","sha":"{SHA}"}}}}"#),
    );
}

fn unpublished(fake: &mut FakeGitHub, tag: &str, releases: &[String]) {
    tagged(fake, tag);
    fake.missing(release_by_tag_path(&repo(), tag));
    fake.respond(RELEASES.to_owned(), &format!("[{}]", releases.join(",")));
}

fn run(fake: &FakeGitHub, recorded: &[(&str, &str)]) -> Result<Vec<(String, String)>, String> {
    run_listing(fake, DraftListing::Complete, recorded)
}

fn run_listing(
    fake: &FakeGitHub,
    listing: DraftListing,
    recorded: &[(&str, &str)],
) -> Result<Vec<(String, String)>, String> {
    let recorded = recorded
        .iter()
        .map(|(package, tag_name)| (name(package), tag(tag_name)))
        .collect();
    recover(
        fake,
        fake,
        listing,
        &repo(),
        &name("velnor-release"),
        &expected(),
        &recorded,
    )
    .map(|found| {
        found
            .iter()
            .map(|(package, tag)| (package.to_string(), tag.to_string()))
            .collect()
    })
    .map_err(|e| e.to_string())
}

fn app_draft(tag: &str) -> String {
    release(tag, true, "velnor-release[bot]", "Bot")
}

#[test]
fn a_draft_the_app_created_for_a_tag_release_plz_skipped_is_recovered() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[app_draft("app-v1.0.0")]);
    assert_eq!(
        run(&fake, &[("tools", "tools-v2.0.0")]),
        Ok(vec![("app".to_owned(), "app-v1.0.0".to_owned())])
    );
}

#[test]
fn every_package_release_plz_did_not_record_is_recovered_when_it_has_a_draft() {
    let mut fake = FakeGitHub::default();
    let drafts = [app_draft("app-v1.0.0"), app_draft("tools-v2.0.0")];
    unpublished(&mut fake, "app-v1.0.0", &drafts);
    unpublished(&mut fake, "tools-v2.0.0", &drafts);
    assert_eq!(
        run(&fake, &[]),
        Ok(vec![
            ("app".to_owned(), "app-v1.0.0".to_owned()),
            ("tools".to_owned(), "tools-v2.0.0".to_owned()),
        ])
    );
}

#[test]
fn a_recorded_package_is_not_looked_at_again() {
    let fake = FakeGitHub::default();
    assert_eq!(
        run(&fake, &[("app", "app-v1.0.0"), ("tools", "tools-v2.0.0")]),
        Ok(Vec::new())
    );
}

#[test]
fn a_tag_that_does_not_exist_or_a_release_already_published_recovers_nothing() {
    let mut fake = FakeGitHub::default();
    fake.missing(tag_ref_path(&repo(), "app-v1.0.0"));
    tagged(&mut fake, "tools-v2.0.0");
    fake.respond(
        release_by_tag_path(&repo(), "tools-v2.0.0"),
        &release("tools-v2.0.0", false, "velnor-release[bot]", "Bot"),
    );
    assert_eq!(run(&fake, &[]), Ok(Vec::new()));
}

#[test]
fn a_tag_with_no_release_at_all_is_refused_when_the_listing_is_complete() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    assert!(run(&fake, &[("tools", "tools-v2.0.0")]).is_err());
}

#[test]
fn a_tag_with_no_visible_release_is_skipped_when_the_listing_is_partial() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    assert_eq!(
        run_listing(&fake, DraftListing::Partial, &[("tools", "tools-v2.0.0")]),
        Ok(Vec::new())
    );
}

#[test]
fn a_draft_somebody_else_created_or_a_second_draft_is_refused() {
    let mut fake = FakeGitHub::default();
    unpublished(
        &mut fake,
        "app-v1.0.0",
        &[release("app-v1.0.0", true, "tailrocks-reviewer", "User")],
    );
    assert_eq!(
        run(&fake, &[("tools", "tools-v2.0.0")]),
        Err("draft release app-v1.0.0 (7) was created by tailrocks-reviewer (User), not by velnor-release[bot]".to_owned())
    );
    let mut fake = FakeGitHub::default();
    unpublished(
        &mut fake,
        "app-v1.0.0",
        &[app_draft("app-v1.0.0"), app_draft("app-v1.0.0")],
    );
    let said = run(&fake, &[("tools", "tools-v2.0.0")])
        .err()
        .unwrap_or_default();
    assert!(
        said.starts_with("2 draft releases have the tag app-v1.0.0"),
        "{said}"
    );
}

#[test]
fn a_failed_lookup_that_is_not_a_missing_page_is_refused() {
    let fake = FakeGitHub::default();
    let said = run(&fake, &[("tools", "tools-v2.0.0")])
        .err()
        .unwrap_or_default();
    assert!(said.contains("no recorded response"), "{said}");
}
