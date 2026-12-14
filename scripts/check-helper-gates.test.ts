// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { tsv, without } from "./helper-gates-repo.testlib";
import type { Row } from "./helper-gates-repo.testlib";
import { disposeAll, fresh, lowered, pr, refusedIncluding, refusedWith, say, stderrLines } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const TAP = "TAP_HELPER";
const FILE = `HEAD:${REGISTRY_PATH}`;

describe("round 1 findings stay refused", () => {
  test("R1-1 a duplicate id is refused in either order, with one text", () => {
    const t = fresh();
    const good = ["TAP_HELPER\t100\t" + t.intro, "TAP_HELPER\t100\t0000000"];
    const outputs = [good, [...good].reverse()].map((order) => {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${order.join("\n")}\n`);
      t.repo.commit("pr");
      return t.repo.check(t.base);
    });
    refusedWith(outputs[0]!, `${FILE}:3: duplicate id TAP_HELPER`);
    expect(outputs[1]?.stderr).toBe(outputs[0]?.stderr ?? "");
  });

  test("R1-2 a gate has one via cell, and a comment marker is refused anywhere in crates", () => {
    const t = fresh();
    for (const row of [`TAP_HELPER\t100\t${t.intro},0000000`, `TAP_HELPER\t100\t${t.intro}\t0000000`]) {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${row}\n`);
      t.repo.commit("pr");
      const outcome = t.repo.check(t.base);
      expect(outcome.code).toBe(1);
      expect(stderrLines(outcome)).toHaveLength(1);
      expect(stderrLines(outcome)[0]).toStartWith(`${FILE}:2: `);
    }
    t.repo.write(REGISTRY_PATH, tsv(lowered(t, t.intro)));
    t.repo.write("crates/velnor-gen/src/tap.rs", "// helper-gate: first in tools-v0.1.100 via 0000000000\n// helper-gate: first in tools-v0.1.100 via 0000000001\npub const TAP: () = ();\n");
    t.repo.commit("pr");
    refusedWith(
      t.repo.check(t.base),
      "crates/velnor-gen/src/tap.rs:1: helper-gate: text is not allowed in crates",
      "crates/velnor-gen/src/tap.rs:2: helper-gate: text is not allowed in crates",
    );
  });

  test("R1-3 a gate id without a keyword is judged like any other", () => {
    const t = fresh();
    const rows = (via: string): Row[] => [...without(t.rows, "FIRST_ARCHIVE_RELEASE"), ["FIRST_ARCHIVE_RELEASE", 100, via]];
    refusedWith(pr(t, 127, rows("0000000")), say.floor("FIRST_ARCHIVE_RELEASE", 100, 127));
    refusedWith(pr(t, 127, rows(t.intro)), say.floor("FIRST_ARCHIVE_RELEASE", 100, 127));
  });

  test("R1-4 a via is a bare commit", () => {
    const t = fresh();
    for (const via of ["rust-ci-v0.1.111:19e135fac1", "first in rust-ci-v0.1.111 via 19e135fac1"]) {
      const outcome = pr(t, 127, lowered(t, via));
      expect(outcome.code).toBe(1);
      expect(stderrLines(outcome)).toHaveLength(1);
      expect(stderrLines(outcome)[0]).toMatch(new RegExp(`^${FILE.replace(/[.]/g, "\\.")}:\\d+: (malformed line|bad via )`));
    }
  });

  test("R1-5 a commit that only moved the gate is not its introduction", () => {
    const t = fresh();
    refusedWith(pr(t, 127, lowered(t, t.moved)), say.wrongVia(TAP, t.moved, 100, t.intro));
  });
});

describe("round 2 findings", () => {
  test("R2-1 a tagged release is judged by the tags, never by HEAD", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEW_HELPER", 127]]);
    const own = t.repo.commit("add NEW_HELPER at the tagged 127");
    refusedWith(pr(t, 127, [...t.rows, ["NEW_HELPER", 127, own]], t.base), say.claim("NEW_HELPER", 127, 127));
    const u = fresh();
    u.repo.state(128, [...without(u.rows, TAP), [TAP, 128]]);
    const raised = u.repo.commit("raise the gate to the in-progress 128");
    u.repo.state(128, [...without(u.rows, TAP), [TAP, 127, raised]]);
    u.repo.commit("lower it to the tagged 127 and cite the raise");
    refusedWith(u.repo.check(raised), say.floor(TAP, 127, 100));
  });

  test("R2-2 a block comment before a gate and a marker in a string are inert and refused", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap.rs", "#[rustfmt::skip]\n/* helper-gate: first in tools-v0.1.100 via 0000000000 */ pub const TAP: () = ();\n");
    t.repo.write("crates/velnor-gen/src/text.rs", 'pub const S: &str = "helper-gate: first in tools-v0.1.100 via 0000000000";\n');
    t.repo.commit("pr");
    refusedWith(
      t.repo.check(t.base),
      "crates/velnor-gen/src/tap.rs:2: helper-gate: text is not allowed in crates",
      "crates/velnor-gen/src/text.rs:1: helper-gate: text is not allowed in crates",
    );
  });

  test("R2-3 the order of the rows never changes the verdict", () => {
    const t = fresh();
    const rows: Row[] = [
      ...without(t.rows, TAP, "FIRST_ARCHIVE_RELEASE"),
      [TAP, 100],
      ["FIRST_ARCHIVE_RELEASE", 90],
      ["UNRELEASED_HELPER", 200, t.intro],
    ];
    let seed = 7;
    const next = (): number => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
    const verdicts = new Set<string>();
    for (let round = 0; round < 12; round++) {
      const shuffled = [...rows].sort(() => next() - 0.5);
      verdicts.add(JSON.stringify(pr(t, 127, shuffled)));
    }
    expect(verdicts.size).toBe(1);
    const only = JSON.parse([...verdicts][0] ?? "{}") as { code: number; stdout: string; stderr: string };
    refusedWith(
      only,
      say.floor("FIRST_ARCHIVE_RELEASE", 90, 127),
      say.needsVia(TAP, 100, 100, t.intro),
      say.unreleasedVia("UNRELEASED_HELPER", 200, 127),
    );
  });

  test("R2-4 a wrong via is not hidden by a right one", () => {
    const t = fresh();
    const pair = [`TAP_HELPER\t100\t${t.intro}`, `TAP_HELPER\t100\t${t.moved}`];
    const outputs = [pair, [...pair].reverse()].map((order) => {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${order.join("\n")}\n`);
      t.repo.commit("pr");
      return t.repo.check(t.base);
    });
    refusedWith(outputs[0]!, `${FILE}:3: duplicate id TAP_HELPER`);
    expect(outputs[1]?.stderr).toBe(outputs[0]?.stderr ?? "");
  });

  test("R2-5 a via belongs to its own row, and an unreleased gate carries none", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap.rs", "// helper-gate: first in tools-v0.1.128 via 0000000000\n#[allow(dead_code)]\npub const TAP: () = ();\n");
    const outcome = pr(t, 127, [...t.rows, ["NEXT_HELPER", 128, "0000000"]]);
    refusedIncluding(outcome, say.unreleasedVia("NEXT_HELPER", 128, 127), "crates/velnor-gen/src/tap.rs:1: helper-gate: text is not allowed in crates");
  });

  test("R2-6 a gate without a keyword, or renamed to drop it, is still judged", () => {
    const t = fresh();
    refusedWith(pr(t, 127, [...without(t.rows, "FIRST_ARCHIVE_RELEASE"), ["FIRST_ARCHIVE_RELEASE", 100]]), say.floor("FIRST_ARCHIVE_RELEASE", 100, 127));
    const u = fresh();
    refusedWith(
      pr(u, 127, [...without(u.rows, "SCOPED_HELPER"), ["SCOPED", 100]]),
      say.removedShipped("SCOPED_HELPER", 127),
      say.claim("SCOPED", 100, 127),
    );
  });

  test("R2-7 a lowering next to a raise is not excused, and a swap is two findings", () => {
    const t = fresh();
    const outcome = pr(t, 127, [...without(t.rows, "ALPHA_HELPER", "BRAVO_HELPER"), ["ALPHA_HELPER", 128], ["BRAVO_HELPER", 100]]);
    refusedWith(outcome, say.floor("BRAVO_HELPER", 100, 127));
    const s = fresh();
    refusedWith(
      pr(s, 127, [...without(s.rows, "ALPHA_HELPER", "BRAVO_HELPER"), ["ALPHA_HELPER", 120], ["BRAVO_HELPER", 100]]),
      say.belowFloor("ALPHA_HELPER", 120, 127),
      say.floor("BRAVO_HELPER", 100, 127),
    );
    const renamed = fresh();
    refusedWith(
      pr(renamed, 127, [...without(renamed.rows, "ALPHA_HELPER", "BRAVO_HELPER"), ["ALPHA2_HELPER", 100], ["BRAVO_HELPER", 100]]),
      say.claim("ALPHA2_HELPER", 100, 127),
      say.floor("BRAVO_HELPER", 100, 127),
      say.removedShipped("ALPHA_HELPER", 127),
    );
  });

  test("R2-8 a source path with a space changes nothing", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap gate.rs", "pub const TAP: () = ();\n");
    refusedWith(pr(t, 127, [...without(t.rows, TAP), [TAP, 100]]), say.needsVia(TAP, 100, 100, t.intro));
  });
});

