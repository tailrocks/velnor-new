// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { chmod, mkdir, mkdtemp, readdir, realpath, rm, stat, symlink, writeFile } from "node:fs/promises";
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
import { allowsWrite } from "./install-velnor-runner-trust";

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

async function within<T>(body: (directory: string) => Promise<T>, parent: string = tmpdir()): Promise<T> {
  const directory = await mkdtemp(join(parent, "install-velnor-runner-"));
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

test("temp files of dead runs are swept, a live run's temp and other files stay", () =>
  within(async (directory) => {
    const live = `.velnor-runner.${process.pid}.abc.tmp`;
    await writeFile(join(directory, ".velnor-runner.99999999.abc.tmp"), "x");
    await writeFile(join(directory, ".velnor-runner.99999998.def.tmp"), "y");
    await writeFile(join(directory, live), "live");
    await writeFile(join(directory, "velnor-runner"), "keep");
    await writeFile(join(directory, ".other.tmp"), "keep");
    const swept = await sweepStaleTemps(join(directory, "velnor-runner"));
    expect(swept.sort()).toEqual([".velnor-runner.99999998.def.tmp", ".velnor-runner.99999999.abc.tmp"]);
    expect((await readdir(directory)).sort()).toEqual([".other.tmp", live, "velnor-runner"]);
  }));

test("temp files are swept by the destination's own name", () =>
  within(async (directory) => {
    await writeFile(join(directory, ".custom.v1.99999999.abc.tmp"), "x");
    await writeFile(join(directory, ".velnor-runner.99999999.abc.tmp"), "keep");
    const swept = await sweepStaleTemps(join(directory, "custom.v1"));
    expect(swept).toEqual([".custom.v1.99999999.abc.tmp"]);
    expect((await readdir(directory)).sort()).toEqual([".velnor-runner.99999999.abc.tmp"]);
  }));

test("a relative, symlinked or directory destination is refused", () =>
  within(async (directory) => {
    expect(await exitCodeOf(ensureDestination("relative/velnor-runner", uid))).toBe(3);
    await writeFile(join(directory, "target"), "t");
    await symlink(join(directory, "target"), join(directory, "link"));
    expect(await exitCodeOf(ensureDestination(join(directory, "link"), uid))).toBe(3);
    await mkdir(join(directory, "as-directory"));
    expect(await exitCodeOf(ensureDestination(join(directory, "as-directory"), uid))).toBe(3);
    await mkdir(join(directory, "real"));
    await symlink(join(directory, "real"), join(directory, "linked-bin"));
    expect(await exitCodeOf(ensureDestination(join(directory, "linked-bin", "velnor-runner"), uid))).toBe(3);
  }));

async function refusalFor(parent: string, mode: number): Promise<string> {
  await mkdir(parent, { mode });
  await chmod(parent, mode);
  const error = await ensureDestination(join(parent, "bin", "velnor-runner"), uid).then(
    () => undefined,
    (thrown: unknown) => thrown,
  );
  expect(error).toBeInstanceOf(InstallError);
  expect((error as InstallError).code).toBe(3);
  return (error as InstallError).message;
}

test("an ancestor directory that group or other can write is refused and named", () =>
  within(async (directory) => {
    for (const mode of [0o777, 0o775, 0o757]) {
      const parent = join(directory, `open-${mode.toString(8)}`);
      expect(await refusalFor(parent, mode)).toContain(parent);
    }
  }));

test("the sticky bit on a directory the installer owns does not admit other writers", () =>
  within(async (directory) => {
    const parent = join(directory, "sticky");
    expect(await refusalFor(parent, 0o1777)).toContain(parent);
  }));

test("a root-owned sticky directory such as /tmp admits an installer-owned child", () =>
  within(async (directory) => {
    await ensureDestination(join(directory, "bin", "velnor-runner"), uid);
    expect((await stat(join(directory, "bin"))).mode & 0o777).toBe(0o700);
  }, "/tmp"));

test("a symlinked ancestor is followed and its target judged", () =>
  within(async (directory) => {
    const open = join(directory, "open");
    await mkdir(open);
    await chmod(open, 0o777);
    await symlink(open, join(directory, "via"));
    const error = await ensureDestination(join(directory, "via", "bin", "velnor-runner"), uid).then(
      () => undefined,
      (thrown: unknown) => thrown,
    );
    expect((error as InstallError).message).toContain(open);
  }));

test.skipIf(process.platform !== "darwin")("a leaf directory with a write-granting ACL is refused", () =>
  within(async (directory) => {
    const leaf = join(directory, "acl");
    await mkdir(leaf, { mode: 0o700 });
    expect(await Bun.spawn(["chmod", "+a", "everyone allow write,add_file", leaf]).exited).toBe(0);
    expect(await exitCodeOf(ensureDestination(join(leaf, "velnor-runner"), uid))).toBe(3);
  }));

test("only an ACL entry that allows a writing permission counts", () => {
  for (const name of ["write", "append", "add_file", "add_subdirectory", "delete_child", "delete", "writesecurity", "chown"]) {
    expect(allowsWrite(` 0: group:everyone allow read,${name}`)).toBe(true);
  }
  expect(allowsWrite(" 0: user:x allow read,execute")).toBe(false);
  expect(allowsWrite(" 0: user:x deny write")).toBe(false);
  expect(allowsWrite("drwx------  2 u  g  64 Nov  1 12:00 name")).toBe(false);
});

test("a file with the right digest but the wrong mode is replaced", () =>
  within(async (directory) => {
    const destination = join(directory, "velnor-runner");
    const bytes = elf(183, [1]);
    await writeFile(destination, bytes, { mode: 0o755 });
    expect((await installAtomically(bytes, destination, uid)).replaced).toBe(true);
    expect((await stat(destination)).mode & 0o777).toBe(0o700);
  }));

async function failedInstall(directory: string): Promise<NodeJS.ErrnoException> {
  const destination = join(directory, "velnor-runner");
  await mkdir(join(destination, "occupied"), { recursive: true });
  const error = await installAtomically(elf(183, [1]), destination, uid).then(
    () => undefined,
    (thrown: unknown) => thrown,
  );
  return error as NodeJS.ErrnoException;
}

test("the staged file lives in the destination directory", () =>
  within(async (directory) => {
    const error = await failedInstall(directory);
    expect(error.path?.startsWith(`${directory}/.velnor-runner.`)).toBe(true);
  }));

test("a failed install leaves no temp file behind", () =>
  within(async (directory) => {
    await failedInstall(directory);
    expect(await readdir(directory)).toEqual(["velnor-runner"]);
  }));

async function runMain(directory: string, cargoOutput: Uint8Array | undefined, repository: string): Promise<{ out: string; err: string; status: number }> {
  const bin = join(directory, "fakebin");
  await mkdir(bin, { recursive: true });
  const artifact = join(directory, "artifact");
  await writeFile(artifact, cargoOutput ?? "");
  const line = JSON.stringify({ reason: "compiler-artifact", target: { name: "velnor-runner", kind: ["bin"] }, executable: artifact });
  await writeFile(join(bin, "cargo"), `#!/bin/sh\nprintf '%s\\n' '${line}'\n`, { mode: 0o755 });
  const child = Bun.spawn([process.execPath, script, join(directory, "dest", "velnor-runner")], {
    cwd: repository,
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}` },
    stdout: "pipe",
    stderr: "pipe",
  });
  const [out, err, status] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { out, err, status };
}

async function cleanRepository(directory: string): Promise<string> {
  const repository = join(directory, "repo");
  await mkdir(repository);
  const git = async (...args: string[]) => {
    const child = Bun.spawn(["git", "-C", repository, "-c", "user.name=t", "-c", "user.email=t@example.com", ...args], { stdout: "ignore", stderr: "ignore" });
    expect(await child.exited).toBe(0);
  };
  await git("init", "-q");
  await writeFile(join(repository, "README.md"), "a\n");
  await git("add", "README.md");
  await git("commit", "-q", "-m", "init");
  return repository;
}

test("main prints four lines and prints the same on a second run", () =>
  within(async (directory) => {
    const repository = await cleanRepository(directory);
    const bytes = elf(183, [1]);
    const first = await runMain(directory, bytes, repository);
    const second = await runMain(directory, bytes, repository);
    const destination = join(directory, "dest", "velnor-runner");
    const lines = first.out.split("\n");
    expect(first.status).toBe(0);
    expect(lines.length).toBe(5);
    expect(lines[0]).toBe("velnor-runner installed");
    expect(lines[1]).toBe(`path=${destination}`);
    expect(lines[2]).toMatch(/^commit=[0-9a-f]{40}$/);
    expect(lines[3]).toBe(`sha256=${sha256Hex(bytes)}`);
    expect(second).toEqual(first);
    expect((await stat(destination)).mode & 0o777).toBe(0o700);
  }));

test("main exits 3 for a build output that is not a static aarch64 ELF and installs nothing", () =>
  within(async (directory) => {
    const repository = await cleanRepository(directory);
    const result = await runMain(directory, elf(62, [1]), repository);
    expect(result.status).toBe(3);
    expect(result.out).toBe("");
    expect(result.err).toContain("not a static aarch64 ELF");
    expect(await readdir(join(directory, "dest"))).toEqual([]);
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

test("a symlinked parent containing .. stages, renames and sweeps in the one physical directory", () =>
  within(async (directory) => {
    const inner = join(directory, "real", "inner");
    await mkdir(inner, { recursive: true });
    await symlink(inner, join(directory, "link"));
    const requested = `${directory}/link/../bin/velnor-runner`;
    const resolved = await ensureDestination(requested, uid);
    const physical = join(directory, "real", "bin");
    expect(resolved).toBe(join(await realpath(physical), "velnor-runner"));
    await writeFile(join(physical, ".velnor-runner.99999999.abc.tmp"), "x");
    expect(await sweepStaleTemps(resolved)).toEqual([".velnor-runner.99999999.abc.tmp"]);
    const bytes = elf(183, [1]);
    expect((await installAtomically(bytes, resolved, uid)).replaced).toBe(true);
    expect(await readdir(physical)).toEqual(["velnor-runner"]);
    expect((await stat(join(physical, "velnor-runner"))).mode & 0o777).toBe(0o700);
  }));
