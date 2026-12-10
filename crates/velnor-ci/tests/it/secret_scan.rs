// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::secret_scan::{Allowed, Hit, find, label};

pub(crate) fn fill(length: usize) -> String {
    "aB3-xY9".chars().cycle().take(length).collect()
}

pub(crate) fn mixed(length: usize) -> String {
    "a_B-3_x-Y9".chars().cycle().take(length).collect()
}

pub(crate) fn shaped(prefix: &str, key_id: usize, secret: usize) -> String {
    format!("{prefix}_{}_{}", fill(key_id), fill(secret))
}

fn hits(text: &str) -> Vec<(usize, &'static str)> {
    find(text.as_bytes())
        .into_iter()
        .map(|Hit { line, pattern }| (line, pattern))
        .collect()
}

#[test]
fn a_key_or_token_of_the_exact_shape_is_found_on_its_line() {
    let key = shaped("cak", 22, 43);
    let token = shaped("cat", 22, 43);
    let found: Vec<(String, Vec<(usize, &str)>)> = vec![
        (format!("a\nvalue = \"{key}\"\n"), vec![(2, "cak_ key")]),
        (format!("Bearer {token}"), vec![(1, "cat_ access token")]),
        (
            format!("{key}\n\n{token}"),
            vec![(1, "cak_ key"), (3, "cat_ access token")],
        ),
        (format!("{key}{key}"), vec![(1, "cak_ key")]),
        (format!("{key}-and-a-longer-tail"), vec![(1, "cak_ key")]),
        (format!("con{token}"), vec![(1, "cat_ access token")]),
        (
            format!("cak_{}_{}", mixed(22), mixed(43)),
            vec![(1, "cak_ key")],
        ),
        (
            format!("cat_{}_{}", mixed(22), mixed(43)),
            vec![(1, "cat_ access token")],
        ),
        (
            format!("{key} {token}"),
            vec![(1, "cak_ key"), (1, "cat_ access token")],
        ),
        (
            format!("{} {key}", shaped("cak", 21, 43)),
            vec![(1, "cak_ key")],
        ),
    ];
    for (text, expected) in found {
        assert_eq!(hits(&text), expected);
    }
}

#[test]
fn a_near_miss_is_not_a_key() {
    let misses = [
        shaped("cak", 21, 43),
        shaped("cak", 23, 43),
        shaped("cat", 22, 42),
        shaped("cbk", 22, 43),
        shaped("CAK", 22, 43),
        format!("cak_{}-{}", fill(22), fill(43)),
        format!("cak_{} {}_{}", fill(10), fill(11), fill(43)),
        format!("cat_{}_{}.{}", fill(22), fill(20), fill(22)),
        format!("cak__{}", fill(43)),
        "cak_".to_owned(),
    ];
    for text in misses {
        assert_eq!(hits(&text), vec![], "{}", text.len());
    }
}

#[test]
fn a_key_inside_a_file_that_is_not_utf8_is_found() {
    let mut bytes = vec![0xff, 0xfe, 0x00, b'\n'];
    bytes.extend_from_slice(shaped("cak", 22, 43).as_bytes());
    assert_eq!(
        find(&bytes),
        vec![Hit {
            line: 2,
            pattern: "cak_ key"
        }]
    );
}

#[test]
fn many_matching_lines_are_found_once_each_without_quadratic_work() {
    let line = format!("{}\n", shaped("cak", 22, 43));
    let found = find(line.repeat(40_000).as_bytes());
    assert_eq!(found.len(), 40_000);
    assert_eq!(found.last().map(|hit| hit.line), Some(40_000));
}

#[test]
fn a_path_is_shown_without_control_characters_and_never_with_a_key() {
    assert_eq!(label(b"dir/a\nb\tc.txt"), "dir/a?b?c.txt");
    assert_eq!(label(b"back\\slash.txt"), "back\\slash.txt");
    assert_eq!(label(&[b'a', 0xff, b'b']), "a\u{fffd}b");
    let named = format!("keys/{}.txt", shaped("cat", 22, 43));
    let shown = label(named.as_bytes());
    assert!(shown.contains("withheld"), "{shown}");
    assert!(
        !shown.contains(&fill(22)) && !shown.contains("keys"),
        "{shown}"
    );
}

#[test]
fn an_allowed_folder_covers_a_file_below_it_whatever_the_bytes_of_its_name() {
    let allowed = Allowed::parse(&["fixtures/".to_owned(), "single.txt".to_owned()])
        .unwrap_or_else(|e| unreachable!("{e}"));
    for name in [
        &b"fixtures/key.txt"[..],
        b"fixtures/deep/er.txt",
        b"fixtures/\xff\xfe.bin",
        b"fixtures/sub\xffdir/key.txt",
        b"single.txt",
    ] {
        assert!(allowed.covers(name), "{}", label(name));
    }
    for name in [
        &b"fixtures"[..],
        b"fixtures-extra/key.txt",
        b"fixturesx",
        b"other/fixtures/key.txt",
        b"single.txt.bak",
        b"\xffixtures/key.txt",
    ] {
        assert_eq!(allowed.covers(name), name == b"fixtures", "{}", label(name));
    }
}
