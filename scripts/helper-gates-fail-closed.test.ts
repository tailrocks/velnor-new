// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { grep } from "./helper-gates-git";
import { reads, wiringErrors } from "./helper-gates-wiring";

setDefaultTimeout(60_000);

const SCRIPTS = ["run-helper-gates.ts", "check-helper-gates.ts", "helper-gates-git.ts", "helper-gates-rules.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"] as const;
const roots: string[] = [];

afterAll(() => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

function scratch(): string {
  const root = mkdtempSync(join(tmpdir(), "helper-gates-fail-closed-"));
  roots.push(root);
  return root;
}

function git(cwd: string, args: readonly string[]): void {
  const child = Bun.spawnSync(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (child.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${child.stderr.toString()}`);
}

function launch(checker: string): number {
  const root = scratch();
  const scripts = join(root, "scripts");
  mkdirSync(scripts);
  for (const file of SCRIPTS) copyFileSync(join(import.meta.dir, file), join(scripts, file));
  writeFileSync(join(scripts, "check-helper-gates.ts"), checker);
  git(root, ["init", "-q"]);
  git(root, ["add", "."]);
  git(root, ["commit", "-q", "-m", "scripts"]);
  const child = Bun.spawnSync(["bun", "--no-env-file", "--config=/dev/null", "scripts/run-helper-gates.ts", "--git-dir", join(root, ".git"), "--base", "HEAD"], {
    cwd: root,
    env: { PATH: process.env.PATH ?? "", HOME: process.env.HOME ?? "", TMPDIR: tmpdir() },
    stdout: "pipe",
    stderr: "pipe",
  });
  return child.exitCode ?? -1;
}

describe("the launcher", () => {
  test("passes when the base checker exits 0", () => {
    expect(launch("process.exit(0);\n")).toBe(0);
  });

  test("fails when the base checker exits non-zero", () => {
    expect(launch("process.exit(3);\n")).toBe(3);
  });

  test("fails when the base checker is killed by a signal", () => {
    expect(launch('process.kill(process.pid, "SIGKILL");\n')).not.toBe(0);
  });
});

describe("the wiring checks", () => {
  const tree = (mode: string, path: string) => ({ entries: [{ mode, path }], read: () => null });

  for (const path of [".env", "crates/velnor-model/.env.local", ".gitattributes", "crates/x/.gitattributes", "Cargo.lock"]) {
    test(`refuse a symlink at ${path}`, () => {
      expect(wiringErrors(tree("120000", path)).filter((line) => line.startsWith(`${path}: mode 120000`))).toHaveLength(1);
    });
  }

  test("accept a plain .env file at the mode check", () => {
    expect(wiringErrors(tree("100644", ".env")).filter((line) => line.includes("mode 100644"))).toEqual([]);
  });

  test("match a mise config path in linear time", () => {
    const start = performance.now();
    expect(reads(`mise${".a".repeat(40)}x`)).toBe(false);
    expect(reads(`mise${".a".repeat(40)}.toml`)).toBe(true);
    expect(performance.now() - start).toBeLessThan(500);
  });
});

describe("git grep", () => {
  test("fails closed when git cannot search", () => {
    expect(() => grep(join(scratch(), "missing.git"), ["-n", "x", "HEAD"], "the head")).toThrow("cannot search the head");
  });

  test("treats no match as empty and a match as its lines", () => {
    const root = scratch();
    git(root, ["init", "-q"]);
    writeFileSync(join(root, "a.txt"), "needle\n");
    git(root, ["add", "."]);
    git(root, ["commit", "-q", "-m", "a"]);
    expect(grep(join(root, ".git"), ["-n", "absent", "HEAD"], "the head")).toBe("");
    expect(grep(join(root, ".git"), ["-n", "needle", "HEAD"], "the head")).toContain("a.txt:1:needle");
  });
});
