// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { MANIFEST_PATH, REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";
import type { Commit, Git, Registry } from "./helper-gates-rules";

export type Run = { readonly code: number; readonly out: string };

export function run(cwd: string, args: readonly string[]): Run {
  const child = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  return { code: child.exitCode, out: child.stdout.toString() };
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

export function showFile(cwd: string, rev: string, path: string): string | null {
  const shown = run(cwd, ["show", `${rev}:${path}`]);
  return shown.code === 0 ? shown.out : null;
}

type Tag = { readonly name: string; readonly commit: string };

function readTags(cwd: string): ReadonlyMap<number, Tag> {
  const names = run(cwd, ["tag", "-l", "tools-v0.1.*", "rust-ci-v0.1.*"]).out.split("\n");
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
    const resolved = run(cwd, ["rev-parse", "--verify", "-q", ref]);
    if (resolved.code !== 0) throw new Error(`cannot read ${ref}; the tag names a missing object`);
    tags.set(number, { name, commit: resolved.out.trim() });
  }
  return tags;
}

export function realGit(cwd: string): Git {
  let tags: ReadonlyMap<number, Tag> | null = null;
  const known = (): ReadonlyMap<number, Tag> => (tags ??= readTags(cwd));
  const atTag = new Map<number, Registry | null>();
  const atCommit = new Map<string, Registry | null>();
  return {
    tags(): readonly number[] {
      return [...known().keys()];
    },
    registryAtTag(tag: number): Registry | null {
      if (!atTag.has(tag)) {
        const named = known().get(tag);
        if (named === undefined) throw new Error(`no tag for 0.1.${tag}`);
        const text = showFile(cwd, named.commit, REGISTRY_PATH);
        atTag.set(tag, text === null ? null : parseRegistry(text, `${named.name}:${REGISTRY_PATH}`));
      }
      return atTag.get(tag) ?? null;
    },
    firstParentRange(after: number | null, upTo: number): readonly Commit[] {
      const end = known().get(upTo)?.commit ?? "";
      const start = after === null ? null : (known().get(after)?.commit ?? "");
      const listed = run(cwd, ["rev-list", "--first-parent", "--reverse", start === null ? end : `${start}..${end}`]);
      return listed.out.split("\n").filter((line) => line !== "") as Commit[];
    },
    registryAtCommit(commit: Commit): Registry | null {
      if (!atCommit.has(commit)) {
        const text = showFile(cwd, commit, REGISTRY_PATH);
        let parsed: Registry | null = null;
        if (text !== null) {
          try {
            parsed = parseRegistry(text, `${commit}:${REGISTRY_PATH}`);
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
