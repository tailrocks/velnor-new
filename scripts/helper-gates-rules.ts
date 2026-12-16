// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";

export const REGISTRY_PATH = "crates/velnor-gen/helper-gates.tsv";
export const MANIFEST_PATH = "crates/velnor-ci/Cargo.toml";

export type GateId = string & { readonly __id: unique symbol };
export type Commit = string & { readonly __commit: unique symbol };
export type Gate = { readonly id: GateId; readonly patch: number; readonly via: Commit | null };
export type Registry = ReadonlyMap<GateId, Gate>;

export interface Git {
  readonly base: string;
  inBase(tag: number): boolean;
  tags(): readonly number[];
  registryAtTag(tag: number): Registry | null;
  firstParentRange(after: number | null, upTo: number): readonly Commit[];
  registryAtCommit(commit: Commit): Registry | null;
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

const tagText = (tag: number): string => `tools-v0.1.${tag}`;

type Floor = { readonly tag: number } | { readonly refused: string };

function floorOf(id: GateId, git: Git): Floor | null {
  for (const tag of git.tags()) {
    const listed = git.registryAtTag(tag)?.get(id);
    if (listed === undefined || listed.patch > tag) continue;
    if (git.inBase(tag)) return { tag };
    return { refused: `${id}: ${tagText(tag)} lists it first but is not an ancestor of ${git.base}; refusing` };
  }
  return null;
}

function introducedBy(id: GateId, floor: number, git: Git): Commit | null {
  const tags = git.tags();
  const first = tags.find((tag) => git.registryAtTag(tag)?.has(id) === true) ?? floor;
  const index = tags.indexOf(first);
  const after = index > 0 ? (tags[index - 1] ?? null) : null;
  for (const commit of git.firstParentRange(after, floor)) {
    if (git.registryAtCommit(commit)?.get(id)?.patch === floor) return commit;
  }
  return null;
}

export type Verdict = { errors: string[]; notes: string[] };

function lowering(gate: Gate, floor: number, git: Git, verdict: Verdict): void {
  const { id, patch, via } = gate;
  if (patch !== floor) {
    verdict.errors.push(`${id}: lowering to 0.1.${patch} is refused; the floor is 0.1.${floor} (first listed by ${tagText(floor)})`);
    return;
  }
  const expected = introducedBy(id, floor, git);
  if (expected === null) {
    verdict.errors.push(`${id}: gate 0.1.${patch} is released (${tagText(floor)}) and lowered, but no commit before ${tagText(floor)} lists it at 0.1.${patch}`);
  } else if (via === null) {
    verdict.errors.push(`${id}: gate 0.1.${patch} is released (${tagText(floor)}) and lowered; it needs via ${expected}`);
  } else if (!expected.startsWith(via)) {
    verdict.errors.push(`${id}: via ${via} is not the commit that introduced it at 0.1.${patch}; expected ${expected}`);
  } else {
    verdict.notes.push(`helper gate correction: OK (0.1.${patch} first in ${tagText(floor)} via ${via})`);
  }
}

function released(gate: Gate, prior: Gate | undefined, floor: number, git: Git, verdict: Verdict): void {
  const { id, patch, via } = gate;
  if (prior !== undefined && patch < prior.patch) return lowering(gate, floor, git, verdict);
  if (prior !== undefined && patch === prior.patch) {
    if (via === null) return;
    if (patch === floor) return lowering(gate, floor, git, verdict);
  } else if (patch < floor) {
    verdict.errors.push(`${id}: gate 0.1.${patch} is below its floor ${tagText(floor)}`);
    return;
  }
  if (via !== null) verdict.errors.push(`${id}: gate 0.1.${patch} is released (${tagText(floor)}) and not lowered; it must carry no via`);
}

export function evaluate(base: Registry, head: Registry, latest: number, git: Git): Verdict {
  const verdict: Verdict = { errors: [], notes: [] };
  const floors = new Map<GateId, Floor | null>();
  const floor = (id: GateId): number | null | "refused" => {
    if (!floors.has(id)) floors.set(id, floorOf(id, git));
    const found = floors.get(id) ?? null;
    if (found === null) return null;
    if ("refused" in found) {
      verdict.errors.push(found.refused);
      return "refused";
    }
    return found.tag;
  };
  for (const gate of [...head.values()].sort((a, b) => (a.id < b.id ? -1 : 1))) {
    const prior = base.get(gate.id);
    if (prior !== undefined && prior.patch === gate.patch && prior.via === gate.via) continue;
    const shipped = floor(gate.id);
    if (shipped === "refused") continue;
    if (shipped !== null) released(gate, prior, shipped, git, verdict);
    else if (gate.patch <= latest) {
      verdict.errors.push(`${gate.id}: gate 0.1.${gate.patch} is at or below the latest release 0.1.${latest} and no release tag lists it; a new gate must be above 0.1.${latest}`);
    } else if (gate.via !== null) {
      verdict.errors.push(`${gate.id}: gate 0.1.${gate.patch} is unreleased (latest 0.1.${latest}) and must carry no via`);
    }
  }
  for (const gate of [...base.values()].sort((a, b) => (a.id < b.id ? -1 : 1))) {
    if (head.has(gate.id)) continue;
    const shipped = floor(gate.id);
    if (shipped === "refused") continue;
    if (shipped !== null) {
      verdict.errors.push(`${gate.id}: removed; it shipped in ${tagText(shipped)} and a released gate cannot be removed`);
    } else if (gate.patch <= latest) {
      verdict.errors.push(`${gate.id}: removed; it is at 0.1.${gate.patch}, at or below the latest release 0.1.${latest}, and no release tag lists it yet; a released gate cannot be removed`);
    } else {
      verdict.notes.push(`removed gate ${gate.id} (reported, not failed)`);
    }
  }
  verdict.errors.sort();
  return verdict;
}

const MODULE_ITEM = /(?<![A-Za-z0-9_])((?:#\[[^\]]*]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])/g;
const CFG_TEST = /#\[\s*cfg\s*\(\s*test\s*\)\s*]/;
const PATH_ATTRIBUTE = /#\[\s*path\s*=\s*"([^"]*)"\s*]/;
const ROOT_FILES = new Set(["lib.rs", "main.rs", "mod.rs"]);

function directoryOf(path: string): string {
  const cut = path.lastIndexOf("/");
  return cut < 0 ? "" : path.slice(0, cut);
}

function join(directory: string, relative: string): string {
  const parts = directory === "" ? [] : directory.split("/");
  for (const part of relative.split("/")) {
    if (part === "..") parts.pop();
    else if (part !== "." && part !== "") parts.push(part);
  }
  return parts.join("/");
}

function moduleDirectory(path: string): string {
  const directory = directoryOf(path);
  const file = path.slice(directory === "" ? 0 : directory.length + 1);
  return ROOT_FILES.has(file) ? directory : join(directory, file.replace(/\.rs$/, ""));
}

type Inline = { readonly name: string; readonly end: number; readonly test: boolean };

function closingBrace(text: string, kinds: Uint8Array, open: number): number {
  let depth = 0;
  for (let at = open; at < text.length; at += 1) {
    if (kinds[at] !== 0) continue;
    if (text[at] === "{") depth += 1;
    else if (text[at] === "}") {
      depth -= 1;
      if (depth === 0) return at;
    }
  }
  return text.length;
}

export function testOnlyModules(path: string, text: string, kinds: Uint8Array, whole: boolean): string[] {
  const found: string[] = [];
  const open: Inline[] = [];
  for (const match of text.matchAll(MODULE_ITEM)) {
    const at = match.index ?? 0;
    if (kinds[at] !== 0) continue;
    while (open.length > 0 && (open[open.length - 1]?.end ?? 0) < at) open.pop();
    const attributes = match[1] ?? "";
    const name = match[2] ?? "";
    const test = whole || CFG_TEST.test(attributes) || open.some((inline) => inline.test);
    if (match[3] === "{") {
      open.push({ name, end: closingBrace(text, kinds, at + match[0].length - 1), test });
      continue;
    }
    if (!test) continue;
    const nested = open.map((inline) => inline.name);
    const explicit = PATH_ATTRIBUTE.exec(attributes);
    if (explicit !== null) {
      found.push(join(directoryOf(path), explicit[1] ?? ""), join(join(moduleDirectory(path), nested.join("/")), explicit[1] ?? ""));
      continue;
    }
    const directory = join(moduleDirectory(path), nested.join("/"));
    found.push(join(directory, `${name}.rs`), join(directory, `${name}/mod.rs`));
  }
  return found;
}
