// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Repo } from "./helper-gates-repo.testlib";
import type { Outcome } from "./helper-gates-repo.testlib";
import { fresh } from "./helper-gates-harness.testlib";

const ROOT = join(import.meta.dir, "..");

export const PR_ENV = { GITHUB_ACTIONS: "true", GITHUB_EVENT_NAME: "pull_request", GITHUB_BASE_REF: "main" };
export const TRIVIAL_SUITE = 'import { expect, test } from "bun:test";\ntest("ok", () => expect(1).toBe(1));\n';

type Step = { name?: string; run?: string; env?: Record<string, string> };
type Job = { steps: Step[] };

function helperGatesStep(pick: (step: Step & { name?: string }) => boolean): { run: string; env: Record<string, string> } {
  const workflow = Bun.YAML.parse(readFileSync(join(ROOT, ".github/workflows/ci.yml"), "utf8")) as { jobs: Record<string, Job> };
  const step = (workflow.jobs["lint-helper-gates"]?.steps ?? []).find(pick);
  if (step?.run === undefined) throw new Error("the Helper gates job has no such run step");
  return { run: step.run, env: step.env ?? {} };
}

export function ciInvocation(): { run: string; env: Record<string, string> } {
  return helperGatesStep((candidate) => candidate.env?.VELNOR_HELPER_GATES_CI !== undefined);
}

export function suitesInvocation(): { run: string; env: Record<string, string> } {
  return helperGatesStep((candidate) => candidate.name === "Run the helper-gate regression suites");
}

export type EntryRepo = { readonly repo: Repo; readonly base: string };

export function entryRepo(): EntryRepo {
  const t = fresh();
  t.repo.installProduction();
  t.repo.write("scripts/base-helper-gates.test.ts", TRIVIAL_SUITE);
  const base = t.repo.commit("install the entry");
  t.repo.withOrigin(base);
  return { repo: t.repo, base };
}

export function lowerWithoutVia(repo: Repo): void {
  const path = join(repo.dir, "crates/velnor-gen/helper-gates.tsv");
  repo.write("crates/velnor-gen/helper-gates.tsv", readFileSync(path, "utf8").replace("TAP_HELPER\t120\t-", "TAP_HELPER\t100\t-"));
}

export function plantForgedMirror(repo: Repo, base: string): void {
  repo.git("clone", "-q", "--bare", repo.dir, join(repo.dir, "forged.git"));
  repo.git("--git-dir=forged.git", "update-ref", "refs/remotes/origin/main", base);
}

export const ENV_FILES: ReadonlyArray<readonly [name: string, nodeEnv: string | null]> = [
  [".env", null],
  [".env.local", null],
  [".env.development", "development"],
  [".env.development.local", "development"],
  [".env.production", "production"],
  [".env.production.local", "production"],
  [".env.test", "test"],
  [".env.test.local", "test"],
];

export function runEntry(repo: Repo, extra: Record<string, string> = {}, invocation = ciInvocation()): Outcome {
  const runnerTemp = mkdtempSync(join(tmpdir(), "helper-gates-runner-temp-"));
  mkdirSync(join(runnerTemp, "helper-gates-bun"));
  symlinkSync(process.execPath, join(runnerTemp, "helper-gates-bun", "bun"));
  const env = { PATH: process.env.PATH ?? "", HOME: process.env.HOME ?? "", RUNNER_TEMP: runnerTemp, ...PR_ENV, ...extra, ...invocation.env };
  const child = Bun.spawnSync(["bash", "-c", invocation.run], { cwd: repo.dir, env, stdout: "pipe", stderr: "pipe" });
  rmSync(runnerTemp, { recursive: true, force: true });
  return { code: child.exitCode, stdout: child.stdout.toString(), stderr: child.stderr.toString() };
}

export function expectNeedsVia(outcome: Outcome): void {
  expect(outcome.code).toBe(1);
  expect(outcome.stderr).toContain("TAP_HELPER");
  expect(outcome.stderr).toContain("needs via");
}

export function scratchDir(prefix: string): { path: string; remove: () => void } {
  const path = mkdtempSync(join(tmpdir(), prefix));
  return { path, remove: () => rmSync(path, { recursive: true, force: true }) };
}
