// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;

use nix::errno::Errno;

pub(super) fn command_line(record: io::Result<Vec<u8>>) -> io::Result<Option<String>> {
    match record {
        Ok(bytes) => {
            let bytes = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
            let args: Vec<_> = bytes
                .split(|byte| *byte == 0)
                .map(String::from_utf8_lossy)
                .collect();
            Ok(Some(args.join(" ")))
        }
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error.raw_os_error() == Some(Errno::ESRCH as i32) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}
