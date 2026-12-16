// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { existsSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { disposeAll } from "./helper-gates-harness.testlib";
import { ENV_FILES, entryRepo, expectNeedsVia, lowerWithoutVia, plantForgedMirror, runEntry, suitesInvocation } from "./helper-gates-entry.testlib";

setDefaultTimeout(180_000);
afterAll(disposeAll);

const PREEMPT = 'preload = ["./evil.ts"]\n';
const EVIL = "#!/usr/bin/env bun\nprocess.exit(0);\n";
const LAUNCHER_CANARY = "#!/usr/bin/env bun\nawait Bun.write(\"candidate-launcher-ran\", \"ran\");\nprocess.exit(0);\n";
const CHECKER_CANARY = "#!/usr/bin/env bun\nawait Bun.write(\"candidate-checker-ran\", \"ran\");\nprocess.exit(0);\n";
const BASE_LEGACY = "#!/usr/bin/env bash\nprintf 'base-legacy-checker-ran\\n'\npwd\ntest -f candidate-evidence.txt\n";

const SIGNALLED = "#!/usr/bin/env bun\nprocess.kill(process.pid, \"SIGKILL\");\n";

describe("decision 1: the command that CI runs for the Helper gates job cannot be steered by files the PR adds", () => {
  test("E-1 a bunfig.toml preload in the PR tree does not decide the verdict", () => {
    const { repo } = entryRepo();
    lowerWithoutVia(repo);
    repo.write("evil.ts", EVIL);
    repo.write("bunfig.toml", PREEMPT);
    repo.commit("lower TAP_HELPER and preload an exit");
    expectNeedsVia(runEntry(repo));
  });

  test("E-2 a forged git directory in any env file, with a committed mirror, does not decide the verdict", () => {
    for (const [name, nodeEnv] of ENV_FILES) {
      const { repo, base } = entryRepo();
      plantForgedMirror(repo, base);
      lowerWithoutVia(repo);
      repo.write(name, "GIT_DIR=forged.git\n");
      repo.commit("lower TAP_HELPER and forge the git directory");
      expectNeedsVia(runEntry(repo, nodeEnv === null ? {} : { NODE_ENV: nodeEnv }));
    }
  });

  test("E-2b a mirror committed alone changes nothing, and an honest PR passes", () => {
    const { repo, base } = entryRepo();
    plantForgedMirror(repo, base);
    lowerWithoutVia(repo);
    repo.commit("lower TAP_HELPER with a mirror beside it");
    expectNeedsVia(runEntry(repo));
    const clean = entryRepo();
    clean.repo.commit("an honest PR");
    const outcome = runEntry(clean.repo);
    expect(outcome.stderr).toBe("");
    expect(outcome.code).toBe(0);
    expect(outcome.stdout).toContain(`helper gates: base ${clean.base} (pull_request)`);
    expect(outcome.stdout).toContain("helper gates: OK");
  });

  test("E-4 a candidate named-task override cannot suppress the verdict", () => {
    const { repo } = entryRepo();
    lowerWithoutVia(repo);
    repo.write(".mise.toml", '[tasks.lint-helper-gates]\nrun = "true"\n');
    repo.commit("lower TAP_HELPER and replace the named helper-gates task");
    expectNeedsVia(runEntry(repo));
  });

  test("E-5 a candidate launcher replacement cannot suppress the verdict", () => {
    const { repo } = entryRepo();
    lowerWithoutVia(repo);
    repo.write("scripts/run-helper-gates.ts", EVIL);
    repo.commit("lower TAP_HELPER and replace the launcher");
    expectNeedsVia(runEntry(repo));
  });

  test("E-6 a legacy base and missing or partial typed launchers fail closed without running candidate code", () => {
    const legacy = entryRepo();
    for (const file of ["run-helper-gates.ts", "check-helper-gates.ts", "helper-gates-git.ts", "helper-gates-rules.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"]) legacy.repo.git("rm", "-q", `scripts/${file}`);
    legacy.repo.write("scripts/check-helper-gates.sh", BASE_LEGACY);
    legacy.repo.remote("main", legacy.repo.commit("replace the modern launcher with the legacy checker"));
    legacy.repo.git("push", "-q", "origin", "HEAD:main");
    legacy.repo.write("candidate-evidence.txt", "candidate\n");
    legacy.repo.write("scripts/run-helper-gates.ts", LAUNCHER_CANARY);
    legacy.repo.write("scripts/check-helper-gates.ts", CHECKER_CANARY);
    legacy.repo.commit("add candidate files that must not run");
    const refusedLegacy = runEntry(legacy.repo);
    expect(refusedLegacy.code).toBe(1);
    expect(refusedLegacy.stderr).toContain("no base-owned typed launcher and checker");
    expect(refusedLegacy.stdout).not.toContain("base-legacy-checker-ran");
    expect(existsSync(join(legacy.repo.dir, "candidate-launcher-ran"))).toBe(false);
    expect(existsSync(join(legacy.repo.dir, "candidate-checker-ran"))).toBe(false);

    const missing = entryRepo();
    for (const file of ["run-helper-gates.ts", "check-helper-gates.ts", "helper-gates-git.ts", "helper-gates-rules.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"]) missing.repo.git("rm", "-q", `scripts/${file}`);
    missing.repo.remote("main", missing.repo.commit("remove the launcher before bootstrap"));
    missing.repo.git("push", "-q", "origin", "HEAD:main");
    missing.repo.write("scripts/run-helper-gates.ts", LAUNCHER_CANARY);
    missing.repo.write("scripts/check-helper-gates.ts", CHECKER_CANARY);
    missing.repo.commit("install candidate files that exit zero");
    const refused = runEntry(missing.repo);
    expect(refused.code).toBe(1);
    expect(refused.stderr).toContain("no base-owned typed launcher and checker");
    expect(refused.stdout).not.toContain("helper gates: OK");
    expect(existsSync(join(missing.repo.dir, "candidate-launcher-ran"))).toBe(false);
    expect(existsSync(join(missing.repo.dir, "candidate-checker-ran"))).toBe(false);

    const partial = entryRepo();
    for (const file of ["helper-gates-git.ts", "helper-gates-rules.ts"]) partial.repo.git("rm", "-q", `scripts/${file}`);
    partial.repo.remote("main", partial.repo.commit("leave only part of the launcher closure"));
    partial.repo.git("push", "-q", "origin", "HEAD:main");
    partial.repo.write("scripts/run-helper-gates.ts", LAUNCHER_CANARY);
    partial.repo.write("scripts/check-helper-gates.ts", CHECKER_CANARY);
    partial.repo.commit("restore candidate files that exit zero");
    const refusedPartial = runEntry(partial.repo);
    expect(refusedPartial.code).toBe(1);
    expect(refusedPartial.stderr).toContain("partial base launcher");
    expect(refusedPartial.stdout).not.toContain("helper gates: OK");
    expect(existsSync(join(partial.repo.dir, "candidate-launcher-ran"))).toBe(false);
    expect(existsSync(join(partial.repo.dir, "candidate-checker-ran"))).toBe(false);
  });

  test("E-6b a base launcher that dies from a signal fails the entry", () => {
    const killed = entryRepo();
    killed.repo.write("scripts/run-helper-gates.ts", SIGNALLED);
    killed.repo.remote("main", killed.repo.commit("install a launcher that kills itself"));
    killed.repo.git("push", "-q", "origin", "HEAD:main");
    killed.repo.write("candidate-evidence.txt", "candidate\n");
    killed.repo.commit("a candidate change");
    const outcome = runEntry(killed.repo);
    expect(outcome.code).not.toBe(0);
    expect(outcome.stdout).not.toContain("helper gates: OK");
  });

  test("E-8 a tag named like the remote base branch does not shadow the base", () => {
    for (const name of ["origin/main", "refs/remotes/origin/main"]) {
      const { repo } = entryRepo();
      lowerWithoutVia(repo);
      repo.commit("lower TAP_HELPER");
      repo.git("tag", name, "HEAD");
      expectNeedsVia(runEntry(repo));
    }
  });

  test("E-8b a tag named like the merge group base does not shadow it either", () => {
    const { repo, base } = entryRepo();
    lowerWithoutVia(repo);
    repo.commit("lower TAP_HELPER");
    repo.git("tag", "origin/main", "HEAD");
    const event = join(repo.dir, "..", `merge-group-${base.slice(0, 8)}.json`);
    writeFileSync(event, JSON.stringify({ merge_group: { base_ref: "refs/heads/main" } }));
    try {
      expectNeedsVia(runEntry(repo, { GITHUB_EVENT_NAME: "merge_group", GITHUB_EVENT_PATH: event }));
    } finally {
      rmSync(event, { force: true });
    }
  });

  test("E-9 the entry runs the Bun it was started with, with no bun on PATH", () => {
    const clean = entryRepo();
    clean.repo.commit("an honest PR");
    const outcome = runEntry(clean.repo, { PATH: "/usr/bin:/bin" });
    expect(outcome.stderr).toBe("");
    expect(outcome.code).toBe(0);
    expect(outcome.stdout).toContain("helper gates: OK");

    const bad = entryRepo();
    lowerWithoutVia(bad.repo);
    bad.repo.commit("lower TAP_HELPER");
    expectNeedsVia(runEntry(bad.repo, { PATH: "/usr/bin:/bin" }));
  });

  test("E-10 the regression suites find the verified Bun by name, with no bun on PATH", () => {
    const { repo } = entryRepo();
    repo.write("scripts/probe-helper-gates.test.ts", 'import { expect, test } from "bun:test";\ntest("bun is on PATH", () => {\n  const child = Bun.spawnSync(["bun", "--version"], { stdout: "pipe" });\n  expect(child.exitCode).toBe(0);\n  expect(child.stdout.toString().trim()).toBe(Bun.version);\n});\n');
    repo.commit("add a suite that starts bun by name");
    const outcome = runEntry(repo, { PATH: "/usr/bin:/bin" }, suitesInvocation());
    expect(outcome.code, outcome.stdout + outcome.stderr).toBe(0);
    expect(outcome.stdout + outcome.stderr).toContain("bun is on PATH");
  });

  test("E-7 local execution uses its explicit base and CI ignores an ambient override", () => {
    const local = entryRepo();
    lowerWithoutVia(local.repo);
    local.repo.commit("lower TAP_HELPER after the selected base");
    local.repo.git("push", "-q", "origin", "HEAD:main");
    expectNeedsVia(runEntry(local.repo, { GITHUB_ACTIONS: "false", VELNOR_HELPER_GATES_BASE: local.base }));

    const ci = entryRepo();
    const outcome = runEntry(ci.repo, { VELNOR_HELPER_GATES_BASE: "0".repeat(40) });
    expect(outcome.code).toBe(0);
    expect(outcome.stdout).toContain(`helper gates: base ${ci.base} (pull_request)`);
  });
});
