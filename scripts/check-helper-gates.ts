// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { MANIFEST_PATH, REGISTRY_PATH, evaluate, parseRegistry } from "./helper-gates-rules";
import type { Registry } from "./helper-gates-rules";
import { discoverGitDir, manifestPatchOf, readHeadTree, realGit, run, showFile } from "./helper-gates-git";
import { gateFileErrors } from "./helper-gates-rust";
import { reads, wiringErrors } from "./helper-gates-wiring";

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

const CLAIM =
  /^(.*): gate 0\.1\.(\d+) is at or below the latest release 0\.1\.\d+ and no release tag lists it; a new gate must be above 0\.1\.\d+$/;

function patchOf(tuple: string | undefined, name: string | undefined, consts: ReadonlyMap<string, number>): number | null {
  if (tuple !== undefined) return Number(tuple);
  if (name === undefined) return null;
  return consts.get(name) ?? null;
}

function collectPatches(text: string, consts: ReadonlyMap<string, number>, patches: Map<string, number>): void {
  const flat = text.replace(/\s+/g, " ");
  const fileOf = (name: string): string => (name === "RustCi" ? "rust-ci" : "release");
  const add = (file: string, key: string, patch: number | null, extra: string): void => {
    if (patch === null) return;
    patches.set(`${fileOf(file)}:${key}${extra}`, patch);
  };
  for (const match of flat.matchAll(/gate_value\(\s*(RustCi|Release)\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*(?:\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)|([A-Z][A-Z0-9_]*))\s*,?\s*\)(?:\.scoped\(\s*"([^"]+)"\s*\))?/g)) {
    add(match[1] ?? "", match[2] ?? "", patchOf(match[4], match[5], consts), `=${match[3] ?? ""}${match[6] === undefined ? "" : `@${match[6]}`}`);
  }
  for (const match of flat.matchAll(/gate_filled\(\s*(RustCi|Release)\s*,\s*"([^"]+)"\s*,\s*(?:\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)|([A-Z][A-Z0-9_]*))\s*,?\s*\)/g)) {
    add(match[1] ?? "", match[2] ?? "", patchOf(match[3], match[4], consts), "+filled");
  }
  for (const match of flat.matchAll(/gate(?:_untagged)?\(\s*(RustCi|Release)\s*,\s*"([^"]+)"\s*,\s*(?:\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)|([A-Z][A-Z0-9_]*))\s*,?\s*\)(?:\.scoped\(\s*"([^"]+)"\s*\))?/g)) {
    add(match[1] ?? "", match[2] ?? "", patchOf(match[3], match[4], consts), match[5] === undefined ? "" : `@${match[5]}`);
  }
}

export function shippedPatches(gitDir: string, rev: string): Map<string, number> {
  const listed = run(gitDir, ["grep", "-l", "-E", "const [A-Z][A-Z0-9_]*|gate(_value|_filled|_untagged)?\\(", rev, "--", "crates"]);
  if (listed.code > 1) throw new Error(`cannot read helper gates from ${rev}`);
  const texts: string[] = [];
  const consts = new Map<string, number>();
  for (const line of listed.out.split("\n").filter((item) => item !== "")) {
    const path = line.startsWith(`${rev}:`) ? line.slice(rev.length + 1) : line;
    const text = showFile(gitDir, rev, path);
    if (text === null) continue;
    texts.push(text);
    for (const match of text.matchAll(/const\s+([A-Z][A-Z0-9_]*)\s*:[^=\n]*=\s*\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)/g)) {
      consts.set(match[1] ?? "", Number(match[2]));
    }
  }
  const patches = new Map<string, number>(consts);
  for (const text of texts) collectPatches(text, consts, patches);
  return patches;
}

function alreadyShipped(error: string, head: Registry, shipped: ReadonlyMap<string, number>): boolean {
  const match = CLAIM.exec(error);
  if (match === null) return false;
  const id = match[1] ?? "";
  const patch = Number(match[2]);
  let row: { readonly patch: number; readonly via: string | null } | null = null;
  for (const [key, gate] of head) {
    if (key === id) row = gate;
  }
  return shipped.get(id) === patch && row !== null && row.patch === patch && row.via === null;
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
    const tree = readHeadTree(gitDir, "HEAD", reads);
    result.errors.push(...gateFileErrors(head, tree.read), ...wiringErrors(tree));
    const shipped = shippedPatches(gitDir, baseRev);
    result.errors = result.errors.filter((error) => !alreadyShipped(error, head, shipped));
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
