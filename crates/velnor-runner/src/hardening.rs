// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

pub(crate) fn close_process_files() -> Result<()> {
    use anyhow::Context;
    use rustix::process::{DumpableBehavior, set_dumpable_behavior};

    set_dumpable_behavior(DumpableBehavior::NotDumpable).context("clear PR_SET_DUMPABLE")
}

#[cfg(test)]
mod tests {
    use rustix::process::{DumpableBehavior, dumpable_behavior};

    use super::close_process_files;

    #[test]
    fn the_process_is_no_longer_dumpable_afterwards() {
        close_process_files().expect("clear the flag");
        assert_eq!(
            dumpable_behavior().ok(),
            Some(DumpableBehavior::NotDumpable)
        );
    }
}
