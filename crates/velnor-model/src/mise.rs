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
        let words = label_words(&label);
        let family = words.iter().copied().find_map(|word| match word {
            "ubuntu" | "linux" => Some(Family::Linux),
            "macos" => Some(Family::Macos),
            "windows" => Some(Family::Windows),
            _ => None,
        })?;
        if words.iter().copied().any(|word| {
            names_foreign_arch(word) || os_family(word).is_some_and(|other| other != family)
        }) {
            return None;
        }
        let arm = words.iter().copied().any(names_arm);
        match family {
            Family::Linux => Some(Self::new("linux", if arm { "arm64" } else { "x64" })),
            Family::Macos => {
                let intel = label.ends_with("-13")
                    || label.ends_with("-intel")
                    || label.ends_with("-large")
                    || names_x64(&words);
                Some(Self::new("macos", if intel { "x64" } else { "arm64" }))
            }
            Family::Windows => Some(Self::new("windows", if arm { "arm64" } else { "x64" })),
            Family::Bsd => None,
        }
    }

    #[must_use]
    pub fn names_other_os_or_arch(label: &str) -> bool {
        label_words(&label.to_ascii_lowercase())
            .into_iter()
            .any(names_other_os_or_arch)
    }

    #[must_use]
    pub fn is_linux_x64_pool(label: &str, declared_os: Option<Os>) -> bool {
        let label = label.to_ascii_lowercase();
        let words = label_words(&label);
        if words.iter().copied().any(names_other_os_or_arch) {
            return false;
        }
        if let Some(os) = declared_os {
            return os == Os::Linux;
        }
        let ubuntu = words.contains(&"ubuntu");
        let linux = ubuntu || words.contains(&"linux");
        linux && (names_x64(&words) || (ubuntu && !words.contains(&"x86")))
    }
}

pub const LINUX_X64_NAMING: &str = "a whole word ubuntu or linux and no word naming another OS or \
    architecture, such as arm64, s390x, mac or windows; ubuntu alone means x64, and linux needs a \
    whole word x64, amd64, x86_64 or x86-64";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Linux,
    Macos,
    Windows,
    Bsd,
}

const FOREIGN_ARCH_PREFIXES: &[&str] = &[
    "ppc", "power", "riscv", "s390", "sparc", "mips", "loong", "i386", "i486", "i586", "i686",
    "ampere", "graviton",
];

fn label_words(label: &str) -> Vec<&str> {
    label.split(['-', '_', '.']).collect()
}

fn os_family(word: &str) -> Option<Family> {
    if matches!(word, "ubuntu" | "linux") {
        Some(Family::Linux)
    } else if ["macos", "osx", "darwin"]
        .iter()
        .any(|prefix| word.starts_with(prefix))
        || stem_then_digits(word, "mac")
    {
        Some(Family::Macos)
    } else if word.starts_with("windows") || stem_then_digits(word, "win") {
        Some(Family::Windows)
    } else if ["freebsd", "openbsd", "netbsd"]
        .iter()
        .any(|prefix| word.starts_with(prefix))
    {
        Some(Family::Bsd)
    } else {
        None
    }
}

fn names_arm(word: &str) -> bool {
    word.contains("arm") || word.contains("aarch")
}

fn names_foreign_arch(word: &str) -> bool {
    FOREIGN_ARCH_PREFIXES
        .iter()
        .any(|prefix| word.starts_with(prefix))
        || word
            .strip_prefix('m')
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

fn names_other_os_or_arch(word: &str) -> bool {
    names_arm(word)
        || names_foreign_arch(word)
        || os_family(word).is_some_and(|family| family != Family::Linux)
}

fn stem_then_digits(word: &str, stem: &str) -> bool {
    word.strip_prefix(stem)
        .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
}

fn names_x64(words: &[&str]) -> bool {
    words.contains(&"x64")
        || words.contains(&"amd64")
        || words.windows(2).any(|pair| pair == ["x86", "64"])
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
mod tests;
