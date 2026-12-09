// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::support::{Sandbox, cleanup, install_runner, succeeded};

const WATCH: &str = "sleep 60 | \"$0\" run --jit - --work-dir /work &\npid=$!\ni=0\nwhile [ $i -lt 1000 ]; do\n  if kill -0 $pid 2>/dev/null && ! cat /proc/$pid/environ >/dev/null 2>&1; then echo closed; kill $pid; exit 0; fi\n  i=$((i+1))\n  sleep 0.01\ndone\necho open; kill $pid; exit 1\n";

#[test]
fn a_step_cannot_open_the_environment_of_the_runner_it_runs_beside() {
    let installed = install_runner("velnor-runner-dumpable");
    let sandbox = Sandbox::new("dumpable");
    let output = sandbox.run(&["/bin/sh", "-c", WATCH, &installed]);
    let _ = std::fs::remove_file(&installed);
    assert_eq!(succeeded(&output).trim(), "closed");
    assert!(cleanup(&sandbox).status.success());
}

const PROBE: &str = r#"
import ctypes, errno, os, sys
kind, pid, role = sys.argv[1], int(sys.argv[2]), sys.argv[3]
libc = ctypes.CDLL(None, use_errno=True)
libc.ptrace.restype = ctypes.c_long
libc.ptrace.argtypes = [ctypes.c_long, ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p]
libc.process_vm_readv.restype = ctypes.c_ssize_t
libc.process_vm_readv.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_ulong, ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong]
class Vec(ctypes.Structure):
    _fields_ = [("base", ctypes.c_void_p), ("len", ctypes.c_size_t)]
def attach():
    return 0 if libc.ptrace(16, pid, None, None) == 0 else ctypes.get_errno()
def mem():
    try:
        os.close(os.open("/proc/%d/mem" % pid, os.O_RDONLY))
        return 0
    except OSError as error:
        return error.errno
def readv():
    buffer = ctypes.create_string_buffer(1)
    local = Vec(ctypes.cast(buffer, ctypes.c_void_p), 1)
    remote = Vec(None, 1)
    done = libc.process_vm_readv(pid, ctypes.byref(local), 1, ctypes.byref(remote), 1, 0)
    return 0 if done == 1 else ctypes.get_errno()
observed = {"attach": attach, "mem": mem, "readv": readv}[kind]()
allowed = {"attach": 0, "mem": 0, "readv": errno.EFAULT}[kind]
refused = {"attach": errno.EPERM, "mem": errno.EACCES, "readv": errno.EPERM}[kind]
sys.exit(0 if observed == (allowed if role == "control" else refused) else 1)
"#;

fn probe_script() -> String {
    format!(
        "probe='{PROBE}'\nsleep 60 | \"$0\" run --jit - --work-dir /work &\npid=$!\nsleep 30 &\nchild=$!\ni=0\nwhile [ $i -lt 1000 ]; do\n  if kill -0 $pid 2>/dev/null && ! cat /proc/$pid/environ >/dev/null 2>&1; then break; fi\n  i=$((i+1))\n  sleep 0.01\ndone\nfor kind in attach mem readv; do\n  if /usr/bin/python3 -c \"$probe\" $kind $child control; then echo \"$kind control ok\"; else echo \"$kind control failed\"; fi\n  if /usr/bin/python3 -c \"$probe\" $kind $pid refused; then echo \"$kind closed\"; else echo \"$kind open\"; fi\ndone\nkill -9 $pid $child\nexit 0\n"
    )
}

#[test]
fn a_step_cannot_attach_to_the_runner_it_runs_beside() {
    let installed = install_runner("velnor-runner-attach");
    let sandbox = Sandbox::new("attach");
    let output = sandbox.run(&["/bin/sh", "-c", &probe_script(), &installed]);
    let _ = std::fs::remove_file(&installed);
    assert_eq!(
        succeeded(&output).lines().collect::<Vec<_>>(),
        [
            "attach control ok",
            "attach closed",
            "mem control ok",
            "mem closed",
            "readv control ok",
            "readv closed",
        ]
    );
    assert!(cleanup(&sandbox).status.success());
}
