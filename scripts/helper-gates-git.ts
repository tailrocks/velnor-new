// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { MANIFEST_PATH, REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";
import type { Anchor, Commit, Git, Registry } from "./helper-gates-rules";

export type Run = { readonly code: number; readonly out: string };

export function run(cwd: string, args: readonly string[]): Run {
  const child = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  return { code: child.exitCode, out: child.stdout.toString() };
}

export function manifestPatchOf(text: string): number {
  const match = /^version = "0\.1\.(\d+)"/m.exec(text);
  if (match === null) throw new Error(`cannot read the velnor-ci version from ${MANIFEST_PATH}`);
  return Number(match[1]);
}

export function showFile(cwd: string, rev: string, path: string): string | null {
  const shown = run(cwd, ["show", `${rev}:${path}`]);
  return shown.code === 0 ? shown.out : null;
}

export function latestToolsTag(cwd: string): number {
  const listed = run(cwd, ["tag", "-l", "tools-v0.1.*"]).out.split("\n");
  return listed.reduce((best, tag) => {
    const match = /^tools-v0\.1\.(\d+)$/.exec(tag);
    return match === null ? best : Math.max(best, Number(match[1]));
  }, 0);
}

export function realGit(cwd: string, headManifest: number): Git {
  const names = new Set(run(cwd, ["tag", "-l", "tools-v0.1.*", "rust-ci-v0.1.*"]).out.split("\n").filter((t) => t !== ""));
  const registries = new Map<string, Registry | null>();
  const refOf = (anchor: Anchor): string => (anchor.kind === "tag" ? `refs/tags/${anchor.ref}^{commit}` : "HEAD");
  const resolveRef = (ref: string): string => {
    const found = run(cwd, ["rev-parse", "--verify", "-q", ref]);
    if (found.code !== 0) throw new Error(`cannot read ${ref}; the tag names a missing object`);
    return found.out.trim();
  };
  const registryAt = (rev: string): Registry | null => {
    if (!registries.has(rev)) {
      const text = showFile(cwd, rev, REGISTRY_PATH);
      let parsed: Registry | null = null;
      if (text !== null) {
        try {
          parsed = parseRegistry(text, `${rev}:${REGISTRY_PATH}`);
        } catch {
          parsed = null;
        }
      }
      registries.set(rev, parsed);
    }
    return registries.get(rev) ?? null;
  };
  return {
    anchor(patch: number): Anchor | null {
      for (const prefix of ["tools-v", "rust-ci-v"]) {
        const ref = `${prefix}0.1.${patch}`;
        if (names.has(ref)) {
          resolveRef(refOf({ kind: "tag", ref }));
          return { kind: "tag", ref };
        }
      }
      return patch === headManifest ? { kind: "head" } : null;
    },
    resolve(commit: Commit): Commit | null {
      const found = run(cwd, ["rev-parse", "--verify", "-q", `${commit}^{commit}`]);
      return found.code === 0 ? (found.out.trim() as Commit) : null;
    },
    isAncestor(commit: Commit, anchor: Anchor): boolean {
      return run(cwd, ["merge-base", "--is-ancestor", commit, resolveRef(refOf(anchor))]).code === 0;
    },
    sameCommit(commit: Commit, anchor: Anchor): boolean {
      return commit === resolveRef(refOf(anchor));
    },
    registryAt(commit: Commit): Registry | null {
      return registryAt(commit);
    },
    parentRegistry(commit: Commit): Registry | null {
      const parent = run(cwd, ["rev-parse", "--verify", "-q", `${commit}^`]);
      return parent.code === 0 ? registryAt(parent.out.trim()) : new Map();
    },
    manifestPatch(anchor: Anchor): number {
      const text = showFile(cwd, resolveRef(refOf(anchor)), MANIFEST_PATH);
      if (text === null) throw new Error(`${MANIFEST_PATH} is missing at ${refOf(anchor)}`);
      return manifestPatchOf(text);
    },
  };
}
