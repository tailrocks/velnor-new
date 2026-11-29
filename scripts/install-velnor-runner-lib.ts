// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { createHash, randomBytes } from "node:crypto";
import { constants, createReadStream } from "node:fs";
import { lstat, mkdir, open, readdir, realpath, rename, rm } from "node:fs/promises";
import { basename, dirname, isAbsolute, join } from "node:path";
import { lsLines, untrustedPath } from "./install-velnor-runner-trust";

export const EXIT_DIRTY = 2;
export const EXIT_UNTRUSTED = 3;
const EM_AARCH64 = 183;
const PT_INTERP = 3;
const ELFCLASS64 = 2;
const ELFDATA2LSB = 1;
const MODE_OWNER_ONLY = 0o700;

export class InstallError extends Error {
  constructor(
    message: string,
    readonly code: number,
  ) {
    super(message);
  }
}

export type Installed = { readonly sha256: string; readonly replaced: boolean };

export function checkStaticAarch64Elf(bytes: Uint8Array): void {
  const reject = (reason: string): never => {
    throw new InstallError(`the build output is not a static aarch64 ELF: ${reason}`, EXIT_UNTRUSTED);
  };
  if (bytes.length < 64 || bytes[0] !== 0x7f || bytes[1] !== 0x45 || bytes[2] !== 0x4c || bytes[3] !== 0x46) {
    return reject("no ELF magic");
  }
  if (bytes[4] !== ELFCLASS64 || bytes[5] !== ELFDATA2LSB) {
    return reject("not ELF64 little-endian");
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const machine = view.getUint16(18, true);
  if (machine !== EM_AARCH64) {
    return reject(`e_machine is ${machine}`);
  }
  const tableOffset = Number(view.getBigUint64(32, true));
  const entrySize = view.getUint16(54, true);
  const entries = view.getUint16(56, true);
  if (entrySize < 4 || tableOffset + entrySize * entries > bytes.length) {
    return reject("program header table is outside the file");
  }
  for (let index = 0; index < entries; index += 1) {
    if (view.getUint32(tableOffset + index * entrySize, true) === PT_INTERP) {
      return reject("it has a PT_INTERP segment, so it is dynamically linked");
    }
  }
}

export function artifactPath(cargoJson: string, packageName: string): string {
  let found: string | undefined;
  for (const line of cargoJson.split("\n")) {
    if (!line.startsWith("{")) {
      continue;
    }
    let message: unknown;
    try {
      message = JSON.parse(line);
    } catch {
      continue;
    }
    const record = message as { reason?: unknown; executable?: unknown; target?: { name?: unknown; kind?: unknown } };
    const kinds = Array.isArray(record.target?.kind) ? record.target.kind : [];
    if (record.reason === "compiler-artifact" && record.target?.name === packageName && kinds.includes("bin") && typeof record.executable === "string") {
      found = record.executable;
    }
  }
  if (found === undefined) {
    throw new InstallError(`cargo reported no executable for ${packageName}`, 1);
  }
  return found;
}

export function sha256Hex(bytes: Uint8Array): string {
  return new Bun.CryptoHasher("sha256").update(bytes).digest("hex");
}

// Returns the destination with its parent resolved physically, once: staging, rename and sweep all use it.
export async function ensureDestination(destination: string, uid: number): Promise<string> {
  if (!isAbsolute(destination)) {
    throw new InstallError(`the destination ${destination} must be an absolute path`, EXIT_UNTRUSTED);
  }
  const existing = await lstat(destination).catch(() => undefined);
  if (existing?.isSymbolicLink() === true || (existing !== undefined && !existing.isFile())) {
    throw new InstallError(`the destination ${destination} must be a regular file or absent`, EXIT_UNTRUSTED);
  }
  const directory = dirname(destination);
  await mkdir(directory, { recursive: true, mode: MODE_OWNER_ONLY });
  const info = await lstat(directory);
  if (!info.isDirectory() || info.uid !== uid) {
    throw new InstallError(`${directory} must be a directory owned by uid ${uid}`, EXIT_UNTRUSTED);
  }
  const untrusted = await untrustedPath(directory, uid, "directory");
  if (untrusted !== undefined) {
    throw new InstallError(`${untrusted} is not trusted: every directory on the path must be owned by uid ${uid} or root, closed to group and other writes unless sticky, and free of write ACLs`, EXIT_UNTRUSTED);
  }
  return join(await realpath(directory), basename(destination));
}

function pidIsAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

export async function sweepStaleTemps(destination: string): Promise<string[]> {
  const directory = dirname(destination);
  const escaped = basename(destination).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const tempPattern = new RegExp(`^\\.${escaped}\\.([0-9]+)\\.[0-9a-f]+\\.tmp$`);
  const stale = (await readdir(directory)).filter((name) => {
    const pid = tempPattern.exec(name)?.[1];
    return pid !== undefined && !pidIsAlive(Number(pid));
  });
  await Promise.all(stale.map((name) => rm(join(directory, name), { force: true })));
  return stale;
}

async function fileSha256(path: string): Promise<string> {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) {
    hash.update(chunk as Buffer);
  }
  return hash.digest("hex");
}

export async function matchesTrust(path: string, uid: number, sha256: string): Promise<boolean> {
  const info = await lstat(path).catch(() => undefined);
  if (info === undefined || !info.isFile() || info.uid !== uid || (info.mode & 0o777) !== MODE_OWNER_ONLY) {
    return false;
  }
  const listing = await lsLines(path);
  if (listing === undefined || listing.length > 1) {
    return false;
  }
  return (await fileSha256(path)) === sha256;
}

export async function installAtomically(bytes: Uint8Array, destination: string, uid: number): Promise<Installed> {
  const sha256 = sha256Hex(bytes);
  if (await matchesTrust(destination, uid, sha256)) {
    return { sha256, replaced: false };
  }
  const temp = join(dirname(destination), `.${basename(destination)}.${process.pid}.${randomBytes(6).toString("hex")}.tmp`);
  try {
    const handle = await open(temp, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, MODE_OWNER_ONLY);
    try {
      await handle.writeFile(bytes);
      await handle.chmod(MODE_OWNER_ONLY);
      await handle.sync();
    } finally {
      await handle.close();
    }
    if (!(await matchesTrust(temp, uid, sha256))) {
      throw new InstallError(`the staged file ${temp} failed its owner, mode, ACL or digest check`, EXIT_UNTRUSTED);
    }
    await rename(temp, destination);
  } finally {
    await rm(temp, { force: true });
  }
  return { sha256, replaced: true };
}
