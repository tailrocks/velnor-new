// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import type { Row } from "./helper-gates-repo.testlib";
import { accepted, disposeAll, fresh, refusedWith, say, stderrLines } from "./helper-gates-harness.testlib";
import type { Outcome } from "./helper-gates-repo.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const NEW = "NEWGATE_HELPER";
const NOT_ANCESTOR = "not an ancestor";

function refusedAsOffBase(outcome: Outcome, tag: string): void {
  expect(outcome.code).toBe(1);
  const lines = stderrLines(outcome).filter((line) => line.includes(NEW));
  expect(lines.length).toBeGreaterThan(0);
  for (const line of lines) {
    expect(line).toContain(tag);
    expect(line).toContain(NOT_ANCESTOR);
  }
}

describe("decision 4: a release tag fixes a floor only when it is in the base's history", () => {
  test("A-1 lowering to a patch that only a side-branch tag lists is refused", () => {
    const t = fresh();
    t.repo.git("checkout", "-q", "-b", "side");
    t.repo.state(128, [...t.rows, [NEW, 128]]);
    const side = t.repo.commit("side lists NEWGATE at 128");
    t.repo.git("tag", "tools-v0.1.128");
    t.repo.git("checkout", "-q", "main");
    t.repo.state(127, [...t.rows, [NEW, 130]]);
    const base = t.repo.commit("main lists NEWGATE at 130");
    t.repo.state(127, [...t.rows, [NEW, 128, side]]);
    t.repo.commit("pr lowers NEWGATE to 128");
    refusedAsOffBase(t.repo.check(base), "tools-v0.1.128");
  });

  test("A-2 the same lowering is accepted when the tag is an ancestor of the base", () => {
    const t = fresh();
    t.repo.state(128, [...t.rows, [NEW, 128]]);
    const intro = t.repo.commit("main lists NEWGATE at 128");
    t.repo.git("tag", "tools-v0.1.128");
    t.repo.state(128, [...t.rows, [NEW, 130]]);
    const base = t.repo.commit("main raises NEWGATE to 130");
    t.repo.state(128, [...t.rows, [NEW, 128, intro]]);
    t.repo.commit("pr lowers NEWGATE to 128");
    const outcome = t.repo.check(base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.correction(128, 128, intro));
  });

  test("A-3 the base commit itself counts as in the base's history, one commit past it does not", () => {
    const own = fresh();
    own.repo.state(128, [...own.rows, [NEW, 128]]);
    const base = own.repo.commit("main lists NEWGATE at 128");
    own.repo.git("tag", "tools-v0.1.128");
    own.repo.state(128, own.rows);
    own.repo.commit("pr removes NEWGATE");
    refusedWith(own.repo.check(base), say.removedShipped(NEW, 128));

    const past = fresh();
    past.repo.state(127, [...past.rows, [NEW, 130]]);
    const pastBase = past.repo.commit("main lists NEWGATE at 130");
    past.repo.git("checkout", "-q", "-b", "side");
    past.repo.state(128, [...past.rows, [NEW, 128]]);
    past.repo.commit("a descendant of the base lists NEWGATE at 128");
    past.repo.git("tag", "tools-v0.1.128");
    past.repo.git("checkout", "-q", "main");
    past.repo.state(127, past.rows);
    past.repo.commit("pr removes NEWGATE");
    refusedAsOffBase(past.repo.check(pastBase), "tools-v0.1.128");
  });

  test("A-4 adding a gate that only a side-branch tag lists is refused too", () => {
    const t = fresh();
    t.repo.git("checkout", "-q", "-b", "side");
    t.repo.state(128, [...t.rows, [NEW, 128]]);
    t.repo.commit("side lists NEWGATE at 128");
    t.repo.git("tag", "tools-v0.1.128");
    t.repo.git("checkout", "-q", "main");
    const added: Row[] = [...t.rows, [NEW, 130]];
    t.repo.state(127, added);
    t.repo.commit("pr adds NEWGATE at 130");
    refusedAsOffBase(t.repo.check(t.base), "tools-v0.1.128");
  });
});
