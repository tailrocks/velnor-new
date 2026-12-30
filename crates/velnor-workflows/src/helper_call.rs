// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::command_scan::segments;
use crate::wrappers::{Invoked, invoked};

const fn floor(patch: u64) -> (u64, u64, u64) {
    (0, 1, patch)
}

pub const HELPER_COMMANDS: &[(&str, (u64, u64, u64))] = &[
    ("report", floor(81)),
    ("bench", floor(81)),
    ("inputs", floor(81)),
    ("release-gate", floor(81)),
    ("gate", floor(81)),
    ("fetch-reports", floor(86)),
    ("check-tag", floor(81)),
    ("release", floor(81)),
    ("plan", floor(81)),
    ("merge-group-passed", floor(88)),
    ("merge-queue-check", floor(100)),
    ("verdict", floor(118)),
    ("write-request", floor(81)),
    ("resolve-qualification", floor(88)),
    ("prepare", floor(81)),
    ("crates-mirror", floor(81)),
    ("fetch", floor(88)),
    ("fetch-assets", floor(109)),
    ("homebrew", floor(125)),
    ("private-token-allowed", floor(88)),
    ("app-token", floor(112)),
    ("revoke-token", floor(114)),
    ("mbx-store", floor(81)),
    ("tools-local", floor(89)),
    ("tools-verify", floor(109)),
    ("check-metadata", floor(81)),
    ("check-configurations", floor(81)),
    ("lane-guard", floor(81)),
    ("test-groups", floor(90)),
    ("artifacts", floor(110)),
    ("restored", floor(81)),
    ("delta", floor(95)),
    ("image", floor(116)),
    ("cache", floor(81)),
    ("run", floor(81)),
    ("sources", floor(88)),
    ("timings", floor(81)),
    ("mise-pin", floor(109)),
    ("validate-artifact-id", floor(89)),
    ("qualification", floor(89)),
    ("runner-drift", floor(117)),
    ("scan-secrets", floor(129)),
    ("mbx-grant", floor(135)),
    ("mbx-redeem", floor(135)),
    ("checks", floor(144)),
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
