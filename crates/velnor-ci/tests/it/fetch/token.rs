use super::*;

#[test]
fn the_token_reaches_only_the_real_cargo_and_git_and_is_revoked_after_the_fetch() -> TestResult {
    let fixture = Fixture::new("fetch-token", 0)?;
    let api = serve(204)?;
    let output = fixture.run(&api, Some(TOKEN), None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("hostile.log"), "");
    assert_eq!(
        fixture.log("cargo.args").trim(),
        format!(
            "fetch --locked --manifest-path {} --config net.offline=false",
            fixture.manifest("Cargo.toml")?.display()
        )
    );
    let cargo_env = fixture.log("cargo.env");
    let git_env = fixture.log("git.env");
    assert!(cargo_env.contains(CREDENTIAL) && git_env.contains(CREDENTIAL));
    assert!(!cargo_env.contains(TOKEN) && !git_env.contains(TOKEN));
    for environment in [&cargo_env, &git_env] {
        assert!(!environment.contains("hostile"), "{environment}");
        assert!(!environment.contains("CARGO_NET_OFFLINE"), "{environment}");
        assert!(environment.contains("GIT_CONFIG_NOSYSTEM=1"));
        assert!(
            environment
                .lines()
                .any(|line| line == "GIT_ALLOW_PROTOCOL=https"),
            "{environment}"
        );
    }
    assert!(!cargo_env.contains("PRIVATE_TOKEN"), "{cargo_env}");
    let requests = api.requests.lock().map_err(|e| e.to_string())?.clone();
    assert_eq!(
        requests,
        [format!(
            "delete /installation/token http/1.1 | authorization: bearer {}",
            TOKEN.to_lowercase()
        )]
    );
    Ok(())
}

#[test]
fn git_under_the_token_never_follows_a_redirect() -> TestResult {
    let fixture = Fixture::new("fetch-redirects", 0)?;
    let root = fs::canonicalize(fixture.repo.root())?;
    let out = root.join("log/redirects.out");
    script(
        &root.join("trusted/bin/cargo"),
        &format!(
            "/usr/bin/git config --get http.followRedirects > {out} 2>&1; echo \"status=$?\" >> {out}",
            out = out.display()
        ),
    )?;
    let api = serve(204)?;
    let output = fixture.run(&api, Some(TOKEN), None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("redirects.out"), "false\nstatus=0\n");
    Ok(())
}

#[test]
fn git_under_the_token_never_starts_automatic_gc_or_maintenance() -> TestResult {
    let fixture = Fixture::new("fetch-maintenance", 0)?;
    let root = fs::canonicalize(fixture.repo.root())?;
    let out = root.join("log/maintenance.out");
    script(
        &root.join("trusted/bin/cargo"),
        &format!(
            "for key in gc.auto maintenance.auto; do /usr/bin/git config --get $key >> {out} 2>&1; done",
            out = out.display()
        ),
    )?;
    let api = serve(204)?;
    let output = fixture.run(&api, Some(TOKEN), None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("maintenance.out"), "0\nfalse\n");
    Ok(())
}

#[test]
fn a_malformed_api_url_still_runs_the_fetch_and_reports_the_missing_revocation() -> TestResult {
    let fixture = Fixture::new("fetch-bad-api", 0)?;
    let api = serve(204)?;
    let output = fixture.run_with(
        &api,
        Some(TOKEN),
        None,
        &["Cargo.toml"],
        &[("VELNOR_API_URL", "ftp://not-the-api.invalid")],
    );
    assert!(!output.status.success());
    assert!(!fixture.log("cargo.args").is_empty(), "the fetch never ran");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("revoked") && stderr.contains("VELNOR_API_URL"),
        "{stderr}"
    );
    assert!(api.requests.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[test]
fn the_runner_proxy_reaches_cargo_and_git_but_a_checkout_cargo_setting_does_not() -> TestResult {
    let fixture = Fixture::new("fetch-proxy", 0)?;
    let api = serve(204)?;
    let proxy = [
        ("HTTPS_PROXY", "http://proxy.runner.invalid:3128"),
        ("https_proxy", "http://proxy.runner.invalid:3128"),
        ("ALL_PROXY", "socks5://proxy.runner.invalid:1080"),
        ("NO_PROXY", "127.0.0.1,.cluster.local"),
    ];
    let output = fixture.run_with(&api, Some(TOKEN), None, &["Cargo.toml"], &proxy);
    assert!(output.status.success(), "{output:?}");
    for environment in [fixture.log("cargo.env"), fixture.log("git.env")] {
        for (name, value) in proxy {
            assert!(environment.contains(&format!("{name}={value}")), "{name}");
        }
        assert!(!environment.contains("hostile"), "{environment}");
    }
    Ok(())
}

#[test]
fn each_manifest_is_fetched_by_its_absolute_path_from_outside_the_checkout() -> TestResult {
    let fixture = Fixture::new("fetch-nested", 0)?;
    fixture.repo.write_unstaged("tools/Cargo.toml", "");
    let api = serve(204)?;
    let output = fixture.run_with(&api, Some(TOKEN), None, &["tools/Cargo.toml"], &[]);
    assert!(output.status.success(), "{output:?}");
    let manifest = fixture.manifest("tools/Cargo.toml")?;
    assert_eq!(
        fixture.log("cargo.args").trim(),
        format!(
            "fetch --locked --manifest-path {} --config net.offline=false",
            manifest.display()
        )
    );
    let root = std::fs::canonicalize(fixture.repo.root())?;
    assert!(!std::path::Path::new(fixture.log("cargo.pwd").trim()).starts_with(root));
    Ok(())
}
