// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::error::CiError;

use super::fetch_pin_files::Checkout;
use super::fetch_pins::{Pin, parse};

pub(super) const EXCEPTIONS_FILE: &str = ".velnor/pin-exceptions.toml";
const EXCEPTIONS_LIMIT: u64 = 64 * 1024;
const MONTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exceptions {
    #[serde(default)]
    exception: Vec<Exception>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Exception {
    pub(super) repository: String,
    pub(super) commit: String,
    pub(super) expires: String,
    reason: String,
}

impl Exception {
    pub(super) fn names(&self, pin: &Pin) -> bool {
        self.repository.eq_ignore_ascii_case(&pin.repository)
            && self.commit.eq_ignore_ascii_case(&pin.commit)
    }
}

pub(super) fn exceptions(checkout: &Checkout) -> Result<Vec<Exception>, CiError> {
    let path = Path::new(EXCEPTIONS_FILE);
    let Some(text) = checkout.read(path, EXCEPTIONS_LIMIT)? else {
        return Ok(Vec::new());
    };
    let file: Exceptions = parse(path, &text)?;
    for exception in &file.exception {
        if !is_date(&exception.expires) || exception.reason.trim().is_empty() {
            return Err(CiError::new(format!(
                "{EXCEPTIONS_FILE}: {} {} needs a reason and an expires date written YYYY-MM-DD",
                exception.repository, exception.commit
            )));
        }
    }
    Ok(file.exception)
}

fn is_date(text: &str) -> bool {
    let number = |part: &str| {
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse::<u64>().ok())
            .flatten()
    };
    let mut parts = text.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (4, 2, 2) = (year.len(), month.len(), day.len()) else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (number(year), number(month), number(day)) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=month_length(year, month)).contains(&day)
}

fn leap(year: u64) -> bool {
    year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400)
}

fn month_length(year: u64, month: u64) -> u64 {
    let length = (1..).zip(MONTHS).find(|(index, _)| *index == month);
    length.map_or(0, |(_, length)| length) + u64::from(month == 2 && leap(year))
}

pub(super) fn expired(today: &str, expires: &str) -> bool {
    today > expires
}

pub(super) fn today() -> Result<String, CiError> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CiError::new("the system clock is before 1970"))?
        .as_secs();
    Ok(date_of(seconds / SECONDS_PER_DAY))
}

fn date_of(days_since_1970: u64) -> String {
    let mut days = days_since_1970;
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    while days >= month_length(year, month) {
        days -= month_length(year, month);
        month += 1;
    }
    format!("{year:04}-{month:02}-{:02}", days + 1)
}

#[cfg(test)]
mod tests {
    use super::{date_of, expired};

    #[test]
    fn an_exception_holds_through_its_day_and_ends_the_next() {
        for (day, date, next) in [
            (20_819, "2027-01-01", "2027-01-02"),
            (19_782, "2024-02-29", "2024-03-01"),
            (20_453, "2025-12-31", "2026-01-01"),
        ] {
            assert_eq!(date_of(day), date);
            assert!(!expired(&date_of(day), date));
            assert_eq!(date_of(day + 1), next);
            assert!(expired(&date_of(day + 1), date));
        }
    }
}
