// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::discover_retirements;
use crate::host_controller::{fixture_config, public_fixture_config, removed_fixture};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn a_removed_connection_known_in_memory_is_not_rediscovered_from_its_snapshot() -> TestResult {
    let config = public_fixture_config("conn-test-1")?;
    let in_memory = config.connections().first().ok_or("connection")?.clone();
    let other = fixture_config("conn-test-2")?;
    let elsewhere = other.connections().first().ok_or("connection")?.clone();
    let dir = tempfile::tempdir()?;
    removed_fixture(dir.path(), &in_memory);

    let mut pending = vec![in_memory.clone()];
    discover_retirements(dir.path(), &config.without_connections(), &mut pending);
    assert_eq!(pending.as_slice(), std::slice::from_ref(&in_memory));

    removed_fixture(dir.path(), &elsewhere);
    discover_retirements(dir.path(), &config.without_connections(), &mut pending);
    assert_eq!(pending.len(), 2);
    assert!(pending.contains(&in_memory));
    assert!(
        pending
            .iter()
            .any(|binding| binding.same_identity(&elsewhere))
    );
    Ok(())
}
