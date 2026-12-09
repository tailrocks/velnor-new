// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";

export const REGISTRY_PATH = "crates/velnor-gen/helper-gates.tsv";
export const MANIFEST_PATH = "crates/velnor-ci/Cargo.toml";

export type GateId = string & { readonly __id: unique symbol };
export type Commit = string & { readonly __commit: unique symbol };
export type Gate = { readonly id: GateId; readonly patch: number; readonly via: Commit | null };
export type Registry = ReadonlyMap<GateId, Gate>;
export type Anchor = { readonly kind: "tag"; readonly ref: string } | { readonly kind: "head" };
export type Release = { readonly released: number; readonly bump: { readonly from: number; readonly to: number } | null };

export interface Git {
  anchor(patch: number): Anchor | null;
  resolve(commit: Commit): Commit | null;
  isAncestor(commit: Commit, anchor: Anchor): boolean;
  sameCommit(commit: Commit, anchor: Anchor): boolean;
  registryAt(commit: Commit): Registry | null;
  parentRegistry(commit: Commit): Registry | null;
  manifestPatch(anchor: Anchor): number;
}

const NAME = /^[A-Z][A-Z0-9_]*$/;
const CONFIG = /^(?:rust-ci|release):[a-z0-9_.]+(?:=[A-Za-z0-9_.-]+)?(?:\+filled)?(?:@[a-z0-9_-]+)?$/;
const COMMIT = /^[0-9a-f]{7,40}$/;
const PATCH = /^(?:0|[1-9][0-9]*)$/;

export function parseRegistry(text: string, source: string): Registry {
  const gates = new Map<GateId, Gate>();
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  if (lines.length === 0) throw new Error(`${source}:1: empty registry`);
  lines.forEach((line, index) => {
    const at = `${source}:${index + 1}`;
    const cells = line.split("\t");
    if (cells.length !== 3) throw new Error(`${at}: malformed line, want id, patch and via separated by tabs`);
    const [id = "", patch = "", via = ""] = cells;
    if (!NAME.test(id) && !CONFIG.test(id)) throw new Error(`${at}: bad id ${JSON.stringify(id)}`);
    if (!PATCH.test(patch)) throw new Error(`${at}: bad patch ${JSON.stringify(patch)}`);
    if (via !== "-" && !COMMIT.test(via)) throw new Error(`${at}: bad via ${JSON.stringify(via)}`);
    if (gates.has(id as GateId)) throw new Error(`${at}: duplicate id ${id}`);
    gates.set(id as GateId, { id: id as GateId, patch: Number(patch), via: via === "-" ? null : (via as Commit) });
  });
  return gates;
}

function tagName(anchor: Anchor, patch: number): string {
  return anchor.kind === "tag" ? anchor.ref : `HEAD (0.1.${patch} in progress)`;
}

function verify(gate: Gate, via: Commit, git: Git): string | null {
  const n = gate.patch;
  const id = gate.id;
  const target = git.anchor(n);
  if (target === null) return `${id}: no tag for 0.1.${n}; fetch tags`;
  const previous = git.anchor(n - 1);
  if (previous === null) return `${id}: no tag for 0.1.${n - 1}; fetch tags`;
  const commit = git.resolve(via);
  if (commit === null) return `${id}: via ${via} is not a commit in this checkout`;
  if (!git.isAncestor(commit, target)) return `${id}: via ${via} is not an ancestor of ${tagName(target, n)}`;
  if (git.sameCommit(commit, previous)) return `${id}: via ${via} is already in ${tagName(previous, n - 1)}`;
  const at = git.registryAt(commit);
  if (at === null) return `${id}: via ${via} has no registry to verify against`;
  const parent = git.parentRegistry(commit);
  if (parent === null) return `${id}: via ${via} has no registry to verify against`;
  if (parent.get(id)?.patch === n) return `${id}: via ${via} does not add ${id} (present in its parent)`;
  const listed = at.get(id);
  if (listed === undefined) return `${id}: via ${via} does not list ${id} at 0.1.${n}`;
  if (listed.patch !== n) return `${id}: via ${via} lists patch ${listed.patch}, not ${n}`;
  if (git.isAncestor(commit, previous) && git.manifestPatch(previous) >= n) {
    return `${id}: via ${via} is already in ${tagName(previous, n - 1)}`;
  }
  return null;
}

export function evaluate(base: Registry, head: Registry, release: Release, git: Git): { errors: string[]; notes: string[] } {
  const errors: string[] = [];
  const notes: string[] = [];
  const stamped = (gate: Gate): boolean => release.bump !== null && gate.patch > release.bump.from && gate.patch <= release.bump.to;
  for (const gate of [...head.values()].sort((a, b) => (a.id < b.id ? -1 : 1))) {
    const prior = base.get(gate.id);
    const changed = prior === undefined || prior.patch !== gate.patch || prior.via !== gate.via;
    if (gate.patch > release.released) {
      if (changed && gate.via !== null) {
        errors.push(`${gate.id}: gate 0.1.${gate.patch} is unreleased (latest tools-v0.1.${release.released}) and must carry no via`);
      }
      continue;
    }
    if (!changed && !stamped(gate)) continue;
    if (gate.via === null) {
      errors.push(
        changed
          ? `${gate.id}: gate 0.1.${gate.patch} is released (tools-v0.1.${release.released}) and changed; it needs via <commit>`
          : `${gate.id}: version bump to 0.1.${release.bump?.to} stamps gate 0.1.${gate.patch} and needs a verified via`,
      );
      continue;
    }
    const refusal = verify(gate, gate.via, git);
    if (refusal !== null) errors.push(refusal);
    else notes.push(`helper gate correction: OK (0.1.${gate.patch} first in tools-v0.1.${gate.patch} via ${gate.via})`);
  }
  for (const id of [...base.keys()].sort()) {
    if (!head.has(id)) notes.push(`removed gate ${id} (reported, not failed)`);
  }
  errors.sort();
  return { errors, notes };
}
