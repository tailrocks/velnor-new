// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { MANIFEST_PATH, REGISTRY_PATH, parseRegistry, testOnlyModules } from "./helper-gates-rules";
import type { Commit, Gate, GateId, Git, Registry } from "./helper-gates-rules";

export type Run = { readonly code: number; readonly out: string };

function withoutGitVariables(env: Readonly<Record<string, string | undefined>>): Record<string, string> {
  return Object.fromEntries(Object.entries(env).filter((entry): entry is [string, string] => entry[1] !== undefined && !entry[0].startsWith("GIT_")));
}

export function run(gitDir: string, args: readonly string[]): Run {
  const child = Bun.spawnSync(["git", `--git-dir=${gitDir}`, ...args], { env: withoutGitVariables(process.env), stdout: "pipe", stderr: "pipe" });
  return { code: child.exitCode, out: child.stdout.toString() };
}

export function grep(gitDir: string, args: readonly string[], what: string): string {
  const found = run(gitDir, ["grep", ...args]);
  if (found.code !== 0 && found.code !== 1) throw new Error(`cannot search ${what}`);
  return found.out;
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

const CODE = 0;
const NOT_CODE = 1;
const RAW_OPEN = /b?r(#*)"/y;
const CHAR_LITERAL = /'(?:\\u\{[0-9a-fA-F_]+\}|\\x[0-9a-fA-F]{2}|\\.|[^\\'])'/y;

type Blob = { readonly path: string; readonly text: string };

function showFiles(gitDir: string, rev: string, paths: readonly string[]): Blob[] {
  const child = Bun.spawnSync(["git", `--git-dir=${gitDir}`, "cat-file", "--batch"], {
    env: withoutGitVariables(process.env),
    stdin: Buffer.from(paths.map((path) => `${rev}:${path}\n`).join("")),
    stdout: "pipe",
    stderr: "pipe",
  });
  if (child.exitCode !== 0) throw new Error(`cannot read helper gates from ${rev}`);
  const output = child.stdout;
  const blobs: Blob[] = [];
  let offset = 0;
  for (const path of paths) {
    const end = output.indexOf(10, offset);
    if (end < 0) break;
    const header = output.subarray(offset, end).toString().split(" ");
    offset = end + 1;
    const size = header[1] === "blob" ? Number(header[2]) : -1;
    if (size < 0) continue;
    blobs.push({ path, text: output.subarray(offset, offset + size).toString() });
    offset += size + 1;
  }
  return blobs;
}

function patchOf(tuple: string | undefined, name: string | undefined, consts: ReadonlyMap<string, number>): number | null {
  if (tuple !== undefined) return Number(tuple);
  if (name === undefined) return null;
  return consts.get(name) ?? null;
}

type LexState = "code" | "lineComment" | "blockComment" | "string" | "rawString";

function classify(text: string): Uint8Array {
  const kinds = new Uint8Array(text.length);
  let state: LexState = "code";
  let comments = 0;
  let terminator = "";
  for (let at = 0; at < text.length; at += 1) {
    if (state === "lineComment") {
      kinds[at] = NOT_CODE;
      if (text[at] === "\n") state = "code";
    } else if (state === "blockComment") {
      kinds[at] = NOT_CODE;
      if (text.startsWith("/*", at)) {
        comments += 1;
        kinds[at + 1] = NOT_CODE;
        at += 1;
      } else if (text.startsWith("*/", at)) {
        comments -= 1;
        kinds[at + 1] = NOT_CODE;
        at += 1;
        if (comments === 0) state = "code";
      }
    } else if (state === "string") {
      if (text[at] === "\\") {
        kinds[at] = NOT_CODE;
        kinds[at + 1] = NOT_CODE;
        at += 1;
      } else if (text[at] === '"') state = "code";
      else kinds[at] = NOT_CODE;
    } else if (state === "rawString") {
      if (text.startsWith(terminator, at)) {
        at += terminator.length - 1;
        state = "code";
      } else kinds[at] = NOT_CODE;
    } else if (text.startsWith("//", at)) {
      state = "lineComment";
      kinds[at] = NOT_CODE;
      kinds[at + 1] = NOT_CODE;
      at += 1;
    } else if (text.startsWith("/*", at)) {
      state = "blockComment";
      comments = 1;
      kinds[at] = NOT_CODE;
      kinds[at + 1] = NOT_CODE;
      at += 1;
    } else {
      RAW_OPEN.lastIndex = at;
      const raw = text[at] === "r" || text[at] === "b" ? RAW_OPEN.exec(text) : null;
      if (raw !== null) {
        state = "rawString";
        terminator = `"${raw[1] ?? ""}`;
        at += raw[0].length - 1;
      } else if (text[at] === '"') {
        state = "string";
      } else {
        CHAR_LITERAL.lastIndex = at;
        const character = text[at] === "'" ? CHAR_LITERAL.exec(text) : null;
        if (character !== null) {
          kinds.fill(NOT_CODE, at, at + character[0].length);
          at += character[0].length - 1;
        }
      }
    }
  }
  return kinds;
}

function closingBrace(text: string, kinds: Uint8Array, open: number): number {
  let depth = 0;
  for (let at = open; at < text.length; at += 1) {
    if (kinds[at] !== CODE) continue;
    if (text[at] === "{") depth += 1;
    else if (text[at] === "}") {
      depth -= 1;
      if (depth === 0) return at;
    }
  }
  return -1;
}

type Production = { readonly text: string; readonly kinds: Uint8Array };

function blank(production: Production, start: number, end: number): Production {
  const kinds = production.kinds.slice();
  kinds.fill(NOT_CODE, start, end);
  return { text: production.text.slice(0, start) + production.text.slice(start, end).replace(/[^\n]/g, " ") + production.text.slice(end), kinds };
}

function productionCode(source: string): Production {
  let production: Production = { text: source, kinds: classify(source) };
  for (const match of source.matchAll(/#\[\s*cfg\s*\(\s*test\s*\)\s*]\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{/g)) {
    const start = match.index ?? 0;
    if (production.kinds[start] !== CODE) continue;
    const open = start + match[0].length - 1;
    const close = closingBrace(production.text, production.kinds, open);
    production = blank(production, start, close < 0 ? source.length : close + 1);
  }
  return production;
}

function codeMatches(production: Production, pattern: RegExp): RegExpMatchArray[] {
  return [...production.text.matchAll(pattern)].filter((match) => production.kinds[match.index ?? 0] === CODE);
}

function collectPatches(production: Production, consts: ReadonlyMap<string, number>, patches: Map<string, number>): void {
  const fileOf = (name: string): string => (name === "RustCi" ? "rust-ci" : "release");
  const add = (file: string, key: string, patch: number | null, extra: string): void => {
    if (patch === null) return;
    patches.set(`${fileOf(file)}:${key}${extra}`, patch);
  };
  for (const match of codeMatches(production, /gate_value\(\s*(RustCi|Release)\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*(?:\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)|([A-Z][A-Z0-9_]*))\s*,?\s*\)(?:\.scoped\(\s*"([^"]+)"\s*\))?/g)) {
    add(match[1] ?? "", match[2] ?? "", patchOf(match[4], match[5], consts), `=${match[3] ?? ""}${match[6] === undefined ? "" : `@${match[6]}`}`);
  }
  for (const match of codeMatches(production, /gate_filled\(\s*(RustCi|Release)\s*,\s*"([^"]+)"\s*,\s*(?:\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)|([A-Z][A-Z0-9_]*))\s*,?\s*\)/g)) {
    add(match[1] ?? "", match[2] ?? "", patchOf(match[3], match[4], consts), "+filled");
  }
  for (const match of codeMatches(production, /gate(?:_untagged)?\(\s*(RustCi|Release)\s*,\s*"([^"]+)"\s*,\s*(?:\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)|([A-Z][A-Z0-9_]*))\s*,?\s*\)(?:\.scoped\(\s*"([^"]+)"\s*\))?/g)) {
    add(match[1] ?? "", match[2] ?? "", patchOf(match[3], match[4], consts), match[5] === undefined ? "" : `@${match[5]}`);
  }
}

const SOURCES = ":(glob)crates/*/src/**/*.rs";

function listPaths(gitDir: string, rev: string, pattern: string, what: string): string[] {
  const listed = grep(gitDir, ["-l", "-E", pattern, rev, "--", SOURCES], `${what} in ${rev}`);
  return listed.split("\n").filter((item) => item !== "").map((line) => (line.startsWith(`${rev}:`) ? line.slice(rev.length + 1) : line));
}

function testOnlyFiles(gitDir: string, rev: string): ReadonlySet<string> {
  const excluded = new Set<string>();
  let pending = showFiles(gitDir, rev, listPaths(gitDir, rev, "cfg\\s*\\(\\s*test\\s*\\)", "test modules")).flatMap((blob) => {
    const kinds = classify(blob.text);
    return testOnlyModules(blob.path, blob.text, (at) => kinds[at] === CODE, false);
  });
  while (pending.length > 0) {
    const fresh = [...new Set(pending)].filter((path) => !excluded.has(path));
    for (const path of fresh) excluded.add(path);
    pending = showFiles(gitDir, rev, fresh).flatMap((blob) => {
      const kinds = classify(blob.text);
      return testOnlyModules(blob.path, blob.text, (at) => kinds[at] === CODE, true);
    });
  }
  return excluded;
}

function legacyRegistry(gitDir: string, rev: string): Registry {
  const testOnly = testOnlyFiles(gitDir, rev);
  const texts: Production[] = [];
  const consts = new Map<string, number>();
  const paths = listPaths(gitDir, rev, "const [A-Z][A-Z0-9_]*|gate(_value|_filled|_untagged)?\\(", "helper gates").filter((path) => !testOnly.has(path));
  for (const { text } of showFiles(gitDir, rev, paths)) {
    const production = productionCode(text);
    texts.push(production);
    for (const match of codeMatches(production, /const\s+([A-Z][A-Z0-9_]*)\s*:[^=\n]*=\s*\(\s*0\s*,\s*1\s*,\s*(\d+)\s*\)/g)) {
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
        if (ancestry.exitCode !== 0 && ancestry.exitCode !== 1) throw new Error(`cannot tell whether tools-v0.1.${tag} is an ancestor of ${base}`);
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
