// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { appendFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { OTHER, Repo, without } from "./helper-gates-repo.testlib";
import { accepted, disposeAll, fresh, lowered, pr, refusedWith, say, track } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const TAP = "TAP_HELPER";

describe("a change that is refused", () => {
  test("FC-1 a lowered gate with no via is told which commit to cite", () => {
    const t = fresh();
    refusedWith(pr(t, 127, lowered(t, "-")), say.needsVia(TAP, 100, 100, t.intro));
  });

  test("FC-2 an unreleased gate with a via", () => {
    const t = fresh();
    refusedWith(pr(t, 127, [...t.rows, ["NEXT_HELPER", 128, t.intro]]), say.unreleasedVia("NEXT_HELPER", 128, 127));
  });

  test("FC-4 a base without the registry has no fallback", () => {
    const r = track(new Repo());
    r.release(99, null);
    r.release(127, null);
    const base = r.git("rev-parse", "HEAD");
    r.state(127, [OTHER]);
    r.commit("add the registry");
    const outcome = r.check(base);
    expect(outcome.code).toBe(1);
    expect(outcome.stderr).toContain(`base registry ${REGISTRY_PATH} is missing at ${base}`);
  });

  test("FC-6 a malformed registry line is an error, never skipped", () => {
    const t = fresh();
    const bad = ["TAP_HELPER\t100", "TAP_HELPER\t-1\t-", "TAP_HELPER\t100\tabc123", "TAP_HELPER\t100\tABCDEF1", "tap_helper\t100\t-", "TAP_HELPER\t0100\t-", ""];
    for (const line of bad) {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${line}\n`);
      t.repo.commit("pr");
      const outcome = t.repo.check(t.base);
      expect(outcome.code).toBe(1);
      expect(outcome.stderr).toStartWith(`HEAD:${REGISTRY_PATH}:2: `);
    }
  });

  test("FC-7 a commit from before the registry cannot be a via", () => {
    const t = fresh();
    refusedWith(pr(t, 127, lowered(t, t.pre)), say.wrongVia(TAP, t.pre, 100, t.intro));
  });

  test("FC-8 a gate listed before its release is attributed to its first listing, not to the release", () => {
    const build = () => {
      const r = track(new Repo());
      r.release(98, [OTHER]);
      r.state(98, [OTHER, ["PRE_HELPER", 100]]);
      const added = r.commit("add PRE_HELPER at 100 before the 99 release");
      r.release(99, [OTHER, ["PRE_HELPER", 100]]);
      const release100 = r.release(100, [OTHER, ["PRE_HELPER", 100]]);
      const base = r.release(127, [OTHER, ["PRE_HELPER", 120]]);
      return { r, added, release100, base };
    };
    const right = build();
    right.r.state(127, [OTHER, ["PRE_HELPER", 100, right.added]]);
    right.r.commit("pr");
    accepted(right.r.check(right.base));
    const wrong = build();
    wrong.r.state(127, [OTHER, ["PRE_HELPER", 100, wrong.release100]]);
    wrong.r.commit("pr");
    refusedWith(wrong.r.check(wrong.base), say.wrongVia("PRE_HELPER", wrong.release100, 100, wrong.added));
  });

  test("FC-9 a via that adds the gate cannot move it to another patch", () => {
    const t = fresh();
    refusedWith(pr(t, 127, [...without(t.rows, TAP), [TAP, 101, t.intro]]), say.floor(TAP, 101, 100));
  });

  test("FC-10 an unreadable tag is an error, never a fall back to HEAD", () => {
    const t = fresh();
    appendFileSync(join(t.repo.dir, ".git", "packed-refs"), "0123456789012345678901234567890123456789 refs/tags/tools-v0.1.110\n");
    const outcome = pr(t, 127, [...t.rows, ["NEW_HELPER", 128]]);
    refusedWith(outcome, "cannot read refs/tags/tools-v0.1.110^{commit}; the tag names a missing object");
    expect(outcome.stdout).not.toContain("OK");
  });

  test("FC-11 a cited commit that never lists the id", () => {
    const t = fresh();
    refusedWith(pr(t, 127, lowered(t, t.unrelated)), say.wrongVia(TAP, t.unrelated, 100, t.intro));
  });

  test("FC-12 the commit that first listed a gate in a release commit is its introduction, the next release is not", () => {
    const build = () => {
      const r = track(new Repo());
      r.release(98, [OTHER]);
      r.state(99, [OTHER, ["REL_HELPER", 100]]);
      const releaseCommit = r.commit("release 99 with REL_HELPER");
      r.tagOnly("tools-v0.1.99");
      const release100 = r.release(100, [OTHER, ["REL_HELPER", 100]]);
      const base = r.release(127, [OTHER, ["REL_HELPER", 120]]);
      return { r, releaseCommit, release100, base };
    };
    const right = build();
    right.r.state(127, [OTHER, ["REL_HELPER", 100, right.releaseCommit]]);
    right.r.commit("pr");
    accepted(right.r.check(right.base));
    const wrong = build();
    wrong.r.state(127, [OTHER, ["REL_HELPER", 100, wrong.release100]]);
    wrong.r.commit("pr");
    refusedWith(wrong.r.check(wrong.base), say.wrongVia("REL_HELPER", wrong.release100, 100, wrong.releaseCommit));
  });

  test("G-13 an id is never run by a shell", () => {
    const t = fresh();
    t.repo.write(REGISTRY_PATH, "OTHER_HELPER\t50\t-\nA;touch pwned\t1\t-\n");
    t.repo.commit("pr");
    const outcome = t.repo.check(t.base);
    expect(outcome.code).toBe(1);
    expect(outcome.stderr).toContain('bad id "A;touch pwned"');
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
    accepted(pr(t, 127, [...without(t.rows, TAP), [TAP, 129]]));
  });

  test("G-3 a file move and a registry reorder change nothing", () => {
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
    expect(outcome.stdout).toContain(say.correction(100, 100, t.intro));
  });

  test("G-6 a release that only has the legacy tag", () => {
    const r = track(new Repo());
    r.release(81, [OTHER], "rust-ci-v0.1.81");
    r.state(81, [OTHER, ["OLD_HELPER", 82]]);
    const added = r.commit("add OLD_HELPER at 82");
    r.release(82, [OTHER, ["OLD_HELPER", 82]], "rust-ci-v0.1.82");
    const base = r.release(127, [OTHER, ["OLD_HELPER", 90]]);
    r.state(127, [OTHER, ["OLD_HELPER", 82, added]]);
    r.commit("pr");
    accepted(r.check(base));
  });

  test("G-15 a gate that shipped earlier than a later raise is lowered back to its first release only", () => {
    const build = () => {
      const r = track(new Repo());
      const first = r.release(99, [OTHER, ["UP_HELPER", 99]]);
      r.state(99, [OTHER, ["UP_HELPER", 100]]);
      const raised = r.commit("raise UP_HELPER to 100");
      r.release(100, [OTHER, ["UP_HELPER", 100]]);
      const base = r.release(127, [OTHER, ["UP_HELPER", 120]]);
      return { r, first, raised, base };
    };
    const right = build();
    right.r.state(127, [OTHER, ["UP_HELPER", 99, right.first]]);
    right.r.commit("pr");
    accepted(right.r.check(right.base));
    const wrong = build();
    wrong.r.state(127, [OTHER, ["UP_HELPER", 100, wrong.raised]]);
    wrong.r.commit("pr");
    refusedWith(wrong.r.check(wrong.base), say.floor("UP_HELPER", 100, 99));
  });

  test("G-8 a deleted unreleased gate is reported and passes", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEXT_HELPER", 128]]);
    const base = t.repo.commit("add NEXT_HELPER unreleased");
    const outcome = pr(t, 127, t.rows, base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.removedNote("NEXT_HELPER"));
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
    refusedWith(t.repo.check(t.base), say.claim("NEW_HELPER", 128, 128));
  });

  test("G-14 a root commit can be the via", () => {
    const r = track(new Repo());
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
