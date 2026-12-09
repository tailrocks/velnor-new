// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { Repo, timeline, tsv, without } from "./helper-gates-repo.testlib";
import type { Row, Timeline } from "./helper-gates-repo.testlib";

setDefaultTimeout(120_000);
const repos: Repo[] = [];
afterAll(() => repos.forEach((repo) => repo.dispose()));

function fresh(): Timeline {
  const made = timeline();
  repos.push(made.repo);
  return made;
}

function pr(t: Timeline, manifest: number, rows: readonly Row[]) {
  t.repo.state(manifest, rows);
  t.repo.commit("pr");
  return t.repo.check(t.base);
}

function refused(outcome: { code: number; stderr: string }, ...texts: string[]): void {
  expect(outcome.code).toBe(1);
  for (const text of texts) expect(outcome.stderr).toContain(text);
}

const lowered = (t: Timeline, via: string): Row[] => [...without(t.rows, "TAP_HELPER"), ["TAP_HELPER", 100, via]];

describe("round 1 findings stay refused", () => {
  test("R1-1 a duplicate id is refused in either order, with one text", () => {
    const t = fresh();
    const good = ["TAP_HELPER\t100\t" + t.intro, "TAP_HELPER\t100\t0000000"];
    const outputs = [good, [...good].reverse()].map((order) => {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${order.join("\n")}\n`);
      t.repo.commit("pr");
      return t.repo.check(t.base);
    });
    refused(outputs[0]!, "duplicate id TAP_HELPER");
    expect(outputs[1]?.stderr).toBe(outputs[0]?.stderr ?? "");
  });

  test("R1-2 a gate has one via cell, and a comment marker is refused anywhere in crates", () => {
    const t = fresh();
    for (const row of [`TAP_HELPER\t100\t${t.intro},0000000`, `TAP_HELPER\t100\t${t.intro}\t0000000`]) {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${row}\n`);
      t.repo.commit("pr");
      refused(t.repo.check(t.base), "helper-gates.tsv:2:");
    }
    t.repo.write(REGISTRY_PATH, tsv(lowered(t, t.intro)));
    t.repo.write("crates/velnor-gen/src/tap.rs", "// helper-gate: first in tools-v0.1.100 via 0000000000\n// helper-gate: first in tools-v0.1.100 via 0000000001\npub const TAP: () = ();\n");
    t.repo.commit("pr");
    refused(t.repo.check(t.base), "crates/velnor-gen/src/tap.rs:1: helper-gate: text is not allowed in crates");
  });

  test("R1-3 a gate id without a keyword is verified like any other", () => {
    const t = fresh();
    const rows = (via: string): Row[] => [...without(t.rows, "FIRST_ARCHIVE_RELEASE"), ["FIRST_ARCHIVE_RELEASE", 100, via]];
    refused(pr(t, 127, rows("0000000")), "FIRST_ARCHIVE_RELEASE: via 0000000 is not a commit in this checkout");
    refused(pr(t, 127, rows(t.intro)), `FIRST_ARCHIVE_RELEASE: via ${t.intro} does not list FIRST_ARCHIVE_RELEASE at 0.1.100`);
  });

  test("R1-4 a via is a bare commit, and the tools tag wins over the legacy tag", () => {
    const t = fresh();
    for (const via of ["rust-ci-v0.1.111:19e135fac1", "first in rust-ci-v0.1.111 via 19e135fac1"]) {
      refused(pr(t, 127, lowered(t, via)), "helper-gates.tsv:", "bad via");
    }
    const r = new Repo();
    repos.push(r);
    r.release(99, [["OTHER_HELPER", 50]]);
    r.release(100, [["OTHER_HELPER", 50]]);
    r.release(101, [["OTHER_HELPER", 50]]);
    r.state(101, [["OTHER_HELPER", 50], ["NEW_HELPER", 101]]);
    const added = r.commit("add NEW_HELPER");
    r.git("tag", "rust-ci-v0.1.101");
    const base = r.release(127, [["OTHER_HELPER", 50], ["NEW_HELPER", 101]]);
    r.state(127, [["OTHER_HELPER", 50], ["NEW_HELPER", 101, added]]);
    r.commit("pr");
    refused(r.check(base), "NEW_HELPER: via", "is not an ancestor of tools-v0.1.101");
  });

  test("R1-5 a commit that only moved the gate is not its introduction", () => {
    const t = fresh();
    refused(pr(t, 127, lowered(t, t.moved)), `TAP_HELPER: via ${t.moved} does not add TAP_HELPER (present in its parent)`);
  });
});

describe("round 2 findings", () => {
  test("R2-1 a tagged release is verified against the tag, never against HEAD", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEW_HELPER", 127]]);
    const own = t.repo.commit("add NEW_HELPER at the tagged 127");
    refused(pr(t, 127, [...t.rows, ["NEW_HELPER", 127, own]]), "NEW_HELPER: via", "is not an ancestor of tools-v0.1.127");
    const u = fresh();
    u.repo.state(128, [...without(u.rows, "TAP_HELPER"), ["TAP_HELPER", 128]]);
    u.repo.commit("raise the gate to the in-progress 128");
    const raised = u.repo.git("rev-parse", "HEAD");
    const outcome = (() => {
      u.repo.state(128, [...without(u.rows, "TAP_HELPER"), ["TAP_HELPER", 127, raised]]);
      u.repo.commit("lower it to the tagged 127 and cite the raise");
      return u.repo.check(raised);
    })();
    refused(outcome, "TAP_HELPER: via", "is not an ancestor of tools-v0.1.127");
  });

  test("R2-2 a block comment before a gate and a marker in a string are inert and refused", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap.rs", "#[rustfmt::skip]\n/* helper-gate: first in tools-v0.1.100 via 0000000000 */ pub const TAP: () = ();\n");
    t.repo.write("crates/velnor-gen/src/text.rs", 'pub const S: &str = "helper-gate: first in tools-v0.1.100 via 0000000000";\n');
    t.repo.commit("pr");
    refused(t.repo.check(t.base), "crates/velnor-gen/src/tap.rs:2: helper-gate:", "crates/velnor-gen/src/text.rs:1: helper-gate:");
  });

  test("R2-3 the order of the rows never changes the verdict", () => {
    const t = fresh();
    const rows: Row[] = [
      ...without(t.rows, "TAP_HELPER", "FIRST_ARCHIVE_RELEASE"),
      ["TAP_HELPER", 100],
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
    const only = JSON.parse([...verdicts][0] ?? "{}") as { code: number; stderr: string };
    refused(only, "FIRST_ARCHIVE_RELEASE: gate 0.1.90 is released", "TAP_HELPER: gate 0.1.100 is released", "UNRELEASED_HELPER: gate 0.1.200 is unreleased");
  });

  test("R2-4 a wrong via is not hidden by a right one", () => {
    const t = fresh();
    const pair = [`TAP_HELPER\t100\t${t.intro}`, `TAP_HELPER\t100\t${t.moved}`];
    const outputs = [pair, [...pair].reverse()].map((order) => {
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\n${order.join("\n")}\n`);
      t.repo.commit("pr");
      return t.repo.check(t.base);
    });
    refused(outputs[0]!, "duplicate id TAP_HELPER");
    expect(outputs[1]?.stderr).toBe(outputs[0]?.stderr ?? "");
  });

  test("R2-5 a via belongs to its own row, and an unreleased gate carries none", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap.rs", "// helper-gate: first in tools-v0.1.128 via 0000000000\n#[allow(dead_code)]\npub const TAP: () = ();\n");
    const rows: Row[] = [...t.rows, ["NEXT_HELPER", 128, "0000000"]];
    refused(pr(t, 127, rows), "NEXT_HELPER: gate 0.1.128 is unreleased (latest tools-v0.1.127) and must carry no via", "crates/velnor-gen/src/tap.rs:1: helper-gate:");
  });

  test("R2-6 a gate without a keyword, or renamed to drop it, still needs its via", () => {
    const t = fresh();
    refused(pr(t, 127, [...without(t.rows, "FIRST_ARCHIVE_RELEASE"), ["FIRST_ARCHIVE_RELEASE", 100]]), "FIRST_ARCHIVE_RELEASE: gate 0.1.100 is released (tools-v0.1.127) and changed; it needs via <commit>");
    const u = fresh();
    const outcome = pr(u, 127, [...without(u.rows, "SCOPED_HELPER"), ["SCOPED", 100]]);
    refused(outcome, "SCOPED: gate 0.1.100 is released (tools-v0.1.127) and changed; it needs via <commit>");
    expect(outcome.stdout).toContain("removed gate SCOPED_HELPER (reported, not failed)");
  });

  test("R2-7 a lowering next to a raise is not excused, and a swap is two findings", () => {
    const t = fresh();
    const outcome = pr(t, 127, [...without(t.rows, "ALPHA_HELPER", "BRAVO_HELPER"), ["ALPHA_HELPER", 128], ["BRAVO_HELPER", 100]]);
    refused(outcome, "BRAVO_HELPER: gate 0.1.100 is released (tools-v0.1.127) and changed; it needs via <commit>");
    expect(outcome.stderr).not.toContain("ALPHA_HELPER");
    const s = fresh();
    const swapped = pr(s, 127, [...without(s.rows, "ALPHA_HELPER", "BRAVO_HELPER"), ["ALPHA_HELPER", 120], ["BRAVO_HELPER", 100]]);
    expect(swapped.stderr.trim().split("\n")).toHaveLength(2);
    const renamed = fresh();
    const both = pr(renamed, 127, [...without(renamed.rows, "ALPHA_HELPER", "BRAVO_HELPER"), ["ALPHA2_HELPER", 100], ["BRAVO_HELPER", 100]]);
    refused(both, "ALPHA2_HELPER: gate 0.1.100 is released", "BRAVO_HELPER: gate 0.1.100 is released");
    expect(both.stdout).toContain("removed gate ALPHA_HELPER");
  });

  test("R2-8 a source path with a space changes nothing", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/tap gate.rs", "pub const TAP: () = ();\n");
    refused(pr(t, 127, [...without(t.rows, "TAP_HELPER"), ["TAP_HELPER", 100]]), "TAP_HELPER: gate 0.1.100 is released");
  });
});
