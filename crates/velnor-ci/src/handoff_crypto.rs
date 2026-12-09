// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, Read, Write};

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::error::CiError;
use crate::handoff::DOMAIN_TAG;

pub const HEADER: &[u8] = b"VELNOR-SEAL-2\n";
pub const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
const PREFIX: usize = NONCE_LEN - 5;
const KEY_BYTES: usize = 32;

pub fn random_secret() -> Result<StaticSecret, CiError> {
    let mut bytes = Zeroizing::new([0_u8; 32]);
    SystemRandom::new()
        .fill(&mut *bytes)
        .map_err(|_| CiError::new("the system random source failed"))?;
    Ok(StaticSecret::from(*bytes))
}

#[must_use]
pub fn public_of(secret: &StaticSecret) -> [u8; 32] {
    PublicKey::from(secret).to_bytes()
}

struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

struct Stream {
    key: LessSafeKey,
    prefix: [u8; PREFIX],
    aad: Vec<u8>,
}

impl Stream {
    fn derive(
        shared: &[u8; 32],
        encapsulated: &[u8; 32],
        recipient: &[u8; 32],
    ) -> Result<Self, CiError> {
        let mut salt = Vec::with_capacity(64);
        salt.extend_from_slice(encapsulated);
        salt.extend_from_slice(recipient);
        let prk = Salt::new(HKDF_SHA256, &salt).extract(shared);
        let fail = |_| CiError::new("the key schedule failed");
        let mut material = Zeroizing::new([0_u8; KEY_BYTES + PREFIX]);
        prk.expand(&[DOMAIN_TAG.as_bytes(), b" seal"], Length(material.len()))
            .map_err(fail)?
            .fill(&mut *material)
            .map_err(fail)?;
        let key = UnboundKey::new(&AES_256_GCM, &material[..KEY_BYTES])
            .map_err(|_| CiError::new("the AES-256-GCM key was refused"))?;
        let mut prefix = [0_u8; PREFIX];
        prefix.copy_from_slice(&material[KEY_BYTES..]);
        let mut aad = HEADER.to_vec();
        aad.extend_from_slice(encapsulated);
        Ok(Self {
            key: LessSafeKey::new(key),
            prefix,
            aad,
        })
    }

    fn nonce(&self, counter: u32, last: bool) -> Nonce {
        let mut bytes = [0_u8; NONCE_LEN];
        bytes[..PREFIX].copy_from_slice(&self.prefix);
        bytes[PREFIX..PREFIX + 4].copy_from_slice(&counter.to_be_bytes());
        bytes[NONCE_LEN - 1] = u8::from(last);
        Nonce::assume_unique_for_key(bytes)
    }
}

pub struct SealWriter<W: Write> {
    out: W,
    stream: Stream,
    buffer: Vec<u8>,
    counter: u32,
}

impl<W: Write> std::fmt::Debug for SealWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealWriter").finish_non_exhaustive()
    }
}

impl<W: Write> SealWriter<W> {
    pub fn new(mut out: W, recipient: &[u8; 32]) -> Result<Self, CiError> {
        let ephemeral = random_secret()?;
        let encapsulated = public_of(&ephemeral);
        let shared = ephemeral.diffie_hellman(&PublicKey::from(*recipient));
        if !shared.was_contributory() {
            return Err(CiError::new(
                "the recipient public key is a low-order point",
            ));
        }
        out.write_all(HEADER)
            .and_then(|()| out.write_all(&encapsulated))
            .map_err(|e| CiError::new(format!("cannot write the sealed header: {e}")))?;
        Ok(Self {
            out,
            stream: Stream::derive(shared.as_bytes(), &encapsulated, recipient)?,
            buffer: Vec::with_capacity(CHUNK + TAG),
            counter: 0,
        })
    }

    fn emit(&mut self, length: usize, last: bool) -> io::Result<()> {
        let mut chunk: Vec<u8> = self.buffer.drain(..length).collect();
        let nonce = self.stream.nonce(self.counter, last);
        self.stream
            .key
            .seal_in_place_append_tag(nonce, Aad::from(self.stream.aad.as_slice()), &mut chunk)
            .map_err(|_| io::Error::other("encryption failed"))?;
        self.counter = self
            .counter
            .checked_add(1)
            .ok_or_else(|| io::Error::other("the bundle has too many chunks"))?;
        self.out.write_all(&chunk)
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.emit(self.buffer.len(), true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for SealWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(data);
        while self.buffer.len() > CHUNK {
            self.emit(CHUNK, false)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn seal_stream(
    recipient: &[u8; 32],
    mut plaintext: impl Read,
    out: impl Write,
) -> Result<(), CiError> {
    let mut writer = SealWriter::new(out, recipient)?;
    io::copy(&mut plaintext, &mut writer)
        .and_then(|_| writer.finish())
        .map(drop)
        .map_err(|e| CiError::new(format!("cannot seal the bundle: {e}")))
}

pub struct OpenReader<R: Read> {
    input: R,
    stream: Stream,
    pending: Vec<u8>,
    plain: Vec<u8>,
    position: usize,
    counter: u32,
    started: bool,
    done: bool,
}

impl<R: Read> std::fmt::Debug for OpenReader<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenReader").finish_non_exhaustive()
    }
}

fn damaged(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

impl<R: Read> OpenReader<R> {
    pub fn new(mut input: R, secret: &StaticSecret) -> Result<Self, CiError> {
        let mut header = [0_u8; HEADER.len()];
        let mut encapsulated = [0_u8; 32];
        input
            .read_exact(&mut header)
            .and_then(|()| input.read_exact(&mut encapsulated))
            .map_err(|_| CiError::new("the sealed file is truncated before its header ends"))?;
        if header != HEADER {
            return Err(CiError::new("the sealed file is not a VELNOR-SEAL-2 file"));
        }
        let shared = secret.diffie_hellman(&PublicKey::from(encapsulated));
        if !shared.was_contributory() {
            return Err(CiError::new(
                "the sealed file carries a low-order public key",
            ));
        }
        Ok(Self {
            input,
            stream: Stream::derive(shared.as_bytes(), &encapsulated, &public_of(secret))?,
            pending: Vec::new(),
            plain: Vec::new(),
            position: 0,
            counter: 0,
            started: false,
            done: false,
        })
    }

    fn read_chunk(&mut self) -> io::Result<Vec<u8>> {
        let mut chunk = vec![0_u8; CHUNK + TAG];
        let mut filled = 0;
        while filled < chunk.len() {
            let read = self.input.read(&mut chunk[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        chunk.truncate(filled);
        Ok(chunk)
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        if !self.started {
            self.pending = self.read_chunk()?;
            self.started = true;
        }
        let mut current = std::mem::take(&mut self.pending);
        if current.len() < TAG {
            return Err(damaged("the sealed file is truncated"));
        }
        self.pending = self.read_chunk()?;
        let last = self.pending.is_empty();
        let nonce = self.stream.nonce(self.counter, last);
        let length = self
            .stream
            .key
            .open_in_place(nonce, Aad::from(self.stream.aad.as_slice()), &mut current)
            .map_err(|_| damaged("the sealed file does not decrypt with this key or was changed"))?
            .len();
        current.truncate(length);
        self.counter = self
            .counter
            .checked_add(1)
            .ok_or_else(|| damaged("the sealed file has too many chunks"))?;
        self.plain = current;
        self.position = 0;
        self.done = last;
        Ok(())
    }
}

impl<R: Read> Read for OpenReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.position == self.plain.len() {
            if self.done {
                return Ok(0);
            }
            self.next_chunk()?;
        }
        let count = out.len().min(self.plain.len() - self.position);
        out[..count].copy_from_slice(&self.plain[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

pub fn signing_key(seed_hex: &str) -> Result<Ed25519KeyPair, CiError> {
    let seed = Zeroizing::new(
        crate::handoff::decode_hex::<32>(seed_hex)
            .ok_or_else(|| CiError::new("the signing key is 64 hexadecimal characters"))?,
    );
    Ed25519KeyPair::from_seed_unchecked(&*seed)
        .map_err(|_| CiError::new("the signing key was refused"))
}

#[must_use]
pub fn sign(pair: &Ed25519KeyPair, message: &[u8]) -> Vec<u8> {
    pair.sign(message).as_ref().to_vec()
}

#[must_use]
pub fn public_of_signing(pair: &Ed25519KeyPair) -> [u8; 32] {
    let mut out = [0_u8; 32];
    out.copy_from_slice(pair.public_key().as_ref());
    out
}

pub fn verify(public: &[u8; 32], message: &[u8], signature: &[u8]) -> Result<(), CiError> {
    UnparsedPublicKey::new(&ED25519, public)
        .verify(message, signature)
        .map_err(|_| CiError::new("the signature does not verify for this job, attempt and run"))
}
