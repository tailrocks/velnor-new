// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use super::*;

#[test]
fn fixture_teardown_does_not_wait_for_a_silent_client() -> TestResult<()> {
    let api = DockerApiFixture::new(ApiPlan::new("0000000000000000000000000000000000000000"))?;
    let mut silent = UnixStream::connect(api.socket())?;
    let mut probe = UnixStream::connect(api.socket())?;
    probe.write_all(b"GET /probe HTTP/1.1\r\nHost: fixture\r\n\r\n")?;
    let mut reply = Vec::new();
    probe.read_to_end(&mut reply)?;
    assert_ne!(reply.len(), 0);
    drop(api);
    let mut closed = [0_u8; 1];
    assert_eq!(
        silent.read(&mut closed)?,
        0,
        "fixture teardown left a silent client connected"
    );
    Ok(())
}

fn assert_stall_fails_and_cleans_up(fault: ApiFault) -> TestResult<()> {
    let git = GitFixture::new()?;
    let mut plan = ApiPlan::new(git.source_sha());
    plan.fault = Some(fault);
    let (output, state) =
        qualify_with_timeout(&git, git.source_sha(), plan, Duration::from_secs(60))?;
    assert_failed_and_cleaned(&output, &state);
    Ok(())
}

macro_rules! stall_cases {
    ($($name:ident => $fault:ident,)*) => {
        $(
            #[test]
            fn $name() -> TestResult<()> {
                assert_stall_fails_and_cleans_up(ApiFault::$fault)
            }
        )*
    };
}

stall_cases! {
    stall_image_inspect => StallImageInspect,
    stall_container_create => StallContainerCreate,
    stall_container_start => StallContainerStart,
    stall_container_inspect => StallContainerInspect,
    stall_wait => StallWait,
    stall_logs => StallLogs,
    stall_exec_create => StallExecCreate,
    stall_exec_stream => StallExecStream,
}
