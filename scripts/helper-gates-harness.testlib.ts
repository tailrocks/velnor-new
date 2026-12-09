// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect } from "bun:test";
import { OTHER, Repo, timeline, without } from "./helper-gates-repo.testlib";
import type { Outcome, Row, Timeline } from "./helper-gates-repo.testlib";

const repos: Repo[] = [];

export function track(repo: Repo): Repo {
  repos.push(repo);
  return repo;
}

export function disposeAll(): void {
  repos.forEach((repo) => repo.dispose());
}

export function fresh(): Timeline {
  const made = timeline();
  track(made.repo);
  return made;
}

export function pr(t: Timeline, manifest: number, rows: readonly Row[], base = t.base): Outcome {
  t.repo.state(manifest, rows);
  t.repo.commit("pr");
  return t.repo.check(base);
}

export const lowered = (t: Timeline, via: string): Row[] => [...without(t.rows, "TAP_HELPER"), ["TAP_HELPER", 100, via]];

export const withRow = (rows: readonly Row[], row: Row): Row[] => [...without(rows, row[0]), row];

export function stderrLines(outcome: Outcome): string[] {
  return outcome.stderr.split("\n").filter((line) => line !== "");
}

export function refusedWith(outcome: Outcome, ...exact: string[]): void {
  expect(stderrLines(outcome)).toEqual([...exact].sort());
  expect(outcome.code).toBe(1);
}

export function refusedIncluding(outcome: Outcome, ...exact: string[]): void {
  expect(outcome.code).toBe(1);
  for (const line of exact) expect(stderrLines(outcome)).toContain(line);
}

export function accepted(outcome: Outcome): void {
  expect(outcome.stderr).toBe("");
  expect(outcome.code).toBe(0);
}

export const say = {
  removedShipped: (id: string, floor: number) => `${id}: removed; it shipped in tools-v0.1.${floor} and a released gate cannot be removed`,
  removedWindow: (id: string, old: number, latest: number) =>
    `${id}: removed; it is at 0.1.${old}, at or below the latest release 0.1.${latest}, and no release tag lists it yet; a released gate cannot be removed`,
  claim: (id: string, patch: number, latest: number) =>
    `${id}: gate 0.1.${patch} is at or below the latest release 0.1.${latest} and no release tag lists it; a new gate must be above 0.1.${latest}`,
  unreleasedVia: (id: string, patch: number, latest: number) => `${id}: gate 0.1.${patch} is unreleased (latest 0.1.${latest}) and must carry no via`,
  floor: (id: string, patch: number, floor: number) => `${id}: lowering to 0.1.${patch} is refused; the floor is 0.1.${floor} (first listed by tools-v0.1.${floor})`,
  needsVia: (id: string, patch: number, floor: number, commit: string) =>
    `${id}: gate 0.1.${patch} is released (tools-v0.1.${floor}) and lowered; it needs via ${commit}`,
  wrongVia: (id: string, via: string, patch: number, commit: string) => `${id}: via ${via} is not the commit that introduced it at 0.1.${patch}; expected ${commit}`,
  releasedNoVia: (id: string, patch: number, floor: number) => `${id}: gate 0.1.${patch} is released (tools-v0.1.${floor}) and not lowered; it must carry no via`,
  belowFloor: (id: string, patch: number, floor: number) => `${id}: gate 0.1.${patch} is below its floor tools-v0.1.${floor}`,
  fetchTags: (base: number) => `no release tag for 0.1.${base} or 0.1.${base - 1}; fetch tags`,
  correction: (patch: number, floor: number, via: string) => `helper gate correction: OK (0.1.${patch} first in tools-v0.1.${floor} via ${via})`,
  removedNote: (id: string) => `removed gate ${id} (reported, not failed)`,
};

export function pretargeted(): { r: Repo; listed: string; release126: string; base: string } {
  const r = track(new Repo());
  r.release(99, [OTHER]);
  r.state(99, [OTHER, ["EARLY_HELPER", 127]]);
  const listed = r.commit("list EARLY_HELPER at 127 before the 126 release");
  const release126 = r.release(126, [OTHER, ["EARLY_HELPER", 127]]);
  r.release(127, [OTHER, ["EARLY_HELPER", 127]]);
  r.state(127, [OTHER, ["EARLY_HELPER", 130]]);
  const base = r.commit("raise EARLY_HELPER on main");
  return { r, listed, release126, base };
}

export function lowerTo(r: Repo, base: string, patch: number, via: string): Outcome {
  r.state(127, [OTHER, ["EARLY_HELPER", patch, via]]);
  r.commit("pr");
  return r.check(base);
}
