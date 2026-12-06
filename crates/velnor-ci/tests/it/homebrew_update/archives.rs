// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::archive::{ArchiveError, Limits, check};
use velnor_release::ReleaseTarget;

use crate::image_candidate::fixture::{
    gzip, header_gnu, header_mode, header_posix, header_v7, member_mode, tar_members, with_data,
};

const BIN: &str = "widget";
const PAYLOAD: &[u8] = b"binary bytes";

fn file(name: &str, mode: u32) -> Vec<u8> {
    member_mode(name, PAYLOAD, b'0', mode)
}

fn directory(name: &str) -> Vec<u8> {
    member_mode(name, b"", b'5', 0o755)
}

fn link(name: &str, kind: u8) -> Vec<u8> {
    member_mode(name, b"", kind, 0o755)
}

fn pack(members: Vec<Vec<u8>>) -> Vec<u8> {
    gzip(&tar_members(members))
}

fn run(bytes: &[u8], target: ReleaseTarget) -> Result<Vec<u8>, ArchiveError> {
    check(bytes, BIN, target, &Limits::RELEASE)
}

type Case = (
    &'static str,
    Vec<Vec<u8>>,
    ReleaseTarget,
    Result<(), ArchiveError>,
);

fn assert_cases(cases: Vec<Case>) {
    for (case, members, target, expected) in cases {
        let outcome = run(&pack(members), target);
        assert_eq!(outcome.map(|_| ()), expected, "{case}");
    }
}

#[test]
fn the_selected_member_is_one_top_level_regular_executable() {
    let linux = ReleaseTarget::LinuxX64;
    assert_cases(vec![
        ("plain", vec![file(BIN, 0o755)], linux, Ok(())),
        ("owner-only execute", vec![file(BIN, 0o700)], linux, Ok(())),
        (
            "with documentation",
            vec![
                file("README.md", 0o644),
                file(BIN, 0o755),
                directory("docs"),
                file("docs/guide.md", 0o644),
            ],
            linux,
            Ok(()),
        ),
        (
            "not executable",
            vec![file(BIN, 0o644)],
            linux,
            Err(ArchiveError::NotExecutable),
        ),
        (
            "group execute only",
            vec![file(BIN, 0o611)],
            linux,
            Err(ArchiveError::NotExecutable),
        ),
        (
            "absent",
            vec![file("other", 0o755)],
            linux,
            Err(ArchiveError::MissingBinary),
        ),
        (
            "nested only",
            vec![directory("dist"), file("dist/widget", 0o755)],
            linux,
            Err(ArchiveError::MissingBinary),
        ),
        (
            "a directory of that name",
            vec![directory(BIN)],
            linux,
            Err(ArchiveError::MissingBinary),
        ),
        (
            "a later duplicate",
            vec![file(BIN, 0o755), file(BIN, 0o755)],
            linux,
            Err(ArchiveError::Duplicate),
        ),
    ]);
}

#[test]
fn a_link_or_any_non_regular_member_refuses_the_archive() {
    let linux = ReleaseTarget::LinuxX64;
    assert_cases(vec![
        (
            "a symbolic link",
            vec![link(BIN, b'2')],
            linux,
            Err(ArchiveError::UnsupportedMember),
        ),
        (
            "a hard link",
            vec![file("real", 0o755), link(BIN, b'1')],
            linux,
            Err(ArchiveError::UnsupportedMember),
        ),
        (
            "a link beside the binary",
            vec![file(BIN, 0o755), link("alias", b'2')],
            linux,
            Err(ArchiveError::UnsupportedMember),
        ),
        (
            "a character device",
            vec![file(BIN, 0o755), link("tty", b'3')],
            linux,
            Err(ArchiveError::UnsupportedMember),
        ),
        (
            "a fifo",
            vec![file(BIN, 0o755), link("pipe", b'6')],
            linux,
            Err(ArchiveError::UnsupportedMember),
        ),
    ]);
}

#[test]
fn members_that_would_overwrite_each_other_on_extraction_refuse_the_archive() {
    let (linux, mac) = (ReleaseTarget::LinuxX64, ReleaseTarget::MacosArm64);
    assert_cases(vec![
        (
            "a case-only alias on macOS",
            vec![file(BIN, 0o755), file("Widget", 0o755)],
            mac,
            Err(ArchiveError::Collision),
        ),
        (
            "a case-only alias on Linux",
            vec![file(BIN, 0o755), file("Widget", 0o755)],
            linux,
            Ok(()),
        ),
        (
            "a case-only directory clash on macOS",
            vec![file(BIN, 0o755), directory("Widget")],
            mac,
            Err(ArchiveError::Collision),
        ),
        (
            "a file under a file",
            vec![
                file("lib", 0o644),
                file("lib/inner", 0o644),
                file(BIN, 0o755),
            ],
            linux,
            Err(ArchiveError::Collision),
        ),
        (
            "a file over a directory",
            vec![
                file("lib/inner", 0o644),
                file("lib", 0o644),
                file(BIN, 0o755),
            ],
            linux,
            Err(ArchiveError::Collision),
        ),
        (
            "a prefix collision by case on macOS",
            vec![
                file("Lib", 0o644),
                file("lib/inner", 0o644),
                file(BIN, 0o755),
            ],
            mac,
            Err(ArchiveError::Collision),
        ),
    ]);
}

#[test]
fn a_member_path_must_be_a_normalized_portable_relative_path() {
    let linux = ReleaseTarget::LinuxX64;
    assert_cases(vec![
        (
            "an absolute path",
            vec![file("/widget", 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
        (
            "a parent component",
            vec![file("../widget", 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
        (
            "an inner parent component",
            vec![file("a/../widget", 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
        (
            "a dot component",
            vec![file("./widget", 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
        (
            "an empty component",
            vec![file("a//b", 0o644), file(BIN, 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
        (
            "a space",
            vec![file("wid get", 0o644), file(BIN, 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
        (
            "a non-ASCII byte",
            vec![file("w\u{e9}", 0o644), file(BIN, 0o755)],
            linux,
            Err(ArchiveError::UnsafePath),
        ),
    ]);
}

#[test]
fn the_binary_comes_back_byte_for_byte() {
    let bytes = pack(vec![file("README.md", 0o644), file(BIN, 0o755)]);
    assert_eq!(run(&bytes, ReleaseTarget::LinuxX64), Ok(PAYLOAD.to_vec()));
}

#[test]
fn a_gzip_stream_must_be_one_complete_valid_member_with_nothing_after_it() {
    let good = pack(vec![file(BIN, 0o755)]);
    let linux = ReleaseTarget::LinuxX64;
    let corrupt_crc = {
        let mut bytes = good.clone();
        let at = bytes.len() - 8;
        bytes[at] ^= 0xff;
        bytes
    };
    let corrupt_size = {
        let mut bytes = good.clone();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        bytes
    };
    let table: Vec<(&str, Vec<u8>, ArchiveError)> = vec![
        (
            "not gzip at all",
            b"plain text, not an archive".to_vec(),
            ArchiveError::Gzip,
        ),
        (
            "a missing footer",
            good[..good.len() - 8].to_vec(),
            ArchiveError::Gzip,
        ),
        ("a wrong checksum", corrupt_crc, ArchiveError::Gzip),
        ("a wrong length", corrupt_size, ArchiveError::Gzip),
        (
            "a second gzip stream",
            [good.clone(), good.clone()].concat(),
            ArchiveError::TrailingStream,
        ),
        (
            "trailing bytes",
            [good.clone(), b"junk".to_vec()].concat(),
            ArchiveError::TrailingStream,
        ),
    ];
    for (case, bytes, expected) in table {
        assert_eq!(run(&bytes, linux), Err(expected), "{case}");
    }
    assert!(run(&good, linux).is_ok());
    let cut = run(&good[..good.len() / 2], linux);
    assert!(matches!(
        cut,
        Err(ArchiveError::Malformed | ArchiveError::Gzip)
    ));
}

#[test]
fn a_tar_that_ends_inside_a_member_or_lies_about_a_size_is_malformed() {
    let mut truncated = tar_members(vec![file(BIN, 0o755)]);
    truncated.truncate(512 + 4);
    assert_eq!(
        run(&gzip(&truncated), ReleaseTarget::LinuxX64),
        Err(ArchiveError::Malformed)
    );
    let lying = header_mode("README.md", 1 << 20, b'0', 0o644);
    assert_eq!(
        run(
            &pack(vec![lying, file(BIN, 0o755)]),
            ReleaseTarget::LinuxX64
        ),
        Err(ArchiveError::Malformed)
    );
}

#[test]
fn every_size_cap_of_the_archive_check_refuses_one_byte_over_and_accepts_the_cap() {
    let payload = vec![7_u8; 4096];
    let members = |payload: &[u8]| vec![member_mode(BIN, payload, b'0', 0o755)];
    let plain = tar_members(members(&payload));
    let archive = gzip(&plain);
    let linux = ReleaseTarget::LinuxX64;
    let limits = Limits {
        sums: 0,
        download: 0,
        expanded: plain.len() as u64,
        binary: payload.len() as u64,
    };
    assert_eq!(check(&archive, BIN, linux, &limits), Ok(payload.clone()));
    let tight = Limits {
        expanded: plain.len() as u64 - 1,
        ..limits
    };
    assert_eq!(
        check(&archive, BIN, linux, &tight),
        Err(ArchiveError::ExpandedTooLarge)
    );
    let small = Limits {
        binary: payload.len() as u64 - 1,
        ..limits
    };
    assert_eq!(
        check(&archive, BIN, linux, &small),
        Err(ArchiveError::BinaryTooLarge)
    );
    let bomb = gzip(&[plain.clone(), vec![0_u8; 1 << 20]].concat());
    let bounded = Limits {
        expanded: 1 << 16,
        ..limits
    };
    assert_eq!(
        check(&bomb, BIN, linux, &limits),
        Err(ArchiveError::ExpandedTooLarge)
    );
    assert_eq!(
        check(&bomb, BIN, linux, &bounded),
        Err(ArchiveError::ExpandedTooLarge)
    );
}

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
