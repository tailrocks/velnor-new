// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use clap::{Args, Subcommand};

#[derive(Debug, Subcommand)]
pub enum TestGroupsCommand {
    #[command(
        about = "Run in the directory of a Cargo root after the tests are built: exit 1 and name every test that two or more groups select. Lists the workspace once per group with cargo-nextest, under the group's filter unchanged and with the --features the build used, so the filter means what the group job runs and the listing reuses that build; ignored tests are exempt, and a listing error fails the check"
    )]
    Check(TestGroupsCheckArgs),
}

#[derive(Debug, Args)]
pub struct TestGroupsCheckArgs {
    #[arg(
        long = "group",
        required = true,
        value_name = "NAME=FILTER",
        value_parser = group_filter,
        help = "A group's name, an equals sign and its nextest filter; repeat for each group"
    )]
    pub groups: Vec<GroupFilter>,
    #[arg(
        long,
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "Comma-separated features the build of the tests used; every listing passes them to cargo-nextest"
    )]
    pub features: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GroupFilter {
    pub name: String,
    pub filter: String,
}

fn group_filter(text: &str) -> Result<GroupFilter, String> {
    match text.split_once('=') {
        Some((name, filter)) if !name.trim().is_empty() && !filter.trim().is_empty() => {
            Ok(GroupFilter {
                name: name.to_owned(),
                filter: filter.to_owned(),
            })
        }
        _ => Err("expected NAME=FILTER with a name and a filter".to_owned()),
    }
}
