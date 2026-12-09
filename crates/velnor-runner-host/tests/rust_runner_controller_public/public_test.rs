// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

macro_rules! public_test {
    ($name:ident, $run:path) => {
        #[test]
        fn $name() -> TestResult<()> {
            match std::env::var_os(harness::CHILD_MARKER) {
                Some(root) => child::run(std::path::Path::new(&root)),
                None => $run(stringify!($name)),
            }
        }
    };
}
