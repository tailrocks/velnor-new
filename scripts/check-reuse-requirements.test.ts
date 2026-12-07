// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { chmod, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { checkReuseRequirements } from "./check-reuse-requirements";

test("checkReuseRequirements rejects drift between the input and pinned requirements", async () => {
  const directory = await mkdtemp(join(import.meta.dir, ".reuse-requirements-test-"));
  const config = join(directory, ".config");
  const bin = join(directory, "bin");
  await mkdir(config);
  await mkdir(bin);
  const uv = join(bin, "uv");
  try {
    await writeFile(join(config, "reuse-requirements.in"), "reuse==3.2.1\n");
    await writeFile(join(config, "reuse-requirements.txt"), "reuse==3.2.2\n");
    await writeFile(uv, "#!/bin/sh\ncp \"$3\" \"$8\"\n");
    await chmod(uv, 0o755);
    await expect(checkReuseRequirements(directory, uv)).rejects.toThrow("out of date");
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
