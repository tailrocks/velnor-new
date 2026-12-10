// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) struct Limits {
    pub(crate) today: i64,
    pub(crate) max_days: i64,
    pub(crate) helper_minimum: (u64, u64, u64),
}

fn text<'a>(table: &'a toml::Table, name: &str, key: &str) -> Result<&'a str, String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("[exemptions.{name}] has no {key}"))
}

pub(crate) fn civil_days(date: &str) -> Result<i64, String> {
    let parts: Vec<i64> = date
        .split('-')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{date} is not YYYY-MM-DD"))?;
    let [year, month, day] = parts.as_slice() else {
        return Err(format!("{date} is not YYYY-MM-DD"));
    };
    if !(1..=12).contains(month) || !(1..=31).contains(day) {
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

const BOUND: [(&str, &str); 2] = [
    ("mbx-action-release", "compatibility"),
    ("owned-tool-bootstrap", "bootstrap"),
];

pub(crate) fn check(name: &str, table: &toml::Table, limits: &Limits) -> Result<(), String> {
    for key in ["tool", "version", "owner", "reason"] {
        text(table, name, key)?;
    }
    let class = text(table, name, "class")?;
    if let Some((_, bound)) = BOUND.iter().find(|(bound, _)| *bound == name)
        && *bound != class
    {
        return Err(format!("[exemptions.{name}] must have the class {bound}"));
    }
    if class == "bootstrap"
        && !BOUND
            .iter()
            .any(|(bound, kind)| *bound == name && *kind == class)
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
            if expires - granted > limits.max_days {
                return Err(format!(
                    "[exemptions.{name}] expires more than {} days after it was granted",
                    limits.max_days
                ));
            }
            if expires < limits.today {
                return Err(format!("[exemptions.{name}] has expired"));
            }
        }
        "compatibility" => {
            text(table, name, "ends_when")?;
            let below = semver(text(table, name, "below_helper")?)?;
            if limits.helper_minimum >= below {
                return Err(format!(
                    "[exemptions.{name}]: the generator accepts no helper below {below:?} any more; delete the exemption"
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

const BASE: &str = "tool = \"t\"\nversion = \"1.0.0\"\nowner = \"o\"\nreason = \"r\"\n";

fn limits() -> Limits {
    Limits {
        today: civil_days("2026-12-10").unwrap_or_default(),
        max_days: 14,
        helper_minimum: (0, 1, 81),
    }
}

fn named(name: &str, extra: &str) -> Result<(), String> {
    let source = format!("{BASE}{extra}");
    check(
        name,
        &table(&source).map_err(|error| error.to_string())?,
        &limits(),
    )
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
