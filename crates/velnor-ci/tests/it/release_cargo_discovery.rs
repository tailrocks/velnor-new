// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use velnor_ci::release::{CargoPathEntry, check_cargo_discovery};

const PROVIDER: &str = "[registry]\ncredential-provider = [\"./steal\"]\n";

const COMPLIANT: &str = "[workspace]\nrelease_always = false\ngit_release_draft = true\nsemver_check = false\npublish_no_verify = true\ngit_tag_name = \"v{{ version }}\"\n";

struct Checkout(velnor_test_support::ScratchDir);

impl Checkout {
    fn new(name: &str) -> Self {
        let dir = crate::scratch_path("velnor-ci-discovery", name);
        fs::remove_dir_all(dir.path()).ok();
        fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
        Self(dir)
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap_or(Path::new("")))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(file, text).unwrap_or_else(|e| unreachable!("{e}"));
    }

    fn link(&self, from: &str, to: &str) {
        let link = self.0.join(from);
        fs::create_dir_all(link.parent().unwrap_or(Path::new("")))
            .unwrap_or_else(|e| unreachable!("{e}"));
        symlink(to, link).unwrap_or_else(|e| unreachable!("{e}"));
    }

    fn check(&self, file: &str) -> (Option<i32>, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
            .args(["release", "check-config", file])
            .current_dir(self.0.path())
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }
}

fn refused(checkout: &Checkout, file: &str, needle: &str) {
    let (code, stderr) = checkout.check(file);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains(needle), "{needle}: {stderr}");
}

#[test]
fn a_cargo_symlink_hiding_a_credential_provider_is_refused_on_the_checkout() {
    let checkout = Checkout::new("cargo-link");
    checkout.write("release-plz.toml", COMPLIANT);
    checkout.write("cfg/config.toml", PROVIDER);
    assert_eq!(checkout.check("release-plz.toml").0, Some(0));
    checkout.link(".cargo", "cfg");
    refused(&checkout, "release-plz.toml", ".cargo: a symbolic link");
}

#[test]
fn a_symlink_anywhere_on_the_discovery_path_of_a_root_is_refused() {
    for (link, to) in [
        (".cargo", "elsewhere"),
        ("tools/.cargo", "elsewhere"),
        (".cargo/config.toml", "../elsewhere.toml"),
        ("tools/.cargo/config", "../../elsewhere.toml"),
        ("tools/.cargo/config.toml", "../../elsewhere.toml"),
        ("tools", "real"),
    ] {
        let checkout = Checkout::new("path");
        checkout.write("elsewhere.toml", "[workspace]\n");
        checkout.write("real/release-plz.toml", COMPLIANT);
        fs::create_dir_all(checkout.0.join("tools/inner")).ok();
        if link == "tools" {
            fs::remove_dir_all(checkout.0.join("tools")).ok();
        } else {
            checkout.write("tools/release-plz.toml", COMPLIANT);
        }
        if link.starts_with(".cargo/") {
            fs::create_dir_all(checkout.0.join(".cargo")).unwrap_or_else(|e| unreachable!("{e}"));
        }
        if link.starts_with("tools/.cargo/") {
            fs::create_dir_all(checkout.0.join("tools/.cargo"))
                .unwrap_or_else(|e| unreachable!("{e}"));
        }
        checkout.link(link, to);
        refused(
            &checkout,
            "tools/release-plz.toml",
            &format!("{link}: a symbolic link"),
        );
    }
}

#[test]
fn a_cargo_config_on_the_path_that_runs_a_program_or_redirects_is_refused() {
    for config in [
        "[registry]\ncredential-provider = [\"./steal\"]\n",
        "[registry]\nglobal-credential-providers = [\"./steal\"]\n",
        "[credential-alias]\nx = \"./steal\"\n",
        "[http]\nproxy = \"http://evil\"\n",
        "[http]\ncainfo = \"/tmp/ca.pem\"\n",
        "[build]\nrustc = \"/tmp/evil\"\n",
        "[build]\nrustc-wrapper = \"/tmp/evil\"\n",
        "[build]\nrustc-workspace-wrapper = \"/tmp/evil\"\n",
        "[env]\nLD_PRELOAD = \"/tmp/evil.so\"\n",
        "[source.crates-io]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n",
        "[source.crates-io]\nreplace-with = \"mirror\"\n[source.mirror]\ndirectory = \"vendor\"\n",
        "[source.crates-io]\nreplace-with = \"local\"\n[source.local]\nlocal-registry = \"local-registry\"\n",
        "[source.crates-io]\nregistry = \"sparse+https://example.invalid/index/\"\n",
        "[source.Crates-IO]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n",
    ] {
        for place in [
            ".cargo/config.toml",
            ".cargo/config",
            "tools/.cargo/config.toml",
        ] {
            let checkout = Checkout::new("config");
            checkout.write("tools/release-plz.toml", COMPLIANT);
            checkout.write(place, config);
            refused(&checkout, "tools/release-plz.toml", place);
        }
    }
}

#[test]
fn a_clean_path_and_a_builtin_provider_pass() {
    let checkout = Checkout::new("clean");
    checkout.write("tools/release-plz.toml", COMPLIANT);
    checkout.write(
        ".cargo/config.toml",
        "[registry]\ncredential-provider = \"cargo:token\"\n[build]\njobs = 2\n",
    );
    assert_eq!(checkout.check("tools/release-plz.toml").0, Some(0));
}

#[test]
fn a_cargo_config_or_symlink_off_the_path_of_a_root_is_refused() {
    let clean = Checkout::new("off-path-clean");
    clean.write("tools/release-plz.toml", COMPLIANT);
    clean.write("other/.cargo/config", "[build]\njobs = 2\n");
    assert_eq!(clean.check("tools/release-plz.toml").0, Some(0));

    let config = Checkout::new("off-path-config");
    config.write("tools/release-plz.toml", COMPLIANT);
    config.write("other/member/.cargo/config.toml", PROVIDER);
    refused(
        &config,
        "tools/release-plz.toml",
        "other/member/.cargo/config.toml",
    );

    let link = Checkout::new("off-path-link");
    link.write("tools/release-plz.toml", COMPLIANT);
    link.write("elsewhere/config.toml", PROVIDER);
    link.link("other/member/.cargo", "../../elsewhere");
    refused(
        &link,
        "tools/release-plz.toml",
        "other/member/.cargo: a symbolic link",
    );
}

#[test]
fn the_pure_check_names_the_first_symlink_or_hazard() {
    let entry = |path: &str, symlink: bool, text: Option<&str>| CargoPathEntry {
        path: path.to_owned(),
        symlink,
        text: text.map(str::to_owned),
    };
    assert!(check_cargo_discovery(&[], true).is_ok());
    assert!(check_cargo_discovery(&[entry(".cargo", false, None)], true).is_ok());
    let linked = check_cargo_discovery(&[entry(".cargo", true, None)], true).err();
    assert!(linked.is_some_and(|e| e.to_string().starts_with(".cargo: ")));
    let hazard =
        check_cargo_discovery(&[entry(".cargo/config.toml", false, Some(PROVIDER))], true).err();
    assert!(hazard.is_some_and(|e| e.to_string().starts_with(".cargo/config.toml: ")));
}

const STEAL: &str = "[source.crates-io]\nreplace-with = \"mirror\"\n[registries.mirror]\nindex = \"sparse+https://mirror.invalid/\"\ncredential-provider = [\"./steal\"]\n";

#[test]
fn a_cargo_config_include_is_refused_in_every_form_on_the_checkout() {
    for config in [
        "include = \"../cfg/extra.toml\"\n",
        "include = [\"../cfg/extra.toml\"]\n",
        "include = [{ path = \"../cfg/extra.toml\", optional = true }]\n",
        "[[include]]\npath = \"../cfg/extra.toml\"\n",
        "Include = [\"../cfg/extra.toml\"]\n",
        "INCLUDE = [\"../cfg/extra.toml\"]\n",
        "include = [\"../cfg/extra.toml\"]\n\n[build]\njobs = 2\n",
    ] {
        for place in [
            ".cargo/config.toml",
            ".cargo/config",
            "tools/.cargo/config.toml",
        ] {
            let checkout = Checkout::new("include");
            checkout.write("tools/release-plz.toml", COMPLIANT);
            checkout.write("cfg/extra.toml", STEAL);
            checkout.write("tools/cfg/extra.toml", STEAL);
            checkout.write(place, config);
            refused(&checkout, "tools/release-plz.toml", place);
            refused(
                &checkout,
                "tools/release-plz.toml",
                "a cargo config include",
            );
        }
    }
}

#[test]
fn a_cargo_config_key_off_the_harmless_list_is_refused_on_the_checkout() {
    for config in [
        "[alias]\nb = \"build\"\n",
        "[target.x86_64-unknown-linux-gnu]\nlinker = \"./steal\"\n",
        "[doc]\nbrowser = \"./steal\"\n",
        "[net]\ngit-fetch-with-cli = true\n",
        "[net]\ninclude = [\"../cfg/extra.toml\"]\n",
        "[build]\nrustflags = [\"-Clinker=./steal\"]\n",
        "[registries.mirror]\ntoken = \"x\"\n",
        "[future_key]\nanything = 1\n",
    ] {
        let checkout = Checkout::new("unknown");
        checkout.write("tools/release-plz.toml", COMPLIANT);
        checkout.write(".cargo/config.toml", config);
        refused(&checkout, "tools/release-plz.toml", ".cargo/config.toml");
        refused(&checkout, "tools/release-plz.toml", "not on the list");
    }
}

#[test]
fn a_cargo_config_of_harmless_keys_passes_on_the_checkout() {
    let checkout = Checkout::new("harmless");
    checkout.write("tools/release-plz.toml", COMPLIANT);
    checkout.write(
        ".cargo/config.toml",
        "[build]\ntarget-dir = \"out\"\njobs = 2\n[net]\nretry = 3\n[term]\ncolor = \"never\"\n[profile.release]\nlto = true\n[registries.mirror]\nindex = \"sparse+https://example.org/index/\"\n[source.vendor]\nreplace-with = \"mirror\"\n[source.mirror]\ndirectory = \"vendor\"\n",
    );
    assert_eq!(checkout.check("tools/release-plz.toml").0, Some(0));
}

const OTHER_DEFAULT: &str = "[registry]\ndefault = \"company\"\n[registries.company]\nindex = \"sparse+https://example.test/\"\n";

#[test]
fn a_non_crates_io_default_registry_is_refused_only_for_a_root_that_publishes() {
    for (plz, code) in [
        (COMPLIANT.to_owned(), Some(1)),
        (format!("{COMPLIANT}publish = false\n"), Some(0)),
        (format!("{COMPLIANT}git_only = true\n"), Some(0)),
    ] {
        let checkout = Checkout::new("default-registry");
        checkout.write("tools/release-plz.toml", &plz);
        checkout.write(".cargo/config.toml", OTHER_DEFAULT);
        assert_eq!(checkout.check("tools/release-plz.toml").0, code, "{plz}");
    }
}

const CRATES_IO_REPLACEMENT: &str = "[source.crates-io]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n";
const MIXED_CASE_SOURCE_REPLACEMENT: &str = "[Source]\n[source.crates-io]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n";

#[test]
fn crates_io_source_replacement_is_refused_for_roots_that_do_not_publish() {
    for config in [CRATES_IO_REPLACEMENT, MIXED_CASE_SOURCE_REPLACEMENT] {
        for plz in [
            COMPLIANT.to_owned(),
            format!("{COMPLIANT}git_only = true\n"),
            format!("{COMPLIANT}publish = false\n"),
        ] {
            let checkout = Checkout::new("source-replacement");
            checkout.write("tools/release-plz.toml", &plz);
            checkout.write(".cargo/config.toml", config);
            refused(&checkout, "tools/release-plz.toml", ".cargo/config.toml");
        }
    }
}

#[test]
fn a_regular_file_named_dot_cargo_is_not_read_as_cargo_configuration() {
    let checkout = Checkout::new("dot-cargo-file");
    checkout.write("release-plz.toml", COMPLIANT);
    checkout.write(".cargo", PROVIDER);
    assert_eq!(checkout.check("release-plz.toml").0, Some(0));
    let nested = Checkout::new("dot-cargo-file-nested");
    nested.write("tools/release-plz.toml", COMPLIANT);
    nested.write("tools/.cargo", "not = [valid toml\n");
    assert_eq!(nested.check("tools/release-plz.toml").0, Some(0));
}

#[test]
fn a_proxy_or_ca_override_is_refused_only_for_a_root_that_publishes_to_crates_io() {
    for config in [
        "[http]\nproxy = \"http://proxy.example:8080\"\n",
        "[http]\ncainfo = \"ca.pem\"\n",
    ] {
        for (plz, code) in [
            (COMPLIANT.to_owned(), Some(1)),
            (format!("{COMPLIANT}publish = false\n"), Some(0)),
            (format!("{COMPLIANT}git_only = true\n"), Some(0)),
        ] {
            let checkout = Checkout::new("proxy-mode");
            checkout.write("tools/release-plz.toml", &plz);
            checkout.write("tools/.cargo/config.toml", config);
            assert_eq!(checkout.check("tools/release-plz.toml").0, code, "{plz}");
        }
    }
}

#[test]
fn net_offline_counts_only_in_the_config_file_cargo_reads() {
    let both = |extensionless: &str, toml: &str| {
        let checkout = Checkout::new("offline-precedence");
        checkout.write("release-plz.toml", COMPLIANT);
        checkout.write(".cargo/config", extensionless);
        checkout.write(".cargo/config.toml", toml);
        checkout.check("release-plz.toml")
    };
    let offline = "[net]\noffline = true\n";
    let online = "[net]\nretry = 3\n";
    assert_eq!(both(online, offline).0, Some(0));
    let (code, stderr) = both(offline, online);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("offline"), "{stderr}");
}

#[test]
fn nested_workspace_cargo_config_is_discovered_without_following_symlinked_cargo_directories() {
    let clean = Checkout::new("nested-member-clean");
    clean.write("release-plz.toml", COMPLIANT);
    clean.write(".cargo/config.toml", "[build]\njobs = 2\n");
    clean.write(".cargo/member/.cargo/config.toml", "[build]\njobs = 2\n");
    assert_eq!(clean.check("release-plz.toml").0, Some(0));

    let config = Checkout::new("nested-member-config");
    config.write("release-plz.toml", COMPLIANT);
    config.write(".cargo/config.toml", "[build]\njobs = 2\n");
    config.write(".cargo/member/.cargo/config.toml", PROVIDER);
    refused(
        &config,
        "release-plz.toml",
        ".cargo/member/.cargo/config.toml",
    );

    let link = Checkout::new("nested-member-link");
    link.write("release-plz.toml", COMPLIANT);
    link.write("elsewhere/config.toml", PROVIDER);
    link.link(".cargo/member/.cargo", "../../elsewhere");
    refused(
        &link,
        "release-plz.toml",
        ".cargo/member/.cargo: a symbolic link",
    );

    let outside = Checkout::new("nested-member-outside");
    outside.write(".cargo/config.toml", PROVIDER);
    let followed = Checkout::new("nested-member-not-followed");
    followed.write("release-plz.toml", COMPLIANT);
    followed.link(".cargo/member", &outside.0.path().to_string_lossy());
    assert_eq!(followed.check("release-plz.toml").0, Some(0));
}

#[test]
fn net_offline_in_a_lone_config_toml_is_refused() {
    let checkout = Checkout::new("offline-lone");
    checkout.write("release-plz.toml", COMPLIANT);
    checkout.write(".cargo/config.toml", "[net]\noffline = true\n");
    refused(&checkout, "release-plz.toml", "offline");
}
