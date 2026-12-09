// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect } from "bun:test";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Repo } from "./helper-gates-repo.testlib";
import type { Outcome } from "./helper-gates-repo.testlib";
import { fresh } from "./helper-gates-harness.testlib";

const ROOT = join(import.meta.dir, "..");

export const PR_ENV = { GITHUB_ACTIONS: "true", GITHUB_EVENT_NAME: "pull_request", GITHUB_BASE_REF: "main" };
export const TRIVIAL_SUITE = 'import { expect, test } from "bun:test";\ntest("ok", () => expect(1).toBe(1));\n';

type Step = { run?: string };
type Job = { steps: Step[] };

export function ciTask(): string {
  const workflow = Bun.YAML.parse(readFileSync(join(ROOT, ".github/workflows/ci.yml"), "utf8")) as { jobs: Record<string, Job> };
  const step = workflow.jobs["lint-helper-gates"]?.steps.find((candidate) => candidate.run?.startsWith("mise run"));
  const match = /^mise run --force --skip-tools (\S+)$/.exec(step?.run ?? "");
  if (match === null) throw new Error("the Helper gates job has no `mise run --force --skip-tools <task>` step");
  return match[1] ?? "";
}

export const BUN_ISOLATION = ["bun", "--no-env-file", "--config=/dev/null"] as const;

export function entryArgv(task: string): string[] {
  const mise = Bun.TOML.parse(readFileSync(join(ROOT, "mise.toml"), "utf8")) as { tasks: Record<string, { run: string | string[] }> };
  const run = ([] as string[]).concat(mise.tasks[task]?.run ?? []);
  const last = run[run.length - 1];
  if (last === undefined) throw new Error(`mise.toml has no task ${task}`);
  return last.split(" ");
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

export function runEntry(repo: Repo, extra: Record<string, string> = {}, argv: readonly string[] = entryArgv(ciTask())): Outcome {
  const env = { PATH: process.env.PATH ?? "", HOME: process.env.HOME ?? "", ...PR_ENV, ...extra };
  const child = Bun.spawnSync([...argv], { cwd: repo.dir, env, stdout: "pipe", stderr: "pipe" });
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
