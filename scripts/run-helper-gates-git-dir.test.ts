// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, expect, setDefaultTimeout, test } from "bun:test";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

setDefaultTimeout(60_000);

const SCRIPTS = ["run-helper-gates.ts", "check-helper-gates.ts", "helper-gates-git.ts", "helper-gates-rules.ts", "helper-gates-rust.ts", "helper-gates-wiring.ts"] as const;
const roots: string[] = [];

afterAll(() => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

function git(cwd: string, args: readonly string[]): void {
  const child = Bun.spawnSync(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (child.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${child.stderr.toString()}`);
}

test("a relative --git-dir reaches the isolated checker as an absolute path", () => {
  const root = mkdtempSync(join(tmpdir(), "helper-gates-git-dir-"));
  roots.push(root);
  const scripts = join(root, "scripts");
  mkdirSync(scripts);
  for (const file of SCRIPTS) copyFileSync(join(import.meta.dir, file), join(scripts, file));
  git(root, ["init", "-q"]);
  git(root, ["add", "."]);
  git(root, ["commit", "-q", "-m", "scripts"]);
  const child = Bun.spawnSync(["bun", "--no-env-file", "--config=/dev/null", "scripts/run-helper-gates.ts", "--git-dir", ".git", "--base", "HEAD"], {
    cwd: root,
    env: { PATH: process.env.PATH ?? "", HOME: process.env.HOME ?? "", TMPDIR: tmpdir() },
    stdout: "pipe",
    stderr: "pipe",
  });
  const output = `${child.stdout.toString()}${child.stderr.toString()}`;
  expect(output).toContain("helper gates: base HEAD (ci)");
  expect(output).not.toContain("not a git repository");
});
