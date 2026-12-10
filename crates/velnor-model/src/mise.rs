// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use crate::{Os, ToolLock, ToolPin, ToolRequest};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MisePlatform<'a> {
    os: &'a str,
    arch: &'a str,
}

impl<'a> MisePlatform<'a> {
    #[must_use]
    pub fn new(os: &'a str, arch: &'a str) -> Self {
        Self {
            os: normalized_os(os),
            arch: normalized_arch(arch),
        }
    }

    #[must_use]
    pub fn matches(self, filter: &str) -> bool {
        let (os, arch) = filter
            .split_once('/')
            .map_or((filter, None), |(os, arch)| (os, Some(arch)));
        (normalized_os(os) == self.os || (os == "unix" && self.os != "windows"))
            && arch.is_none_or(|arch| normalized_arch(arch) == self.arch)
    }

    #[must_use]
    pub fn lock_key(self) -> String {
        format!("{}-{}", self.os, self.arch)
    }
}

impl MisePlatform<'static> {
    #[must_use]
    pub fn runner(label: &str) -> Option<Self> {
        let label = label.to_ascii_lowercase();
        let has_token = |token| label.split('-').any(|part| part == token);
        let arm = names_arm(&label);
        if has_token("ubuntu") || has_token("linux") {
            Some(Self::new("linux", if arm { "arm64" } else { "x64" }))
        } else if has_token("macos") {
            let intel = label.ends_with("-13")
                || label.ends_with("-intel")
                || label.ends_with("-large")
                || ["x64", "amd64", "x86_64"]
                    .iter()
                    .any(|token| has_token(token));
            Some(Self::new("macos", if intel { "x64" } else { "arm64" }))
        } else if has_token("windows") {
            Some(Self::new("windows", if arm { "arm64" } else { "x64" }))
        } else {
            None
        }
    }

    #[must_use]
    pub fn is_linux_x64_pool(label: &str, declared_os: Option<Os>) -> bool {
        let label = label.to_ascii_lowercase();
        let names = |words: &[&str]| words.iter().any(|word| label.contains(word));
        let linux = match declared_os {
            Some(os) => os == Os::Linux,
            None => names(&["ubuntu", "linux"]),
        };
        linux
            && !names_arm(&label)
            && !names(&[
                "mac", "osx", "darwin", "win", "aarch", "s390", "ppc", "riscv", "i386", "i686",
                "graviton",
            ])
    }
}

fn names_arm(label: &str) -> bool {
    label.contains("arm") || label.contains("aarch64")
}

fn normalized_os(os: &str) -> &str {
    match os {
        "darwin" => "macos",
        "win" => "windows",
        other => other,
    }
}

fn normalized_arch(arch: &str) -> &str {
    match arch {
        "aarch64" => "arm64",
        "x86_64" | "amd64" => "x64",
        other => other,
    }
}

impl ToolRequest {
    #[must_use]
    pub fn applies_on(&self, platform: MisePlatform<'_>) -> bool {
        self.os
            .as_ref()
            .is_none_or(|filters| filters.iter().any(|filter| platform.matches(filter)))
    }
}

impl ToolPin {
    pub fn locked_on(&self, platform: MisePlatform<'_>) -> Result<Vec<&ToolLock>, String> {
        let mut found = Vec::new();
        for request in self
            .requested
            .iter()
            .filter(|request| request.applies_on(platform))
        {
            let candidates: Vec<_> = self
                .locked
                .iter()
                .filter(|row| {
                    options_match(request, row)
                        && row.os.as_ref().is_none_or(|filters| {
                            filters.iter().any(|filter| platform.matches(filter))
                        })
                        && if row.specifiers.is_empty() {
                            version_matches(&request.version, &row.version)
                        } else {
                            row.specifiers.contains(&request.version)
                        }
                })
                .collect();
            let ambiguous = candidates.iter().any(|row| {
                row.specifiers.is_empty()
                    && self
                        .requested
                        .iter()
                        .filter(|other| {
                            options_match(other, row)
                                && version_matches(&other.version, &row.version)
                        })
                        .map(|other| &other.version)
                        .collect::<BTreeSet<_>>()
                        .len()
                        > 1
            });
            if candidates.len() != 1 || ambiguous {
                return Err(format!(
                    "request {} has no unambiguous locked version; regenerate mise.lock with specifiers",
                    request.version
                ));
            }
            found.extend(candidates);
        }
        Ok(found)
    }
}

fn options_match(request: &ToolRequest, row: &ToolLock) -> bool {
    let packslip = row
        .backend
        .as_deref()
        .is_some_and(|backend| backend.starts_with("packslip:"));
    request
        .options
        .iter()
        .filter(|(key, _)| !(packslip && key.as_str() == "workflow"))
        .eq(row.options.iter())
}

fn version_matches(request: &str, version: &str) -> bool {
    request == version
        || request == "latest"
        || version
            .strip_prefix(request)
            .is_some_and(|rest| rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::MisePlatform;
    use crate::Os;

    #[test]
    fn a_moved_linux_x64_job_needs_a_pool_that_names_linux_x64() {
        let rows = [
            ("ubuntu-26.04-scale-set", None, true),
            ("velnor-linux-x64", None, true),
            ("velnor-box", Some(Os::Linux), true),
            ("ubuntu-26.04-scale-set", Some(Os::Linux), true),
            ("velnor-box", None, false),
            ("build-pool", None, false),
            ("macbook-pro-pool", None, false),
            ("osx-build", None, false),
            ("win11-pool", None, false),
            ("windows11-runner", None, false),
            ("winnt-pool", None, false),
            ("my-mac-pool", None, false),
            ("pool-aarch64", None, false),
            ("ubuntu-aarch-pool", None, false),
            ("linux-s390x-pool", None, false),
            ("ubuntu-ppc64le", None, false),
            ("linux-riscv64-pool", None, false),
            ("linux-i386-pool", None, false),
            ("linux-i686-pool", None, false),
            ("ubuntu-graviton-pool", None, false),
            ("build-arm64", None, false),
            ("ubuntu-26.04-arm-scale-set", None, false),
            ("velnor-box", Some(Os::Macos), false),
            ("velnor-box", Some(Os::Windows), false),
            ("ubuntu-26.04-scale-set", Some(Os::Macos), false),
        ];
        for (label, declared_os, accepted) in rows {
            assert_eq!(
                MisePlatform::is_linux_x64_pool(label, declared_os),
                accepted,
                "{label} {declared_os:?}"
            );
        }
    }
}
