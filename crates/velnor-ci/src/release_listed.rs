// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;
use crate::publish::{SUMS, read_sums};

#[derive(Debug, PartialEq, Eq)]
pub enum Listing {
    Listed,
    Unlisted,
}

pub fn listing(sums: &[u8], name: &str, present: bool) -> Result<Listing, CiError> {
    if !read_sums(sums)?.contains_key(name) {
        return Ok(Listing::Unlisted);
    }
    if present {
        Ok(Listing::Listed)
    } else {
        Err(CiError::new(format!(
            "{SUMS} lists {name}, which is not in the directory"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::{Listing, listing};

    #[test]
    fn listing_rejects_checksum_data_with_wrong_length_or_malformed_name() {
        let wrong_length = format!("{}  artifact.tar\n", "a".repeat(63));
        let non_hex = format!("{}g  artifact.tar\n", "a".repeat(63));
        let invalid_name = format!("{}  ../artifact.tar\n", "a".repeat(64));

        assert!(listing(wrong_length.as_bytes(), "artifact.tar", true).is_err());
        assert!(listing(non_hex.as_bytes(), "artifact.tar", true).is_err());
        assert!(listing(invalid_name.as_bytes(), "../artifact.tar", true).is_err());

        let valid = format!("{}  artifact.tar\n", "a".repeat(64));
        assert_eq!(
            listing(valid.as_bytes(), "artifact.tar", true),
            Ok(Listing::Listed)
        );
        assert_eq!(
            listing(valid.as_bytes(), "other.tar", false),
            Ok(Listing::Unlisted)
        );
    }
}
