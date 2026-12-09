// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::sync::OnceLock;

use crate::key_gates::{KeyGate, KeyRow, rows};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GateId {
    Name(&'static str),
    Config {
        file: &'static str,
        key: &'static str,
        value: Option<&'static str>,
        filled: bool,
        scope: Option<&'static str>,
    },
}

impl fmt::Display for GateId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => f.write_str(name),
            Self::Config {
                file,
                key,
                value,
                filled,
                scope,
            } => {
                write!(f, "{file}:{key}")?;
                if let Some(value) = value {
                    write!(f, "={value}")?;
                }
                if *filled {
                    f.write_str("+filled")?;
                }
                if let Some(scope) = scope {
                    write!(f, "@{scope}")?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Commit(&'static str);

impl Commit {
    /// # Panics
    ///
    /// Panics when `hex` is not 7 to 40 lowercase hex digits; in a `const` item that is a compile error.
    #[must_use]
    pub const fn new(hex: &'static str) -> Self {
        assert!(
            is_commit(hex.as_bytes()),
            "a commit is 7 to 40 lowercase hex digits"
        );
        Self(hex)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

#[must_use]
pub const fn is_commit(bytes: &[u8]) -> bool {
    if bytes.len() < 7 || bytes.len() > 40 {
        return false;
    }
    let mut index = 0;
    while index < bytes.len() {
        if !matches!(bytes[index], b'0'..=b'9' | b'a'..=b'f') {
            return false;
        }
        index += 1;
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HelperGate {
    id: GateId,
    patch: u64,
    via: Option<Commit>,
}

impl HelperGate {
    #[must_use]
    const fn named(id: &'static str, patch: u64) -> Self {
        Self {
            id: GateId::Name(id),
            patch,
            via: None,
        }
    }

    #[must_use]
    const fn config(
        file: &'static str,
        key: &'static str,
        value: Option<&'static str>,
        filled: bool,
        patch: u64,
    ) -> Self {
        Self {
            id: GateId::Config {
                file,
                key,
                value,
                filled,
                scope: None,
            },
            patch,
            via: None,
        }
    }

    #[must_use]
    const fn scoped(mut self, scope: &'static str) -> Self {
        if let GateId::Config {
            scope: ref mut slot,
            ..
        } = self.id
        {
            *slot = Some(scope);
        }
        self
    }

    #[must_use]
    const fn via(mut self, commit: &'static str) -> Self {
        self.via = Some(Commit::new(commit));
        self
    }

    #[must_use]
    pub const fn first(&self) -> (u64, u64, u64) {
        (0, 1, self.patch)
    }

    #[must_use]
    pub fn version(&self) -> String {
        format!("0.1.{}", self.patch)
    }

    #[must_use]
    pub const fn patch(&self) -> u64 {
        self.patch
    }

    #[must_use]
    pub const fn id(&self) -> GateId {
        self.id
    }

    #[must_use]
    pub const fn commit(&self) -> Option<Commit> {
        self.via
    }
}

fn convert(row: &KeyRow) -> KeyGate {
    let mut gate = HelperGate::config(
        row.file().name(),
        row.key(),
        row.value(),
        row.filled(),
        row.patch(),
    );
    if let Some(scope) = row.scope() {
        gate = gate.scoped(scope);
    }
    if let Some(commit) = row.commit() {
        gate = gate.via(commit.as_str());
    }
    KeyGate {
        file: row.file(),
        key: row.key(),
        value: row.value(),
        filled: row.filled(),
        gate,
    }
}

/// Every config key's gate, `rust-ci.toml` first. The rows are plain data; this is the only place
/// that turns one into a gate.
pub fn key_gates() -> impl Iterator<Item = &'static KeyGate> {
    static GATES: OnceLock<Vec<KeyGate>> = OnceLock::new();
    GATES.get_or_init(|| rows().map(convert).collect()).iter()
}

/// The named gates. They live inside this file so that no other module can build one.
pub mod helper_gates {
    use super::HelperGate;

    macro_rules! helper_gates {
        ($($name:ident = $patch:literal $(via $via:literal)?;)*) => {
            $(pub const $name: HelperGate = HelperGate::named(stringify!($name), $patch)$(.via($via))?;)*
            pub const ALL: &[HelperGate] = &[$($name),*];
        };
    }

    helper_gates! {
        ANCHOR_KEY_PRUNE_HELPER = 112 via "8f6ef6dd09";
        ANSIBLE_SELECT_HELPER = 113 via "3a4114ea3d";
        APART_LANE_HELPER = 120;
        APART_WASTE_HELPER = 123;
        AUDIT_BEFORE_SAVES_HELPER = 116 via "3797db0eb5";
        BATCHED_HELPER = 97;
        BUDGET_HELPER = 92;
        BUDGET_MODES_HELPER = 104;
        BUDGET_REQUIRED_CHECK_HELPER = 125 via "5fe4cb2316";
        BUDGET_STEP_HELPER = 116;
        BUILT_RECORD_HELPER = 107 via "4ee933bf35";
        CACHE_AFTER_PRODUCER_HELPER = 112 via "d937e8dfc6";
        CARRY_VERDICT_HELPER = 125 via "7a932db6aa";
        CASE_INSENSITIVE_LABEL_HELPER = 112 via "106a05c994";
        CHAINED_SAVES_HELPER = 110 via "c14fa4818f";
        CHECKED_SAVES_HELPER = 100;
        CHECKS_HELPER = 112 via "a60bd44dc6";
        CHECK_ALONE_POST_MERGE_HELPER = 97 via "e25d599090";
        CLEANUP_RUNNER_HELPER = 125 via "b4b3f10d8d";
        DELTA_CLEANUP_HELPER = 102 via "d56256c182";
        DELTA_HELPER = 95;
        DIRECT_SOURCES_HELPER = 125 via "c1103d9f84";
        DOCS_POST_MERGE_HELPER = 97 via "e25d599090";
        EARLY_POLICY_HELPER = 110 via "9c258dd24a";
        FAMILY_TAG_PUSH_CONCURRENCY_HELPER = 126 via "da50100ff5";
        FIRST_ARCHIVE_RELEASE = 94;
        FIRST_TOOLS_TAG = 85;
        GENERATOR_BINARY_RELEASE = 111 via "1e48e76705";
        GROUP_HELPER = 96 via "61067c17fc";
        HELPER_MINIMUM = 81;
        HTTP_GIT_HELPER = 116 via "974de6fae1";
        IGNORED_COUNT_HELPER = 86;
        IMAGE_HELPER = 116 via "1adc10de34";
        INPUTS_IDENTITY_HELPER = 101;
        INPUTS_LINT_READS_HELPER = 126 via "f22db9bbca";
        LANE_GUARD_ORDER_HELPER = 112 via "8843633902";
        LANE_JOB_FIXES_HELPER = 111 via "68c167d71e";
        LINT_READS_HELPER = 126 via "f22db9bbca";
        LISTED_MANIFESTS_HELPER = 116 via "18440c1489";
        LITERAL_ROOTS_HELPER = 112 via "106a05c994";
        MACHO_HELPER = 125 via "8cf64f9126";
        MBX_COMPILING_ONLY_HELPER = 112 via "4ed1cf44b7";
        MBX_OUT_DIR_HELPER = 111 via "534aa8684b";
        MBX_PIN_HELPER = 109;
        MBX_REPORTS_HELPER = 111 via "351e1f2a59";
        MBX_SELECTED_STORE_HELPER = 112 via "e4e4c86f21";
        MBX_STORE_OUT_DIR_HELPER = 112;
        MEMBER_LOCK_HELPER = 88 via "1a97547af5";
        MERGE_GROUP_HELPER = 103;
        NESTED_TARGET_HELPER = 107 via "8c68e540ed";
        NEXTEST_WEAKENINGS_HELPER = 126;
        NOT_GENERATED_HELPER = 111 via "2c70d48ddc";
        PACKAGE_FEATURES_HELPER = 126 via "951a585bd7";
        PATCH_CONSUMERS_HELPER = 128;
        PER_ROOT_AUDIT_HELPER = 102;
        PER_ROOT_SETUP_HELPER = 112 via "b465708228";
        PRIVATE_BASE_HELPER = 111 via "193adc8c56";
        PRIVATE_HANDOFF_HELPER = 126 via "dccd0bac1f";
        PRIVATE_PREFIX_HELPER = 112 via "e34b20da63";
        PRIVATE_PURGE_HELPER = 112 via "81eb49accb";
        PRIVATE_SOURCES_HELPER = 112;
        PR_LANE_PACKAGES_HELPER = 126 via "951a585bd7";
        PUBLIC_PROBE_FAILS_HELPER = 114 via "c9dfb11d50b1cbbf55273621878dd949d4a7c5f9";
        PULL_REQUEST_AUDIT_HELPER = 117 via "9433bccbaa317039437f9a05c670c400529ad63b";
        QUEUE_CHECK_HELPER = 100;
        RECORD_GROUPS_HELPER = 97;
        RECORD_RECOVERY_HELPER = 93;
        RELEASE_APP_HELPER_MINT = 114;
        REPORT_FIELDS_HELPER = 112 via "9ae30da2fc";
        REQUIRED_CHECK_HELPER = 97 via "af11477df1";
        REQUIRED_FEATURES_HELPER = 116 via "3e88438447";
        SAVING_HELPER = 81;
        SCOPED_LOCKS_HELPER = 104 via "03507c96ce";
        SHARED_RUNS_HELPER = 111 via "6f9fabf5e1";
        SOURCES_FETCH_HELPER = 88;
        SOURCES_RESTORED_ENV_HELPER = 113 via "f5ced2b48c";
        SPARSE_HINT_HELPER = 103;
        TAG_PUSH_HELPER = 98;
        TAP_HELPER = 125 via "7d2f13abbd";
        TARGET_DIR_HELPER = 85;
        TEST_LANE_HELPER = 93;
        TEST_LANE_JOB_HELPER = 107 via "9d5c60385d";
        TOOLS_ANCHOR_ATTEMPT_HELPER = 112 via "b9a341e37e";
        TOOLS_ANCHOR_HELPER = 110 via "3e56d7299d";
        TOOLS_ANCHOR_KEY_HELPER = 111 via "a1a1595d9f";
        TOOLS_CACHE_KEY_HELPER = 110 via "ca67828281";
        TOOLS_CARGO_BIN_HELPER = 125 via "596b1c5b08";
        TOOLS_CLEAR_HELPER = 110 via "8db5d70509";
        TOOLS_LOCAL_HELPER = 89;
        TOOLS_SAVED_KEY_HELPER = 112 via "1232b8d596";
        TOOLS_SAVE_TIMEOUT_HELPER = 126 via "0053e6d912";
        TOOLS_VERIFY_HELPER = 109 via "984afb1ed5";
        UBUNTU_2604_HELPER = 125 via "7ee22a983b";
        VERSION_GROUPS_HELPER = 97;
    }
}
