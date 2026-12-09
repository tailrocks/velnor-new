// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { OTHER, Repo, tsv, without } from "./helper-gates-repo.testlib";
import type { Row, Timeline } from "./helper-gates-repo.testlib";
import { accepted, disposeAll, fresh, lowered, lowerTo, pr, pretargeted, refusedWith, say, stderrLines, track, withRow } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const TAP = "TAP_HELPER";

describe("rule 2: a released gate is lowered only to its floor, citing the commit that introduced it", () => {
  test("T2-2 lowering to the floor with no via names the expected commit", () => {
    const t = fresh();
    refusedWith(pr(t, 127, lowered(t, "-")), say.needsVia(TAP, 100, 100, t.intro));
  });

  test("T2-3 lowering to anything but the floor is refused, with the right via", () => {
    for (const patch of [99, 101]) {
      const t = fresh();
      refusedWith(pr(t, 127, [...without(t.rows, TAP), [TAP, patch, t.intro]]), say.floor(TAP, patch, 100));
    }
  });

  test("T2-3c a gate raised before the tag is not lowered to its first listing", () => {
    const r = track(new Repo());
    r.release(98, [OTHER]);
    r.state(98, [OTHER, ["MOVE_HELPER", 100]]);
    const first = r.commit("add MOVE_HELPER at 100");
    r.state(99, [OTHER, ["MOVE_HELPER", 105]]);
    r.commit("raise MOVE_HELPER to 105");
    r.release(100, [OTHER, ["MOVE_HELPER", 105]]);
    const base = r.release(127, [OTHER, ["MOVE_HELPER", 120]]);
    r.state(127, [OTHER, ["MOVE_HELPER", 100, first]]);
    r.commit("pr");
    refusedWith(r.check(base), say.floor("MOVE_HELPER", 100, 127));
  });

  test("T2-3d a gate dropped before the tag has no floor to be lowered to", () => {
    const r = track(new Repo());
    r.release(98, [OTHER]);
    r.state(98, [OTHER, ["DROPPED_HELPER", 100]]);
    const first = r.commit("add DROPPED_HELPER at 100");
    r.release(100, [OTHER]);
    r.release(127, [OTHER]);
    r.state(127, [OTHER, ["DROPPED_HELPER", 120]]);
    const base = r.commit("add DROPPED_HELPER again");
    r.state(127, [OTHER, ["DROPPED_HELPER", 100, first]]);
    r.commit("pr");
    refusedWith(r.check(base), say.claim("DROPPED_HELPER", 100, 127));
  });

  test("T2-4a the introducing commit is the first that lists the gate, not a later re-add", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.state(99, [OTHER, ["READD_HELPER", 100]]);
    const first = r.commit("add READD_HELPER at 100");
    r.state(99, [OTHER]);
    r.commit("drop it");
    r.state(99, [OTHER, ["READD_HELPER", 100]]);
    const again = r.commit("add it again");
    r.release(100, [OTHER, ["READD_HELPER", 100]]);
    const base = r.release(127, [OTHER, ["READD_HELPER", 120]]);
    r.state(127, [OTHER, ["READD_HELPER", 100, again]]);
    r.commit("pr");
    refusedWith(r.check(base), say.wrongVia("READD_HELPER", again, 100, first));
    r.state(127, [OTHER, ["READD_HELPER", 100, first]]);
    r.commit("pr fixed");
    accepted(r.check(base));
  });

  test("T2-4b a commit that only moved the row is not its introduction", () => {
    const t = fresh();
    refusedWith(pr(t, 127, lowered(t, t.moved)), say.wrongVia(TAP, t.moved, 100, t.intro));
  });

  test("T2-4c the previous release, an unrelated commit, a commit before the registry and an unknown commit are refused", () => {
    for (const pick of ["unrelated", "pre", "unknown"] as const) {
      const t = fresh();
      const via = pick === "unknown" ? "0123456789abcdef0123456789abcdef01234567" : t[pick];
      refusedWith(pr(t, 127, lowered(t, via)), say.wrongVia(TAP, via, 100, t.intro));
    }
  });

  test("T2-4d a seven digit prefix of the commit is the commit, and seven digits that match nothing are not", () => {
    const t = fresh();
    accepted(pr(t, 127, lowered(t, t.intro.slice(0, 7))));
    const u = fresh();
    refusedWith(pr(u, 127, lowered(u, "0123456")), say.wrongVia(TAP, "0123456", 100, u.intro));
  });

  test("T2-4e a via shorter than seven digits is not a commit", () => {
    for (const length of [4, 6]) {
      const t = fresh();
      const via = t.intro.slice(0, length);
      t.repo.write(REGISTRY_PATH, `OTHER_HELPER\t50\t-\nTAP_HELPER\t100\t${via}\n`);
      t.repo.commit("pr");
      refusedWith(t.repo.check(t.base), `HEAD:${REGISTRY_PATH}:2: bad via "${via}"`);
    }
  });

  test("T2-5 a config key row is lowered like any other gate", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.state(99, [OTHER, ["release:binaries.attest", 100]]);
    const first = r.commit("add the key row at 100");
    r.release(100, [OTHER, ["release:binaries.attest", 100]]);
    const base = r.release(127, [OTHER, ["release:binaries.attest", 120]]);
    r.state(127, [OTHER, ["release:binaries.attest", 100, first]]);
    r.commit("pr");
    accepted(r.check(base));
    const t = fresh();
    refusedWith(pr(t, 127, withRow(t.rows, ["rust-ci:lint.tools@alint", 100])), say.floor("rust-ci:lint.tools@alint", 100, 127));
  });

  test("T2-6a only the first-parent line names the introducing commit", () => {
    const r = track(new Repo());
    r.release(99, [OTHER]);
    r.state(99, [OTHER]);
    r.commit("trunk moves");
    let side = "";
    const merged = r.merge("side", () => {
      r.state(99, [OTHER, ["SIDE_HELPER", 100]]);
      side = r.commit("add SIDE_HELPER on a side branch");
    });
    r.release(100, [OTHER, ["SIDE_HELPER", 100]]);
    const base = r.release(127, [OTHER, ["SIDE_HELPER", 120]]);
    r.state(127, [OTHER, ["SIDE_HELPER", 100, side]]);
    r.commit("pr");
    refusedWith(r.check(base), say.wrongVia("SIDE_HELPER", side, 100, merged));
    r.state(127, [OTHER, ["SIDE_HELPER", 100, merged]]);
    r.commit("pr fixed");
    accepted(r.check(base));
  });

  test("T2-6d a listing from before the tag that precedes the first listing is out of range", () => {
    const build = () => {
      const r = track(new Repo());
      r.release(97, [OTHER]);
      r.state(97, [OTHER, ["OLD_HELPER", 100]]);
      const early = r.commit("list OLD_HELPER at 100");
      r.state(97, [OTHER]);
      r.commit("drop OLD_HELPER");
      r.release(98, [OTHER]);
      r.state(98, [OTHER, ["OLD_HELPER", 100]]);
      const again = r.commit("list OLD_HELPER again");
      r.release(100, [OTHER, ["OLD_HELPER", 100]]);
      const base = r.release(127, [OTHER, ["OLD_HELPER", 120]]);
      return { r, early, again, base };
    };
    const right = build();
    right.r.state(127, [OTHER, ["OLD_HELPER", 100, right.again]]);
    right.r.commit("pr");
    accepted(right.r.check(right.base));
    const wrong = build();
    wrong.r.state(127, [OTHER, ["OLD_HELPER", 100, wrong.early]]);
    wrong.r.commit("pr");
    refusedWith(wrong.r.check(wrong.base), say.wrongVia("OLD_HELPER", wrong.early, 100, wrong.again));
  });

  test("T2-6c a gate listed before its tag is attributed to the first listing", () => {
    const { r, listed, release126, base } = pretargeted();
    refusedWith(lowerTo(r, base, 127, release126), say.wrongVia("EARLY_HELPER", release126, 127, listed));
  });

  test("T2-7 a raise needs no via, carries none, and stays at or above the floor", () => {
    const t = fresh();
    accepted(pr(t, 127, withRow(t.rows, [TAP, 125])));
    const u = fresh();
    refusedWith(pr(u, 127, withRow(u.rows, [TAP, 125, u.intro])), say.releasedNoVia(TAP, 125, 100));
    const w = fresh();
    refusedWith(pr(w, 127, withRow(w.rows, ["ALPHA_HELPER", 110])), say.belowFloor("ALPHA_HELPER", 110, 127));
    const x = fresh();
    accepted(pr(x, 127, withRow(x.rows, ["ALPHA_HELPER", 127])));
  });

  test("T2-8 a gate with a floor that is added back is held to that floor", () => {
    const base = (t = fresh()) => {
      t.repo.state(127, without(t.rows, TAP));
      return { t, base: t.repo.commit("TAP_HELPER absent on main") };
    };
    const low = base();
    refusedWith(pr(low.t, 127, [...without(low.t.rows, TAP), [TAP, 99]], low.base), say.belowFloor(TAP, 99, 100));
    const ok = base();
    accepted(pr(ok.t, 127, [...without(ok.t.rows, TAP), [TAP, 100]], ok.base));
    const via = base();
    refusedWith(pr(via.t, 127, [...without(via.t.rows, TAP), [TAP, 100, via.t.intro]], via.base), say.releasedNoVia(TAP, 100, 100));
  });

  test("T2-9 two bad gates give two findings in id order", () => {
    const t = fresh();
    const outcome = pr(t, 127, [...without(t.rows, TAP, "BRAVO_HELPER"), [TAP, 100], ["BRAVO_HELPER", 100]]);
    refusedWith(outcome, say.needsVia(TAP, 100, 100, t.intro), say.floor("BRAVO_HELPER", 100, 127));
    expect(stderrLines(outcome)[0]).toContain("BRAVO_HELPER");
  });

  test("T2-9b findings from the added side and the removed side come out in one id order", () => {
    const t = fresh();
    const outcome = pr(t, 127, [...without(t.rows, "ALPHA_HELPER", TAP), [TAP, 100, "0123456"]]);
    expect(stderrLines(outcome)).toEqual([say.removedShipped("ALPHA_HELPER", 127), say.wrongVia(TAP, "0123456", 100, t.intro)]);
    expect(outcome.code).toBe(1);
  });

  test("T2-10 clearing the via of a gate that sits at its floor is a change that needs no via", () => {
    const r = track(new Repo());
    r.release(97, [OTHER]);
    r.state(97, [OTHER, ["G_HELPER", 100]]);
    const intro = r.commit("list G_HELPER at 100");
    r.release(100, [OTHER, ["G_HELPER", 100]]);
    const base = r.release(127, [OTHER, ["G_HELPER", 100, intro]]);
    r.state(127, [OTHER, ["G_HELPER", 100]]);
    r.commit("pr");
    accepted(r.check(base));
  });

  test("T2-11 a gate that the base branch gained after the branch point is not a removal by the pull request", () => {
    const t = fresh();
    t.repo.git("checkout", "-q", "-b", "pr");
    t.repo.state(127, t.rows);
    t.repo.commit("pr work");
    t.repo.git("checkout", "-q", "main");
    t.repo.release(128, [...t.rows, ["NEWER_HELPER", 128]]);
    t.repo.git("checkout", "-q", "pr");
    accepted(t.repo.check("main"));
  });
});

describe("rule 3: an unreleased gate changes freely above the latest release", () => {
  test("T3-1 a new gate above the latest release needs no via", () => {
    const t = fresh();
    const outcome = pr(t, 127, [...t.rows, ["NEW_HELPER", 128]]);
    accepted(outcome);
    expect(outcome.stdout).toContain("helper gates: OK");
  });

  test("T3-2 an unreleased gate is raised, lowered and renamed freely", () => {
    const base = () => {
      const t = fresh();
      t.repo.state(127, [...t.rows, ["NEXT_HELPER", 130]]);
      return { t, base: t.repo.commit("add NEXT_HELPER unreleased") };
    };
    for (const row of [["NEXT_HELPER", 140], ["NEXT_HELPER", 128], ["NEXT2_HELPER", 130]] as Row[]) {
      const b = base();
      accepted(pr(b.t, 127, [...without(b.t.rows, "NEXT_HELPER"), row], b.base));
    }
  });

  test("T3-4 an unreleased gate at or below the latest release, new or lowered, is refused", () => {
    const t = fresh();
    t.repo.state(127, [...t.rows, ["NEXT_HELPER", 130]]);
    const base = t.repo.commit("add NEXT_HELPER unreleased");
    refusedWith(pr(t, 127, [...without(t.rows, "NEXT_HELPER"), ["NEXT_HELPER", 127]], base), say.claim("NEXT_HELPER", 127, 127));
    const u = fresh();
    refusedWith(pr(u, 127, [...u.rows, ["NEW_HELPER", 1]]), say.claim("NEW_HELPER", 1, 127));
  });

  test("T3-5 an unreleased gate carries no via", () => {
    const t = fresh();
    refusedWith(pr(t, 127, [...t.rows, ["NEXT_HELPER", 128, t.intro]]), say.unreleasedVia("NEXT_HELPER", 128, 127));
  });

  test("T3-6 the head manifest raises the latest release, and a lowered head manifest does not lower it", () => {
    const t = fresh();
    refusedWith(pr(t, 130, [...t.rows, ["NEXT_HELPER", 129]]), say.claim("NEXT_HELPER", 129, 130));
    const u = fresh();
    accepted(pr(u, 1, [...u.rows, ["NEXT_HELPER", 128]]));
  });

  test("T3-7 helper-gate text under crates is refused wherever it sits", () => {
    const t = fresh();
    t.repo.write("crates/velnor-gen/src/a b.rs", "/* helper-gate: first in tools-v0.1.100 via 0000000 */\n");
    t.repo.commit("pr");
    refusedWith(t.repo.check(t.base), "crates/velnor-gen/src/a b.rs:1: helper-gate: text is not allowed in crates");
  });
});

describe("rule 7: the manifest version is read as TOML", () => {
  const withManifest = (text: string, rows: (t: Timeline) => Row[]) => {
    const t = fresh();
    t.repo.manifest(text);
    t.repo.write(REGISTRY_PATH, tsv(rows(t)));
    t.repo.commit("pr");
    return t.repo.check(t.base);
  };
  const next = (t: Timeline): Row[] => [...t.rows, ["NEXT_HELPER", 128]];
  const real = 'name = "velnor-ci"\nversion = "0.1.128"\n';

  test("T7-1 a decoy table above [package] does not set the version", () => {
    refusedWith(withManifest(`[decoy]\nversion = "0.1.1"\n\n[package]\n${real}`, next), say.claim("NEXT_HELPER", 128, 128));
  });

  test("T7-2 version text in a comment or a multi-line string above [package] is inert", () => {
    refusedWith(withManifest(`# version = "0.1.99"\n[meta]\nnote = """\nversion = "0.1.99"\n"""\n[package]\n${real}`, next), say.claim("NEXT_HELPER", 128, 128));
  });

  test("T7-3 a version that is not a literal 0.1.N is an error naming the file", () => {
    const line = "cannot read the velnor-ci version from crates/velnor-ci/Cargo.toml";
    for (const text of ['[package]\nname = "velnor-ci"\nversion.workspace = true\n', '[package]\nversion = "1.0.0"\n', 'name = "velnor-ci"\n']) {
      refusedWith(withManifest(text, next), line);
    }
  });

  test("T7-4 CRLF line endings and a trailing comment parse", () => {
    const crlf = '[package]\r\nname = "velnor-ci"\r\nversion = "0.1.128" # note\r\n';
    refusedWith(withManifest(crlf, next), say.claim("NEXT_HELPER", 128, 128));
    accepted(withManifest(crlf, (t) => [...t.rows, ["NEXT_HELPER", 129]]));
  });
});
