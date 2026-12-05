// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ReleaseRunners, RunnerArch};

pub(crate) fn legacy(text: &str) -> String {
    let hosted = ReleaseRunners::BelowHelperGate.fallback(RunnerArch::X64);
    let arm = ReleaseRunners::BelowHelperGate.fallback(RunnerArch::Arm64);
    text.replace("ubuntu-26.04-arm", arm).replace_standalone(hosted)
}

trait StandaloneReplace {
    fn replace_standalone(&self, with: &str) -> String;
}

impl StandaloneReplace for String {
    fn replace_standalone(&self, with: &str) -> String {
        let mut out = String::new();
        let mut rest = self.as_str();
        while let Some(at) = rest.find("ubuntu-26.04") {
            let end = at + "ubuntu-26.04".len();
            out.push_str(&rest[..at]);
            if rest[end..].starts_with('-') {
                out.push_str("ubuntu-26.04");
            } else {
                out.push_str(with);
            }
            rest = &rest[end..];
        }
        out.push_str(rest);
        out
    }
}
