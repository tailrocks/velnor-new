// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::{
    CrateMetadata, ManifestShape, Version, expand_asset_template, inspect_manifest,
    looks_like_date_version,
};
use velnor_release::{HomebrewError, TagForm, TapRepo};

fn version(text: &str) -> Option<Version> {
    Version::parse(text)
}

fn at(major: u64, minor: u64, patch: u64) -> Version {
    Version {
        major,
        minor,
        patch,
    }
}

#[test]
fn a_version_is_three_plain_numbers_and_orders_numerically() {
    let table = [
        ("0.0.0", Some(at(0, 0, 0))),
        ("1.2.3", Some(at(1, 2, 3))),
        ("10.20.30", Some(at(10, 20, 30))),
        ("18446744073709551615.0.0", Some(at(u64::MAX, 0, 0))),
        ("18446744073709551616.0.0", None),
        ("01.2.3", None),
        ("1.02.3", None),
        ("1.2", None),
        ("1.2.3.4", None),
        ("1.2.3-rc.1", None),
        ("1.2.3+build", None),
        ("v1.2.3", None),
        ("1..3", None),
        ("+1.2.3", None),
        ("-1.2.3", None),
        ("", None),
    ];
    for (text, expected) in table {
        assert_eq!(version(text), expected, "{text:?}");
    }
    assert!(version("0.1.10") > version("0.1.9"));
    assert!(version("1.0.0") > version("0.99.99"));
}

#[test]
fn a_tag_form_reads_the_version_of_its_own_tags_only() {
    let prefixed = TagForm::Prefixed {
        prefix: "tools-".to_owned(),
    };
    let table = [
        (&TagForm::V, "v1.2.3", Some(at(1, 2, 3))),
        (&TagForm::V, "1.2.3", None),
        (&TagForm::V, "tools-v1.2.3", None),
        (&TagForm::Bare, "1.2.3", Some(at(1, 2, 3))),
        (&TagForm::Bare, "v1.2.3", None),
        (&prefixed, "tools-v0.1.10", Some(at(0, 1, 10))),
        (&prefixed, "v0.1.10", None),
        (&prefixed, "tools-0.1.10", None),
        (&prefixed, "rust-ci-v0.1.82", None),
        (
            &TagForm::Preview,
            "preview-0123456789abcdef0123456789abcdef01234567",
            None,
        ),
    ];
    for (form, tag, expected) in table {
        assert_eq!(form.version_of(tag), expected, "{form:?} {tag}");
    }
}

#[test]
fn an_asset_that_homebrew_would_read_as_a_date_is_recognized_after_expansion() {
    let table = [
        ("widget-2026-11-28-x86_64.tar.gz", true),
        ("widget-20261128.tar.gz", true),
        ("widget-1.2.2026-01-02-aarch64.tar.gz", true),
        ("widget-1.2.3-x86_64.tar.gz", false),
        ("widget-2026-1-28.tar.gz", false),
        ("widget-2026112.tar.gz", false),
        ("widget-x86_64-apple-darwin.tar.gz", false),
    ];
    for (name, expected) in table {
        assert_eq!(looks_like_date_version(name), expected, "{name}");
    }
    let expanded = expand_asset_template(
        "widget-2026-11-{{ version }}.tar.gz",
        &Version {
            major: 28,
            minor: 1,
            patch: 0,
        },
    );
    assert_eq!(expanded, "widget-2026-11-28.1.0.tar.gz");
    assert!(looks_like_date_version(&expanded));
}

#[test]
fn a_tap_is_a_homebrew_prefixed_repository_that_homebrew_resolves_to_itself() {
    let accepted = [
        "acme/homebrew-tools",
        "Acme/homebrew-Tools",
        "acme/homebrew-a.b_c-d",
        "tailrocks/homebrew-tap",
    ];
    let refused = [
        "acme/tools",
        "acme/homebrew-",
        "acme/homebrew-.",
        "acme/homebrew-..",
        "acme/homebrew-homebrew-tools",
        "Acme/homebrew-Homebrew-tools",
        "Acme/homebrew-Linuxbrew-tools",
        "acme/Homebrew-tools",
        "acme/homebrew-tools/extra",
        "acme",
        "",
    ];
    for text in accepted {
        assert!(TapRepo::parse(text).is_some(), "{text}");
    }
    for text in refused {
        assert_eq!(TapRepo::parse(text), None, "{text}");
    }
}

#[test]
fn a_tap_names_its_install_form_and_its_lower_case_brew_path() {
    let tools = TapRepo::parse("Acme/homebrew-Tools").unwrap_or_else(|| unreachable!("a tap"));
    let tap = TapRepo::parse("tailrocks/homebrew-tap").unwrap_or_else(|| unreachable!("a tap"));
    assert_eq!(tools.install_name("widget"), "Acme/Tools/widget");
    assert_eq!(tap.install_name("taskrock"), "tailrocks/tap/taskrock");
    assert_eq!(
        tools.brew_path(),
        ("acme".to_owned(), "homebrew-tools".to_owned())
    );
    assert_eq!(tools.to_string(), "Acme/homebrew-Tools");
    assert_eq!((tools.owner(), tools.name()), ("Acme", "homebrew-Tools"));
}

const MEMBER: &str = "[package]\nname = \"app\"\ndescription = \"Own words.\"\nhomepage = \"https://own.test\"\nlicense = \"MIT\"\n";
const INHERITING: &str = "[package]\nname = \"app\"\ndescription.workspace = true\nrepository.workspace = true\nlicense = \"MIT\"\n";
const WORKSPACE: &str = "[workspace]\nmembers = [\"app\"]\n\n[workspace.package]\ndescription = \"Shared words.\"\nrepository = \"https://shared.test\"\nlicense = \"Apache-2.0\"\n";

fn metadata(member: &str, workspace: Option<&str>) -> Result<CrateMetadata, HomebrewError> {
    CrateMetadata::from_manifests(
        "crates/app/Cargo.toml",
        member,
        workspace.map(|text| ("Cargo.toml", text)),
    )
}

fn missing(field: &'static str) -> HomebrewError {
    HomebrewError::MissingMetadata {
        field,
        manifest: "crates/app/Cargo.toml".to_owned(),
    }
}

#[test]
fn crate_metadata_comes_from_the_member_the_workspace_and_the_repository_fallback() {
    let from = |description: &str, homepage: &str, license: &str| {
        Ok(CrateMetadata {
            description: description.to_owned(),
            homepage: homepage.to_owned(),
            license: license.to_owned(),
        })
    };
    assert_eq!(
        metadata(MEMBER, None),
        from("Own words.", "https://own.test", "MIT")
    );
    assert_eq!(
        metadata(INHERITING, Some(WORKSPACE)),
        from("Shared words.", "https://shared.test", "MIT")
    );
    assert_eq!(metadata(INHERITING, None), Err(missing("description")));
    let no_license = MEMBER.replace("license = \"MIT\"\n", "");
    assert_eq!(metadata(&no_license, None), Err(missing("license")));
    let no_homepage = MEMBER.replace("homepage = \"https://own.test\"\n", "");
    assert_eq!(metadata(&no_homepage, None), Err(missing("homepage")));
    let repository = no_homepage.replace(
        "[package]\n",
        "[package]\nrepository = \"https://repo.test\"\n",
    );
    assert_eq!(
        metadata(&repository, None),
        from("Own words.", "https://repo.test", "MIT")
    );
    assert_eq!(
        metadata("[package", None),
        Err(HomebrewError::MalformedManifest {
            manifest: "crates/app/Cargo.toml".to_owned()
        })
    );
}

#[test]
fn a_manifest_shape_says_what_must_be_looked_up_elsewhere() {
    let shape = |inherits: bool, workspace: Option<&str>, table: bool| ManifestShape {
        inherits,
        workspace: workspace.map(str::to_owned),
        has_workspace_table: table,
    };
    let explicit = "[package]\nname = \"app\"\nworkspace = \"../..\"\nlicense.workspace = true\n";
    let table = [
        (MEMBER, shape(false, None, false)),
        (INHERITING, shape(true, None, false)),
        (explicit, shape(true, Some("../.."), false)),
        (WORKSPACE, shape(false, None, true)),
        (
            "[package]\nname = \"root\"\nlicense.workspace = true\n\n[workspace]\n",
            shape(true, None, true),
        ),
    ];
    for (text, expected) in table {
        assert_eq!(inspect_manifest("Cargo.toml", text), Ok(expected), "{text}");
    }
    assert_eq!(
        inspect_manifest("Cargo.toml", "[package"),
        Err(HomebrewError::MalformedManifest {
            manifest: "Cargo.toml".to_owned()
        })
    );
}
