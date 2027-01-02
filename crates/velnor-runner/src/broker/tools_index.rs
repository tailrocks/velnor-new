// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

pub(crate) const NAME: &str = ".velnor-tools-index.bin";
pub(crate) const READY: &str = ".ready";
pub(crate) const INDEX_DIR: &str = "index";

pub(crate) fn index_relative(owner_hash: &str, tools_key: &str) -> std::path::PathBuf {
    std::path::Path::new(INDEX_DIR)
        .join(owner_hash)
        .join(tools_key)
}
const MAGIC: &[u8; 4] = b"VNMI";
const VERSION: u32 = 1;
const DIGEST_BYTES: usize = 32;
pub(crate) const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 4096;
const MAX_TEXT: usize = 64 * 1024;

pub(crate) struct Record {
    pub(crate) store_key: String,
    pub(crate) activation_digest: String,
    pub(crate) bin_dirs: Vec<String>,
    pub(crate) env_exports: Vec<(String, String)>,
    pub(crate) tool_versions: Vec<(String, String)>,
    pub(crate) mbx_cargo_shim_target: Option<String>,
}

const INDEX_DOMAIN: &[u8] = b"velnor-tools-index-v1";

fn field(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(&length.to_be_bytes());
    hasher.update(bytes);
}

pub(crate) fn derive_tools_key(store_key: &str, activation_digest: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    field(&mut hasher, INDEX_DOMAIN);
    field(&mut hasher, store_key.as_bytes());
    field(&mut hasher, activation_digest.as_bytes());
    hasher.finalize().to_hex().to_string()
}

pub(crate) fn valid_key(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn put_text(out: &mut Vec<u8>, text: &str) -> Option<()> {
    let length = u32::try_from(text.len()).ok()?;
    if text.len() > MAX_TEXT || text.contains('\0') {
        return None;
    }
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    Some(())
}

fn put_list(out: &mut Vec<u8>, values: &[String]) -> Option<()> {
    let count = u32::try_from(values.len()).ok()?;
    if values.len() > MAX_ITEMS {
        return None;
    }
    out.extend_from_slice(&count.to_le_bytes());
    for value in values {
        put_text(out, value)?;
    }
    Some(())
}

fn put_pairs(out: &mut Vec<u8>, pairs: &[(String, String)]) -> Option<()> {
    let count = u32::try_from(pairs.len()).ok()?;
    if pairs.len() > MAX_ITEMS {
        return None;
    }
    out.extend_from_slice(&count.to_le_bytes());
    for (name, value) in pairs {
        put_text(out, name)?;
        put_text(out, value)?;
    }
    Some(())
}

impl Record {
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        put_text(&mut out, &self.store_key)?;
        put_text(&mut out, &self.activation_digest)?;
        put_list(&mut out, &self.bin_dirs)?;
        put_pairs(&mut out, &self.env_exports)?;
        put_pairs(&mut out, &self.tool_versions)?;
        match &self.mbx_cargo_shim_target {
            None => out.push(0),
            Some(target) => {
                out.push(1);
                put_text(&mut out, target)?;
            }
        }
        let digest = blake3::hash(&out);
        out.extend_from_slice(digest.as_bytes());
        Some(out)
    }
}

pub(crate) fn digest_hex(bytes: &[u8]) -> Option<String> {
    let body = bytes.get(..bytes.len().checked_sub(DIGEST_BYTES)?)?;
    let trailing: [u8; DIGEST_BYTES] = bytes.get(body.len()..)?.try_into().ok()?;
    (blake3::hash(body).as_bytes() == &trailing).then(|| hex_of(&trailing))
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let slice = self.data.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.take(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn text(&mut self) -> Option<String> {
        let length = usize::try_from(self.u32()?).ok()?;
        if length > MAX_TEXT {
            return None;
        }
        let bytes = self.take(length)?;
        if bytes.contains(&0) {
            return None;
        }
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn count(&mut self) -> Option<usize> {
        let count = usize::try_from(self.u32()?).ok()?;
        (count <= MAX_ITEMS).then_some(count)
    }

    fn list(&mut self) -> Option<Vec<String>> {
        let count = self.count()?;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(self.text()?);
        }
        Some(out)
    }

    fn pairs(&mut self) -> Option<Vec<(String, String)>> {
        let count = self.count()?;
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push((self.text()?, self.text()?));
        }
        Some(out)
    }
}

fn decode_body(body: &[u8]) -> Option<Record> {
    let mut reader = Reader { data: body, at: 0 };
    if reader.take(4)? != MAGIC {
        return None;
    }
    if reader.u32()? != VERSION {
        return None;
    }
    let store_key = reader.text()?;
    let activation_digest = reader.text()?;
    let bin_dirs = reader.list()?;
    let env_exports = reader.pairs()?;
    let tool_versions = reader.pairs()?;
    let mbx_cargo_shim_target = match reader.byte()? {
        0 => None,
        1 => Some(reader.text()?),
        _ => return None,
    };
    if reader.at != body.len() {
        return None;
    }
    Some(Record {
        store_key,
        activation_digest,
        bin_dirs,
        env_exports,
        tool_versions,
        mbx_cargo_shim_target,
    })
}

pub(crate) fn decode(bytes: &[u8]) -> Option<(Record, String)> {
    if bytes.len() < DIGEST_BYTES + 12 {
        return None;
    }
    let digest = digest_hex(bytes)?;
    let body = &bytes[..bytes.len() - DIGEST_BYTES];
    Some((decode_body(body)?, digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Record {
        Record {
            store_key: "store".to_owned(),
            activation_digest: "activation".to_owned(),
            bin_dirs: vec!["/store/data/bin".to_owned()],
            env_exports: vec![("RUSTUP_TOOLCHAIN".to_owned(), "stable".to_owned())],
            tool_versions: vec![("node".to_owned(), "22.0.0".to_owned())],
            mbx_cargo_shim_target: Some("/store/data/mbx".to_owned()),
        }
    }

    #[test]
    fn the_tools_index_round_trips_and_detects_tampering() {
        let index = sample();
        let bytes = index.encode().unwrap_or_else(|| panic!("encode the index"));
        let (decoded, digest) = decode(&bytes).unwrap_or_else(|| panic!("decode the index"));
        assert_eq!(decoded.store_key, index.store_key);
        assert_eq!(decoded.activation_digest, index.activation_digest);
        assert_eq!(decoded.bin_dirs, index.bin_dirs);
        assert_eq!(decoded.env_exports, index.env_exports);
        assert_eq!(decoded.tool_versions, index.tool_versions);
        assert_eq!(decoded.mbx_cargo_shim_target, index.mbx_cargo_shim_target);
        assert_eq!(digest.len(), 64);

        let mut tampered = bytes;
        tampered[10] ^= 0x01;
        assert!(decode(&tampered).is_none());
    }
}
