// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { assertRequirementsMatch } from "./check-reuse-requirements";

test("a changed compiled requirements file fails the drift check", async () => {
  const directory = await mkdtemp(join(import.meta.dir, ".reuse-requirements-test-"));
  const source = join(directory, "reuse-requirements.in");
  const pinned = join(directory, "reuse-requirements.txt");
  const compiled = join(directory, "compiled.txt");
  try {
    await writeFile(source, "reuse==3.2.1\n");
    await writeFile(pinned, "reuse==3.2.1\n");
    await writeFile(compiled, "reuse==3.2.2\n");
    await expect(assertRequirementsMatch(pinned, compiled)).rejects.toThrow("out of date");
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
