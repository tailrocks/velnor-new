// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{BotApp, FormulaName, TagForm, valid_asset_template};

#[test]
fn a_preview_tag_names_its_commit_only_when_it_is_forty_lower_case_hex_digits() {
    let forty = "0123456789abcdef0123456789abcdef01234567";
    let prefixed = TagForm::Prefixed {
        prefix: "tools-".to_owned(),
    };
    let table = [
        (TagForm::Preview, format!("preview-{forty}"), Some(forty)),
        (TagForm::Preview, "preview-abc".to_owned(), None),
        (TagForm::Preview, format!("preview-{forty}0"), None),
        (
            TagForm::Preview,
            format!("preview-{}", forty.to_uppercase()),
            None,
        ),
        (TagForm::Preview, format!("Preview-{forty}"), None),
        (TagForm::Preview, "v1.2.3".to_owned(), None),
        (TagForm::V, format!("preview-{forty}"), None),
        (TagForm::Bare, format!("preview-{forty}"), None),
        (prefixed, format!("preview-{forty}"), None),
    ];
    for (form, tag, expected) in &table {
        assert_eq!(form.commit_of(tag), *expected, "{form:?} {tag}");
    }
}

#[test]
fn the_tag_form_parser_accepts_exactly_the_four_documented_forms() {
    let tools = |prefix: &str| {
        Some(TagForm::Prefixed {
            prefix: prefix.to_owned(),
        })
    };
    let table = [
        ("v{{ version }}", Some(TagForm::V)),
        ("{{ version }}", Some(TagForm::Bare)),
        ("tools-v{{ version }}", tools("tools-")),
        ("my-tools-v{{ version }}", tools("my-tools-")),
        ("preview-{{ commit }}", Some(TagForm::Preview)),
        ("toolsv{{ version }}", None),
        ("Tools-v{{ version }}", None),
        ("tools--v{{ version }}", None),
        ("-v{{ version }}", None),
        ("v{{ version }}-rc", None),
        ("preview-{{ version }}", None),
        ("v1.2.3", None),
        ("", None),
    ];
    for (text, expected) in table {
        assert_eq!(TagForm::parse(text), expected, "{text:?}");
    }
}

#[test]
fn names_and_slugs_follow_their_grammars_at_their_length_limits() {
    let name_64 = format!("a{}", "b".repeat(63));
    let name_65 = format!("a{}", "b".repeat(64));
    for accepted in ["widget", "foo-2bar", "a", "tap", "a1", name_64.as_str()] {
        assert!(FormulaName::parse(accepted).is_ok(), "{accepted}");
    }
    for refused in [
        "1tool", "foo-", "foo--bar", "-foo", "Foo", "foo_bar", "", &name_65,
    ] {
        assert!(FormulaName::parse(refused).is_err(), "{refused}");
    }
    let app_34 = "a".repeat(34);
    let app_35 = "a".repeat(35);
    for accepted in ["acme-tap-bot", "a", "1-2", app_34.as_str()] {
        assert!(BotApp::parse(accepted).is_ok(), "{accepted}");
    }
    for refused in [
        "Acme",
        "acme_bot",
        "-acme",
        "acme-",
        "acme--bot",
        "",
        &app_35,
    ] {
        assert!(BotApp::parse(refused).is_err(), "{refused}");
    }
}

#[test]
fn an_asset_template_is_a_plain_tar_gz_name_once_the_version_is_expanded() {
    for accepted in [
        "widget.tar.gz",
        "widget-{{ version }}.tar.gz",
        "{{ version }}-widget.tar.gz",
        "w_1.2-x.tar.gz",
    ] {
        assert!(valid_asset_template(accepted), "{accepted}");
    }
    for refused in [
        ".widget.tar.gz",
        "-widget.tar.gz",
        "widget.zip",
        "widget.tgz",
        "dir/widget.tar.gz",
        "widget {{ version }}.tar.gz",
        "widget-{{ other }}.tar.gz",
        "",
    ] {
        assert!(!valid_asset_template(refused), "{refused}");
    }
}
