// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { mkdir, mkdtemp, readdir, rm, stat, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  artifactPath,
  checkStaticAarch64Elf,
  ensureDestination,
  InstallError,
  installAtomically,
  sha256Hex,
  sweepStaleTemps,
} from "./install-velnor-runner-lib";

const uid = process.getuid?.() ?? -1;
const script = new URL("./install-velnor-runner.ts", import.meta.url).pathname;

function elf(machine: number, segmentTypes: readonly number[], head: readonly number[] = [0x7f, 0x45, 0x4c, 0x46, 2, 1]): Uint8Array {
  const bytes = new Uint8Array(64 + 56 * segmentTypes.length);
  bytes.set(head);
  const view = new DataView(bytes.buffer);
  view.setUint16(18, machine, true);
  view.setBigUint64(32, 64n, true);
  view.setUint16(54, 56, true);
  view.setUint16(56, segmentTypes.length, true);
  segmentTypes.forEach((type, index) => view.setUint32(64 + 56 * index, type, true));
  return bytes;
}

async function scratch(): Promise<string> {
  return mkdtemp(join(tmpdir(), "install-velnor-runner-"));
}

async function within<T>(body: (directory: string) => Promise<T>): Promise<T> {
  const directory = await scratch();
  try {
    return await body(directory);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
}

async function exitCodeOf(promise: Promise<unknown>): Promise<number | undefined> {
  return promise.then(
    () => undefined,
    (error: unknown) => (error instanceof InstallError ? error.code : -1),
  );
}

test("the ELF check accepts a static aarch64 ELF", () => {
  expect(() => checkStaticAarch64Elf(elf(183, [1, 1, 0x6474e551]))).not.toThrow();
});

test("the ELF check rejects x86-64, Mach-O and a dynamic aarch64 ELF", async () => {
  const machO = new Uint8Array(128);
  machO.set([0xcf, 0xfa, 0xed, 0xfe]);
  for (const bytes of [elf(62, [1]), machO, elf(183, [3, 1]), elf(183, [1], [0x7f, 0x45, 0x4c, 0x46, 1, 1]), new Uint8Array(3)]) {
    expect(await exitCodeOf(Promise.resolve().then(() => checkStaticAarch64Elf(bytes)))).toBe(3);
  }
});

test("the artifact path comes from the last compiler-artifact message of the bin", () => {
  const artifact = (name: string, kind: string, executable: string | null) =>
    JSON.stringify({ reason: "compiler-artifact", target: { name, kind: [kind] }, executable });
  const stream = [
    "not json",
    artifact("velnor-runner", "lib", null),
    artifact("velnor-runner", "bin", "/t/old"),
    artifact("other", "bin", "/t/other"),
    artifact("velnor-runner", "bin", "/t/velnor-runner"),
    JSON.stringify({ reason: "build-finished", success: true }),
  ].join("\n");
  expect(artifactPath(stream, "velnor-runner")).toBe("/t/velnor-runner");
  expect(() => artifactPath(artifact("velnor-runner", "lib", null), "velnor-runner")).toThrow(InstallError);
});

test("an install yields mode 0700, no leftover temp, and the same result on a second run", () =>
  within(async (directory) => {
    const destination = join(directory, "nested", "bin", "velnor-runner");
    const bytes = elf(183, [1]);
    await ensureDestination(destination, uid);
    const first = await installAtomically(bytes, destination, uid);
    const inode = (await stat(destination)).ino;
    await ensureDestination(destination, uid);
    const second = await installAtomically(bytes, destination, uid);
    const info = await stat(destination);
    expect(first).toEqual({ sha256: sha256Hex(bytes), replaced: true });
    expect(second).toEqual({ sha256: first.sha256, replaced: false });
    expect(info.mode & 0o777).toBe(0o700);
    expect(info.uid).toBe(uid);
    expect(info.ino).toBe(inode);
    expect(await readdir(join(directory, "nested", "bin"))).toEqual(["velnor-runner"]);
  }));

test("a changed binary replaces the destination atomically and a wrong-mode file is replaced", () =>
  within(async (directory) => {
    const destination = join(directory, "velnor-runner");
    await writeFile(destination, "old", { mode: 0o755 });
    const bytes = elf(183, [1]);
    expect((await installAtomically(bytes, destination, uid)).replaced).toBe(true);
    expect(new Uint8Array(await Bun.file(destination).arrayBuffer())).toEqual(bytes);
    expect((await stat(destination)).mode & 0o777).toBe(0o700);
    expect(await readdir(directory)).toEqual(["velnor-runner"]);
  }));

test("stale temp files of a killed run are swept and other files stay", () =>
  within(async (directory) => {
    await writeFile(join(directory, ".velnor-runner.123.abc.tmp"), "x");
    await writeFile(join(directory, ".velnor-runner.9.def.tmp"), "y");
    await writeFile(join(directory, "velnor-runner"), "keep");
    await writeFile(join(directory, ".other.tmp"), "keep");
    const swept = await sweepStaleTemps(directory);
    expect(swept.sort()).toEqual([".velnor-runner.123.abc.tmp", ".velnor-runner.9.def.tmp"]);
    expect((await readdir(directory)).sort()).toEqual([".other.tmp", "velnor-runner"]);
  }));

test("a relative, symlinked or directory destination and a group-writable directory are refused", () =>
  within(async (directory) => {
    expect(await exitCodeOf(ensureDestination("relative/velnor-runner", uid))).toBe(3);
    await writeFile(join(directory, "target"), "t");
    await symlink(join(directory, "target"), join(directory, "link"));
    expect(await exitCodeOf(ensureDestination(join(directory, "link"), uid))).toBe(3);
    await mkdir(join(directory, "as-directory"));
    expect(await exitCodeOf(ensureDestination(join(directory, "as-directory"), uid))).toBe(3);
    const open = join(directory, "open");
    await mkdir(open, { mode: 0o777 });
    await Bun.spawn(["chmod", "777", open]).exited;
    expect(await exitCodeOf(ensureDestination(join(open, "velnor-runner"), uid))).toBe(3);
  }));

test("a dirty tree is refused with exit 2, nothing on stdout, and the destination untouched", () =>
  within(async (directory) => {
    const repository = join(directory, "repo");
    const destination = join(directory, "dest", "velnor-runner");
    await mkdir(repository);
    const git = async (...args: string[]) => {
      const child = Bun.spawn(["git", "-C", repository, "-c", "user.name=t", "-c", "user.email=t@example.com", ...args], { stdout: "ignore", stderr: "ignore" });
      expect(await child.exited).toBe(0);
    };
    await git("init", "-q");
    await writeFile(join(repository, "README.md"), "a\n");
    await git("add", "README.md");
    await git("commit", "-q", "-m", "init");
    await writeFile(join(repository, "README.md"), "a\nb\n");
    const child = Bun.spawn([process.execPath, script, destination], { cwd: repository, stdout: "pipe", stderr: "pipe" });
    const [out, err, status] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
    expect(status).toBe(2);
    expect(out).toBe("");
    expect(err).toContain("uncommitted changes");
    expect(await Bun.file(destination).exists()).toBe(false);
    expect(await stat(join(directory, "dest")).catch(() => undefined)).toBeUndefined();
  }));
