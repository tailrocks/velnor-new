// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { chmod, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { checkReuseRequirements } from "./check-reuse-requirements";

test("checkReuseRequirements preserves resolved pins while rejecting package and hash drift", async () => {
  const directory = await mkdtemp(join(import.meta.dir, ".reuse-requirements-test-"));
  const config = join(directory, ".config");
  const bin = join(directory, "bin");
  const committed = "# generated from .config/reuse-requirements.in\nreuse==3.2.1 \\\n    --hash=sha256:abc\n    # via input\n";
  const header = `# generated from ${directory}/.config/reuse-requirements.in\nreuse==3.2.1 \\\n    --hash=sha256:abc\n    # via temporary output\n`;
  try {
    await mkdir(config);
    await mkdir(bin);
    await writeFile(join(config, "reuse-requirements.in"), "reuse\n");
    await writeFile(join(config, "reuse-requirements.txt"), committed);
    const compiled = join(directory, "compiled.txt");
    await writeFile(compiled, header);
    const uv = join(bin, "uv");
    await writeFile(uv, "#!/bin/sh\nroot=$(dirname \"$(dirname \"$0\")\")\ntest \"$3\" = .config/reuse-requirements.in || exit 1\ntest \"$4\" = --constraint || exit 1\ngrep -qx 'reuse==3.2.1' \"$5\" || exit 1\nif grep -q -- '--hash=' \"$5\"; then exit 1; fi\ncp \"$root/compiled.txt\" \"${10}\"\n");
    await chmod(uv, 0o755);

    await checkReuseRequirements(directory, uv);
    await writeFile(compiled, header.replace("reuse==3.2.1", "reuse==3.2.2"));
    await expect(checkReuseRequirements(directory, uv)).rejects.toThrow("out of date");
    await writeFile(compiled, header.replace("sha256:abc", "sha256:def"));
    await expect(checkReuseRequirements(directory, uv)).rejects.toThrow("out of date");
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
