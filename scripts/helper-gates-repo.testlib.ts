// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { MANIFEST_PATH, REGISTRY_PATH } from "./helper-gates-rules";

export type Row = readonly [id: string, patch: number, via?: string];
export type Outcome = { readonly code: number; readonly stdout: string; readonly stderr: string };

const CHECKER = join(import.meta.dir, "check-helper-gates.ts");

export function tsv(rows: readonly Row[]): string {
  return rows.map(([id, patch, via]) => `${id}\t${patch}\t${via ?? "-"}\n`).join("");
}

export class Repo {
  readonly dir: string = mkdtempSync(join(tmpdir(), "helper-gates-"));

  constructor() {
    this.git("init", "-q", "-b", "main");
    this.git("config", "user.name", "t");
    this.git("config", "user.email", "t@example.com");
    this.git("config", "commit.gpgsign", "false");
    this.git("config", "tag.gpgsign", "false");
  }

  git(...args: string[]): string {
    const child = Bun.spawnSync(["git", ...args], { cwd: this.dir, stdout: "pipe", stderr: "pipe" });
    if (child.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${child.stderr.toString()}`);
    return child.stdout.toString().trim();
  }

  write(path: string, text: string): void {
    mkdirSync(dirname(join(this.dir, path)), { recursive: true });
    writeFileSync(join(this.dir, path), text);
  }

  state(manifest: number, rows: readonly Row[] | null): void {
    this.write(MANIFEST_PATH, `[package]\nname = "velnor-ci"\nversion = "0.1.${manifest}"\n`);
    if (rows !== null) this.write(REGISTRY_PATH, tsv(rows));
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

  dispose(): void {
    rmSync(this.dir, { recursive: true, force: true });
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
