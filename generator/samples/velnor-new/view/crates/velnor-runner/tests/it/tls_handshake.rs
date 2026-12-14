// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod harness;

use anyhow::Result;
use harness::{CHILD, Scratch, client_report, pki, run_scenario, wait_for_refusals, write_pem};
use std::sync::atomic::Ordering;

#[cfg(target_os = "linux")]
const SYSTEM_BUNDLE: &str = "VELNOR_SYSTEM_CERT_FILE";
#[cfg(target_os = "linux")]
const UNIONED: &str = "a_root_in_ssl_cert_dir_and_a_root_in_ssl_cert_file_are_both_trusted";
#[cfg(target_os = "linux")]
const EMPTY: &str = "an_empty_ssl_cert_file_leaves_the_roots_in_ssl_cert_dir_trusted";
#[cfg(any(target_os = "linux", target_os = "macos"))]
const SECOND: &str = "a_root_in_the_second_directory_of_ssl_cert_dir_is_trusted";
#[cfg(target_os = "linux")]
const SYSTEM_AND_FILE: &str = "a_system_bundle_and_ssl_cert_file_are_both_trusted";
const TRUSTED: &str = "https_and_wss_both_complete_a_handshake_with_a_root_from_ssl_cert_file";
const UNTERMINATED: &str =
    "an_unterminated_certificate_before_the_root_in_ssl_cert_file_leaves_it_trusted";
const REJECTED_ROOTS: &str =
    "an_ssl_cert_file_of_rejected_blocks_reports_that_the_roots_were_rejected";
#[cfg(target_os = "macos")]
const BAD_DIR_BLOCK: &str = "a_der_invalid_block_in_ssl_cert_dir_leaves_the_good_root_trusted";
#[cfg(target_os = "macos")]
const BAD_SAME_FILE: &str = "a_der_invalid_block_after_the_root_in_one_file_leaves_it_trusted";
#[cfg(target_os = "macos")]
const BAD_CERT_FILE: &str =
    "a_der_invalid_block_before_the_root_in_ssl_cert_file_leaves_it_trusted";
#[cfg(target_os = "macos")]
const DER_INVALID: &str = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
const REFUSED: &str = "https_and_wss_both_refuse_a_certificate_from_an_unknown_ca";

#[tokio::test]
async fn https_and_wss_both_complete_a_handshake_with_a_root_from_ssl_cert_file() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, scratch) = (pki()?, Scratch::new()?);
    let ca = write_pem(scratch.path(), "ca.pem", &pki.ca_pem)?;
    let (report, served) =
        run_scenario(TRUSTED, &pki, &[("SSL_CERT_FILE", ca.as_os_str())]).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn https_and_wss_both_refuse_a_certificate_from_an_unknown_ca() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (report, served) = run_scenario(REFUSED, &pki()?, &[]).await?;
    assert!(report.contains("https=err"), "{report}");
    assert!(report.contains("wss=err"), "{report}");
    let (https, wss) = wait_for_refusals(&served).await;
    assert!(
        https.iter().any(|error| error.contains("UnknownCA")),
        "{https:?}"
    );
    assert!(
        wss.iter().any(|error| error.contains("UnknownCA")),
        "{wss:?}"
    );
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 0);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 0);
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_root_in_ssl_cert_dir_and_a_root_in_ssl_cert_file_are_both_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (from_dir, from_file) = (pki()?, pki()?);
    let (dir, file) = (Scratch::new()?, Scratch::new()?);
    write_pem(dir.path(), "a.pem", &from_dir.ca_pem)?;
    let file = write_pem(file.path(), "b.pem", &from_file.ca_pem)?;
    let env = [
        ("SSL_CERT_DIR", dir.path().as_os_str()),
        ("SSL_CERT_FILE", file.as_os_str()),
    ];
    for pki in [&from_dir, &from_file] {
        let (report, _) = run_scenario(UNIONED, pki, &env).await?;
        assert!(report.contains("https=ok"), "{report}");
        assert!(report.contains("wss=ok"), "{report}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_empty_ssl_cert_file_leaves_the_roots_in_ssl_cert_dir_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    write_pem(dir.path(), "a.pem", &pki.ca_pem)?;
    let env = [
        ("SSL_CERT_DIR", dir.path().as_os_str()),
        ("SSL_CERT_FILE", std::ffi::OsStr::new("")),
    ];
    let (report, _) = run_scenario(EMPTY, &pki, &env).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_root_in_the_second_directory_of_ssl_cert_dir_is_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, first, second) = (pki()?, Scratch::new()?, Scratch::new()?);
    write_pem(second.path(), "a.pem", &pki.ca_pem)?;
    let dirs = std::env::join_paths([first.path(), second.path()])?;
    let (report, served) =
        run_scenario(SECOND, &pki, &[("SSL_CERT_DIR", dirs.as_os_str())]).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_system_bundle_and_ssl_cert_file_are_both_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (system, configured) = (pki()?, pki()?);
    let (system_dir, configured_dir) = (Scratch::new()?, Scratch::new()?);
    let system_bundle = write_pem(system_dir.path(), "system.pem", &system.ca_pem)?;
    let configured_file = write_pem(configured_dir.path(), "configured.pem", &configured.ca_pem)?;
    let env = [
        (SYSTEM_BUNDLE, system_bundle.as_os_str()),
        ("SSL_CERT_FILE", configured_file.as_os_str()),
    ];
    for pki in [&system, &configured] {
        let (report, served) = run_scenario(SYSTEM_AND_FILE, pki, &env).await?;
        assert!(report.contains("https=ok"), "{report}");
        assert!(report.contains("wss=ok"), "{report}");
        assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
        assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_root_in_the_second_directory_of_ssl_cert_dir_is_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, first, second) = (pki()?, Scratch::new()?, Scratch::new()?);
    write_pem(second.path(), "a.pem", &pki.ca_pem)?;
    std::fs::write(
        second.path().join("broken.pem"),
        "-----BEGIN CERTIFICATE-----\n!!notbase64!!\n-----END CERTIFICATE-----\n",
    )?;
    std::fs::create_dir(second.path().join("nested"))?;
    std::os::unix::fs::symlink(
        second.path().join("missing.pem"),
        second.path().join("dangling.pem"),
    )?;
    std::fs::remove_dir(first.path())?;
    let dirs = std::env::join_paths([first.path(), second.path()])?;
    let (report, served) =
        run_scenario(SECOND, &pki, &[("SSL_CERT_DIR", dirs.as_os_str())]).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}

async fn assert_trusted(
    name: &str,
    pki: &harness::Pki,
    env: &[(&str, &std::ffi::OsStr)],
) -> Result<()> {
    let (report, served) = run_scenario(name, pki, env).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_der_invalid_block_in_ssl_cert_dir_leaves_the_good_root_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    write_pem(dir.path(), "a.pem", &pki.ca_pem)?;
    write_pem(dir.path(), "bad.pem", DER_INVALID)?;
    let env = [("SSL_CERT_DIR", dir.path().as_os_str())];
    assert_trusted(BAD_DIR_BLOCK, &pki, &env).await
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_der_invalid_block_after_the_root_in_one_file_leaves_it_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    write_pem(
        dir.path(),
        "mixed.pem",
        &format!("{}\n{DER_INVALID}", pki.ca_pem),
    )?;
    let env = [("SSL_CERT_DIR", dir.path().as_os_str())];
    assert_trusted(BAD_SAME_FILE, &pki, &env).await
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_der_invalid_block_before_the_root_in_ssl_cert_file_leaves_it_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    let file = write_pem(
        dir.path(),
        "ca.pem",
        &format!("{DER_INVALID}\n{}", pki.ca_pem),
    )?;
    let env = [("SSL_CERT_FILE", file.as_os_str())];
    assert_trusted(BAD_CERT_FILE, &pki, &env).await
}

#[tokio::test]
async fn an_unterminated_certificate_before_the_root_in_ssl_cert_file_leaves_it_trusted()
-> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    let file = write_pem(
        dir.path(),
        "ca.pem",
        &format!("-----BEGIN CERTIFICATE-----\nAAAA\n{}", pki.ca_pem),
    )?;
    let env = [("SSL_CERT_FILE", file.as_os_str())];
    assert_trusted(UNTERMINATED, &pki, &env).await
}

#[tokio::test]
async fn an_ssl_cert_file_of_rejected_blocks_reports_that_the_roots_were_rejected() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    let rejected = "-----BEGIN CERTIFICATE-----\n!!notbase64!!\n-----END CERTIFICATE-----\n";
    let file = write_pem(dir.path(), "ca.pem", &format!("{rejected}{rejected}"))?;
    let (report, _) =
        run_scenario(REJECTED_ROOTS, &pki, &[("SSL_CERT_FILE", file.as_os_str())]).await?;
    assert!(report.contains("https=err"), "{report}");
    assert!(report.contains("wss=err"), "{report}");
    assert!(report.contains("roots were rejected"), "{report}");
    assert!(!report.contains("holds no certificate"), "{report}");
    Ok(())
}
