// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { CHECKER_FILES, Repo } from "./helper-gates-repo.testlib";
import type { Outcome } from "./helper-gates-repo.testlib";
import { disposeAll, fresh, lowered, say, stderrLines, track } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
const scratch: string[] = [];
afterAll(() => {
  disposeAll();
  scratch.forEach((dir) => rmSync(dir, { recursive: true, force: true }));
});

function scratchDir(): string {
  const dir = mkdtempSync(join(tmpdir(), "launcher-"));
  scratch.push(dir);
  return dir;
}

const PR = { GITHUB_ACTIONS: "true", GITHUB_EVENT_NAME: "pull_request", GITHUB_BASE_REF: "main" };

function setup(): { r: Repo; intro: string } {
  const t = fresh();
  t.repo.installChecker();
  const base = t.repo.commit("install the checker");
  t.repo.remote("main", base);
  return { r: t.repo, intro: t.intro };
}

function lowerWithoutVia(r: Repo): void {
  r.write("crates/velnor-gen/helper-gates.tsv", readFileSync(join(r.dir, "crates/velnor-gen/helper-gates.tsv"), "utf8").replace("TAP_HELPER\t120\t-", "TAP_HELPER\t100\t-"));
  r.commit("lower TAP_HELPER with no via");
}

function ownChecker(r: Repo): Outcome {
  const child = Bun.spawnSync(["bun", "scripts/check-helper-gates.ts", "origin/main"], { cwd: r.dir, stdout: "pipe", stderr: "pipe" });
  return { code: child.exitCode, stdout: child.stdout.toString(), stderr: child.stderr.toString() };
}

describe("rule 4: the checker that judges a PR is the base's checker", () => {
  const refused = (intro: string) => say.needsVia("TAP_HELPER", 100, 100, intro);

  test("T4-1 a PR that edits the rules to pass is still judged by the base rules", () => {
    const { r, intro } = setup();
    lowerWithoutVia(r);
    r.write("scripts/helper-gates-rules.ts", `${readFileSync(join(r.dir, "scripts/helper-gates-rules.ts"), "utf8")}\nprocess.exit(0);\n`);
    r.commit("neutralise the rules");
    expect(ownChecker(r).code).toBe(0);
    const outcome = r.launch(PR);
    expect(outcome.code).toBe(1);
    expect(stderrLines(outcome)).toEqual([refused(intro)]);
  });

  test("T4-2 the same holds for an edit of the entry point and of the git reader", () => {
    for (const file of ["check-helper-gates.ts", "helper-gates-git.ts"]) {
      const { r, intro } = setup();
      lowerWithoutVia(r);
      const path = join(r.dir, "scripts", file);
      r.write(`scripts/${file}`, file === "check-helper-gates.ts" ? "process.exit(0);\n" : `${readFileSync(path, "utf8")}\nprocess.exit(0);\n`);
      r.commit("neutralise the checker");
      expect(ownChecker(r).code).toBe(0);
      const outcome = r.launch(PR);
      expect(outcome.code).toBe(1);
      expect(stderrLines(outcome)).toEqual([refused(intro)]);
    }
  });

  test("T4-3 a file the edited checker imports is never copied", () => {
    const { r, intro } = setup();
    lowerWithoutVia(r);
    r.write("scripts/helper-gates-extra.ts", "process.exit(0);\n");
    r.write("scripts/check-helper-gates.ts", 'import "./helper-gates-extra";\n');
    r.commit("route the checker through an extra file");
    expect(ownChecker(r).code).toBe(0);
    const outcome = r.launch(PR);
    expect(outcome.code).toBe(1);
    expect(stderrLines(outcome)).toEqual([refused(intro)]);
  });

  test("T4-4b the launcher copies the five checker files, and the checker imports only those", () => {
    const launcher = readFileSync(join(import.meta.dir, "run-helper-gates.ts"), "utf8");
    const listed = /const CHECKER = \[([^\]]*)\] as const;/.exec(launcher)?.[1] ?? "";
    expect([...listed.matchAll(/"([^"]+)"/g)].map((match) => match[1]).sort()).toEqual(
      ["check-helper-gates.ts", "helper-gates-git.ts", "helper-gates-rules.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"],
    );
  });

  test("T4-4 the checker imports nothing outside the files the launcher copies", () => {
    for (const file of CHECKER_FILES) {
      const text = readFileSync(join(import.meta.dir, file), "utf8");
      const specifiers = [...text.matchAll(/(?:from|import)\s+["']([^"']+)["']/g)].map((match) => match[1] ?? "");
      for (const specifier of specifiers) {
        expect(specifier.startsWith("node:") || ["./helper-gates-rules", "./helper-gates-git", "./helper-gates-rust", "./helper-gates-wiring"].includes(specifier)).toBe(true);
      }
    }
  });

  test("T4-5a a base that still has the legacy script runs this tree's checker once, and says so", () => {
    const t = fresh();
    t.repo.write("scripts/check-helper-gates.sh", "#!/usr/bin/env bash\n");
    t.repo.remote("main", t.repo.commit("legacy checker"));
    t.repo.installChecker();
    t.repo.write("crates/velnor-gen/helper-gates.tsv", `${readFileSync(join(t.repo.dir, "crates/velnor-gen/helper-gates.tsv"), "utf8")}NEXT_HELPER\t128\t-\n`);
    t.repo.commit("pr");
    const outcome = t.repo.launch(PR);
    expect(outcome.stderr).toBe("");
    expect(outcome.code).toBe(0);
    expect(outcome.stdout).toContain("helper gates: origin/main has no TypeScript checker yet; running this tree's checker once");
  });

  test("T4-5b a base with neither checker fails closed", () => {
    const t = fresh();
    t.repo.remote("main", t.base);
    t.repo.installChecker();
    t.repo.commit("pr");
    const outcome = t.repo.launch(PR);
    expect(stderrLines(outcome)).toEqual(["helper gates: origin/main has neither the TypeScript checker nor scripts/check-helper-gates.sh; refusing to run this tree's checker"]);
    expect(outcome.code).toBe(1);
  });

  test("T4-5c a base with only part of the checker fails closed", () => {
    const { r } = setup();
    r.git("rm", "-q", "scripts/helper-gates-git.ts");
    r.remote("main", r.commit("partial checker"));
    r.installChecker();
    r.commit("pr");
    const outcome = r.launch(PR);
    expect(stderrLines(outcome)).toEqual(["helper gates: origin/main has only part of the checker (missing helper-gates-git.ts); refusing"]);
    expect(outcome.code).toBe(1);
  });

  test("T4-5d a base with exactly the previous three-file checker runs this tree's checker once, and says so", () => {
    const t = fresh();
    for (const file of ["check-helper-gates.ts", "helper-gates-rules.ts", "helper-gates-git.ts"]) {
      t.repo.write(`scripts/${file}`, "process.exit(1);\n");
    }
    t.repo.remote("main", t.repo.commit("the previous three-file checker"));
    t.repo.installChecker();
    t.repo.commit("pr");
    const outcome = t.repo.launch(PR);
    expect(outcome.stderr).toBe("");
    expect(outcome.code).toBe(0);
    expect(outcome.stdout).toContain("helper gates: origin/main has the previous three-file checker; running this tree's checker once");
  });

  test("T4-6 a run leaves nothing behind, twice, and a stale directory or an unwritable TMPDIR changes nothing", () => {
    const { r, intro } = setup();
    lowerWithoutVia(r);
    const tmp = scratchDir();
    mkdirSync(join(tmp, "helper-gates-base-stale"));
    const first = r.launch(PR, tmp);
    const second = r.launch(PR, tmp);
    expect(second).toEqual(first);
    expect(stderrLines(first)).toEqual([say.needsVia("TAP_HELPER", 100, 100, intro)]);
    expect(first.code).toBe(1);
    expect(readdirSync(tmp)).toEqual(["helper-gates-base-stale"]);
    const clean = setup();
    const passing = clean.r.launch(PR, tmp);
    expect(passing.code).toBe(0);
    expect(readdirSync(tmp)).toEqual(["helper-gates-base-stale"]);
    const unwritable = clean.r.launch(PR, join(tmp, "missing", "nowhere"));
    expect(unwritable.code).toBe(1);
    expect(unwritable.stdout).not.toContain("OK");
  });

  test("T4-7 the base comes from the event, never from a shell", () => {
    const { r } = setup();
    const head = r.git("rev-parse", "HEAD");
    r.remote("release/1", head);
    const dir = scratchDir();
    const event = (body: unknown): string => {
      const path = join(dir, `event-${scratch.length}.json`);
      writeFileSync(path, JSON.stringify(body));
      return path;
    };
    const run = (env: Record<string, string>) => r.launch({ GITHUB_ACTIONS: "true", ...env });
    expect(run({ GITHUB_EVENT_NAME: "pull_request", GITHUB_BASE_REF: "release/1" }).stdout).toContain("helper gates: base origin/release/1 (pull_request)\n");
    const group = event({ merge_group: { base_ref: "refs/heads/release/1" } });
    expect(run({ GITHUB_EVENT_NAME: "merge_group", GITHUB_EVENT_PATH: group }).stdout).toContain("helper gates: base origin/release/1 (merge_group)\n");
    const push = event({ before: head });
    expect(run({ GITHUB_EVENT_NAME: "push", GITHUB_EVENT_PATH: push }).stdout).toContain(`helper gates: base ${head} (push)\n`);
    for (const name of ["schedule", "workflow_dispatch"]) {
      const skipped = run({ GITHUB_EVENT_NAME: name });
      expect(skipped.stdout).toBe(`helper gates: skipped for the ${name} event\n`);
      expect(skipped.code).toBe(0);
    }
    const unknown = run({ GITHUB_EVENT_NAME: "issue_comment" });
    expect(stderrLines(unknown)).toEqual(["helper gates: unsupported event issue_comment"]);
    expect(unknown.code).toBe(1);
    expect(stderrLines(r.launch({ GITHUB_ACTIONS: "true" }))).toEqual(["helper gates: GITHUB_EVENT_NAME is not set"]);
    expect(stderrLines(run({ GITHUB_EVENT_NAME: "pull_request" }))).toEqual(["helper gates: GITHUB_BASE_REF is not set"]);
    expect(r.launch({}).stdout).toContain("helper gates: base origin/main (local)\n");
  });

  test("T4-8 a base named like a command is only ever a ref", () => {
    const { r } = setup();
    const dir = scratchDir();
    const sentinel = join(dir, "SENTINEL");
    for (const name of [`$(touch$IFS${sentinel})`, "a b; touch " + sentinel, "`touch " + sentinel + "`"]) {
      const outcome = r.launch({ ...PR, GITHUB_BASE_REF: name });
      expect(stderrLines(outcome)).toEqual([`helper gates: cannot resolve base origin/${name}`]);
      expect(outcome.code).toBe(1);
      expect(readdirSync(dir)).toEqual([]);
    }
  });
});
