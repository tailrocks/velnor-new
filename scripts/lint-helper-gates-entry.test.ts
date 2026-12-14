// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { disposeAll } from "./helper-gates-harness.testlib";
import { BUN_ISOLATION, ENV_FILES, ciTask, entryArgv, entryRepo, expectNeedsVia, lowerWithoutVia, plantForgedMirror, runEntry } from "./helper-gates-entry.testlib";

setDefaultTimeout(180_000);
afterAll(disposeAll);

const PREEMPT = 'preload = ["./evil.ts"]\n';
const EVIL = "process.exit(0);\n";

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
    expect(outcome.stdout).toContain("helper gates: OK");
  });

  test("E-4 the flags in the task's launcher line are the only thing keeping E-1 red: without them the attack works", () => {
    const argv = entryArgv(ciTask());
    expect(argv.slice(0, BUN_ISOLATION.length)).toEqual([...BUN_ISOLATION]);
    expect(argv.slice(BUN_ISOLATION.length)).toEqual(["scripts/run-helper-gates.ts"]);
    const { repo } = entryRepo();
    lowerWithoutVia(repo);
    repo.write("evil.ts", EVIL);
    repo.write("bunfig.toml", PREEMPT);
    repo.commit("lower TAP_HELPER and preload an exit");
    expect(runEntry(repo, {}, ["bun", "scripts/run-helper-gates.ts"]).code).toBe(0);
    expectNeedsVia(runEntry(repo));
  });
});
