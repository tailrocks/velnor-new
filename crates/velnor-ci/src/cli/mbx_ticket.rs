// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use clap::Args;

#[derive(Debug, Args)]
pub struct MbxGrantArgs {
    #[arg(
        long,
        value_name = "AUDIENCE",
        help = "The audience of the OIDC token the cache server accepts"
    )]
    pub audience: String,
}

#[derive(Debug, Args)]
pub struct MbxRedeemArgs {
    #[arg(
        long,
        value_name = "URL",
        help = "The base URL of the in-cluster mbx cache server"
    )]
    pub url: String,
}
