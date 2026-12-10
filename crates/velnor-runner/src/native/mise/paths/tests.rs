// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::unexportable;

#[test]
fn names_what_cannot_be_exported_as_one_path_entry() {
    let rows = [
        ("/store/bin", None),
        ("/store/bin dir", None),
        ("/store/a\nb", Some("a newline")),
        ("/store/a\rb", Some("a newline")),
        ("\n", Some("a newline")),
        ("/store/a:/other", Some("a path separator")),
        (":", Some("a path separator")),
        ("/store/a\n:b", Some("a newline")),
    ];
    for (entry, expected) in rows {
        assert_eq!(unexportable(entry), expected, "{entry:?}");
    }
}
