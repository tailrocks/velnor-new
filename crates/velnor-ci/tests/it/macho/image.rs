// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub(super) const LC_SEGMENT_64: u32 = 0x19;
pub(super) const LC_CODE_SIGNATURE: u32 = 0x1d;
pub(super) const LC_VERSION_MIN_MACOSX: u32 = 0x24;
pub(super) const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
pub(super) const LC_SOURCE_VERSION: u32 = 0x2a;
pub(super) const LC_BUILD_VERSION: u32 = 0x32;
pub(super) const LC_MAIN: u32 = 0x8000_0028;
pub(super) const LC_LOAD_DYLINKER: u32 = 0xe;
pub(super) const HEADER: usize = 32;

pub(super) fn wide(value: u32) -> usize {
    usize::try_from(value).unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) fn long(value: usize) -> u64 {
    u64::try_from(value).unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) fn wide64(value: u64) -> usize {
    usize::try_from(value).unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) fn narrow(value: usize) -> u32 {
    u32::try_from(value).unwrap_or_else(|e| unreachable!("{e}"))
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes
        .get(at..at + N)
        .and_then(|slice| slice.try_into().ok())
        .unwrap_or_else(|| unreachable!("{N} bytes at {at} lie outside the image"))
}

#[derive(Clone)]
pub(crate) struct Image {
    pub(super) bytes: Vec<u8>,
}

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it/data/macho")
}

impl Image {
    pub(super) fn fixture(name: &str) -> Self {
        let bytes = std::fs::read(data_dir().join(name))
            .unwrap_or_else(|e| unreachable!("fixture {name}: {e}"));
        Self { bytes }
    }

    pub(super) fn path(name: &str) -> PathBuf {
        data_dir().join(name)
    }

    pub(super) fn le32(&self, at: usize) -> u32 {
        u32::from_le_bytes(array(&self.bytes, at))
    }

    pub(super) fn le64(&self, at: usize) -> u64 {
        u64::from_le_bytes(array(&self.bytes, at))
    }

    pub(super) fn be32(&self, at: usize) -> u32 {
        u32::from_be_bytes(array(&self.bytes, at))
    }

    pub(super) fn set(&mut self, at: usize, value: &[u8]) {
        let target = self
            .bytes
            .get_mut(at..at + value.len())
            .unwrap_or_else(|| unreachable!("{at} lies outside the image"));
        target.copy_from_slice(value);
    }

    pub(super) fn set_le32(&mut self, at: usize, value: u32) {
        self.set(at, &value.to_le_bytes());
    }

    pub(super) fn set_le64(&mut self, at: usize, value: u64) {
        self.set(at, &value.to_le_bytes());
    }

    pub(super) fn set_be32(&mut self, at: usize, value: u32) {
        self.set(at, &value.to_be_bytes());
    }

    pub(super) fn header_end(&self) -> usize {
        HEADER + wide(self.le32(20))
    }

    pub(super) fn commands(&self) -> Vec<(u32, usize)> {
        let mut found = Vec::new();
        let mut at = HEADER;
        for _ in 0..self.le32(16) {
            found.push((self.le32(at), at));
            at += wide(self.le32(at + 4));
        }
        found
    }

    pub(super) fn command(&self, id: u32) -> usize {
        self.commands()
            .into_iter()
            .find_map(|(command, at)| (command == id).then_some(at))
            .unwrap_or_else(|| unreachable!("no command {id:#x}"))
    }

    pub(super) fn segment(&self, name: &str) -> usize {
        self.commands()
            .into_iter()
            .filter(|(command, _)| *command == LC_SEGMENT_64)
            .map(|(_, at)| at)
            .find(|at| {
                let raw = &self.bytes[at + 8..at + 24];
                raw.split(|byte| *byte == 0).next() == Some(name.as_bytes())
            })
            .unwrap_or_else(|| unreachable!("no segment {name}"))
    }

    pub(super) fn retag(&mut self, from: u32, to: u32) {
        let at = self.command(from);
        self.set_le32(at, to);
    }

    pub(super) fn push_command(&mut self, command: &[u8]) {
        let end = self.header_end();
        assert!(self.bytes[end..end + command.len()].iter().all(|b| *b == 0));
        self.set(end, command);
        self.set_le32(16, self.le32(16) + 1);
        self.set_le32(20, self.le32(20) + narrow(command.len()));
    }

    pub(super) fn signature(&self) -> (usize, usize) {
        let at = self.command(LC_CODE_SIGNATURE);
        (wide(self.le32(at + 8)), wide(self.le32(at + 12)))
    }

    pub(super) fn child(&self, slot: u32) -> Option<usize> {
        let (start, _) = self.signature();
        (0..wide(self.be32(start + 8)))
            .map(|i| start + 12 + 8 * i)
            .find(|at| self.be32(*at) == slot)
            .map(|at| start + wide(self.be32(at + 4)))
    }

    pub(super) fn directory(&self) -> usize {
        self.child(0)
            .unwrap_or_else(|| unreachable!("no CodeDirectory"))
    }

    pub(super) fn write(&self, dir: &Path, name: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| unreachable!("{e}"));
        let path = dir.join(name);
        std::fs::write(&path, &self.bytes).unwrap_or_else(|e| unreachable!("{e}"));
        path
    }

    pub(super) fn parts(&self) -> Parts {
        let (start, size) = self.signature();
        let directory = self.directory();
        let length = wide(self.be32(directory + 4));
        let children = (0..wide(self.be32(start + 8)))
            .filter_map(|index| {
                let entry = start + 12 + 8 * index;
                let slot = self.be32(entry);
                let offset = start + wide(self.be32(entry + 4));
                let length = wide(self.be32(offset + 4));
                (slot != 0).then(|| (slot, self.bytes[offset..offset + length].to_vec()))
            })
            .collect();
        Parts {
            image: Self {
                bytes: self.bytes[..start].to_vec(),
            },
            directory: self.bytes[directory..directory + length].to_vec(),
            children,
            rehash_on_assemble: false,
            original: size,
        }
    }
}

pub(super) struct Parts {
    pub(super) image: Image,
    pub(super) directory: Vec<u8>,
    pub(super) children: Vec<(u32, Vec<u8>)>,
    pub(super) rehash_on_assemble: bool,
    original: usize,
}

impl Parts {
    pub(super) fn cd32(&self, at: usize) -> u32 {
        u32::from_be_bytes(array(&self.directory, at))
    }

    pub(super) fn set_cd32(&mut self, at: usize, value: u32) {
        self.directory[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    pub(super) fn rehash(&mut self) {
        let limit = wide(self.cd32(32));
        let page = 1usize << self.directory[39];
        let table = wide(self.cd32(16));
        for index in 0..wide(self.cd32(28)) {
            let start = index * page;
            let end = (start + page).min(limit);
            let digest = Sha256::digest(&self.image.bytes[start..end]);
            let at = table + index * 32;
            self.directory[at..at + 32].copy_from_slice(&digest);
        }
    }

    pub(super) fn with_special_slots(&mut self, total: u32) {
        let old = self.cd32(24);
        let table = wide(self.cd32(16));
        let added = wide(total - old) * 32;
        self.directory.splice(table..table, vec![0u8; added]);
        self.set_cd32(16, narrow(table + added));
        self.set_cd32(24, total);
        self.set_cd32(4, narrow(self.directory.len()));
    }

    pub(super) fn set_special(&mut self, slot: usize, digest: [u8; 32]) {
        let at = wide(self.cd32(16)) - slot * 32;
        self.directory[at..at + 32].copy_from_slice(&digest);
    }

    fn serialize(&self) -> Vec<u8> {
        let blobs = std::iter::once((0u32, &self.directory))
            .chain(self.children.iter().map(|(slot, blob)| (*slot, blob)))
            .collect::<Vec<_>>();
        let mut offset = (12 + 8 * blobs.len()).next_multiple_of(8);
        let mut index = Vec::new();
        let mut body = vec![0u8; offset - 12 - 8 * blobs.len()];
        for (slot, blob) in &blobs {
            index.extend_from_slice(&slot.to_be_bytes());
            index.extend_from_slice(&narrow(offset).to_be_bytes());
            body.extend_from_slice(blob);
            offset += blob.len();
        }
        let mut signature = Vec::new();
        signature.extend_from_slice(&0xfade_0cc0u32.to_be_bytes());
        signature.extend_from_slice(&narrow(offset).to_be_bytes());
        signature.extend_from_slice(&narrow(blobs.len()).to_be_bytes());
        signature.extend(index);
        signature.extend(body);
        signature.resize(signature.len().max(self.original), 0);
        signature
    }

    pub(super) fn assemble(mut self) -> Image {
        let command = self.image.command(LC_CODE_SIGNATURE);
        self.image
            .set_le32(command + 12, narrow(self.serialize().len()));
        if self.rehash_on_assemble {
            self.rehash();
        }
        let signature = self.serialize();
        let mut image = self.image;
        image.bytes.extend(signature);
        image
    }
}

pub(super) fn blob(magic: u32, length: u32, body: &[u8]) -> Vec<u8> {
    let mut blob = magic.to_be_bytes().to_vec();
    blob.extend_from_slice(&length.to_be_bytes());
    blob.extend_from_slice(body);
    blob
}
