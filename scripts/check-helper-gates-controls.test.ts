// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { OTHER, Repo, timeline, without } from "./helper-gates-repo.testlib";
import type { Row, Timeline } from "./helper-gates-repo.testlib";

setDefaultTimeout(120_000);
const repos: Repo[] = [];
afterAll(() => repos.forEach((repo) => repo.dispose()));

function fresh(): Timeline {
  const made = timeline();
  repos.push(made.repo);
  return made;
}

function pr(t: Timeline, manifest: number, rows: readonly Row[], base = t.base) {
  t.repo.state(manifest, rows);
  t.repo.commit("pr");
  return t.repo.check(base);
}

function refused(outcome: { code: number; stderr: string }, ...texts: string[]): void {
  expect(outcome.code).toBe(1);
  for (const text of texts) expect(outcome.stderr).toContain(text);
}

function accepted(outcome: { code: number; stderr: string }): void {
  expect(outcome.stderr).toBe("");
  expect(outcome.code).toBe(0);
}

const lowered = (t: Timeline, via: string): Row[] => [...without(t.rows, "TAP_HELPER"), ["TAP_HELPER", 100, via]];

describe("a change that is refused", () => {
  test("FC-1 a lowered gate with no via", () => {
    const t = fresh();
    refused(pr(t, 127, lowered(t, "-")), "TAP_HELPER: gate 0.1.100 is released (tools-v0.1.127) and changed; it needs via <commit>");
  });

  test("FC-2 an unreleased gate with a via", () => {
    const t = fresh();
    refused(pr(t, 127, [...t.rows, ["NEXT_HELPER", 128, t.intro]]), "NEXT_HELPER: gate 0.1.128 is unreleased");
  });

  test("FC-3 a bump leaves an unchanged in-range gate unstamped", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEXT_HELPER", 128]]);
    const base = t.repo.commit("add NEXT_HELPER unreleased");
    refused(pr(t, 128, [...t.rows, ["NEXT_HELPER", 128]], base), "NEXT_HELPER: version bump to 0.1.128 stamps gate 0.1.128 and needs a verified via");
  });

  test("FC-4 a base without the registry has no fallback", () => {
    const r = new Repo();
    repos.push(r);
    r.release(99, null);
    r.release(127, null);
    const base = r.git("rev-parse", "HEAD");
    r.state(127, [OTHER]);
    r.commit("add the registry");
    refused(r.check(base), "base registry crates/velnor-gen/helper-gates.tsv is missing at");
  });

  test("FC-5 a release with no tag asks for a fetch", () => {
    const t = fresh();
    refused(pr(t, 127, [...t.rows, ["NEW_HELPER", 110, t.intro]]), "NEW_HELPER: no tag for 0.1.110; fetch tags");
  });

  test("FC-6 a malformed registry line is an error, never skipped", () => {
    const t = fresh();
    const bad = ["TAP_HELPER\t100", "TAP_HELPER\t-1\t-", "TAP_HELPER\t100\tabc123", "TAP_HELPER\t100\tABCDEF1", "tap_helper\t100\t-", "TAP_HELPER\t0100\t-", ""];
    for (const line of bad) {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${line}\n`);
      t.repo.commit("pr");
      refused(t.repo.check(t.base), "helper-gates.tsv:2:");
    }
  });

  test("FC-7 a commit from before the registry cannot be a via", () => {
    const t = fresh();
    refused(pr(t, 127, lowered(t, t.pre)), `TAP_HELPER: via ${t.pre} has no registry to verify against`);
  });

  test("FC-8 a via already in the previous release is refused, and a pre-targeted gate is not", () => {
    const build = (manifestAtPrevious: number): { r: Repo; added: string; base: string } => {
      const r = new Repo();
      repos.push(r);
      r.release(98, [OTHER]);
      r.state(98, [OTHER, ["PRE_HELPER", 100]]);
      const added = r.commit("add PRE_HELPER at 100 before the 99 release");
      r.state(manifestAtPrevious, [OTHER, ["PRE_HELPER", 100]]);
      r.commit("release 99");
      r.git("tag", "tools-v0.1.99");
      r.release(100, [OTHER, ["PRE_HELPER", 100]]);
      const base = r.release(127, [OTHER, ["PRE_HELPER", 120]]);
      r.state(127, [OTHER, ["PRE_HELPER", 100, added]]);
      r.commit("pr");
      return { r, added, base };
    };
    const early = build(100);
    refused(early.r.check(early.base), `PRE_HELPER: via ${early.added} is already in tools-v0.1.99`);
    const normal = build(99);
    accepted(normal.r.check(normal.base));
  });

  test("FC-9 a via that adds the gate at another patch", () => {
    const t = fresh();
    refused(pr(t, 127, [...without(t.rows, "TAP_HELPER"), ["TAP_HELPER", 101, t.intro]]), `TAP_HELPER: via ${t.intro} lists patch 100, not 101`);
  });

  test("FC-10 an unreadable tag is an error, never a fall back to HEAD", () => {
    const t = fresh();
    appendFileSync(join(t.repo.dir, ".git", "packed-refs"), "0123456789012345678901234567890123456789 refs/tags/tools-v0.1.110\n");
    const outcome = pr(t, 127, [...t.rows, ["NEW_HELPER", 110, t.intro]]);
    refused(outcome, "tools-v0.1.110");
    expect(outcome.stdout).not.toContain("OK");
  });

  test("FC-11 a cited commit that never lists the id", () => {
    const t = fresh();
    refused(pr(t, 127, lowered(t, t.unrelated)), `TAP_HELPER: via ${t.unrelated} does not list TAP_HELPER at 0.1.100`);
  });

  test("FC-12 a via that is the previous release commit", () => {
    const r = new Repo();
    repos.push(r);
    r.release(98, [OTHER]);
    r.state(99, [OTHER, ["REL_HELPER", 100]]);
    const releaseCommit = r.commit("release 99 with REL_HELPER");
    r.git("tag", "tools-v0.1.99");
    r.release(100, [OTHER, ["REL_HELPER", 100]]);
    const base = r.release(127, [OTHER, ["REL_HELPER", 120]]);
    r.state(127, [OTHER, ["REL_HELPER", 100, releaseCommit]]);
    r.commit("pr");
    refused(r.check(base), `REL_HELPER: via ${releaseCommit} is already in tools-v0.1.99`);
  });

  test("G-13 an id is never run by a shell", () => {
    const t = fresh();
    t.repo.write(REGISTRY_PATH, "OTHER_HELPER\t50\t-\nA;touch pwned\t1\t-\n");
    t.repo.commit("pr");
    refused(t.repo.check(t.base), "bad id");
    expect(existsSync(join(t.repo.dir, "pwned"))).toBe(false);
  });
});

describe("a change that is accepted", () => {
  test("G-1 a new gate above the released version needs no via", () => {
    const t = fresh();
    accepted(pr(t, 127, [...t.rows, ["NEW_HELPER", 128]]));
  });

  test("G-2 a gate raised to an unreleased version", () => {
    const t = fresh();
    accepted(pr(t, 127, [...without(t.rows, "TAP_HELPER"), ["TAP_HELPER", 129]]));
  });

  test("G-3 a ident rename, a file move and a registry reorder change nothing", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap.rs", "pub const TAP: () = ();\n");
    t.repo.commit("add a source file");
    t.repo.git("mv", "crates/velnor-gen/src/tap.rs", "crates/velnor-gen/src/tap_renamed.rs");
    accepted(pr(t, 127, [...t.rows].reverse()));
  });

  test("G-4 a correction that cites the commit that added the gate", () => {
    const t = fresh();
    const outcome = pr(t, 127, lowered(t, t.intro));
    accepted(outcome);
    expect(outcome.stdout).toContain(`helper gate correction: OK (0.1.100 first in tools-v0.1.100 via ${t.intro})`);
  });

  test("G-5 a gate added for the in-progress release is stamped at the bump", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEXT_HELPER", 128]]);
    const added = t.repo.commit("add NEXT_HELPER unreleased");
    accepted(pr(t, 128, [...t.rows, ["NEXT_HELPER", 128, added]]));
  });

  test("G-6 a release that only has the legacy tag", () => {
    const r = new Repo();
    repos.push(r);
    r.release(81, [OTHER], "rust-ci-v0.1.81");
    r.state(81, [OTHER, ["OLD_HELPER", 82]]);
    const added = r.commit("add OLD_HELPER at 82");
    r.release(82, [OTHER, ["OLD_HELPER", 82]], "rust-ci-v0.1.82");
    const base = r.release(127, [OTHER, ["OLD_HELPER", 90]]);
    r.state(127, [OTHER, ["OLD_HELPER", 82, added]]);
    r.commit("pr");
    accepted(r.check(base));
  });

  test("G-15 a correction that cites the commit that raised the gate to its release", () => {
    const r = new Repo();
    repos.push(r);
    r.release(99, [OTHER, ["UP_HELPER", 99]]);
    r.state(99, [OTHER, ["UP_HELPER", 100]]);
    const raised = r.commit("raise UP_HELPER to 100");
    r.release(100, [OTHER, ["UP_HELPER", 100]]);
    const base = r.release(127, [OTHER, ["UP_HELPER", 120]]);
    r.state(127, [OTHER, ["UP_HELPER", 100, raised]]);
    r.commit("pr");
    accepted(r.check(base));
  });

  test("G-8 a deleted gate is reported and passes", () => {
    const t = fresh();
    const outcome = pr(t, 127, without(t.rows, "SCOPED_HELPER"));
    accepted(outcome);
    expect(outcome.stdout).toContain("removed gate SCOPED_HELPER (reported, not failed)");
  });

  test("G-9 an unchanged registry passes", () => {
    const t = fresh();
    accepted(pr(t, 127, t.rows));
  });

  test("G-10 helper-gate text outside crates is not refused", () => {
    const t = fresh();
    t.repo.write("docs/notes.md", "helper-gate: first in tools-v0.1.100 via 0000000\n");
    accepted(pr(t, 127, t.rows));
  });

  test("G-11 a release tagged between the PR run and the queue run rejects an unmarked gate", () => {
    const t = fresh();
    accepted(pr(t, 127, [...t.rows, ["NEW_HELPER", 128]]));
    t.repo.git("tag", "tools-v0.1.128", t.base);
    refused(t.repo.check(t.base), "NEW_HELPER: gate 0.1.128 is released (tools-v0.1.128) and changed; it needs via <commit>");
  });

  test("G-14 a root commit can be the via", () => {
    const r = new Repo();
    repos.push(r);
    r.state(98, [OTHER, ["ROOT_HELPER", 99]]);
    const root = r.commit("root adds ROOT_HELPER at 99");
    r.release(98, [OTHER, ["ROOT_HELPER", 99]]);
    r.release(99, [OTHER, ["ROOT_HELPER", 99]]);
    const base = r.release(127, [OTHER, ["ROOT_HELPER", 120]]);
    r.state(127, [OTHER, ["ROOT_HELPER", 99, root]]);
    r.commit("pr");
    accepted(r.check(base));
  });
});

describe("the helper gates job", () => {
  const workflow = readFileSync(join(import.meta.dir, "..", ".github", "workflows", "repository-checks.yml"), "utf8");
  const job = (Bun.YAML.parse(workflow) as { jobs: Record<string, { if?: string; steps: { name?: string; env?: Record<string, string>; run?: string }[] }> }).jobs["helper-gates"];

  test("G-12 the job runs for a merge_group event", () => {
    expect(job?.if ?? "").toContain("merge_group");
  });

  test("the job reads the pinned config only because it never runs a fork", () => {
    const env = (Bun.YAML.parse(workflow) as { jobs: Record<string, { env?: Record<string, string> }> }).jobs["helper-gates"]?.env;
    expect(env?.MISE_NO_CONFIG).toBe("0");
    expect(env?.MISE_LOCKFILE).toBe("1");
    expect(job?.if ?? "").toContain("github.event.pull_request.head.repo.full_name == github.repository");
  });

  test("G-12 the checker gets the base ref of the PR or of the merge group", () => {
    const step = job?.steps.find((candidate) => candidate.name === "Check the added gates against the base");
    expect(step?.env?.BASE_REF).toBe("${{ github.event.merge_group.base_ref || github.base_ref }}");
    expect(step?.run).toContain('bun scripts/check-helper-gates.ts "origin/${BASE_REF#refs/heads/}"');
  });
});
