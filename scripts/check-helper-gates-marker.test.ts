"use strict";
import { expect, test } from "bun:test";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const checker = new URL("./check-helper-gates.sh", import.meta.url).pathname;

async function run(command: string[], directory: string): Promise<{ status: number; output: string }> {
  const child = Bun.spawn(command, { cwd: directory, stdout: "pipe", stderr: "pipe" });
  const [stdout, stderr, status] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  return { status, output: `${stdout}${stderr}` };
}

async function history(wrongMarker: boolean): Promise<{ directory: string; introducing: string; result: { status: number; output: string } }> {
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
  await writeFile(gateFile, "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117);\n");
  await git("add", ".");
  await git("commit", "-qm", "introduce helper gate");
  const introducing = await git("rev-parse", "HEAD");
  await git("commit", "--allow-empty", "-qm", "post-previous release change");
  const reachableWrongCommit = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.117");
  const markerCommit = wrongMarker ? reachableWrongCommit : introducing;
  await writeFile(gateFile, `const HELPER_GATE: (u64, u64, u64) = (0, 1, 117); // helper-gate: first in tools-v0.1.117 via ${markerCommit}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark released helper gate");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, introducing, result };
}

async function prefixHistory(wrongMarker: boolean): Promise<{
  directory: string;
  introducing: string;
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
  await writeFile(gateFile, `${gateLine} // earlier suffix\n`);
  await git("add", ".");
  await git("commit", "-qm", "previous release");
  await git("tag", "tools-v0.1.116");

  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  await writeFile(gateFile, `${gateLine} // earlier suffix\n${gateLine}\n`);
  await git("add", ".");
  await git("commit", "-qm", "introduce exact helper gate line");
  const introducing = await git("rev-parse", "HEAD");
  await git("commit", "--allow-empty", "-qm", "post-introduction change");
  const earlier = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.117");
  const markerCommit = wrongMarker ? earlier : introducing;
  await writeFile(gateFile, `${gateLine} // helper-gate: first in tools-v0.1.117 via ${markerCommit}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark exact helper gate line");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, introducing, earlier, result };
}

async function sameVersionHistory(secondMarker: "second" | "first" | "unrelated"): Promise<{
  directory: string;
  secondIntroducing: string;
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
  await git("tag", "tools-v0.1.116");

  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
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
  await git("tag", "tools-v0.1.117");

  const marker = (line: string, commit: string) => `${line} // helper-gate: first in tools-v0.1.117 via ${commit}`;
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
  return { directory, secondIntroducing, result };
}

test("the checker accepts the introducing commit and rejects a reachable non-introducing commit", async () => {
  const accepted = await history(false);
  const rejected = await history(true);
  try {
    expect(accepted.result.status).toBe(0);
    expect(rejected.result.status).not.toBe(0);
    expect(rejected.result.output).toContain(rejected.introducing);
  } finally {
    await Promise.all([rm(accepted.directory, { recursive: true, force: true }), rm(rejected.directory, { recursive: true, force: true })]);
  }
});

test("the checker verifies each same-version gate against its exact introducing line", async () => {
  const accepted = await sameVersionHistory("second");
  const firstGateCommit = await sameVersionHistory("first");
  const unrelatedConstantCommit = await sameVersionHistory("unrelated");
  try {
    expect(accepted.result.status).toBe(0);
    expect(firstGateCommit.result.status).not.toBe(0);
    expect(firstGateCommit.result.output).toContain(firstGateCommit.secondIntroducing);
    expect(unrelatedConstantCommit.result.status).not.toBe(0);
    expect(unrelatedConstantCommit.result.output).toContain(unrelatedConstantCommit.secondIntroducing);
  } finally {
    await Promise.all([
      rm(accepted.directory, { recursive: true, force: true }),
      rm(firstGateCommit.directory, { recursive: true, force: true }),
      rm(unrelatedConstantCommit.directory, { recursive: true, force: true }),
    ]);
  }
});

test("the checker does not treat a longer prefixed line as the introducing gate line", async () => {
  const wrong = await prefixHistory(true);
  const correct = await prefixHistory(false);
  try {
    expect(wrong.result.status).not.toBe(0);
    expect(wrong.result.output).toContain(wrong.introducing);
    expect(wrong.result.output).not.toContain(`introducing commit is ${wrong.earlier}`);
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
  introducing: string;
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
  await git("commit", "-qm", "previous release");
  await git("tag", "tools-v0.1.116");

  const dotLine = "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117); /* a\\xb */";
  const backslashLine = "const HELPER_GATE: (u64, u64, u64) = (0, 1, 117); /* a\\.b */";
  await writeFile(join(directory, "crates", "velnor-ci", "Cargo.toml"), 'version = "0.1.117"\n');
  await writeFile(gateFile, `${dotLine}\n`);
  await git("add", ".");
  await git("commit", "-qm", "add a gate line that differs only by a backslash");
  const earlier = await git("rev-parse", "HEAD");
  await writeFile(gateFile, `${backslashLine}\n`);
  await git("add", ".");
  await git("commit", "-qm", "introduce the exact gate line");
  const introducing = await git("rev-parse", "HEAD");
  await git("tag", "tools-v0.1.117");
  const markerCommit = wrongMarker ? earlier : introducing;
  await writeFile(gateFile, `${backslashLine} // helper-gate: first in tools-v0.1.117 via ${markerCommit}\n`);
  await git("add", "crates/velnor-rust/src/gate.rs");
  await git("commit", "-qm", "mark the gate line");
  const result = await run(["bash", checker, "tools-v0.1.116"], directory);
  return { directory, introducing, earlier, result };
}

test("the checker does not let a backslash in the gate line match a different line", async () => {
  const wrong = await backslashHistory(true);
  const correct = await backslashHistory(false);
  try {
    expect(wrong.result.status).not.toBe(0);
    expect(wrong.result.output).toContain(wrong.introducing);
    expect(correct.result.status).toBe(0);
  } finally {
    await Promise.all([rm(wrong.directory, { recursive: true, force: true }), rm(correct.directory, { recursive: true, force: true })]);
  }
});
