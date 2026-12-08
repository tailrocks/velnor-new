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
    await writeFile(uv, "#!/bin/sh\nroot=$(dirname \"$(dirname \"$0\")\")\ninput=\nconstraint=\noutput=\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    pip|compile|--generate-hashes|--universal|--no-build) shift ;;\n    .config/reuse-requirements.in) input=$1; shift ;;\n    --constraint|-o) option=$1; shift; test $# -gt 0 || exit 1; if [ \"$option\" = --constraint ]; then constraint=$1; else output=$1; fi; shift ;;\n    *) exit 1 ;;\n  esac\ndone\ntest \"$input\" = .config/reuse-requirements.in || exit 1\ntest -n \"$constraint\" || exit 1\ntest -n \"$output\" || exit 1\ngrep -qx 'reuse==3.2.1' \"$constraint\" || exit 1\nif grep -q -- '--hash=' \"$constraint\"; then exit 1; fi\ncp \"$root/compiled.txt\" \"$output\"\n");
    await chmod(uv, 0o755);

    await checkReuseRequirements(directory, uv);
    const controlConstraints = join(directory, "control-constraints.txt");
    const controlOutput = join(directory, "control-compiled.txt");
    await writeFile(controlConstraints, "reuse==3.2.1\n");
    const reordered = Bun.spawn([uv, "pip", "compile", "--generate-hashes", "--universal", "--no-build", "--constraint", controlConstraints, ".config/reuse-requirements.in", "-o", controlOutput], { cwd: directory, stdout: "inherit", stderr: "inherit" });
    expect(await reordered.exited).toBe(0);
    expect(await Bun.file(controlOutput).text()).toBe(header);
    await writeFile(compiled, header.replace("reuse==3.2.1", "reuse==3.2.2"));
    await expect(checkReuseRequirements(directory, uv)).rejects.toThrow("out of date");
    await writeFile(compiled, header.replace("sha256:abc", "sha256:def"));
    await expect(checkReuseRequirements(directory, uv)).rejects.toThrow("out of date");
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
