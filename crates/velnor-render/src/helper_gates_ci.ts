// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join } from "node:path";
const BUN_FLAGS = ["--no-env-file", "--config=/dev/null"] as const;
const LAUNCHER = ["run-helper-gates.ts", "check-helper-gates.ts", "helper-gates-git.ts", "helper-gates-rules.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"] as const;
const SKIPPED = new Set(["schedule", "workflow_dispatch"]);
type Env = Readonly<Record<string, string | undefined>>;
type Base = { readonly ref: string; readonly event: string } | { readonly skip: string };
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
function resolveBase(env: Env): Base {
  if (env.GITHUB_ACTIONS !== "true") return { ref: env.VELNOR_HELPER_GATES_BASE || "refs/remotes/origin/main", event: "local" };
  const event = required(env, "GITHUB_EVENT_NAME");
  if (SKIPPED.has(event)) return { skip: `skipped for the ${event} event` };
  if (event === "pull_request") return { ref: `refs/remotes/origin/${required(env, "GITHUB_BASE_REF")}`, event };
  if (event === "merge_group") {
    const ref = (eventBody(env).merge_group as { base_ref?: unknown } | undefined)?.base_ref;
    if (typeof ref !== "string" || !ref.startsWith("refs/heads/")) throw new Refusal("the merge group event has no base_ref");
    return { ref: `refs/remotes/origin/${ref.slice("refs/heads/".length)}`, event };
  }
  if (event === "push") {
    const before = eventBody(env).before;
    if (typeof before !== "string" || !/^[0-9a-f]{40}$/.test(before)) throw new Refusal("the push event has no before commit");
    if (/^0+$/.test(before)) return { skip: "skipped for a push that creates a branch" };
    return { ref: before, event };
  }
  throw new Refusal(`unsupported event ${event}`);
}
function exists(gitDir: string, rev: string, path: string): boolean {
  return git(gitDir, ["cat-file", "-e", `${rev}:${path}`]).code === 0;
}
function candidateGitDir(): string {
  const child = Bun.spawnSync(["git", "rev-parse", "--absolute-git-dir"], { cwd: process.cwd(), env: cleanEnv(process.env), stdout: "pipe", stderr: "pipe" });
  if (child.exitCode !== 0) throw new Refusal("the candidate repository is not a git checkout");
  return child.stdout.toString().trim();
}
function fetchHistory(gitDir: string): void {
  const refs = "+refs/heads/*:refs/remotes/origin/*";
  const unshallow = git(gitDir, ["fetch", "--force", "--tags", "--quiet", "--unshallow", "origin", refs]);
  if (unshallow.code === 0) return;
  const fetched = git(gitDir, ["fetch", "--force", "--tags", "--quiet", "origin", refs]);
  if (fetched.code !== 0) throw new Refusal("cannot fetch the candidate repository history and tags");
}
function launcherEnv(): Record<string, string> {
  return { PATH: [dirname(process.execPath), process.env.PATH ?? ""].filter((entry) => entry !== "").join(delimiter), HOME: process.env.HOME ?? "", TMPDIR: process.env.TMPDIR ?? tmpdir() };
}
function main(): number {
  const base = resolveBase(process.env);
  if ("skip" in base) {
    console.log(`helper gates: ${base.skip}`);
    return 0;
  }
  const gitDir = candidateGitDir();
  fetchHistory(gitDir);
  const resolved = git(gitDir, ["rev-parse", "--verify", "-q", `${base.ref}^{commit}`]);
  if (resolved.code !== 0) throw new Refusal(`cannot resolve base ${base.ref}`);
  const commit = resolved.out.trim();
  const present = LAUNCHER.filter((file) => exists(gitDir, commit, `scripts/${file}`));
  if (present.length === 0) {
    throw new Refusal(`${commit} has no base-owned typed launcher and checker; refusing legacy bootstrap`);
  }
  if (present.length !== 0 && present.length !== LAUNCHER.length) {
    const missing = LAUNCHER.find((file) => !present.includes(file));
    throw new Refusal(`${commit} has a partial base launcher (missing ${missing}); refusing`);
  }
  const root = mkdtempSync(join(tmpdir(), "helper-gates-entry-"));
  try {
    const launcher = join(root, "launcher");
    const empty = join(root, "empty");
    mkdirSync(launcher);
    mkdirSync(empty);
    for (const file of LAUNCHER) {
      const shown = git(gitDir, ["show", `${commit}:scripts/${file}`]);
      if (shown.code !== 0) throw new Refusal(`cannot read scripts/${file} from ${commit}`);
      writeFileSync(join(launcher, file), shown.out);
    }
    const child = Bun.spawnSync([process.execPath, ...BUN_FLAGS, join(launcher, "run-helper-gates.ts"), "--git-dir", gitDir, "--base", commit, "--event", base.event], {
      cwd: empty,
      env: launcherEnv(),
      stdout: "inherit",
      stderr: "inherit",
    });
    return child.exitCode ?? 1;
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}
try {
  process.exit(main());
} catch (error) {
  console.error(`helper gates: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
}
