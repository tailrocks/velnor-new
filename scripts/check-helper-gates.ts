// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { MANIFEST_PATH, REGISTRY_PATH, evaluate, parseRegistry } from "./helper-gates-rules";
import type { Registry } from "./helper-gates-rules";
import { discoverGitDir, manifestPatchOf, readHeadTree, realGit, run, showFile } from "./helper-gates-git";
import { gateFileErrors } from "./helper-gates-rust";
import { wiringErrors } from "./helper-gates-wiring";

const READ = /^(?:Cargo\.toml|\.?mise(?:\.local)?\.toml|crates\/.*\.(?:rs|toml))$/;

function readRegistry(gitDir: string, rev: string, label: string): Registry {
  const text = showFile(gitDir, rev, REGISTRY_PATH);
  if (text === null) throw new Error(`base registry ${REGISTRY_PATH} is missing at ${label}`);
  return parseRegistry(text, `${label}:${REGISTRY_PATH}`);
}

function manifestAt(gitDir: string, rev: string): number {
  const text = showFile(gitDir, rev, MANIFEST_PATH);
  if (text === null) throw new Error(`${MANIFEST_PATH} is missing at ${rev}`);
  return manifestPatchOf(text);
}

export function check(gitDir: string, base: string): { code: number; stdout: string[]; stderr: string[] } {
  const stdout: string[] = [];
  const stderr: string[] = [];
  try {
    if (run(gitDir, ["rev-parse", "--git-dir"]).code !== 0) throw new Error(`${gitDir} is not a git repository`);
    const mergeBase = run(gitDir, ["merge-base", base, "HEAD"]);
    const baseRev = mergeBase.code === 0 ? mergeBase.out.trim() : base;
    const baseManifest = manifestAt(gitDir, base);
    const headManifest = manifestAt(gitDir, "HEAD");
    const git = realGit(gitDir, base);
    const tags = git.tags();
    if (!tags.includes(baseManifest) && !tags.includes(baseManifest - 1)) {
      throw new Error(`no release tag for 0.1.${baseManifest} or 0.1.${baseManifest - 1}; fetch tags`);
    }
    const latest = Math.max(tags[tags.length - 1] ?? 0, baseManifest, headManifest);
    const head = parseRegistry(showFile(gitDir, "HEAD", REGISTRY_PATH) ?? "", `HEAD:${REGISTRY_PATH}`);
    const result = evaluate(readRegistry(gitDir, baseRev, base), head, latest, git);
    const stray = run(gitDir, ["grep", "-n", "helper-gate:", "HEAD", "--", "crates"]);
    for (const line of stray.out.split("\n").filter((l) => l !== "")) {
      const [, path = "", at = ""] = line.split(":");
      result.errors.push(`${path}:${at}: helper-gate: text is not allowed in crates`);
    }
    const tree = readHeadTree(gitDir, "HEAD", (path) => READ.test(path));
    result.errors.push(...gateFileErrors(head, tree.read), ...wiringErrors(tree));
    result.errors.sort();
    stdout.push(...result.notes);
    stderr.push(...result.errors);
    if (result.errors.length === 0) stdout.push(`helper gates: OK (every changed gate is above velnor-ci 0.1.${latest} or sits at its floor with its introducing commit)`);
    return { code: result.errors.length === 0 ? 0 : 1, stdout, stderr };
  } catch (error) {
    stderr.push(error instanceof Error ? error.message : String(error));
    return { code: 1, stdout, stderr };
  }
}

if (import.meta.main) {
  const [base, flag, explicit] = process.argv.slice(2);
  if (base === undefined || (flag !== undefined && (flag !== "--git-dir" || explicit === undefined))) {
    console.error("usage: bun scripts/check-helper-gates.ts <base-ref> [--git-dir <dir>]");
    process.exit(2);
  }
  const result = check(explicit ?? discoverGitDir(process.cwd()), base);
  for (const line of result.stdout) console.log(line);
  for (const line of result.stderr) console.error(line);
  process.exit(result.code);
}
