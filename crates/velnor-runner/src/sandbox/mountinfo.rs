// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use super::flatten::Wedged;

const MOUNTINFO: &str = "/proc/self/mountinfo";
const MOUNT_POINT_FIELD: usize = 4;
const ESCAPE_DIGITS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mount {
    pub(super) device: String,
    pub(super) subvolume: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Mounts(Vec<PathBuf>);

fn escaped(digits: &[u8]) -> Option<u8> {
    if digits.len() != ESCAPE_DIGITS || !digits.iter().all(|digit| (b'0'..=b'7').contains(digit)) {
        return None;
    }
    let value = digits
        .iter()
        .fold(0_u16, |value, digit| value * 8 + u16::from(digit - b'0'));
    u8::try_from(value).ok()
}

fn decode(field: &[u8]) -> PathBuf {
    let mut bytes = Vec::with_capacity(field.len());
    let mut at = 0;
    while let Some(&byte) = field.get(at) {
        let decoded = (byte == b'\\')
            .then(|| field.get(at + 1..at + 1 + ESCAPE_DIGITS))
            .flatten()
            .and_then(escaped);
        if let Some(value) = decoded {
            bytes.push(value);
            at += 1 + ESCAPE_DIGITS;
        } else {
            bytes.push(byte);
            at += 1;
        }
    }
    PathBuf::from(OsString::from_vec(bytes))
}

fn point_of(line: &[u8]) -> Option<PathBuf> {
    let field = line
        .split(|byte| *byte == b' ')
        .nth(MOUNT_POINT_FIELD)
        .filter(|field| !field.is_empty())?;
    Some(decode(field))
}

impl Mounts {
    pub(super) fn parse(table: &[u8]) -> Result<Self, Wedged> {
        let points: Vec<PathBuf> = table
            .split(|byte| *byte == b'\n')
            .filter_map(point_of)
            .collect();
        if points.is_empty() {
            Err(Wedged::MountTable)
        } else {
            Ok(Self(points))
        }
    }

    pub(super) fn read() -> Result<Self, Wedged> {
        let table = std::fs::read(MOUNTINFO).map_err(|_| Wedged::MountTable)?;
        Self::parse(&table)
    }

    pub(super) fn at_or_below(&self, path: &Path) -> bool {
        self.0.iter().any(|point| point.starts_with(path))
    }
}

pub(super) fn device_of(mountinfo: &str, path: &Path) -> Option<(u32, u32)> {
    mountinfo
        .lines()
        .filter_map(|line| {
            let (before, _) = line.split_once(" - ")?;
            let mount_point = point_of(before.as_bytes())?;
            let (major, minor) = before.split_whitespace().nth(2)?.split_once(':')?;
            let device: (u32, u32) = (major.parse().ok()?, minor.parse().ok()?);
            path.starts_with(&mount_point)
                .then_some((mount_point.as_os_str().len(), device))
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, device)| device)
}

pub(super) fn mount_of(mountinfo: &str, path: &Path) -> Option<Mount> {
    mountinfo
        .lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(" - ")?;
            let mount_point = point_of(before.as_bytes())?;
            let mut tail = after.split_whitespace();
            let (kind, device, options) = (tail.next()?, tail.next()?, tail.next()?);
            let subvolume = options
                .split(',')
                .find_map(|option| option.strip_prefix("subvolid="))?
                .parse()
                .ok()?;
            (kind == "btrfs" && path.starts_with(&mount_point)).then(|| {
                (
                    mount_point.as_os_str().len(),
                    Mount {
                        device: device.to_owned(),
                        subvolume,
                    },
                )
            })
        })
        .max_by_key(|(length, _)| *length)
        .map(|(_, mount)| mount)
}
