// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Repo } from "./helper-gates-repo.testlib";
import { disposeAll, fresh } from "./helper-gates-harness.testlib";
import { ENV_FILES, PR_ENV, expectNeedsVia, lowerWithoutVia, plantForgedMirror } from "./helper-gates-entry.testlib";

setDefaultTimeout(120_000);
const scratch: string[] = [];
afterAll(() => {
  disposeAll();
  scratch.forEach((dir) => rmSync(dir, { recursive: true, force: true }));
});

const PROBE = `import { readdirSync } from "node:fs";
console.log("PROBE " + JSON.stringify({ cwd: process.cwd(), cwdEntries: readdirSync("."), here: readdirSync(import.meta.dir), keys: Object.keys(process.env).sort(), path: process.env.PATH, home: process.env.HOME, argv: process.argv.slice(2) }));
`;

function realChecker(): { r: Repo; base: string } {
  const t = fresh();
  t.repo.installChecker();
  const base = t.repo.commit("install the checker");
  t.repo.remote("main", base);
  return { r: t.repo, base };
}

function probe(): Repo {
  const t = fresh();
  for (const file of ["check-helper-gates.ts", "helper-gates-rules.ts", "helper-gates-git.ts"]) t.repo.write(`scripts/${file}`, file === "check-helper-gates.ts" ? PROBE : "export {};\n");
  t.repo.remote("main", t.repo.commit("install the probe"));
  t.repo.commit("pr");
  return t.repo;
}

function probed(r: Repo, env: Record<string, string>, tmp?: string): { cwd: string; cwdEntries: string[]; here: string[]; keys: string[]; path: string; home: string; argv: string[] } {
  const outcome = r.launch({ ...PR_ENV, ...env }, tmp);
  const line = outcome.stdout.split("\n").find((candidate) => candidate.startsWith("PROBE "));
  if (line === undefined) throw new Error(`the probe did not run: ${outcome.stderr}`);
  return JSON.parse(line.slice("PROBE ".length));
}

describe("decision 1: the base checker runs isolated from everything the PR controls", () => {
  test("I-1 a forged git directory in any env file Bun reads cannot redirect the checker", () => {
    for (const [name, nodeEnv] of [...ENV_FILES, ["(none)", null] as const]) {
      const { r, base } = realChecker();
      plantForgedMirror(r, base);
      lowerWithoutVia(r);
      if (name !== "(none)") r.write(name, "GIT_DIR=forged.git\n");
      r.commit("lower TAP_HELPER and forge the git directory");
      const outcome = r.launch(nodeEnv === null ? PR_ENV : { ...PR_ENV, NODE_ENV: nodeEnv });
      expectNeedsVia(outcome);
    }
  });

  test("I-2 git state in the launching environment cannot redirect any launcher git call", () => {
    const emptyObjects = mkdtempSync(join(tmpdir(), "empty-objects-"));
    scratch.push(emptyObjects);
    const cases: Array<(r: Repo) => Record<string, string>> = [
      (r) => ({ GIT_DIR: join(r.dir, "forged.git") }),
      () => ({ GIT_NAMESPACE: "forged" }),
      () => ({ GIT_OBJECT_DIRECTORY: emptyObjects }),
    ];
    for (const make of cases) {
      const { r, base } = realChecker();
      plantForgedMirror(r, base);
      lowerWithoutVia(r);
      r.commit("lower TAP_HELPER");
      expectNeedsVia(r.launch({ ...PR_ENV, ...make(r) }));
    }
  });

  test("I-3 the checker starts in an empty directory, wherever TMPDIR points", () => {
    const r = probe();
    const inside = join(r.dir, "tmp");
    mkdirSync(inside);
    for (const tmp of [undefined, inside]) {
      const seen = probed(r, {}, tmp);
      expect(seen.cwdEntries).toEqual([]);
      expect(seen.cwd).not.toBe(r.dir);
      expect(seen.here.length).toBeGreaterThan(0);
    }
  });

  test("I-4 the checker's environment is exactly PATH, HOME and TMPDIR", () => {
    const r = probe();
    const tmp = mkdtempSync(join(tmpdir(), "launch-tmp-"));
    scratch.push(tmp);
    const hostile = { GIT_DIR: join(r.dir, ".git"), GIT_WORK_TREE: r.dir, GITHUB_TOKEN: "t", BUN_OPTIONS: "--smol", NODE_OPTIONS: "--x", LD_PRELOAD: "x", NODE_ENV: "production" };
    const seen = probed(r, hostile, tmp);
    expect(seen.keys).toEqual(["HOME", "PATH", "TMPDIR"]);
    expect(seen.path).toBe(process.env.PATH ?? "");
    expect(seen.home).toBe(process.env.HOME ?? "");
  });

  test("I-5 the checker reads the repository it is given, from an empty directory", () => {
    const { r } = realChecker();
    const emptyDir = mkdtempSync(join(tmpdir(), "empty-cwd-"));
    scratch.push(emptyDir);
    const run = (gitDir: string) => {
      const child = Bun.spawnSync(["bun", "--no-env-file", "--config=/dev/null", join(r.dir, "scripts/check-helper-gates.ts"), "origin/main", "--git-dir", gitDir], { cwd: emptyDir, stdout: "pipe", stderr: "pipe" });
      return { code: child.exitCode, stdout: child.stdout.toString(), stderr: child.stderr.toString() };
    };
    const passing = run(join(r.dir, ".git"));
    expect(passing.stderr).toBe("");
    expect(passing.code).toBe(0);
    expect(passing.stdout).toContain("helper gates: OK");
    lowerWithoutVia(r);
    r.commit("lower TAP_HELPER");
    expectNeedsVia(run(join(r.dir, ".git")));
    const missing = run(join(emptyDir, "not-a-repository"));
    expect(missing.code).toBe(1);
    expect(missing.stdout).not.toContain("OK");
  });
});
