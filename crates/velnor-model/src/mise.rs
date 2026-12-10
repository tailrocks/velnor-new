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
        if names_foreign_arch(&words)
            || names_x86_32(&words)
            || words
                .iter()
                .copied()
                .any(|word| os_family(word).is_some_and(|other| other != family))
        {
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
            Family::Other => None,
        }
    }

    #[must_use]
    pub fn names_other_os_or_arch(label: &str) -> bool {
        names_other_os_or_arch_in(&label_words(&label.to_ascii_lowercase()))
    }

    #[must_use]
    pub fn is_linux_x64_pool(label: &str, declared_os: Option<Os>) -> bool {
        let label = label.to_ascii_lowercase();
        let words = label_words(&label);
        if label.is_empty()
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            || names_other_os_or_arch_in(&words)
        {
            return false;
        }
        if let Some(os) = declared_os {
            return os == Os::Linux;
        }
        let ubuntu = words.contains(&"ubuntu");
        let linux = ubuntu || words.contains(&"linux");
        linux && (names_x64(&words) || ubuntu)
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
    Other,
}

const FOREIGN_ARCH_PREFIXES: &[&str] = &[
    "ppc", "power", "riscv", "s390", "sparc", "mips", "loong", "i386", "i486", "i586", "i686",
    "ia64",
];

/// Names of arm64 CPUs and boards: they read as arm64 where the word `arm` is absent.
const ARM_FAMILY_PREFIXES: &[&str] = &["ampere", "graviton", "altra", "cobalt", "rpi", "raspberry"];

const OTHER_OS_PREFIXES: &[&str] = &[
    "freebsd", "openbsd", "netbsd", "solaris", "illumos", "android", "cygwin",
];

const OTHER_OS_STEMS: &[&str] = &["aix", "hpux", "ios"];

fn label_words(label: &str) -> Vec<&str> {
    label.split(['-', '_', '.']).collect()
}

fn os_family(word: &str) -> Option<Family> {
    if matches!(word, "ubuntu" | "linux") {
        Some(Family::Linux)
    } else if ["mac", "osx", "darwin"]
        .iter()
        .any(|prefix| word.starts_with(prefix))
    {
        Some(Family::Macos)
    } else if word.starts_with("win") {
        Some(Family::Windows)
    } else if OTHER_OS_PREFIXES
        .iter()
        .any(|prefix| word.starts_with(prefix))
        || OTHER_OS_STEMS
            .iter()
            .any(|stem| stem_then_digits(word, stem))
    {
        Some(Family::Other)
    } else {
        None
    }
}

fn names_arm(word: &str) -> bool {
    word.contains("arm")
        || word.contains("aarch")
        || ARM_FAMILY_PREFIXES
            .iter()
            .any(|prefix| word.starts_with(prefix))
}

/// Every `x86` word needs `64` right after it; one without is 32-bit.
fn names_x86_32(words: &[&str]) -> bool {
    words
        .iter()
        .enumerate()
        .any(|(index, word)| *word == "x86" && words.get(index + 1) != Some(&"64"))
}

fn stem_then_digits(word: &str, stem: &str) -> bool {
    word.strip_prefix(stem)
        .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
}

fn starts_with_digit(word: &str) -> bool {
    word.starts_with(|next: char| next.is_ascii_digit())
}

fn names_apple_silicon(words: &[&str]) -> bool {
    words.iter().any(|word| {
        word.starts_with("apple") || word.strip_prefix('m').is_some_and(starts_with_digit)
    }) || words
        .windows(2)
        .any(|pair| pair[0] == "m" && starts_with_digit(pair[1]))
}

fn names_foreign_arch(words: &[&str]) -> bool {
    words.iter().any(|word| {
        FOREIGN_ARCH_PREFIXES
            .iter()
            .any(|prefix| word.starts_with(prefix))
    })
}

fn names_other_os_or_arch(word: &str) -> bool {
    names_arm(word) || os_family(word).is_some_and(|family| family != Family::Linux)
}

fn names_other_os_or_arch_in(words: &[&str]) -> bool {
    names_foreign_arch(words)
        || names_x86_32(words)
        || names_apple_silicon(words)
        || words.iter().copied().any(names_other_os_or_arch)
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
