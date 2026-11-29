// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;

use super::support::{RUNNER, Sandbox, cleanup, succeeded};

const INSTALLED: &str = "/var/lib/velnor/bin/velnor-runner-dumpable";
const WATCH: &str = "sleep 60 | \"$0\" run --jit - --work-dir /work &\npid=$!\ni=0\nwhile [ $i -lt 1000 ]; do\n  if kill -0 $pid 2>/dev/null && ! cat /proc/$pid/environ >/dev/null 2>&1; then echo closed; kill $pid; exit 0; fi\n  i=$((i+1))\n  sleep 0.01\ndone\necho open; kill $pid; exit 1\n";

#[test]
fn a_step_cannot_open_the_environment_of_the_runner_it_runs_beside() {
    assert!(std::fs::copy(RUNNER, INSTALLED).is_ok());
    assert!(std::fs::set_permissions(INSTALLED, std::fs::Permissions::from_mode(0o755)).is_ok());
    let sandbox = Sandbox::new("dumpable");
    let output = sandbox.run(&["/bin/sh", "-c", WATCH, INSTALLED]);
    let _ = std::fs::remove_file(INSTALLED);
    assert_eq!(succeeded(&output).trim(), "closed");
    assert!(cleanup(&sandbox).status.success());
}
