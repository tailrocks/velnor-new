// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { OTHER, Repo } from "./helper-gates-repo.testlib";
import type { Row } from "./helper-gates-repo.testlib";
import { accepted, disposeAll, refusedWith, say, track } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const TAP = "TAP_HELPER";

function untagged(): { repo: Repo; base: string } {
  const repo = track(new Repo());
  repo.release(99, null);
  repo.release(126, null);
  repo.release(127, null);
  repo.state(127, [OTHER, [TAP, 125]]);
  const base = repo.commit("main adds the registry with TAP_HELPER at 125");
  return { repo, base };
}

function pull(manifest: number, rows: readonly Row[]): ReturnType<Repo["check"]> {
  const { repo, base } = untagged();
  repo.state(manifest, rows);
  repo.commit("pr");
  return repo.check(base);
}

describe("a registry that no release tag carries yet", () => {
  test("D1 a raise above the latest release is accepted", () => {
    const outcome = pull(127, [OTHER, [TAP, 128]]);
    accepted(outcome);
    expect(outcome.stdout).toContain("helper gates: OK");
  });

  test("D2 the fail-closed side stays closed", () => {
    refusedWith(pull(127, [OTHER, [TAP, 126]]), say.claim(TAP, 126, 127));
    refusedWith(pull(127, [OTHER, [TAP, 128, "0123456789abcdef0123456789abcdef01234567"]]), say.unreleasedVia(TAP, 128, 127));
    refusedWith(pull(128, [OTHER, [TAP, 128]]), say.claim(TAP, 128, 128));
  });
});
