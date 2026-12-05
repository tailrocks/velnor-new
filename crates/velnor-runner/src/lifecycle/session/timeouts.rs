// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct SessionTimeouts {
    pub create_grace: Duration,
    pub close: Duration,
    pub shutdown_close: Duration,
}

impl SessionTimeouts {
    pub const PRODUCTION: Self = Self {
        create_grace: Duration::from_secs(5),
        close: Duration::from_secs(30),
        shutdown_close: Duration::from_secs(4),
    };
}
