// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};
use velnor_ci::error::CiError;
use velnor_ci::github::{GitHub, release_by_tag_path, tag_ref_path};
use velnor_ci::release::PlainName;
use velnor_ci::release_family::GitHubPost;
use velnor_ci::release_notes::{ReleaseDraft, Underivable};
use velnor_ci::release_recover::{DraftListing, Expected, Recovery};

use crate::support::{FakeGitHub, repo};

const SHA: &str = "2222222222222222222222222222222222222222";
const RELEASES: &str = "/repos/tailrocks/velnor-new/releases?per_page=100&page=1";
const APP: &str = "velnor-release[bot]";

type Found = Result<Vec<(String, String)>, String>;
type Posted = Vec<(String, Value)>;

fn name(text: &str) -> PlainName {
    PlainName::new("package", text).unwrap_or_else(|e| unreachable!("{e}"))
}

fn tag(text: &str) -> PlainName {
    PlainName::tag(text).unwrap_or_else(|e| unreachable!("{e}"))
}

fn wanted(tag: &str, draft: Result<ReleaseDraft, Underivable>) -> Expected {
    Expected {
        tag: tag.to_owned(),
        lead: true,
        draft,
    }
}

fn cannot(reason: &str, prerelease: bool) -> Underivable {
    Underivable {
        reason: reason.to_owned(),
        prerelease,
    }
}

fn notes(body: &str) -> ReleaseDraft {
    ReleaseDraft {
        body: body.to_owned(),
        prerelease: false,
    }
}

fn expected() -> BTreeMap<String, Expected> {
    BTreeMap::from([
        (
            "app".to_owned(),
            wanted("app-v1.0.0", Ok(notes("app notes"))),
        ),
        (
            "tools".to_owned(),
            wanted("tools-v2.0.0", Ok(notes("tools notes"))),
        ),
    ])
}

fn release(tag: &str, draft: bool, login: &str, kind: &str) -> String {
    format!(
        r#"{{"id":7,"tag_name":"{tag}","draft":{draft},"author":{{"login":"{login}","type":"{kind}"}},"upload_url":"https://uploads.github.com/repos/tailrocks/velnor-new/releases/7/assets{{?name,label}}"}}"#
    )
}

struct Drafts<'a> {
    reads: &'a FakeGitHub,
    creator: &'a str,
    posted: Mutex<Posted>,
}

impl GitHub for Drafts<'_> {
    fn get(&self, path: &str) -> Result<String, CiError> {
        self.reads.get(path)
    }
}

impl GitHubPost for Drafts<'_> {
    fn post(&self, path: &str, json: &str) -> Result<String, CiError> {
        let sent: Value = serde_json::from_str(json).unwrap_or_else(|e| unreachable!("{e}"));
        let tag = sent["tag_name"].as_str().unwrap_or_default().to_owned();
        self.posted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((path.to_owned(), sent));
        Ok(release(&tag, true, self.creator, "Bot"))
    }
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

fn run(fake: &FakeGitHub, recorded: &[(&str, &str)]) -> Found {
    run_with(fake, DraftListing::Complete, recorded, &expected(), APP).0
}

fn run_with(
    fake: &FakeGitHub,
    listing: DraftListing,
    recorded: &[(&str, &str)],
    expected: &BTreeMap<String, Expected>,
    creator: &str,
) -> (Found, Posted) {
    run_verified(fake, listing, recorded, expected, creator, SHA)
}

fn run_verified(
    fake: &FakeGitHub,
    listing: DraftListing,
    recorded: &[(&str, &str)],
    expected: &BTreeMap<String, Expected>,
    creator: &str,
    verified: &str,
) -> (Found, Posted) {
    let recorded = recorded
        .iter()
        .map(|(package, tag_name)| (name(package), tag(tag_name)))
        .collect();
    let drafts = Drafts {
        reads: fake,
        creator,
        posted: Mutex::new(Vec::new()),
    };
    let found = Recovery {
        github: fake,
        drafts: &drafts,
        listing,
        repo: &repo(),
        app: &name("velnor-release"),
        verified,
    }
    .recover(expected, &recorded)
    .map(|found| {
        found
            .iter()
            .map(|(package, tag)| (package.to_string(), tag.to_string()))
            .collect()
    })
    .map_err(|e| e.to_string());
    let posted = drafts
        .posted
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    (found, posted)
}

fn app_draft(tag: &str) -> String {
    release(tag, true, APP, "Bot")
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
        &release("tools-v2.0.0", false, APP, "Bot"),
    );
    assert_eq!(run(&fake, &[]), Ok(Vec::new()));
}

#[test]
fn a_tag_with_no_release_at_all_gets_a_draft_the_app_creates_when_the_listing_is_complete() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    let wanted_app = BTreeMap::from([(
        "app".to_owned(),
        wanted(
            "app-v1.0.0",
            Ok(ReleaseDraft {
                body: "app notes".to_owned(),
                prerelease: true,
            }),
        ),
    )]);
    let (found, posted) = run_with(&fake, DraftListing::Complete, &[], &wanted_app, APP);
    assert_eq!(found, Ok(vec![("app".to_owned(), "app-v1.0.0".to_owned())]));
    assert_eq!(
        posted,
        [(
            "/repos/tailrocks/velnor-new/releases".to_owned(),
            json!({
                "tag_name": "app-v1.0.0",
                "target_commitish": SHA,
                "name": "app-v1.0.0",
                "body": "app notes",
                "draft": true,
                "prerelease": true,
            })
        )]
    );
}

#[test]
fn two_packages_sharing_one_orphan_tag_get_one_draft_with_the_lead_notes_and_both_are_recorded() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    let mut follower = wanted("app-v1.0.0", Ok(notes("follower notes")));
    follower.lead = false;
    let shared = BTreeMap::from([
        ("app".to_owned(), follower),
        (
            "tools".to_owned(),
            wanted("app-v1.0.0", Ok(notes("lead notes"))),
        ),
    ]);
    let (found, posted) = run_with(&fake, DraftListing::Complete, &[], &shared, APP);
    assert_eq!(
        found,
        Ok(vec![
            ("app".to_owned(), "app-v1.0.0".to_owned()),
            ("tools".to_owned(), "app-v1.0.0".to_owned()),
        ])
    );
    let bodies: Vec<&Value> = posted.iter().map(|(_, sent)| &sent["body"]).collect();
    assert_eq!(bodies, [&json!("lead notes")]);
}

#[test]
fn an_orphan_tag_on_another_commit_creates_no_draft_and_halts() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    let elsewhere = "3333333333333333333333333333333333333333";
    let (found, posted) = run_verified(
        &fake,
        DraftListing::Complete,
        &[("tools", "tools-v2.0.0")],
        &expected(),
        APP,
        elsewhere,
    );
    assert_eq!(
        found,
        Err(format!(
            "tag app-v1.0.0 is on {SHA}, not on the verified commit {elsewhere}; release pull requests must be squash-merged (or merged through a merge queue with squash) so the tag names the verified commit"
        ))
    );
    assert_eq!(posted, []);
}

#[test]
fn an_orphan_tag_whose_notes_cannot_be_derived_is_refused_with_the_manual_remedy() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    let mut unreadable = expected();
    unreadable.insert(
        "app".to_owned(),
        wanted(
            "app-v1.0.0",
            Err(cannot("CHANGELOG.md has no section for 1.0.0", true)),
        ),
    );
    let (found, posted) = run_with(
        &fake,
        DraftListing::Complete,
        &[("tools", "tools-v2.0.0")],
        &unreadable,
        APP,
    );
    let said = found.err().unwrap_or_default();
    assert!(
        said.contains("CHANGELOG.md has no section for 1.0.0"),
        "{said}"
    );
    assert!(
        said.contains("gh release create app-v1.0.0 --draft --prerelease --title app-v1.0.0"),
        "{said}"
    );
    assert_eq!(posted, []);
}

#[test]
fn a_release_somebody_else_created_for_an_orphan_tag_is_refused() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    let (found, _) = run_with(
        &fake,
        DraftListing::Complete,
        &[("tools", "tools-v2.0.0")],
        &expected(),
        "tailrocks-reviewer",
    );
    let said = found.err().unwrap_or_default();
    assert!(
        said.contains("did not create a draft release app-v1.0.0 by velnor-release[bot]"),
        "{said}"
    );
}

#[test]
fn a_tag_with_no_visible_release_is_skipped_when_the_listing_is_partial() {
    let mut fake = FakeGitHub::default();
    unpublished(&mut fake, "app-v1.0.0", &[]);
    let (found, posted) = run_with(
        &fake,
        DraftListing::Partial,
        &[("tools", "tools-v2.0.0")],
        &expected(),
        APP,
    );
    assert_eq!(found, Ok(Vec::new()));
    assert_eq!(posted, []);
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
