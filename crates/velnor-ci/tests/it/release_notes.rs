// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::release_notes::{ReleaseDraft, Underivable, release_draft, releases};

const CHANGELOG: &str = "# Changelog\n\n## [Unreleased]\n\n- later\n\n## [1.2.0](https://example.test/compare) - 2026-12-06\n\n### Added\n\n```sh\n## not a heading\n```\n\n- new\n\n## [1.1.0] - 2026-11-01\n\n- old\n";

fn draft(config: &str, version: &str, changelog: &str) -> Result<ReleaseDraft, String> {
    release_draft(config, "app", version, || Ok(changelog.to_owned()))
        .map_err(|cannot| cannot.reason)
}

#[test]
fn the_notes_are_the_changelog_section_of_the_version_and_nothing_else() {
    assert_eq!(
        draft("[workspace]\n", "1.2.0", CHANGELOG),
        Ok(ReleaseDraft {
            body: "### Added\n\n```sh\n## not a heading\n```\n\n- new".to_owned(),
            prerelease: false,
        })
    );
    assert_eq!(
        draft("[workspace]\n", "1.1.0", CHANGELOG).map(|release| release.body),
        Ok("- old".to_owned())
    );
}

#[test]
fn release_draft_uses_only_the_requested_version_section() {
    let changelog = "## 1.3.0\n\n- next\n\n## 1.2.0\n\n- requested\n\n```md\n## 1.1.0\n```\n\n## 1.1.0\n\n- old\n";
    assert_eq!(
        draft("[workspace]\n", "1.2.0", changelog),
        Ok(ReleaseDraft {
            body: "- requested\n\n```md\n## 1.1.0\n```".to_owned(),
            prerelease: false,
        })
    );
}

#[test]
fn a_version_the_changelog_lacks_or_lists_twice_has_no_notes() {
    assert_eq!(
        draft("", "1.2", CHANGELOG),
        Err("CHANGELOG.md has no section for 1.2".to_owned())
    );
    let twice = format!("{CHANGELOG}\n## 1.1.0\n\n- again\n");
    assert_eq!(
        draft("", "1.1.0", &twice),
        Err("CHANGELOG.md has more than one section for 1.1.0".to_owned())
    );
}

#[test]
fn the_release_type_decides_the_prerelease_flag() {
    let changelog = "## 2.0.0-rc.1\n\n- candidate\n";
    for (config, expected) in [
        ("", false),
        ("[workspace]\ngit_release_type = \"prod\"\n", false),
        ("[workspace]\ngit_release_type = \"pre\"\n", true),
        ("[workspace]\ngit_release_type = \"auto\"\n", true),
        (
            "[workspace]\ngit_release_type = \"pre\"\n[[package]]\nname = \"app\"\ngit_release_type = \"prod\"\n",
            false,
        ),
    ] {
        assert_eq!(
            draft(config, "2.0.0-rc.1", changelog).map(|release| release.prerelease),
            Ok(expected),
            "{config}"
        );
    }
    assert_eq!(
        draft(
            "[workspace]\ngit_release_type = \"auto\"\n",
            "2.0.0",
            "## 2.0.0\n"
        )
        .map(|release| release.prerelease),
        Ok(false)
    );
}

#[test]
fn a_setting_only_release_plz_can_apply_leaves_the_tag_to_a_person() {
    for key in [
        "git_release_body = \"x\"",
        "git_release_name = \"x\"",
        "git_release_latest = true",
        "changelog_path = \"x\"",
    ] {
        for config in [
            format!("[workspace]\n{key}\n"),
            format!("[[package]]\nname = \"app\"\n{key}\n"),
        ] {
            let said = draft(&config, "1.2.0", CHANGELOG).err().unwrap_or_default();
            assert!(
                said.contains(key.split(' ').next().unwrap_or_default()),
                "{said}"
            );
        }
    }
    assert!(
        draft(
            "[[package]]\nname = \"other\"\ngit_release_body = \"x\"\n",
            "1.2.0",
            CHANGELOG
        )
        .is_ok()
    );
}

#[test]
fn a_changelog_release_plz_does_not_update_gives_an_empty_body_without_reading_it() {
    assert_eq!(
        release_draft(
            "[workspace]\nchangelog_update = false\n",
            "app",
            "1.2.0",
            || Err("unreadable".to_owned())
        ),
        Ok(ReleaseDraft {
            body: String::new(),
            prerelease: false,
        })
    );
    assert_eq!(
        release_draft("", "app", "1.2.0", || Err(
            "cannot read CHANGELOG.md".to_owned()
        )),
        Err(Underivable {
            reason: "cannot read CHANGELOG.md".to_owned(),
            prerelease: false,
        })
    );
}

#[test]
fn an_underivable_release_still_says_whether_it_is_a_prerelease() {
    assert_eq!(
        release_draft(
            "[workspace]\ngit_release_type = \"pre\"\n",
            "app",
            "1.2.0",
            || Err("cannot read CHANGELOG.md".to_owned())
        ),
        Err(Underivable {
            reason: "cannot read CHANGELOG.md".to_owned(),
            prerelease: true,
        })
    );
    assert_eq!(
        release_draft(
            "[workspace]\ngit_release_type = \"pre\"\ngit_release_body = \"x\"\n",
            "app",
            "1.2.0",
            || Ok(String::new())
        )
        .map_err(|cannot| cannot.prerelease),
        Err(true)
    );
}

#[test]
fn a_fence_closes_only_on_the_same_mark_with_at_least_its_length() {
    let changelog = "## 1.0.0\n\n````md\n```\n# not a title\n```\n## not a title either\n````\n\n~~~\n```\n## inside tildes\n~~~\n\n- after\n\n## 0.9.0\n\n- old\n";
    assert_eq!(
        draft("", "1.0.0", changelog),
        Ok(ReleaseDraft {
            body: "````md\n```\n# not a title\n```\n## not a title either\n````\n\n~~~\n```\n## inside tildes\n~~~\n\n- after".to_owned(),
            prerelease: false,
        })
    );
}

#[test]
fn only_a_package_that_turns_its_release_off_follows_a_lead() {
    assert!(releases("[workspace]\n", "app"));
    assert!(releases(
        "[[package]]\nname = \"app\"\ngit_release_enable = true\n",
        "app"
    ));
    assert!(!releases(
        "[[package]]\nname = \"app\"\ngit_release_enable = false\n",
        "app"
    ));
    assert!(releases(
        "[[package]]\nname = \"other\"\ngit_release_enable = false\n",
        "app"
    ));
}
