// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Owned, Scope, read, write};
use crate::config::ConnectionId;

#[test]
fn writing_a_connection_keeps_the_record_of_a_connection_named_like_its_staging_file()
-> Result<(), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    let dotted = ConnectionId::parse(".a.tmp")?;
    let plain = ConnectionId::parse("a")?;
    let first = Owned {
        name: "velnor-a".to_owned(),
        runner_group_id: 1,
        scope: Scope::Repository { repository_id: 1 },
        server: "https://example.invalid/".to_owned(),
        scale_set_id: Some(7),
    };
    let second = Owned {
        scale_set_id: Some(8),
        ..first.clone()
    };
    write(state.path(), &dotted, &first)?;
    write(state.path(), &plain, &second)?;
    assert_eq!(read(state.path(), &dotted)?, Some(first));
    assert_eq!(read(state.path(), &plain)?, Some(second));
    Ok(())
}

#[test]
fn a_fifo_in_place_of_the_record_is_a_config_error_and_does_not_block()
-> Result<(), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    let id = ConnectionId::parse("lab")?;
    std::fs::create_dir(state.path().join(super::DIRECTORY))?;
    let fifo = super::record(state.path(), &id);
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()?
            .success()
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    let path = state.path().to_path_buf();
    std::thread::spawn(move || {
        let _ = sender.send(read(&path, &id));
    });
    let outcome = receiver
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|_| "a FIFO in place of the record hung the read")?;
    assert_eq!(outcome, Err(crate::error::HostError::Config));
    Ok(())
}
