// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { join } from "node:path";

export async function checkReuseRequirements(root: string, uv = "uv"): Promise<void> {
  const temporary = await mkdtemp(join(root, ".reuse-requirements-"));
  const compiled = join(temporary, "requirements.txt");
  try {
    const child = Bun.spawn([
      uv, "pip", "compile", join(root, ".config/reuse-requirements.in"),
      "--generate-hashes", "--universal", "--no-build", "-o", compiled,
    ], { cwd: root, stdout: "inherit", stderr: "inherit" });
    if (await child.exited !== 0) throw new Error("uv pip compile failed");
    await assertRequirementsMatch(join(root, ".config/reuse-requirements.txt"), compiled);
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

export async function assertRequirementsMatch(pinned: string, compiled: string): Promise<void> {
  const expected = await readFile(pinned);
  const actual = await readFile(compiled);
  if (!expected.equals(actual)) throw new Error(".config/reuse-requirements.txt is out of date; recompile it from .config/reuse-requirements.in");
}

if (import.meta.main) {
  const root = process.argv[2];
  if (root === undefined || process.argv.length !== 3) throw new Error("usage: check-reuse-requirements <repository root>");
  await checkReuseRequirements(root);
}
