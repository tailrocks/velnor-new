// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { OTHER, Repo, without } from "./helper-gates-repo.testlib";
import type { Row } from "./helper-gates-repo.testlib";
import { accepted, disposeAll, fresh, lowered, lowerTo, pr, pretargeted, refusedWith, say, track } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const TAP = "TAP_HELPER";

describe("the floor is computed from release tags only", () => {
  test("F-1 the floor is the lowest tag that lists the gate, not the last", () => {
    const t = fresh();
    const outcome = pr(t, 127, lowered(t, t.intro));
    accepted(outcome);
    expect(outcome.stdout).toContain(say.correction(100, 100, t.intro));
    const u = fresh();
    refusedWith(pr(u, 127, [...without(u.rows, TAP), [TAP, 101, u.intro]]), say.floor(TAP, 101, 100));
  });

  test("F-2 a gate at the manifest patch with no tag is refused, with or without a PR commit as its via", () => {
    for (const withVia of [false, true]) {
      const t = fresh();
      t.repo.state(128, t.rows);
      const base = t.repo.commit("manifest 128 lands, no tag yet");
      t.repo.state(128, [...t.rows, ["NEXT_HELPER", 128]]);
      const own = t.repo.commit("add NEXT_HELPER at 128");
      const rows: Row[] = [...t.rows, withVia ? ["NEXT_HELPER", 128, own] : ["NEXT_HELPER", 128]];
      refusedWith(pr(t, 128, rows, base), say.claim("NEXT_HELPER", 128, 128));
    }
  });

  test("F-3 a patch above the tag number does not count, and the search for the commit starts at the first listing", () => {
    const { r, listed, base } = pretargeted();
    refusedWith(lowerTo(r, base, 126, listed), say.floor("EARLY_HELPER", 126, 127));
    const again = pretargeted();
    accepted(lowerTo(again.r, again.base, 127, again.listed));
  });

  test("F-4 a malformed registry at a tag is an error naming the tag, and a tag without one is skipped", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.write(REGISTRY_PATH, "BAD\n");
    r.state(100, null);
    r.commit("release 100 with a broken registry");
    r.tagOnly("tools-v0.1.100");
    const base = r.release(127, [OTHER]);
    r.state(127, [OTHER, ["NEW_HELPER", 128]]);
    r.commit("pr");
    const outcome = r.check(base);
    refusedWith(outcome, `tools-v0.1.100:${REGISTRY_PATH}:1: malformed line, want id, patch and via separated by tabs`);
  });

  test("F-5 a manifest bump without its tag already closes that patch, before and after the tag appears", () => {
    const t = fresh();
    t.repo.state(128, t.rows);
    const base = t.repo.commit("manifest 128 lands, no tag yet");
    accepted(pr(t, 128, [...t.rows, ["NEXT_HELPER", 129]], base));
    const u = fresh();
    u.repo.state(128, u.rows);
    const ubase = u.repo.commit("manifest 128 lands, no tag yet");
    refusedWith(pr(u, 128, [...u.rows, ["NEXT_HELPER", 128]], ubase), say.claim("NEXT_HELPER", 128, 128));
    u.repo.git("tag", "tools-v0.1.128", ubase);
    refusedWith(u.repo.check(ubase), say.claim("NEXT_HELPER", 128, 128));
  });

  test("F-6 the tools tag wins over the legacy tag of the same number", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.release(100, [OTHER]);
    r.release(101, [OTHER]);
    r.state(101, [OTHER, ["NEW_HELPER", 101]]);
    const added = r.commit("add NEW_HELPER at 101");
    r.tagOnly("rust-ci-v0.1.101");
    r.release(127, [OTHER, ["NEW_HELPER", 101]]);
    r.state(127, [OTHER, ["NEW_HELPER", 110]]);
    const base = r.commit("raise NEW_HELPER on main");
    r.state(127, [OTHER, ["NEW_HELPER", 101, added]]);
    r.commit("pr");
    refusedWith(r.check(base), say.floor("NEW_HELPER", 101, 127));
  });

  test("F-7 sparse tags: the range starts at the tag before the first listing, and a root commit can be the via", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.release(101, [OTHER]);
    r.state(101, [OTHER, ["MID_HELPER", 126]]);
    const added = r.commit("add MID_HELPER at 126");
    r.release(126, [OTHER, ["MID_HELPER", 126]]);
    r.release(127, [OTHER, ["MID_HELPER", 126]]);
    r.state(127, [OTHER, ["MID_HELPER", 130]]);
    const base = r.commit("raise MID_HELPER on main");
    r.state(127, [OTHER, ["MID_HELPER", 126, added]]);
    r.commit("pr");
    accepted(r.check(base));
  });

  test("F-9 an annotated tag and a lightweight tag give the same floor", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.state(99, [OTHER, ["ANNO_HELPER", 100]]);
    const added = r.commit("add ANNO_HELPER at 100");
    r.state(100, [OTHER, ["ANNO_HELPER", 100]]);
    r.commit("release 100");
    r.git("tag", "-a", "-m", "release", "tools-v0.1.100");
    r.release(127, [OTHER, ["ANNO_HELPER", 120]]);
    r.state(127, [OTHER, ["ANNO_HELPER", 100, added]]);
    r.commit("pr");
    accepted(r.check(r.git("rev-parse", "HEAD~1")));
  });

  test("F-10 a checkout without tags fails closed and asks for a fetch, for an addition and for a lowering", () => {
    const t = fresh();
    for (const tag of t.repo.git("tag", "-l").split("\n")) t.repo.git("tag", "-d", tag);
    refusedWith(pr(t, 127, [...t.rows, ["NEW_HELPER", 128]]), say.fetchTags(127));
    const u = fresh();
    for (const tag of u.repo.git("tag", "-l").split("\n")) u.repo.git("tag", "-d", tag);
    refusedWith(pr(u, 127, lowered(u, u.intro)), say.fetchTags(127));
  });

  test("F-14 a tag that names a missing object is an error naming the tag, not a silent skip", () => {
    const t = fresh();
    accepted(pr(t, 127, t.rows));
    t.repo.write(".git/refs/tags/tools-v0.1.128", "1111111111111111111111111111111111111111\n");
    refusedWith(t.repo.check(t.base), "cannot read refs/tags/tools-v0.1.128^{commit}; the tag names a missing object");
  });

  test("F-11 a gate first recorded by a tag after untagged releases has that later tag as its floor", () => {
    const r = track(new Repo());
    r.release(99, null);
    r.release(127, null);
    r.state(127, [OTHER, ["PRE_HELPER", 120]]);
    const added = r.commit("add PRE_HELPER at 120");
    r.release(128, [OTHER, ["PRE_HELPER", 120]]);
    r.state(128, [OTHER, ["PRE_HELPER", 125]]);
    const base = r.commit("raise PRE_HELPER on main");
    r.state(128, [OTHER, ["PRE_HELPER", 120, added]]);
    r.commit("lower");
    refusedWith(r.check(base), say.floor("PRE_HELPER", 120, 128));
    r.state(128, [OTHER]);
    r.commit("remove");
    refusedWith(r.check(base), say.removedShipped("PRE_HELPER", 128));
    r.state(128, [OTHER, ["PRE_HELPER", 128]]);
    r.commit("raise to the floor");
    accepted(r.check(base));
  });

  test("F-12 a tag newer than both manifests still closes its patch", () => {
    const t = fresh();
    t.repo.release(128, t.rows);
    t.repo.state(127, t.rows);
    const base = t.repo.commit("manifest back at 127");
    refusedWith(pr(t, 127, [...t.rows, ["NEXT_HELPER", 128]], base), say.claim("NEXT_HELPER", 128, 128));
  });

  test("F-13 the head manifest cannot hide the base manifest", () => {
    const t = fresh();
    t.repo.state(128, t.rows);
    const base = t.repo.commit("manifest 128 lands, no tag yet");
    refusedWith(pr(t, 1, [...t.rows, ["NEXT_HELPER", 128]], base), say.claim("NEXT_HELPER", 128, 128));
  });
});

describe("rule 1: a released gate cannot be removed", () => {
  test("T1-1 deleting a released gate is refused with its floor tag, and an untouched registry passes", () => {
    const t = fresh();
    refusedWith(pr(t, 127, without(t.rows, TAP)), say.removedShipped(TAP, 100));
    const u = fresh();
    accepted(pr(u, 127, u.rows));
  });

  test("T1-2 deleting every gate but one gives one finding per gate", () => {
    const t = fresh();
    refusedWith(
      pr(t, 127, [OTHER]),
      say.removedShipped("ALPHA_HELPER", 127),
      say.removedShipped("BRAVO_HELPER", 127),
      say.removedShipped("rust-ci:lint.tools@alint", 127),
      say.removedShipped("FIRST_ARCHIVE_RELEASE", 127),
      say.removedShipped("SCOPED_HELPER", 127),
      say.removedShipped(TAP, 100),
    );
  });

  test("T1-3 deleting a gate and adding another at the release patch is two findings", () => {
    const t = fresh();
    refusedWith(
      pr(t, 127, [...without(t.rows, "FIRST_ARCHIVE_RELEASE"), ["RENAMED_GATE", 127]]),
      say.removedShipped("FIRST_ARCHIVE_RELEASE", 127),
      say.claim("RENAMED_GATE", 127, 127),
    );
  });

  test("T1-4 a rename at the same patch is a removal and a claim", () => {
    const t = fresh();
    refusedWith(
      pr(t, 127, [...without(t.rows, "ALPHA_HELPER"), ["ALPHA2_HELPER", 100]]),
      say.removedShipped("ALPHA_HELPER", 127),
      say.claim("ALPHA2_HELPER", 100, 127),
    );
  });

  test("T1-5 an unreleased gate can be removed and the removal is reported", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEXT_HELPER", 128]]);
    const base = t.repo.commit("add NEXT_HELPER unreleased");
    const outcome = pr(t, 127, t.rows, base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.removedNote("NEXT_HELPER"));
  });

  test("T1-6 a gate at or below the latest release that no tag lists yet counts as released", () => {
    const r = track(new Repo());
    r.release(99, null);
    r.release(127, null);
    r.state(127, [OTHER, ["WINDOW_HELPER", 50], ["FUTURE_HELPER", 130]]);
    const base = r.commit("registry lands");
    r.state(127, [OTHER, ["FUTURE_HELPER", 130]]);
    r.commit("remove WINDOW_HELPER");
    refusedWith(r.check(base), say.removedWindow("WINDOW_HELPER", 50, 127));
    r.state(127, [OTHER, ["WINDOW_HELPER", 50]]);
    r.commit("remove FUTURE_HELPER");
    const outcome = r.check(base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.removedNote("FUTURE_HELPER"));
  });

  test("T1-7 removing a row and adding it back unchanged is no change", () => {
    const t = fresh();
    t.repo.state(127, without(t.rows, TAP));
    t.repo.commit("remove");
    accepted(pr(t, 127, t.rows));
  });

  test("T1-9 a registry deleted at HEAD is refused", () => {
    const t = fresh();
    t.repo.git("rm", "-q", REGISTRY_PATH);
    t.repo.commit("delete the registry");
    refusedWith(t.repo.check(t.base), `HEAD:${REGISTRY_PATH}:1: empty registry`);
  });

  test("T1-10 a config key row is a gate like any other, released or in the window", () => {
    const t = fresh();
    refusedWith(pr(t, 127, without(t.rows, "rust-ci:lint.tools@alint")), say.removedShipped("rust-ci:lint.tools@alint", 127));
    const r = track(new Repo());
    r.release(99, null);
    r.release(127, null);
    r.state(127, [OTHER, ["release:binaries.attest", 60]]);
    const base = r.commit("registry lands");
    r.state(127, [OTHER]);
    r.commit("remove the key row");
    refusedWith(r.check(base), say.removedWindow("release:binaries.attest", 60, 127));
  });
});

