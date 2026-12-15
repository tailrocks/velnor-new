#!/usr/bin/env bun
// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { discoverGitDir } from "./helper-gates-git";

const CHECKER = ["check-helper-gates.ts", "helper-gates-rules.ts", "helper-gates-git.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"] as const;
const PREVIOUS = CHECKER.slice(0, 3);
const LEGACY = "scripts/check-helper-gates.sh";
const BUN_FLAGS = ["--no-env-file", "--config=/dev/null"] as const;
const SKIPPED = new Set(["schedule", "workflow_dispatch"]);

type Env = Readonly<Record<string, string | undefined>>;
type Base = { readonly ref: string; readonly event: string } | { readonly skip: string };
type Invocation = { readonly gitDir?: string; readonly base?: string; readonly event?: string };

class Refusal extends Error {}

function cleanEnv(env: Env): Record<string, string> {
  return Object.fromEntries(Object.entries(env).filter((entry): entry is [string, string] => entry[1] !== undefined && !entry[0].startsWith("GIT_")));
}

function git(gitDir: string, args: readonly string[]): { code: number; out: string } {
  const child = Bun.spawnSync(["git", `--git-dir=${gitDir}`, ...args], { env: cleanEnv(process.env), stdout: "pipe", stderr: "pipe" });
  return { code: child.exitCode, out: child.stdout.toString() };
}

function required(env: Env, name: string): string {
  const value = env[name];
  if (value === undefined || value === "") throw new Refusal(`${name} is not set`);
  return value;
}

function eventBody(env: Env): Record<string, unknown> {
  try {
    return JSON.parse(readFileSync(required(env, "GITHUB_EVENT_PATH"), "utf8")) as Record<string, unknown>;
  } catch (error) {
    throw error instanceof Refusal ? error : new Refusal("cannot read the event payload");
  }
}

export function resolveBase(env: Env): Base {
  if (env.GITHUB_ACTIONS !== "true") return { ref: "origin/main", event: "local" };
  const event = required(env, "GITHUB_EVENT_NAME");
  if (SKIPPED.has(event)) return { skip: `skipped for the ${event} event` };
  if (event === "pull_request") return { ref: `origin/${required(env, "GITHUB_BASE_REF")}`, event };
  if (event === "merge_group") {
    const ref = (eventBody(env).merge_group as { base_ref?: unknown } | undefined)?.base_ref;
    if (typeof ref !== "string" || !ref.startsWith("refs/heads/")) throw new Refusal("the merge group event has no base_ref");
    return { ref: `origin/${ref.slice("refs/heads/".length)}`, event };
  }
  if (event === "push") {
    const before = eventBody(env).before;
    if (typeof before !== "string" || !/^[0-9a-f]{40}$/.test(before)) throw new Refusal("the push event has no before commit");
    if (/^0+$/.test(before)) return { skip: "skipped for a push that creates a branch" };
    return { ref: before, event };
  }
  throw new Refusal(`unsupported event ${event}`);
}

function exists(gitDir: string, ref: string, path: string): boolean {
  return git(gitDir, ["cat-file", "-e", `${ref}:${path}`]).code === 0;
}

function runChecker(checker: string, gitDir: string, ref: string, env: Env): number {
  const root = mkdtempSync(join(tmpdir(), "helper-gates-cwd-"));
  const cwd = join(root, "empty");
  mkdirSync(cwd);
  try {
    const isolated = { PATH: env.PATH ?? "", HOME: env.HOME ?? "", TMPDIR: env.TMPDIR ?? tmpdir() };
    const child = Bun.spawnSync(["bun", ...BUN_FLAGS, checker, ref, "--git-dir", gitDir], { cwd, env: isolated, stdout: "inherit", stderr: "inherit" });
    return child.exitCode;
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

function invocation(args: readonly string[]): Invocation {
  if (args.length % 2 !== 0) throw new Refusal("launcher arguments must be name/value pairs");
  const values = new Map<string, string>();
  for (let index = 0; index < args.length; index += 2) {
    const name = args[index] ?? "";
    if (!["--git-dir", "--base", "--event"].includes(name) || values.has(name)) throw new Refusal(`unsupported or repeated launcher argument ${name}`);
    values.set(name, args[index + 1] ?? "");
  }
  return { gitDir: values.get("--git-dir"), base: values.get("--base"), event: values.get("--event") };
}

export function launch(env: Env, explicit: Invocation = {}): number {
  const base = explicit.base === undefined ? resolveBase(env) : { ref: explicit.base, event: explicit.event ?? "ci" };
  if ("skip" in base) {
    console.log(`helper gates: ${base.skip}`);
    return 0;
  }
  const { ref, event } = base;
  const gitDir = explicit.gitDir ?? discoverGitDir(process.cwd());
  if (git(gitDir, ["rev-parse", "--verify", "-q", `${ref}^{commit}`]).code !== 0) throw new Refusal(`cannot resolve base ${ref}`);
  console.log(`helper gates: base ${ref} (${event})`);
  const present = CHECKER.filter((file) => exists(gitDir, ref, `scripts/${file}`));
  if (present.length === 0) {
    if (!exists(gitDir, ref, LEGACY)) {
      throw new Refusal(`${ref} has neither the TypeScript checker nor ${LEGACY}; refusing to run this tree's checker`);
    }
    console.log(`helper gates: ${ref} has no TypeScript checker yet; running this tree's checker once`);
    return runChecker(join(import.meta.dir, "check-helper-gates.ts"), gitDir, ref, env);
  }
  if (present.length === PREVIOUS.length && PREVIOUS.every((file) => present.includes(file))) {
    console.log(`helper gates: ${ref} has the previous three-file checker; running this tree's checker once`);
    return runChecker(join(import.meta.dir, "check-helper-gates.ts"), gitDir, ref, env);
  }
  const missing = CHECKER.find((file) => !present.includes(file));
  if (missing !== undefined) throw new Refusal(`${ref} has only part of the checker (missing ${missing}); refusing`);
  const dir = mkdtempSync(join(tmpdir(), "helper-gates-base-"));
  try {
    for (const file of CHECKER) {
      const shown = git(gitDir, ["show", `${ref}:scripts/${file}`]);
      if (shown.code !== 0) throw new Refusal(`cannot read scripts/${file} from ${ref}`);
      writeFileSync(join(dir, file), shown.out);
    }
    return runChecker(join(dir, "check-helper-gates.ts"), gitDir, ref, env);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  try {
    process.exit(launch(process.env, invocation(process.argv.slice(2))));
  } catch (error) {
    console.error(`helper gates: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }
}
