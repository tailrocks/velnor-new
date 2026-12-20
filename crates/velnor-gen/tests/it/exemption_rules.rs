// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) const MAX_HOLD_DAYS: i64 = 14;
const MAX_HELPER_LEAD: u64 = 30;

pub(crate) struct Limits {
    pub(crate) today: i64,
    pub(crate) max_hold_days: i64,
    pub(crate) helper_minimum: (u64, u64, u64),
}

pub(crate) fn policy_bound(max_exception_days: i64) -> Result<(), String> {
    if !(0..=MAX_HOLD_DAYS).contains(&max_exception_days) {
        return Err(format!(
            "max_exception_days is {max_exception_days}, and the allowed range is 0 to {MAX_HOLD_DAYS} days"
        ));
    }
    Ok(())
}

fn text<'a>(table: &'a toml::Table, name: &str, key: &str) -> Result<&'a str, String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("[exemptions.{name}] has no {key}"))
}

pub(crate) fn civil_days(date: &str) -> Result<i64, String> {
    if date.len() != 10
        || !date.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
    {
        return Err(format!("{date} is not YYYY-MM-DD"));
    }
    let parts: Vec<i64> = date
        .split('-')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{date} is not YYYY-MM-DD"))?;
    let [year, month, day] = parts.as_slice() else {
        return Err(format!("{date} is not YYYY-MM-DD"));
    };
    let last_day = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    if *year == 0 || !(1..=last_day).contains(day) {
        return Err(format!("{date} is not a calendar date"));
    }
    let year = if *month <= 2 { year - 1 } else { *year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted = if *month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Ok(era * 146_097 + day_of_era - 719_468)
}

pub(crate) fn semver(version: &str) -> Result<(u64, u64, u64), String> {
    let parts = version
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("{version} is not X.Y.Z"))?;
    match parts.as_slice() {
        [major, minor, patch] => Ok((*major, *minor, *patch)),
        _ => Err(format!("{version} is not X.Y.Z")),
    }
}

const BOUND: [(&str, &str, &str); 2] = [
    ("mbx-action-release", "compatibility", "velnor-gen"),
    ("owned-tool-bootstrap", "bootstrap", "owned-tool build"),
];

pub(crate) fn check(name: &str, table: &toml::Table, limits: &Limits) -> Result<(), String> {
    for key in ["tool", "version", "owner", "reason"] {
        text(table, name, key)?;
    }
    let class = text(table, name, "class")?;
    if let Some((_, expected_class, expected_owner)) =
        BOUND.iter().find(|(bound, _, _)| *bound == name)
    {
        if *expected_class != class {
            return Err(format!(
                "[exemptions.{name}] must have the class {expected_class}"
            ));
        }
        if text(table, name, "owner")? != *expected_owner {
            return Err(format!(
                "[exemptions.{name}] must have the owner {expected_owner}"
            ));
        }
    }
    if class == "bootstrap"
        && !BOUND
            .iter()
            .any(|(bound, kind, _)| *bound == name && *kind == class)
    {
        return Err(format!(
            "[exemptions.{name}] is a bootstrap, and only the named bootstrap exemption has no end condition"
        ));
    }
    match class {
        "hold" => {
            text(table, name, "blocking_issue")?;
            let granted = civil_days(text(table, name, "granted")?)?;
            let expires = civil_days(text(table, name, "expires")?)?;
            if granted > limits.today {
                return Err(format!("[exemptions.{name}] is granted in the future"));
            }
            if expires < granted {
                return Err(format!("[exemptions.{name}] expires before it was granted"));
            }
            if expires - granted > limits.max_hold_days {
                return Err(format!(
                    "[exemptions.{name}] expires more than {} days after it was granted",
                    limits.max_hold_days
                ));
            }
            if expires < limits.today {
                return Err(format!("[exemptions.{name}] has expired"));
            }
        }
        "compatibility" => {
            text(table, name, "ends_when")?;
            let below = semver(text(table, name, "below_helper")?)?;
            let (major, minor, patch) = limits.helper_minimum;
            if limits.helper_minimum >= below {
                return Err(format!(
                    "[exemptions.{name}]: the generator accepts no helper below {below:?} any more; delete the exemption"
                ));
            }
            if below > (major, minor, patch + MAX_HELPER_LEAD) {
                return Err(format!(
                    "[exemptions.{name}]: below_helper {below:?} is more than {MAX_HELPER_LEAD} releases above the helper minimum {:?}",
                    limits.helper_minimum
                ));
            }
        }
        "bootstrap" => {
            if table.contains_key("expires") {
                return Err(format!(
                    "[exemptions.{name}] is a bootstrap and has no expiry"
                ));
            }
        }
        other => return Err(format!("[exemptions.{name}] has the unknown class {other}")),
    }
    Ok(())
}

fn table(source: &str) -> Result<toml::Table, toml::de::Error> {
    source.parse()
}

fn base(owner: &str) -> String {
    format!("tool = \"t\"\nversion = \"1.0.0\"\nowner = \"{owner}\"\nreason = \"r\"\n")
}

fn limits() -> Limits {
    Limits {
        today: civil_days("2026-12-10").unwrap_or_default(),
        max_hold_days: MAX_HOLD_DAYS,
        helper_minimum: (0, 1, 81),
    }
}

fn owned_by(name: &str, owner: &str, extra: &str) -> Result<(), String> {
    let source = format!("{}{extra}", base(owner));
    check(
        name,
        &table(&source).map_err(|error| error.to_string())?,
        &limits(),
    )
}

fn named(name: &str, extra: &str) -> Result<(), String> {
    let owner = BOUND
        .iter()
        .find(|(bound, _, _)| *bound == name)
        .map_or("o", |(_, _, owner)| *owner);
    owned_by(name, owner, extra)
}

fn verdict(extra: &str) -> Result<(), String> {
    named("x", extra)
}

#[test]
fn civil_days_counts_calendar_days() {
    assert_eq!(civil_days("1970-01-02"), Ok(1));
    assert_eq!(
        civil_days("2026-12-10").and_then(|late| Ok(late - civil_days("2026-11-26")?)),
        Ok(14)
    );
    assert!(civil_days("2026-13-01").is_err());
    assert!(civil_days("2026-02-29").is_err());
    assert!(civil_days("2024-2-29").is_err());
    assert!(civil_days("2024-02-29").is_ok());
    assert!(civil_days("soon").is_err());
}

#[test]
fn a_hold_needs_a_blocking_issue_and_an_expiry_within_the_limit() {
    let hold = "class = \"hold\"\nblocking_issue = \"owner/repo#1\"\n";
    assert_eq!(
        verdict(&format!(
            "{hold}granted = \"2026-12-01\"\nexpires = \"2026-12-15\"\n"
        )),
        Ok(())
    );
    assert!(
        verdict("class = \"hold\"\ngranted = \"2026-12-01\"\nexpires = \"2026-12-15\"\n").is_err()
    );
    assert!(verdict(&format!("{hold}granted = \"2026-12-01\"\n")).is_err());
    assert!(
        verdict(&format!(
            "{hold}granted = \"2026-12-01\"\nexpires = \"2026-12-16\"\n"
        ))
        .is_err()
    );
    assert!(
        verdict(&format!(
            "{hold}granted = \"2026-11-01\"\nexpires = \"2026-11-15\"\n"
        ))
        .is_err()
    );
}

#[test]
fn a_hold_cannot_be_granted_in_the_future() {
    let hold = "class = \"hold\"\nblocking_issue = \"owner/repo#1\"\n";
    assert!(
        verdict(&format!(
            "{hold}granted = \"2099-01-01\"\nexpires = \"2099-01-10\"\n"
        ))
        .is_err()
    );
}

#[test]
fn a_compatibility_exemption_ends_when_the_generator_drops_the_helper() {
    let live =
        "class = \"compatibility\"\nends_when = \"the minimum helper reaches below_helper\"\n";
    assert_eq!(
        verdict(&format!("{live}below_helper = \"0.1.109\"\n")),
        Ok(())
    );
    assert!(verdict(&format!("{live}below_helper = \"0.1.81\"\n")).is_err());
    assert!(verdict("class = \"compatibility\"\nbelow_helper = \"0.1.109\"\n").is_err());
}

#[test]
fn a_bootstrap_has_no_expiry_and_an_unknown_class_is_refused() {
    let bootstrap = "owned-tool-bootstrap";
    assert_eq!(named(bootstrap, "class = \"bootstrap\"\n"), Ok(()));
    assert!(
        named(
            bootstrap,
            "class = \"bootstrap\"\nexpires = \"2026-12-15\"\n"
        )
        .is_err()
    );
    assert!(verdict("class = \"permanent\"\n").is_err());
    assert!(verdict("").is_err());
}

#[test]
fn a_class_is_bound_to_the_exemption_it_describes() {
    let live = "class = \"compatibility\"\nends_when = \"the minimum helper reaches below_helper\"\nbelow_helper = \"0.1.109\"\n";
    assert_eq!(named("mbx-action-release", live), Ok(()));
    assert!(named("mbx-action-release", "class = \"bootstrap\"\n").is_err());
    assert!(named("owned-tool-bootstrap", live).is_err());
    assert!(verdict("class = \"bootstrap\"\n").is_err());
}

#[test]
fn a_bound_exemption_must_keep_its_owner() {
    let live = "class = \"compatibility\"\nends_when = \"the minimum helper reaches below_helper\"\nbelow_helper = \"0.1.109\"\n";
    assert_eq!(named("mbx-action-release", live), Ok(()));
    assert!(owned_by("mbx-action-release", "somebody", live).is_err());
    assert!(
        owned_by(
            "owned-tool-bootstrap",
            "somebody",
            "class = \"bootstrap\"\n"
        )
        .is_err()
    );
}

#[test]
fn a_below_helper_far_above_the_helper_minimum_is_refused() {
    let live =
        "class = \"compatibility\"\nends_when = \"the minimum helper reaches below_helper\"\n";
    assert_eq!(
        named(
            "mbx-action-release",
            &format!("{live}below_helper = \"0.1.111\"\n")
        ),
        Ok(())
    );
    assert!(
        named(
            "mbx-action-release",
            &format!("{live}below_helper = \"0.1.112\"\n")
        )
        .is_err()
    );
    assert!(
        named(
            "mbx-action-release",
            &format!("{live}below_helper = \"99.0.0\"\n")
        )
        .is_err()
    );
}

#[test]
fn the_policy_cannot_raise_the_hold_limit() {
    assert_eq!(policy_bound(14), Ok(()));
    assert_eq!(policy_bound(7), Ok(()));
    assert_eq!(policy_bound(0), Ok(()));
    assert!(policy_bound(-1).is_err());
    assert!(policy_bound(15).is_err());
    assert!(policy_bound(9999).is_err());
}

#[test]
fn a_hold_uses_the_tighter_policy_limit() -> Result<(), Box<dyn std::error::Error>> {
    let limits = Limits {
        max_hold_days: 7,
        ..limits()
    };
    let hold = format!(
        "{}class = \"hold\"\nblocking_issue = \"owner/repo#1\"\ngranted = \"2026-12-05\"\n",
        base("o")
    );
    assert_eq!(
        check(
            "x",
            &table(&format!("{hold}expires = \"2026-12-12\""))?,
            &limits
        ),
        Ok(())
    );
    assert!(
        check(
            "x",
            &table(&format!("{hold}expires = \"2026-12-13\""))?,
            &limits
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn a_hold_expiry_cannot_precede_its_grant() {
    let hold = "class = \"hold\"\nblocking_issue = \"owner/repo#1\"\n";
    let result = verdict(&format!(
        "{hold}granted = \"2026-12-10\"\nexpires = \"2026-12-09\"\n"
    ));
    assert_eq!(
        result,
        Err("[exemptions.x] expires before it was granted".into())
    );
}

#[test]
fn a_hold_longer_than_the_fixed_limit_is_refused_whatever_the_policy_says() {
    let hold = "class = \"hold\"\nblocking_issue = \"owner/repo#1\"\nmax_exception_days = 9999\n";
    assert!(
        verdict(&format!(
            "{hold}granted = \"2026-10-01\"\nexpires = \"2026-12-30\"\n"
        ))
        .is_err()
    );
}
