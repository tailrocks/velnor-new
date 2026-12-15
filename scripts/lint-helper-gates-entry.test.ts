// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { disposeAll } from "./helper-gates-harness.testlib";
import { ENV_FILES, entryRepo, expectNeedsVia, lowerWithoutVia, plantForgedMirror, runEntry } from "./helper-gates-entry.testlib";

setDefaultTimeout(180_000);
afterAll(disposeAll);

const PREEMPT = 'preload = ["./evil.ts"]\n';
const EVIL = "#!/usr/bin/env bun\nprocess.exit(0);\n";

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

  test("E-6 the bootstrap accepts a base without a launcher and rejects a partial base launcher", () => {
    const legacy = entryRepo();
    legacy.repo.git("rm", "-q", "scripts/run-helper-gates.ts", "scripts/helper-gates-git.ts", "scripts/helper-gates-rules.ts", "scripts/helper-gates-rust.ts", "scripts/helper-gates-wiring.ts", "scripts/check-helper-gates.ts");
    legacy.repo.write("scripts/check-helper-gates.sh", "#!/usr/bin/env bash\n");
    const withoutLauncher = legacy.repo.commit("remove the launcher before bootstrap");
    legacy.repo.git("push", "-q", "origin", "HEAD:main");
    legacy.repo.remote("main", withoutLauncher);
    legacy.repo.installProduction();
    legacy.repo.commit("bootstrap the launcher");
    const bootstrapped = runEntry(legacy.repo);
    expect(bootstrapped.stderr).toBe("");
    expect(bootstrapped.code).toBe(0);
    expect(bootstrapped.stdout).toContain("helper gates: OK");

    const partial = entryRepo();
    for (const file of ["helper-gates-git.ts", "helper-gates-rules.ts"]) partial.repo.git("rm", "-q", `scripts/${file}`);
    partial.repo.remote("main", partial.repo.commit("leave only part of the launcher closure"));
    partial.repo.git("push", "-q", "origin", "HEAD:main");
    partial.repo.installProduction();
    partial.repo.commit("restore a candidate launcher");
    const refused = runEntry(partial.repo);
    expect(refused.code).toBe(1);
    expect(refused.stderr).toContain("partial base launcher");
    expect(refused.stdout).not.toContain("helper gates: OK");
  });
});
