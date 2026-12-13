// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;

use velnor_ci::error::CiError;
use velnor_ci::homebrew_dispatch::{DispatchApi, Origin, dispatch};
use velnor_ci::release::PlainName;
use velnor_release::{FormulaName, TapRepo};

struct StubApi {
    repo: Result<Vec<u8>, CiError>,
    workflow: Result<Vec<u8>, CiError>,
    enable: Result<(), CiError>,
    post: Result<Vec<u8>, CiError>,
    calls: RefCell<Vec<String>>,
}

impl DispatchApi for StubApi {
    fn get_ok(&self, path: &str) -> Result<Vec<u8>, CiError> {
        self.calls.borrow_mut().push(format!("GET {path}"));
        if path.ends_with("/update-formula.yml") {
            self.workflow.clone()
        } else {
            self.repo.clone()
        }
    }

    fn put_empty(&self, path: &str, _context: &str) -> Result<(), CiError> {
        self.calls.borrow_mut().push(format!("PUT {path}"));
        self.enable.clone()
    }

    fn post_run(&self, path: &str, _json: &str) -> Result<Vec<u8>, CiError> {
        self.calls.borrow_mut().push(format!("POST {path}"));
        self.post.clone()
    }
}

#[test]
fn origin_parse_https_accepts_only_clean_https_origins() {
    for good in [
        "https://github.com",
        "https://github.com/",
        "https://ghe.example.com:8443",
        "https://ghe.example.com:8443/",
    ] {
        assert!(Origin::parse_https(good).is_ok(), "{good}");
    }
    assert_eq!(
        Origin::parse_https("https://github.com/")
            .unwrap_or_else(|e| unreachable!("{e}"))
            .as_str(),
        "https://github.com"
    );
    let with_user = ["https://", "u", "@github.com"].concat();
    for bad in [
        "",
        "http://github.com",
        "http://127.0.0.1:8080",
        "https://",
        "https://:443",
        with_user.as_str(),
        "https://github.com/path",
        "https://github.com//",
        "https://github.com?x=1",
        "https://github.com#frag",
        "https://github.com ",
        "https://github.com:notaport",
        "https://github.com:99999",
        "https://github.com:+443",
        "https://github.com:0",
        "https://github.com:0443",
        "https://github.com:",
        "https://[::1]:bad",
    ] {
        assert!(Origin::parse_https(bad).is_err(), "{bad}");
    }
}

#[test]
fn dispatch_rejects_invalid_ports_in_run_html_url() {
    let origin = Origin::parse_https("https://github.com").unwrap_or_else(|e| unreachable!("{e}"));
    let tap = TapRepo::parse("acme/homebrew-tools").unwrap_or_else(|| unreachable!("tap"));
    let formula = FormulaName::parse("widget").unwrap_or_else(|e| unreachable!("{e}"));
    let tag = PlainName::tag("v1.2.3").unwrap_or_else(|e| unreachable!("{e}"));
    let active = br#"{"state":"active"}"#.to_vec();
    for bad_port in [":notaport", ":99999", ":+443", ":0", ":0443", ":"] {
        let html_url = format!("https://github.com{bad_port}/acme/homebrew-tools/actions/runs/99");
        let post = serde_json::json!({
            "workflow_run_id": 99_u64,
            "run_url": "https://api.github.com/repos/acme/homebrew-tools/actions/runs/99",
            "html_url": html_url,
        })
        .to_string()
        .into_bytes();
        let api = StubApi {
            repo: Ok(br#"{"id":1,"default_branch":"main"}"#.to_vec()),
            workflow: Ok(active.clone()),
            enable: Ok(()),
            post: Ok(post),
            calls: RefCell::new(Vec::new()),
        };
        let err = dispatch(&api, &origin, "tok", &tap, &formula, &tag)
            .expect_err("invalid port html_url must fail");
        assert!(err.to_string().contains("html_url"), "{bad_port}: {err}");
    }
}

#[test]
fn redact_inert_masks_secret_split_by_control_chars() {
    let masked = velnor_ci::escape::redact_inert(
        "state `ghs_split\u{0007}_token` invalid",
        &["ghs_split_token"],
        500,
    );
    assert!(!masked.contains("ghs_split_token"), "{masked}");
    assert!(masked.contains("***"), "{masked}");
}

#[test]
fn dispatch_rejects_empty_token_and_maps_missing_errors() {
    let origin = Origin::parse_https("https://github.com").unwrap_or_else(|e| unreachable!("{e}"));
    let tap = TapRepo::parse("acme/homebrew-tools").unwrap_or_else(|| unreachable!("tap"));
    let formula = FormulaName::parse("widget").unwrap_or_else(|e| unreachable!("{e}"));
    let tag = PlainName::tag("v1.2.3").unwrap_or_else(|e| unreachable!("{e}"));
    let api = StubApi {
        repo: Err(CiError::missing("not found")),
        workflow: Ok(Vec::new()),
        enable: Ok(()),
        post: Ok(Vec::new()),
        calls: RefCell::new(Vec::new()),
    };

    let empty = dispatch(&api, &origin, "", &tap, &formula, &tag).expect_err("empty token");
    assert_eq!(empty.to_string(), "set GITHUB_TOKEN to a GitHub token");
    assert_eq!(api.calls.borrow().len(), 0);

    let missing = dispatch(&api, &origin, "tok", &tap, &formula, &tag).expect_err("missing");
    assert!(missing.is_missing());
    assert!(
        missing
            .to_string()
            .contains("check that the dispatch App is installed on the tap")
    );
}
