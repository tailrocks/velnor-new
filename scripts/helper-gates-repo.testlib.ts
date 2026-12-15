// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { newestRenderer } from "./helper-gates-rust";
import { MANIFEST_PATH, REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";

export type Row = readonly [id: string, patch: number, via?: string];
export type Outcome = { readonly code: number; readonly stdout: string; readonly stderr: string };

const SCRIPTS = import.meta.dir;
const ROOT = join(SCRIPTS, "..");
const PINNED = [
  "Cargo.toml",
  "Cargo.lock",
  "crates/velnor-model/Cargo.toml",
  "crates/velnor-model/src/lib.rs",
  "crates/velnor-model/src/helper_gate.rs",
  "crates/velnor-model/src/key_gates/mod.rs",
] as const;
const CHECKER = join(SCRIPTS, "check-helper-gates.ts");
const LAUNCHER = join(SCRIPTS, "run-helper-gates.ts");
export const BUN_FLAGS = ["--no-env-file", "--config=/dev/null"] as const;
export const CHECKER_FILES = ["check-helper-gates.ts", "helper-gates-rules.ts", "helper-gates-git.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"] as const;

export function tsv(rows: readonly Row[]): string {
  return rows.map(([id, patch, via]) => `${id}\t${patch}\t${via ?? "-"}\n`).join("");
}

export class Repo {
  readonly dir: string = mkdtempSync(join(tmpdir(), "helper-gates-"));
  private originRoot: string | null = null;

  constructor() {
    this.git("init", "-q", "-b", "main");
    this.git("config", "user.name", "t");
    this.git("config", "user.email", "t@example.com");
    this.git("config", "core.autocrlf", "false");
    this.git("config", "commit.gpgsign", "false");
    this.git("config", "tag.gpgsign", "false");
  }

  git(...args: string[]): string {
    const child = Bun.spawnSync(["git", ...args], { cwd: this.dir, stdout: "pipe", stderr: "pipe" });
    if (child.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${child.stderr.toString()}`);
    return child.stdout.toString().trim();
  }

  remove(path: string): void {
    rmSync(join(this.dir, path));
  }

  writeRaw(path: string, text: string): void {
    mkdirSync(dirname(join(this.dir, path)), { recursive: true });
    writeFileSync(join(this.dir, path), text);
  }

  write(path: string, text: string): void {
    this.writeRaw(path, text);
    if (path === REGISTRY_PATH) this.gateFiles(text);
  }

  state(manifest: number, rows: readonly Row[] | null): void {
    this.write(MANIFEST_PATH, `[package]\nname = "velnor-ci"\nversion = "0.1.${manifest}"\n`);
    if (rows !== null) {
      this.write(REGISTRY_PATH, tsv(rows));
    }
  }

  gateFiles(registry: string): void {
    for (const path of PINNED) this.writeRaw(path, readFileSync(join(ROOT, path), "utf8"));
    for (const [path, text] of render(registry)) this.writeRaw(path, text);
  }

  commit(message: string): string {
    this.git("add", "-A");
    this.git("commit", "-q", "--allow-empty", "-m", message);
    return this.git("rev-parse", "HEAD");
  }

  release(manifest: number, rows: readonly Row[] | null, tag = `tools-v0.1.${manifest}`): string {
    this.state(manifest, rows);
    const sha = this.commit(`release ${manifest}`);
    this.git("tag", tag);
    return sha;
  }

  check(base: string): Outcome {
    const child = Bun.spawnSync(["bun", CHECKER, base], { cwd: this.dir, stdout: "pipe", stderr: "pipe" });
    return { code: child.exitCode, stdout: child.stdout.toString(), stderr: child.stderr.toString() };
  }

  manifest(text: string): void {
    this.write(MANIFEST_PATH, text);
  }

  tagOnly(tag: string): void {
    this.git("tag", tag);
  }

  installChecker(): void {
    for (const file of CHECKER_FILES) this.write(`scripts/${file}`, readFileSync(join(SCRIPTS, file), "utf8"));
  }

  installProduction(): void {
    for (const file of readdirSync(SCRIPTS)) {
      if (!file.includes("helper-gates") || file.endsWith(".test.ts") || file.endsWith(".testlib.ts") || file.startsWith("extract-")) continue;
      mkdirSync(join(this.dir, "scripts"), { recursive: true });
      copyFileSync(join(SCRIPTS, file), join(this.dir, "scripts", file));
    }
  }

  withOrigin(sha: string): string {
    this.originRoot = mkdtempSync(join(tmpdir(), "helper-gates-origin-"));
    const bare = join(this.originRoot, "origin.git");
    this.git("clone", "-q", "--bare", this.dir, bare);
    this.git("remote", "add", "origin", bare);
    this.git("fetch", "-q", "origin", "+refs/heads/*:refs/remotes/origin/*");
    this.remote("main", sha);
    return bare;
  }

  remote(name: string, sha: string): void {
    this.git("update-ref", `refs/remotes/origin/${name}`, sha);
  }

  merge(side: string, build: () => void): string {
    const trunk = this.git("rev-parse", "--abbrev-ref", "HEAD");
    this.git("checkout", "-q", "-b", side);
    build();
    this.git("checkout", "-q", trunk);
    this.git("merge", "-q", "--no-ff", "-m", `merge ${side}`, side);
    return this.git("rev-parse", "HEAD");
  }

  launch(env: Record<string, string>, tmp?: string): Outcome {
    const clean: Record<string, string> = { PATH: process.env.PATH ?? "", HOME: process.env.HOME ?? "", ...env };
    if (tmp !== undefined) clean.TMPDIR = tmp;
    const child = Bun.spawnSync(["bun", ...BUN_FLAGS, LAUNCHER], { cwd: this.dir, env: clean, stdout: "pipe", stderr: "pipe" });
    return { code: child.exitCode, stdout: child.stdout.toString(), stderr: child.stderr.toString() };
  }

  dispose(): void {
    rmSync(this.dir, { recursive: true, force: true });
    if (this.originRoot !== null) rmSync(this.originRoot, { recursive: true, force: true });
  }
}

function render(registry: string): ReadonlyMap<string, string> {
  try {
    return newestRenderer().render(parseRegistry(registry, "rows"));
  } catch {
    return new Map();
  }
}

export type Timeline = {
  readonly repo: Repo;
  readonly pre: string;
  readonly unrelated: string;
  readonly intro: string;
  readonly moved: string;
  readonly base: string;
  readonly rows: readonly Row[];
};

export const OTHER: Row = ["OTHER_HELPER", 50];
export const CONFIG: Row = ["rust-ci:lint.tools@alint", 126];

export function timeline(): Timeline {
  const repo = new Repo();
  repo.state(98, null);
  const pre = repo.commit("before the registry");
  repo.release(99, [OTHER]);
  const unrelated = repo.commit("unrelated");
  repo.state(99, [OTHER, ["TAP_HELPER", 100]]);
  const intro = repo.commit("add TAP_HELPER at 100");
  repo.state(99, [["TAP_HELPER", 100], OTHER]);
  const moved = repo.commit("reorder the registry");
  repo.release(100, [OTHER, ["TAP_HELPER", 100]]);
  repo.release(101, [OTHER, ["TAP_HELPER", 100]]);
  repo.release(126, [OTHER, ["TAP_HELPER", 120]]);
  const rows: Row[] = [
    ["ALPHA_HELPER", 100],
    ["BRAVO_HELPER", 120],
    CONFIG,
    ["FIRST_ARCHIVE_RELEASE", 127],
    OTHER,
    ["SCOPED_HELPER", 127],
    ["TAP_HELPER", 120],
  ];
  repo.release(127, rows);
  return { repo, pre, unrelated, intro, moved, base: repo.git("rev-parse", "HEAD"), rows };
}

export function without(rows: readonly Row[], ...ids: string[]): Row[] {
  return rows.filter(([id]) => !ids.includes(id));
}

export function lines(text: string): string[] {
  return text.split("\n").filter((line) => line !== "");
}
