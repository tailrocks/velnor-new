// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::command_scan::segments;
use crate::wrappers::{Invoked, invoked};

pub const HELPER_COMMANDS: &[(&str, (u64, u64, u64))] = &[
    ("report", (0, 1, 81)),
    ("bench", (0, 1, 81)),
    ("inputs", (0, 1, 81)),
    ("release-gate", (0, 1, 81)),
    ("gate", (0, 1, 81)),
    ("fetch-reports", (0, 1, 86)),
    ("check-tag", (0, 1, 81)),
    ("release", (0, 1, 81)),
    ("plan", (0, 1, 81)),
    ("merge-group-passed", (0, 1, 88)),
    ("merge-queue-check", (0, 1, 100)),
    ("verdict", (0, 1, 118)),
    ("write-request", (0, 1, 81)),
    ("resolve-qualification", (0, 1, 88)),
    ("prepare", (0, 1, 81)),
    ("crates-mirror", (0, 1, 81)),
    ("fetch", (0, 1, 88)),
    ("fetch-assets", (0, 1, 109)),
    ("homebrew", (0, 1, 125)),
    ("private-token-allowed", (0, 1, 88)),
    ("app-token", (0, 1, 112)),
    ("revoke-token", (0, 1, 114)),
    ("mbx-store", (0, 1, 81)),
    ("tools-local", (0, 1, 89)),
    ("tools-verify", (0, 1, 109)),
    ("check-metadata", (0, 1, 81)),
    ("check-configurations", (0, 1, 81)),
    ("lane-guard", (0, 1, 81)),
    ("test-groups", (0, 1, 90)),
    ("artifacts", (0, 1, 110)),
    ("restored", (0, 1, 81)),
    ("delta", (0, 1, 95)),
    ("image", (0, 1, 116)),
    ("cache", (0, 1, 81)),
    ("run", (0, 1, 81)),
    ("sources", (0, 1, 88)),
    ("timings", (0, 1, 81)),
    ("mise-pin", (0, 1, 109)),
    ("validate-artifact-id", (0, 1, 89)),
    ("qualification", (0, 1, 89)),
    ("runner-drift", (0, 1, 117)),
    ("scan-secrets", (0, 1, 129)),
    ("mbx-grant", (0, 1, 135)),
    ("mbx-redeem", (0, 1, 135)),
];

pub(crate) fn subcommand(run: &str) -> Option<String> {
    let command = segments(run)?.into_iter().next()?;
    command.into_iter().nth(1).map(|word| word.text)
}

/// Whether a command of a `run` value is the `velnor-ci` helper.
///
/// `wrappers::invoked` looks through assignments, `env` and the other command wrappers and
/// reads every command of a sequence, so `nohup velnor-ci check`, `timeout 5 velnor-ci check`
/// and `sh -c 'velnor-ci check'` call the helper like `velnor-ci check`. A command that the
/// scan cannot read counts when any word of it names the helper. A command word counts when
/// its basename is exactly `velnor-ci`, so `velnor-ci`, `/usr/local/bin/velnor-ci` and
/// `~/bin/velnor-ci` do, and `velnor-cix` and `echo velnor-ci-notes` do not. A path that
/// stays inside the workspace (`./velnor-ci`, `stage/velnor-ci`) is a binary of the
/// repository, not the pinned helper that `helper = true` installs, and the write token rule
/// treats it as repository code. `cargo run -p velnor-ci` is not the helper either.
pub(crate) fn calls_velnor_ci(run: &str) -> bool {
    invoked(run).iter().any(|call| match call {
        Invoked::Command(words) => words.first().is_some_and(|word| names_helper(word)),
        Invoked::Opaque(words) => words.iter().any(|word| names_helper(word)),
    })
}

fn names_helper(word: &str) -> bool {
    word.rsplit('/').next() == Some("velnor-ci") && !inside_workspace(word)
}

fn inside_workspace(word: &str) -> bool {
    word.contains('/')
        && !word.starts_with(['/', '~'])
        && !word.contains('$')
        && !word.split('/').any(|part| part == "..")
}
