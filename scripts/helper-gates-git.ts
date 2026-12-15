// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { MANIFEST_PATH, REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";
import type { Commit, Gate, GateId, Git, Registry } from "./helper-gates-rules";

export type Run = { readonly code: number; readonly out: string };

function withoutGitVariables(env: Readonly<Record<string, string | undefined>>): Record<string, string> {
  return Object.fromEntries(Object.entries(env).filter((entry): entry is [string, string] => entry[1] !== undefined && !entry[0].startsWith("GIT_")));
}

export function run(gitDir: string, args: readonly string[]): Run {
  const child = Bun.spawnSync(["git", `--git-dir=${gitDir}`, ...args], { env: withoutGitVariables(process.env), stdout: "pipe", stderr: "pipe" });
  return { code: child.exitCode, out: child.stdout.toString() };
}

export function discoverGitDir(cwd: string): string {
  const child = Bun.spawnSync(["git", "rev-parse", "--absolute-git-dir"], { cwd, env: withoutGitVariables(process.env), stdout: "pipe", stderr: "pipe" });
  if (child.exitCode !== 0) throw new Error("not inside a git repository; pass --git-dir");
  return child.stdout.toString().trim();
}

export function manifestPatchOf(text: string): number {
  const fail = (): never => {
    throw new Error(`cannot read the velnor-ci version from ${MANIFEST_PATH}`);
  };
  let parsed: unknown;
  try {
    parsed = Bun.TOML.parse(text);
  } catch {
    return fail();
  }
  const version = (parsed as { package?: { version?: unknown } }).package?.version;
  const match = typeof version === "string" ? /^0\.1\.(\d+)$/.exec(version) : null;
  return match === null ? fail() : Number(match[1]);
}

export function showFile(gitDir: string, rev: string, path: string): string | null {
  const shown = run(gitDir, ["show", `${rev}:${path}`]);
  return shown.code === 0 ? shown.out : null;
}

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

function legacyRegistry(gitDir: string, rev: string): Registry {
  const listed = run(gitDir, ["grep", "-l", "-E", "const [A-Z][A-Z0-9_]*|gate(_value|_filled|_untagged)?\\(", rev, "--", ":(glob)crates/*/src/**/*.rs"]);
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
  const gates = new Map<GateId, Gate>();
  for (const [name, patch] of patches) {
    const id = name as GateId;
    gates.set(id, { id, patch, via: null });
  }
  return gates;
}

function historicalRegistry(gitDir: string, rev: string, label: string): Registry {
  const text = showFile(gitDir, rev, REGISTRY_PATH);
  if (text === null) return legacyRegistry(gitDir, rev);
  const gates = new Map(parseRegistry(text, `${label}:${REGISTRY_PATH}`));
  for (const [id, gate] of legacyRegistry(gitDir, rev)) {
    if (!gates.has(id)) gates.set(id, gate);
  }
  return gates;
}

type Tag = { readonly name: string; readonly commit: string };

function readTags(gitDir: string): ReadonlyMap<number, Tag> {
  const names = run(gitDir, ["tag", "-l", "tools-v0.1.*", "rust-ci-v0.1.*"]).out.split("\n");
  const found = new Map<number, string>();
  for (const prefix of ["rust-ci-v", "tools-v"]) {
    for (const name of names) {
      const match = new RegExp(`^${prefix}0\\.1\\.(\\d+)$`).exec(name);
      if (match !== null) found.set(Number(match[1]), name);
    }
  }
  const tags = new Map<number, Tag>();
  for (const [number, name] of [...found].sort((a, b) => a[0] - b[0])) {
    const ref = `refs/tags/${name}^{commit}`;
    const resolved = run(gitDir, ["rev-parse", "--verify", "-q", ref]);
    if (resolved.code !== 0) throw new Error(`cannot read ${ref}; the tag names a missing object`);
    tags.set(number, { name, commit: resolved.out.trim() });
  }
  return tags;
}

export function realGit(gitDir: string, base: string): Git {
  let tags: ReadonlyMap<number, Tag> | null = null;
  const known = (): ReadonlyMap<number, Tag> => (tags ??= readTags(gitDir));
  const atTag = new Map<number, Registry | null>();
  const atCommit = new Map<string, Registry | null>();
  const inBaseHistory = new Map<number, boolean>();
  return {
    base,
    inBase(tag: number): boolean {
      if (!inBaseHistory.has(tag)) {
        const commit = known().get(tag)?.commit;
        if (commit === undefined) throw new Error(`no tag for 0.1.${tag}`);
        const ancestry = Bun.spawnSync(["git", `--git-dir=${gitDir}`, "merge-base", "--is-ancestor", commit, base], { env: withoutGitVariables(process.env), stdout: "pipe", stderr: "pipe" });
        if (ancestry.exitCode > 1) throw new Error(`cannot tell whether tools-v0.1.${tag} is an ancestor of ${base}`);
        inBaseHistory.set(tag, ancestry.exitCode === 0);
      }
      return inBaseHistory.get(tag) ?? false;
    },
    tags(): readonly number[] {
      return [...known().keys()];
    },
    registryAtTag(tag: number): Registry | null {
      if (!atTag.has(tag)) {
        const named = known().get(tag);
        if (named === undefined) throw new Error(`no tag for 0.1.${tag}`);
        atTag.set(tag, historicalRegistry(gitDir, named.commit, named.name));
      }
      return atTag.get(tag) ?? null;
    },
    firstParentRange(after: number | null, upTo: number): readonly Commit[] {
      const end = known().get(upTo)?.commit ?? "";
      const start = after === null ? null : (known().get(after)?.commit ?? "");
      const listed = run(gitDir, ["rev-list", "--first-parent", "--reverse", start === null ? end : `${start}..${end}`]);
      return listed.out.split("\n").filter((line) => line !== "") as Commit[];
    },
    registryAtCommit(commit: Commit): Registry | null {
      if (!atCommit.has(commit)) {
        const text = showFile(gitDir, commit, REGISTRY_PATH);
        let parsed: Registry | null = null;
        if (text === null) {
          parsed = legacyRegistry(gitDir, commit);
        } else {
          try {
            parsed = historicalRegistry(gitDir, commit, commit);
          } catch {
            parsed = null;
          }
        }
        atCommit.set(commit, parsed);
      }
      return atCommit.get(commit) ?? null;
    },
  };
}

export type TreeEntry = { readonly mode: string; readonly path: string; readonly sha: string; readonly kind: string };
export type HeadTree = { readonly entries: readonly TreeEntry[]; readonly read: (path: string) => Uint8Array | null };

function treeEntries(gitDir: string, rev: string): TreeEntry[] {
  const child = Bun.spawnSync(["git", `--git-dir=${gitDir}`, "ls-tree", "-r", "-z", rev], { env: withoutGitVariables(process.env), stdout: "pipe", stderr: "pipe" });
  if (child.exitCode !== 0) throw new Error(`cannot list the tree of ${rev}`);
  return child.stdout
    .toString()
    .split("\0")
    .filter((record) => record !== "")
    .map((record) => {
      const match = /^(\d+) (\w+) ([0-9a-f]+)\t([\s\S]+)$/.exec(record);
      if (match === null) throw new Error(`cannot read the tree entry ${JSON.stringify(record)}`);
      return { mode: match[1] ?? "", kind: match[2] ?? "", sha: match[3] ?? "", path: match[4] ?? "" };
    });
}

function blobs(gitDir: string, shas: readonly string[]): ReadonlyMap<string, Uint8Array> {
  const found = new Map<string, Uint8Array>();
  if (shas.length === 0) return found;
  const child = Bun.spawnSync(["git", `--git-dir=${gitDir}`, "cat-file", "--batch"], {
    env: withoutGitVariables(process.env),
    stdin: new TextEncoder().encode(`${shas.join("\n")}\n`),
    stdout: "pipe",
    stderr: "pipe",
  });
  if (child.exitCode !== 0) throw new Error("cannot read the blobs of the head tree");
  const out = new Uint8Array(child.stdout);
  let at = 0;
  for (const sha of shas) {
    const end = out.indexOf(10, at);
    const header = new TextDecoder().decode(out.subarray(at, end)).split(" ");
    if (header[0] !== sha || header[1] !== "blob") throw new Error(`cannot read the blob ${sha}`);
    const size = Number(header[2]);
    found.set(sha, out.slice(end + 1, end + 1 + size));
    at = end + 1 + size + 1;
  }
  return found;
}

export function readHeadTree(gitDir: string, rev: string, wanted: (path: string) => boolean): HeadTree {
  const entries = treeEntries(gitDir, rev);
  const chosen = entries.filter((entry) => entry.kind === "blob" && wanted(entry.path));
  const content = blobs(gitDir, [...new Set(chosen.map((entry) => entry.sha))]);
  const byPath = new Map(chosen.map((entry) => [entry.path, entry.sha]));
  return {
    entries,
    read: (path) => {
      const sha = byPath.get(path);
      return sha === undefined ? null : (content.get(sha) ?? null);
    },
  };
}
