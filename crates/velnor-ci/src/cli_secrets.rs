// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use clap::Args;

#[derive(Debug, Args)]
pub struct ScanSecretsArgs {
    #[arg(
        long,
        help = "A tracked file, or a folder with everything below it, that may hold a key pattern (a test fixture); repeatable"
    )]
    pub allow: Vec<String>,
}
