// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const CHECKER = ["check-helper-gates.ts", "helper-gates-rules.ts", "helper-gates-git.ts"] as const;
const LEGACY = "scripts/check-helper-gates.sh";
const SKIPPED = new Set(["schedule", "workflow_dispatch"]);

type Env = Readonly<Record<string, string | undefined>>;
type Base = { readonly ref: string; readonly event: string } | { readonly skip: string };

class Refusal extends Error {}

function git(args: readonly string[]): { code: number; out: string } {
  const child = Bun.spawnSync(["git", ...args], { stdout: "pipe", stderr: "pipe" });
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

function exists(ref: string, path: string): boolean {
  return git(["cat-file", "-e", `${ref}:${path}`]).code === 0;
}

function runChecker(command: readonly string[], ref: string): number {
  const child = Bun.spawnSync([...command, ref], { stdout: "inherit", stderr: "inherit" });
  return child.exitCode;
}

export function launch(env: Env): number {
  const base = resolveBase(env);
  if ("skip" in base) {
    console.log(`helper gates: ${base.skip}`);
    return 0;
  }
  const { ref, event } = base;
  if (git(["rev-parse", "--verify", "-q", `${ref}^{commit}`]).code !== 0) throw new Refusal(`cannot resolve base ${ref}`);
  console.log(`helper gates: base ${ref} (${event})`);
  const present = CHECKER.filter((file) => exists(ref, `scripts/${file}`));
  if (present.length === 0) {
    if (!exists(ref, LEGACY)) {
      throw new Refusal(`${ref} has neither the TypeScript checker nor ${LEGACY}; refusing to run this tree's checker`);
    }
    console.log(`helper gates: ${ref} has no TypeScript checker yet; running this tree's checker once`);
    return runChecker(["bun", "scripts/check-helper-gates.ts"], ref);
  }
  const missing = CHECKER.find((file) => !present.includes(file));
  if (missing !== undefined) throw new Refusal(`${ref} has only part of the checker (missing ${missing}); refusing`);
  const dir = mkdtempSync(join(tmpdir(), "helper-gates-base-"));
  try {
    for (const file of CHECKER) {
      const shown = git(["show", `${ref}:scripts/${file}`]);
      if (shown.code !== 0) throw new Refusal(`cannot read scripts/${file} from ${ref}`);
      writeFileSync(join(dir, file), shown.out);
    }
    return runChecker(["bun", join(dir, "check-helper-gates.ts")], ref);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  try {
    process.exit(launch(process.env));
  } catch (error) {
    console.error(`helper gates: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }
}
