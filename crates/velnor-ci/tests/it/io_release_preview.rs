// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod cli_errors;
mod cli_preview;
mod cli_publish_open;
mod cli_publish_preview;
mod git_version;
mod server;
mod tap_e2e;

#[test]
fn prune_preserves_tap_pins() {
    tap_e2e::run_prune_preserves_tap_pins();
}

#[test]
fn large_release_page_is_read() {
    cli_preview::run_large_release_page_is_read();
}

#[test]
fn redirected_version_asset_drops_authorization() {
    cli_preview::run_redirected_version_asset_drops_authorization();
}
