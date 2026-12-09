// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";

export async function checkReuseRequirements(root: string, uv = "uv"): Promise<void> {
  const temporary = await mkdtemp(join(root, ".reuse-requirements-"));
  const compiled = join(temporary, "requirements.txt");
  const constraints = join(temporary, "constraints.txt");
  try {
    const pinned = join(root, ".config/reuse-requirements.txt");
    await writeFile(constraints, await resolvedPins(pinned));
    const child = Bun.spawn([
      uv, "pip", "compile", ".config/reuse-requirements.in",
      "--constraint", constraints, "--generate-hashes", "--universal", "--no-build", "-o", compiled,
    ], { cwd: root, stdout: "inherit", stderr: "inherit" });
    if (await child.exited !== 0) throw new Error("uv pip compile failed");
    await assertRequirementsMatch(pinned, compiled);
  } finally {
    await rm(temporary, { recursive: true, force: true });
  }
}

async function resolvedPins(path: string): Promise<string> {
  const contents = await readFile(path, "utf8");
  const pins = contents
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#") && !line.trimStart().startsWith("--hash="))
    .map((line) => line.trim().replace(/\\\s*$/, "").trim())
    .filter(Boolean);
  return `${pins.join("\n")}\n`;
}

export async function assertRequirementsMatch(pinned: string, compiled: string): Promise<void> {
  const expected = await resolvedRequirements(pinned);
  const actual = await resolvedRequirements(compiled);
  if (expected !== actual) throw new Error(".config/reuse-requirements.txt is out of date; recompile it from .config/reuse-requirements.in");
}

async function resolvedRequirements(path: string): Promise<string> {
  const contents = await readFile(path, "utf8");
  return contents
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#"))
    .map((line) => line.trim())
    .filter(Boolean)
    .join("\n");
}

if (import.meta.main) {
  const root = process.argv[2];
  if (root === undefined || process.argv.length !== 3) throw new Error("usage: check-reuse-requirements <repository root>");
  await checkReuseRequirements(root);
}
