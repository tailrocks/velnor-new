// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import {
  artifactPath,
  checkStaticAarch64Elf,
  EXIT_DIRTY,
  ensureDestination,
  InstallError,
  installAtomically,
  sweepStaleTemps,
} from "./install-velnor-runner-lib";

const TARGET = "aarch64-unknown-linux-musl";
const PACKAGE = "velnor-runner";

async function git(args: readonly string[]): Promise<string> {
  const child = Bun.spawn(["git", ...args], { stdout: "pipe", stderr: "inherit" });
  const [text, status] = await Promise.all([new Response(child.stdout).text(), child.exited]);
  if (status !== 0) {
    throw new InstallError(`git ${args.join(" ")} exited with ${status}`, 1);
  }
  return text.trim();
}

async function build(root: string): Promise<string> {
  const child = Bun.spawn(
    ["cargo", "zigbuild", "--locked", "--release", "--package", PACKAGE, "--bin", PACKAGE, "--target", TARGET, "--message-format=json-render-diagnostics"],
    { cwd: root, stdout: "pipe", stderr: "inherit" },
  );
  const [json, status] = await Promise.all([new Response(child.stdout).text(), child.exited]);
  if (status !== 0) {
    throw new InstallError(`cargo zigbuild exited with ${status}`, 1);
  }
  return artifactPath(json, PACKAGE);
}

async function main(): Promise<void> {
  const args = process.argv.slice(2);
  if (args.length > 1) {
    throw new InstallError("usage: install-velnor-runner [absolute destination path]", 1);
  }
  const uid = process.getuid?.() ?? -1;
  const destination = args[0] ?? join(homedir(), ".local/share/velnor/bin", PACKAGE);
  const root = await git(["rev-parse", "--show-toplevel"]);
  if ((await git(["-C", root, "status", "--porcelain", "--untracked-files=no"])) !== "") {
    throw new InstallError("tracked files have uncommitted changes; commit or revert them first", EXIT_DIRTY);
  }
  const commit = await git(["-C", root, "rev-parse", "HEAD"]);
  await ensureDestination(destination, uid);
  await sweepStaleTemps(dirname(destination));
  const artifact = await build(root);
  const bytes = new Uint8Array(await Bun.file(artifact).arrayBuffer());
  checkStaticAarch64Elf(bytes);
  const { sha256 } = await installAtomically(bytes, destination, uid);
  process.stdout.write(`velnor-runner installed\npath=${destination}\ncommit=${commit}\nsha256=${sha256}\n`);
}

main().catch((error: unknown) => {
  process.stderr.write(`install-velnor-runner: ${error instanceof Error ? error.message : String(error)}\n`);
  process.exit(error instanceof InstallError ? error.code : 1);
});
