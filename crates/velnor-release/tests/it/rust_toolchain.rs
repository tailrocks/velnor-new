// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{ReleaseError, ReleasePlan};

use crate::fixture::{TestResult, files};

#[test]
fn release_plans_require_an_exact_rust_toolchain_pin() -> TestResult {
    let mut files = files();
    files.rust_toolchain = Some("7.8.9".to_owned());
    assert_eq!(ReleasePlan::read(&files)?.rust_toolchain, "7.8.9");

    for pin in [None, Some("stable")] {
        files.rust_toolchain = pin.map(str::to_owned);
        assert_eq!(
            ReleasePlan::read(&files).err(),
            Some(ReleaseError::RustToolchainNotPinned)
        );
    }
    Ok(())
}
