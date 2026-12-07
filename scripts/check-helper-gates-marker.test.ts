"use strict";
import { expect, test } from "bun:test";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const checker = new URL("./check-helper-gates.sh", import.meta.url).pathname;

async function run(command: string[], directory: string): Promise<{ status: number; output: string }> {
  const child = Bun.spawn(command, { cwd: directory, env: { ...process.env, TMPDIR: process.env.TMPDIR ?? tmpdir() }, stdout: "pipe", stderr: "pipe" });
  const [stdout, stderr, status] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { status, output: `${stdout}${stderr}` };
}

async function history(nonIntroducingMarker: boolean, sameLineMarker = false): Promise<{ directory: string; result: { status: number; output: string } }> {
  const directory = await mkdtemp(join(tmpdir(), "helper-gate-marker-"));
  const git = async (...args: string[]) => {
    const result = await run(["git", ...args], directory);
    if (result.status !== 0) throw new Error(result.output);
    return result.output.trim();
  };
  await git("init", "-q");
  await git("config", "user.name", "Helper gate test");
  await git("config", "user.email", "helper-gate@example.invalid");
  await mkdir(join(directory, "crates", "velnor-ci"), { recursive: true });
  await mkdir(join(directory, "crates", "velnor-rust", "src"), { recursive: true });
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.116"\n');
  await writeFile(join(directory, "crates", "velnor-rust", "src", "gate.rs"), "");
  await git("add", ".");
  await git("commit", "-qm", "previous release");
  await git("tag", "tools-v0.1.116");
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  const gateFile = join(directory, "crates", "velnor-rust", "src", "gate.rs");
  await writeFile(gateFile, "const HELPER_GATE: (u64, u64, u64) = (0, 1, 116);\n");
  await git("add", ".");
  await git("commit", "-qm", "introduce gate with earlier floor");
  const introducing = await git("rev-parse", "HEAD");
  await writeFile(gateFile, "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117);\n");
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "raise helper gate floor");
  await git("commit", "--allow-empty", "-qm", "post-previous release change");
  const nonIntroducing = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.117");
  const markerCommit = nonIntroducingMarker ? nonIntroducing : introducing;
  const marker = `// helper-gate: first in tools-v0.1.117 via ${markerCommit}`;
  await writeFile(gateFile, sameLineMarker
    ? `const HELPER_GATE: (u64, u64, u64) = (0, 1, 117); ${marker}\n`
    : `${marker}\nconst HELPER_GATE: (u64, u64, u64) = (0, 1, 117);\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark released helper gate");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, result };
}

async function prefixHistory(wrongMarker: boolean): Promise<{
  directory: string;
  earlier: string;
  result: { status: number; output: string };
}> {
  const directory = await mkdtemp(join(tmpdir(), "helper-gate-prefix-"));
  const git = async (...args: string[]) => {
    const result = await run(["git", ...args], directory);
    if (result.status !== 0) throw new Error(result.output);
    return result.output.trim();
  };
  await git("init", "-q");
  await git("config", "user.name", "Helper gate test");
  await git("config", "user.email", "helper-gate@example.invalid");
  await mkdir(join(directory, "crates", "velnor-ci"), { recursive: true });
  await mkdir(join(directory, "crates", "velnor-rust", "src"), { recursive: true });
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.116"\n');
  const gateFile = join(directory, "crates", "velnor-rust", "src", "gate.rs");
  const gateLine = "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117);";
  await writeFile(gateFile, "");
  await git("add", ".");
  await git("commit", "-qm", "initial history");

  await writeFile(gateFile, `${gateLine} // earlier suffix\n`);
  await git("add", ".");
  await git("commit", "-qm", "introduce longer helper gate line");
  const earlier = await git("rev-parse", "HEAD");
  await writeFile(gateFile, `${gateLine} // earlier suffix\n${gateLine}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "introduce exact helper gate line");
  const introducing = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.116");
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  await git("add", "crates/velnor-ci/Cargo.toml");
  await git("commit", "-qm", "bump package version");
  await git("tag", "tools-v0.1.117");
  const markerCommit = wrongMarker ? earlier : introducing;
  await writeFile(gateFile, `// helper-gate: first in tools-v0.1.117 via ${markerCommit}\n${gateLine}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark exact helper gate line");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, earlier, result };
}

async function sameVersionHistory(secondMarker: "second" | "first" | "unrelated"): Promise<{
  directory: string;
  result: { status: number; output: string };
}> {
  const directory = await mkdtemp(join(tmpdir(), "helper-gate-lines-"));
  const git = async (...args: string[]) => {
    const result = await run(["git", ...args], directory);
    if (result.status !== 0) throw new Error(result.output);
    return result.output.trim();
  };
  await git("init", "-q");
  await git("config", "user.name", "Helper gate test");
  await git("config", "user.email", "helper-gate@example.invalid");
  await mkdir(join(directory, "crates", "velnor-ci"), { recursive: true });
  await mkdir(join(directory, "crates", "velnor-rust", "src"), { recursive: true });
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.116"\n');
  const gateFile = join(directory, "crates", "velnor-rust", "src", "gate.rs");
  await writeFile(gateFile, "");
  await git("add", ".");
  await git("commit", "-qm", "previous release");

  const unrelated = "const UNRELATED_VERSION: (u64, u64, u64) = (0, 1, 117);";
  const firstGate = "const FIRST_HELPER_GATE: (u64, u64, u64) = (0, 1, 117);";
  const secondGate = "const SECOND_HELPER_GATE: (u64, u64, u64) = (0, 1, 117);";
  await writeFile(gateFile, `${unrelated}\n`);
  await git("add", ".");
  await git("commit", "-qm", "introduce unrelated version constant");
  const unrelatedIntroducing = await git("rev-parse", "HEAD");

  await writeFile(gateFile, `${unrelated}\n${firstGate}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "introduce first helper gate");
  const firstIntroducing = await git("rev-parse", "HEAD");

  await writeFile(gateFile, `${unrelated}\n${firstGate}\n${secondGate}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "introduce second helper gate");
  const secondIntroducing = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.116");
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  await git("add", "crates/velnor-ci/Cargo.toml");
  await git("commit", "-qm", "bump package version");
  await git("tag", "tools-v0.1.117");

  const marker = (line: string, commit: string) => `// helper-gate: first in tools-v0.1.117 via ${commit}\n${line}`;
  const secondCommit = secondMarker === "second"
    ? secondIntroducing
    : secondMarker === "first"
      ? firstIntroducing
      : unrelatedIntroducing;
  await writeFile(
    gateFile,
    `${unrelated}\n${marker(firstGate, firstIntroducing)}\n${marker(secondGate, secondCommit)}\n`,
  );
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark released helper gates");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, result };
}

test("the checker accepts first-release commits even when they added a different floor or no gate line", async () => {
  const accepted = await history(false);
  const nonIntroducing = await history(true);
  try {
    expect(accepted.result.status).toBe(0);
    expect(nonIntroducing.result.status).toBe(0);
  } finally {
    await Promise.all([rm(accepted.directory, { recursive: true, force: true }), rm(nonIntroducing.directory, { recursive: true, force: true })]);
  }
});

test("the checker requires a marker on its own line directly above the gate", async () => {
  const sameLine = await history(false, true);
  const above = await history(false);
  try {
    expect(sameLine.result.status).not.toBe(0);
    expect(sameLine.result.output).toContain("helper-gate marker must be on its own line directly above the gate");
    expect(above.result.status).toBe(0);
  } finally {
    await Promise.all([rm(sameLine.directory, { recursive: true, force: true }), rm(above.directory, { recursive: true, force: true })]);
  }
});

async function reservedHistory(options: {
  declarationFloor: 116 | 117;
  rename: boolean;
  unshippedMarker: boolean;
}): Promise<{ directory: string; result: { status: number; output: string } }> {
  const directory = await mkdtemp(join(tmpdir(), "helper-gate-reserved-"));
  const git = async (...args: string[]) => {
    const result = await run(["git", ...args], directory);
    if (result.status !== 0) throw new Error(result.output);
    return result.output.trim();
  };
  await git("init", "-q");
  await git("config", "user.name", "Helper gate test");
  await git("config", "user.email", "helper-gate@example.invalid");
  await mkdir(join(directory, "crates", "velnor-ci"), { recursive: true });
  await mkdir(join(directory, "crates", "velnor-rust", "src"), { recursive: true });
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.116"\n');
  const oldFile = join(directory, "crates", "velnor-rust", "src", "old_gate.rs");
  const currentFile = join(directory, "crates", "velnor-rust", "src", "gate.rs");
  const gateLine = `const HELPER_GATE: (u64, u64, u64) = (0, 1, ${options.declarationFloor});`;
  await writeFile(oldFile, "");
  await git("add", ".");
  await git("commit", "-qm", "initial history");
  await writeFile(oldFile, `${gateLine}\n`);
  await git("add", "crates/velnor-rust/src/old_gate.rs");
  await git("commit", "-qm", "declare helper gate");
  const declaration = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.116");
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  if (options.declarationFloor !== 117) {
    await writeFile(oldFile, "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117);\n");
    await git("add", "crates/velnor-rust/src");
    await git("commit", "-qm", "raise helper gate floor");
  } else {
    await git("add", "crates/velnor-ci/Cargo.toml");
    await git("commit", "-qm", "bump package version");
  }
  await git("tag", "tools-v0.1.117");
  if (options.rename) {
    await git("mv", "crates/velnor-rust/src/old_gate.rs", "crates/velnor-rust/src/gate.rs");
    await git("commit", "-qm", "rename helper gate file");
  }
  let markerCommit = declaration;
  if (options.unshippedMarker) {
    await git("checkout", "-qb", "unshipped-marker");
    await git("commit", "--allow-empty", "-qm", "unshipped marker commit");
    markerCommit = await git("rev-parse", "HEAD");
    await git("checkout", "-q", "-");
  }
  const markerFile = options.rename ? currentFile : oldFile;
  await writeFile(
    markerFile,
    `// helper-gate: first in tools-v0.1.117 via ${markerCommit}\nconst HELPER_GATE: (u64, u64, u64) = (0, 1, 117);\n`,
  );
  await git("add", options.rename ? "crates/velnor-rust/src/gate.rs" : "crates/velnor-rust/src/old_gate.rs");
  await git("commit", "-qm", "mark helper gate");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, result };
}

test("the checker accepts a reserved floor in the previous tag and follows a rename", async () => {
  const reserved = await reservedHistory({ declarationFloor: 117, rename: false, unshippedMarker: false });
  const renamed = await reservedHistory({ declarationFloor: 117, rename: true, unshippedMarker: false });
  try {
    expect(reserved.result.status).toBe(0);
    expect(renamed.result.status).toBe(0);
  } finally {
    await Promise.all([rm(reserved.directory, { recursive: true, force: true }), rm(renamed.directory, { recursive: true, force: true })]);
  }
});

test("the checker rejects a previous-tag SHA that did not reserve the current floor", async () => {
  const wrongFloor = await reservedHistory({ declarationFloor: 116, rename: false, unshippedMarker: false });
  try {
    expect(wrongFloor.result.status).not.toBe(0);
    expect(wrongFloor.result.output).toContain("did not add gate 0.1.117 at that floor");
  } finally {
    await rm(wrongFloor.directory, { recursive: true, force: true });
  }
});

test("the checker rejects a marker SHA outside the named release", async () => {
  const unshipped = await reservedHistory({ declarationFloor: 117, rename: false, unshippedMarker: true });
  try {
    expect(unshipped.result.status).not.toBe(0);
    expect(unshipped.result.output).toContain("is not in tools-v0.1.117");
  } finally {
    await rm(unshipped.directory, { recursive: true, force: true });
  }
});

test("the checker verifies same-version reserved gates against their exact declaration lines", async () => {
  const accepted = await sameVersionHistory("second");
  const firstGateCommit = await sameVersionHistory("first");
  const unrelatedConstantCommit = await sameVersionHistory("unrelated");
  try {
    expect(accepted.result.status).toBe(0);
    expect(firstGateCommit.result.status).not.toBe(0);
    expect(firstGateCommit.result.output).toContain("did not add gate 0.1.117 at that floor");
    expect(unrelatedConstantCommit.result.status).not.toBe(0);
    expect(unrelatedConstantCommit.result.output).toContain("did not add gate 0.1.117 at that floor");
  } finally {
    await Promise.all([
      rm(accepted.directory, { recursive: true, force: true }),
      rm(firstGateCommit.directory, { recursive: true, force: true }),
      rm(unrelatedConstantCommit.directory, { recursive: true, force: true }),
    ]);
  }
});

test("the checker does not treat a longer prefixed line as a reserved gate declaration", async () => {
  const wrong = await prefixHistory(true);
  const correct = await prefixHistory(false);
  try {
    expect(wrong.result.status).not.toBe(0);
    expect(wrong.result.output).toContain(wrong.earlier);
    expect(wrong.result.output).toContain("did not add gate 0.1.117 at that floor");
    expect(correct.result.status).toBe(0);
  } finally {
    await Promise.all([
      rm(wrong.directory, { recursive: true, force: true }),
      rm(correct.directory, { recursive: true, force: true }),
    ]);
  }
});

async function backslashHistory(wrongMarker: boolean): Promise<{
  directory: string;
  earlier: string;
  result: { status: number; output: string };
}> {
  const directory = await mkdtemp(join(tmpdir(), "helper-gate-backslash-"));
  const git = async (...args: string[]) => {
    const result = await run(["git", ...args], directory);
    if (result.status !== 0) throw new Error(result.output);
    return result.output.trim();
  };
  await git("init", "-q");
  await git("config", "user.name", "Helper gate test");
  await git("config", "user.email", "helper-gate@example.invalid");
  await mkdir(join(directory, "crates", "velnor-ci"), { recursive: true });
  await mkdir(join(directory, "crates", "velnor-rust", "src"), { recursive: true });
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.116"\n');
  const gateFile = join(directory, "crates", "velnor-rust", "src", "gate.rs");
  await writeFile(gateFile, "\n");
  await git("add", ".");
  await git("commit", "-qm", "initial history");

  const dotLine = "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117); /* a\\xb */";
  const backslashLine = "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117); /* a\\.b */";
  await writeFile(gateFile, `${dotLine}\n`);
  await git("add", ".");
  await git("commit", "-qm", "add a gate line that differs only by a backslash");
  const earlier = await git("rev-parse", "HEAD");
  await writeFile(gateFile, `${backslashLine}\n`);
  await git("add", ".");
  await git("commit", "-qm", "introduce the exact gate line");
  const introducing = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.116");
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  await git("add", "crates/velnor-ci/Cargo.toml");
  await git("commit", "-qm", "bump package version");
  await git("tag", "tools-v0.1.117");
  const markerCommit = wrongMarker ? earlier : introducing;
  await writeFile(gateFile, `// helper-gate: first in tools-v0.1.117 via ${markerCommit}\n${backslashLine}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark the gate line");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, earlier, result };
}

test("the checker does not let a backslash in the gate declaration match a different line", async () => {
  const wrong = await backslashHistory(true);
  const correct = await backslashHistory(false);
  try {
    expect(wrong.result.status).not.toBe(0);
    expect(wrong.result.output).toContain(wrong.earlier);
    expect(wrong.result.output).toContain("did not add gate 0.1.117 at that floor");
    expect(correct.result.status).toBe(0);
  } finally {
    await Promise.all([rm(wrong.directory, { recursive: true, force: true }), rm(correct.directory, { recursive: true, force: true })]);
  }
});
