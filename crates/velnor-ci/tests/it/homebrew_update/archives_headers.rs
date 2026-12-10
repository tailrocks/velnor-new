// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::archive::ArchiveError;
use velnor_release::ReleaseTarget;

use super::archives::{BIN, PAYLOAD, assert_cases};
use crate::image_candidate::fixture::{
    header_gnu, header_posix, header_v7, member_mode, with_data,
};

#[test]
fn bytes_that_are_not_a_posix_prefix_cannot_rename_or_hide_a_member() {
    let linux = ReleaseTarget::LinuxX64;
    let size = PAYLOAD.len();
    let times = b"12345670123\0";
    let posix_bin = || member_mode(BIN, PAYLOAD, b'0', 0o755);
    assert_cases(vec![
        (
            "a GNU header that carries an access time, then a POSIX binary",
            vec![
                with_data(header_gnu(BIN, size, b'0', 0o755, times), PAYLOAD),
                posix_bin(),
            ],
            linux,
            Err(ArchiveError::Malformed),
        ),
        (
            "a GNU header that carries a creation time",
            vec![
                with_data(
                    header_gnu(
                        BIN,
                        size,
                        b'0',
                        0o755,
                        &[[0_u8; 12].as_slice(), b"12345670123\0"].concat(),
                    ),
                    PAYLOAD,
                ),
                posix_bin(),
            ],
            linux,
            Err(ArchiveError::Malformed),
        ),
        (
            "a GNU header without times is an ordinary member",
            vec![with_data(header_gnu(BIN, size, b'0', 0o755, b""), PAYLOAD)],
            linux,
            Ok(()),
        ),
        (
            "a header without a magic keeps its name whatever follows byte 345",
            vec![with_data(
                header_v7(BIN, size, b'0', 0o755, b"junk"),
                PAYLOAD,
            )],
            linux,
            Ok(()),
        ),
        (
            "a POSIX header joins its prefix",
            vec![with_data(
                header_posix(BIN, size, b'0', 0o755, "dist"),
                PAYLOAD,
            )],
            linux,
            Err(ArchiveError::MissingBinary),
        ),
    ]);
}
