// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::build_fixture::Source;

#[test]
fn the_validation_script_gets_no_credentials_and_leaves_no_process_behind() {
    let source = Source::new("script-env");
    source.script("sleep 30 &\nenv > \"$PWD/../script.env\"");
    let run = source.run(
        &[],
        &[
            ("KUBECONFIG", Some("/etc/kube/config")),
            ("CARGO_HOME", Some("/etc/cargo")),
        ],
    );
    assert!(run.ok, "{}", run.stderr);
    let seen = source.text("script.env");
    assert!(seen.contains("PATH="), "{seen}");
    assert!(
        seen.contains("HOME=") && seen.contains("/.velnor-job-image-candidate-"),
        "build-test.sh kept the real home directory: {seen}"
    );
    for hidden in [
        "DOCKER_HOST",
        "KUBECONFIG",
        "CARGO_HOME",
        "DOCKER_CONFIG",
        "FAKE_DIR",
    ] {
        assert!(!seen.contains(hidden), "{hidden} reached build-test.sh");
    }
}

#[test]
fn the_validation_script_home_is_not_inside_the_source_or_the_output_directory() {
    let source = Source::new("script-home");
    source.script("env > \"$PWD/../script.env\"");
    let run = source.run(&[], &[]);
    assert!(run.ok, "{}", run.stderr);
    let home = source
        .text("script.env")
        .lines()
        .find_map(|line| line.strip_prefix("HOME=").map(str::to_owned))
        .unwrap_or_default();
    assert!(home.contains("/.velnor-job-image-candidate-"), "{home}");
    assert!(!home.contains("-script-home/"), "{home}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_process_that_left_the_script_session_is_stopped_before_the_build_runs() {
    let source = Source::new("script-detached");
    source.script(concat!(
        "setsid sh -c 'echo $$ > \"$1.tmp\" && mv \"$1.tmp\" \"$1\"; while :; do sleep 1; done' sh \"$PWD/../detached.pid\" >/dev/null 2>&1 &\n",
        "while [ ! -e \"$PWD/../detached.pid\" ]; do sleep 0.01; done"
    ));
    let run = source.run(&[], &[]);
    assert!(run.ok, "{}", run.stderr);
    let text = source.text("detached.pid");
    let Ok(pid) = text.trim().parse::<u32>() else {
        panic!("the detached process never published its process id: {text:?}");
    };
    assert!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "a process started by build-test.sh was still running after the build"
    );
}
