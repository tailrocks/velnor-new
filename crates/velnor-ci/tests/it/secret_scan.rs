// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::secret_scan::{Hit, find};

pub(crate) fn fill(length: usize) -> String {
    "aB3-xY9".chars().cycle().take(length).collect()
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
