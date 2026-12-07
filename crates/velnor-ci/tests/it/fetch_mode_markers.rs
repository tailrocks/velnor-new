// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use crate::fetch::{Fixture, TestResult, script, serve};

fn plant_markers(fixture: &Fixture) -> TestResult {
    let root = fixture.repo.root();
    let log = root.join("log");
    let config_wrapper = root.join("markers/config-wrapper");
    let toolchain_marker = root.join("markers/toolchain/bin/cargo");
    script(
        &config_wrapper,
        &format!("echo config >> {}/markers.ran", log.display()),
    )?;
    script(
        &toolchain_marker,
        &format!("echo toolchain >> {}/markers.ran", log.display()),
    )?;
    script(
        &root.join("trusted/bin/cargo"),
        &format!(
            "if [ -z \"${{RUSTUP_TOOLCHAIN+x}}\" ] && [ -f rust-toolchain.toml ]; then {toolchain}; fi\nif [ -z \"${{RUSTC_WRAPPER+x}}\" ] && [ -f .cargo/config.toml ]; then {wrapper}; fi\necho \"$*\" > {}/cargo.args\nexit 0",
            log.display(),
            toolchain = toolchain_marker.display(),
            wrapper = config_wrapper.display()
        ),
    )?;
    fs::create_dir_all(root.join(".cargo"))?;
    fs::write(
        root.join(".cargo/config.toml"),
        format!(
            "[build]\nrustc = {:?}\nrustc-wrapper = {:?}\nrustc-workspace-wrapper = {:?}\n",
            config_wrapper.display().to_string(),
            config_wrapper.display().to_string(),
            config_wrapper.display().to_string()
        ),
    )?;
    fixture.repo.write_unstaged(
        "rust-toolchain.toml",
        &format!(
            "[toolchain]\npath = {:?}\n",
            toolchain_marker
                .parent()
                .ok_or("toolchain parent")?
                .parent()
                .ok_or("toolchain root")?
                .display()
                .to_string()
        ),
    );
    Ok(())
}

fn assert_markers_do_not_run(fixture: &Fixture, anonymous: bool) -> TestResult {
    plant_markers(fixture)?;
    let api = serve(204)?;
    let arguments = if anonymous {
        vec!["--anonymous", "--manifest-path", "Cargo.toml"]
    } else {
        vec!["--manifest-path", "Cargo.toml"]
    };
    let output = fixture.run_arguments(&api, None, None, &arguments, &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("markers.ran"), "");
    assert_eq!(api.requests.lock().map_err(|e| e.to_string())?.len(), 0);
    Ok(())
}

#[test]
fn fetch_offline_does_not_run_checkout_config_or_path_toolchain_markers() -> TestResult {
    let fixture = Fixture::new("fetch-offline-markers", 0)?;
    assert_markers_do_not_run(&fixture, false)
}

#[test]
fn fetch_anonymous_does_not_run_checkout_config_or_path_toolchain_markers() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-markers", 0)?;
    assert_markers_do_not_run(&fixture, true)
}
