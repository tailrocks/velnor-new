import { describe, expect, test } from "bun:test";
import { makeDispatch } from "./dispatch.ts";
import { pred } from "./evaluate.ts";
import { emptyLedger, endpointIs, fakeEnv, route } from "./fake-env.ts";
import { healthyLab } from "./healthy-lab.ts";
import { cleanupOk, makeLab } from "./lab.ts";
import { makeTrial } from "./trial.ts";
import type { Json, Obj, WaitRecord } from "./lib.ts";

const ref = (branch: string, sha = "a".repeat(40)): Obj => ({ ref: `refs/heads/${branch}`, object: { sha } });
const expiredWait = (name: string): WaitRecord => ({ name, measures: "m", started_at: "t", ended_at: "t", waited_seconds: 21601, outcome: "expired", bound: "queue", bound_seconds: 21600, polls: 3, ended_by: "bound of 21600 seconds reached" });

describe("preflight and the trial before the first write", () => {
  test("a healthy lab passes the preflight", async () => {
    const { env } = fakeEnv(healthyLab());
    const result = await makeLab(env).preflight();
    expect(result.reasons).toEqual([]);
    expect(result.status).toBe("pass");
  });

  for (const [name, answer] of [
    ["a failed read", { exit_code: 1, stdout: { message: "Server Error" } }],
    ["an error object read with exit 0", { exit_code: 0, stdout: { message: "Not Found" } }],
    ["a read that is not JSON", { exit_code: 0, stdout: "upstream error" }],
  ] as const) {
    test(`${name} of the tap-experiment branch inventory fails the preflight and the trial makes no write`, async () => {
      const lab = fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), answer]]));
      const result = await makeLab(lab.env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons.some((reason) => reason.includes("could not be read") && reason.includes("tap-experiment"))).toBe(true);

      const trial = fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), answer]]));
      await makeTrial(trial.env).trial();
      expect(trial.writes()).toEqual([]);
      expect(trial.env.ledger.created.branches).toEqual([]);
      expect(trial.env.ledger.created.auto_merge_intent).toBe(false);
      const summary = JSON.parse(String(trial.files.get("/raw/summary.json"))) as { verdict: string; measurements: Record<string, { status: string }> };
      expect(summary.verdict).toBe("FAIL");
      expect(summary.measurements["1"]!.status).toBe("not_run");
      expect(summary.measurements["3"]!.status).toBe("not_run");
    });
  }

  test("an unreadable ruleset list or open pull request list also fails the preflight", async () => {
    for (const pattern of [/rulesets\?per_page=100$/, /pulls\?state=open/]) {
      const lab = fakeEnv(healthyLab([[(call) => call.kind === "list" && pattern.test(call.endpoint), { exit_code: 1, stdout: { message: "Bad credentials" } }]]));
      const result = await makeLab(lab.env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons.some((reason) => reason.includes("could not be read"))).toBe(true);
    }
  });

  test("an existing tap-experiment branch is a collision", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), { stdout: [ref("tap-experiment")] }]]));
    const result = await makeLab(lab.env).preflight();
    expect(result.reasons).toContain("collision: branch tap-experiment exists");
  });
});

describe("a measurement concludes through its dispatch waits", () => {
  const passing = { a: pred("r", [], true) };

  test("an expired dispatch wait of the measurement fails it although every predicate is true", () => {
    const { env } = fakeEnv(route());
    env.ledger.steps["done:fresh"] = { wait: expiredWait("dispatch-run:fresh") as unknown as Json };
    const result = makeDispatch(env).conclude("fresh proposal predicate failed", passing, [], {}, "fresh", null);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("expired waits: dispatch-run:fresh (21600 seconds)");
    expect(result.observed.expired_dispatch_waits).toEqual(["dispatch-run:fresh"]);
  });

  test("an expired dispatch wait of another measurement does not fail it", () => {
    const { env } = fakeEnv(route());
    env.ledger.steps["done:owned-1"] = { wait: expiredWait("dispatch-run:owned-1") as unknown as Json };
    expect(makeDispatch(env).conclude("fresh proposal predicate failed", passing, [], {}, "fresh", null).status).toBe("pass");
  });

  test("a satisfied dispatch wait changes nothing", () => {
    const { env } = fakeEnv(route());
    env.ledger.steps["done:fresh"] = { wait: { ...expiredWait("dispatch-run:fresh"), outcome: "satisfied" } as unknown as Json };
    expect(makeDispatch(env).conclude("x", passing, [], {}, "fresh", null).status).toBe("pass");
  });
});

describe("setup records a branch only after creating it", () => {
  const before = { settings: { allow_auto_merge: false } };

  test("a branch that already exists is never recorded for cleanup and setup stops before any ruleset write", async () => {
    const lab = fakeEnv(
      route(
        [(call) => call.method === "PATCH", { stdout: {} }],
        [endpointIs(/git\/refs$/), { exit_code: 1, stdout: { message: "Reference already exists" } }],
      ),
    );
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.reason).toContain("could not be created");
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(lab.calls.filter((call) => /rulesets/.test(call.endpoint))).toEqual([]);
  });

  test("a created branch is recorded", async () => {
    const lab = fakeEnv(route([(call) => call.method === "PATCH", { stdout: {} }], [endpointIs(/git\/refs$/), { stdout: {} }]));
    await makeLab(lab.env).setup(before);
    expect(lab.env.ledger.created.branches).toEqual(["tap-experiment"]);
  });

  test("a failed auto-merge change stops setup before the branch is created", async () => {
    const lab = fakeEnv(route([(call) => call.method === "PATCH", { exit_code: 1, stdout: { message: "Forbidden" } }]));
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(lab.calls.some((call) => /git\/refs$/.test(call.endpoint))).toBe(false);
  });
});

describe("cleanup deletes only what it recorded and fails closed", () => {
  const ledgerWith = (branches: string[], runs: number[] = []) => {
    const ledger = emptyLedger();
    ledger.created.branches = branches;
    ledger.created.runs = runs;
    return ledger;
  };

  test("a recorded branch is deleted and an existing unrecorded branch is left alone", async () => {
    let deleted = false;
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref("velnor/formula/owned")] })],
        [endpointIs(/matching-refs\/heads\/tap-experiment$/), { stdout: [ref("tap-experiment")] }],
      ]),
      ledgerWith(["velnor/formula/owned"]),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes().map((call) => call.endpoint)).toEqual(["repos/tailrocks/velnor-lab/git/refs/heads/velnor/formula/owned"]);
    expect(cleanupOk(result)).toBe(true);
  });

  test("a branch inventory that cannot be read is never deleted and fails the cleanup", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { exit_code: 1, stdout: { message: "Server Error" } }]]), ledgerWith(["velnor/formula/owned"]));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
    expect((result.unreadable as string[]).length).toBeGreaterThan(0);
  });

  test("a run that does not reach a terminal status within the cancel bound fails the cleanup and keeps both wait records", async () => {
    const lab = fakeEnv(
      healthyLab([
        [endpointIs(/actions\/runs\/7\/(force-)?cancel$/), { stdout: {} }],
        [endpointIs(/actions\/runs\/7$/), { stdout: { status: "in_progress" } }],
      ]),
      ledgerWith([], [7]),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(cleanupOk(result)).toBe(false);
    expect((result.waits as unknown as WaitRecord[]).map((wait) => [wait.name, wait.outcome])).toEqual([["cleanup:cancel:7", "expired"], ["cleanup:force-cancel:7", "expired"]]);
    expect(lab.writes().map((call) => call.endpoint)).toEqual(["repos/tailrocks/velnor-lab/actions/runs/7/cancel", "repos/tailrocks/velnor-lab/actions/runs/7/force-cancel"]);
  });

  test("an unrecorded lab with nothing to undo passes", async () => {
    const lab = fakeEnv(healthyLab(), ledgerWith([]));
    expect(cleanupOk(await makeLab(lab.env).cleanup("cleanup"))).toBe(true);
  });
});

describe("a branch is recorded for cleanup only when a read shows it at the expected head", () => {
  const head = "c".repeat(40);

  test("a branch at the expected head is recorded", async () => {
    const { env } = fakeEnv(route([endpointIs(/matching-refs\/heads\/velnor\/formula\/fresh$/), { stdout: [ref("velnor/formula/fresh", head)] }]));
    expect(await makeDispatch(env).recordBranchAtHead("velnor/formula/fresh", head)).toBe(true);
    expect(env.ledger.created.branches).toEqual(["velnor/formula/fresh"]);
  });

  test("a branch at another head, an absent branch, an unreadable inventory and a malformed head record nothing", async () => {
    const cases: Array<[string, Json | string, number, string]> = [
      ["another head", [ref("velnor/formula/fresh", "d".repeat(40))], 0, head],
      ["absent", [], 0, head],
      ["unreadable", { message: "Server Error" }, 1, head],
      ["not a list", { message: "Not Found" }, 0, head],
      ["malformed head", [ref("velnor/formula/fresh", head)], 0, "not-a-sha"],
    ];
    for (const [, stdout, exit, expected] of cases) {
      const { env } = fakeEnv(route([endpointIs(/matching-refs\/heads\/velnor\/formula\/fresh$/), { stdout, exit_code: exit }]));
      expect(await makeDispatch(env).recordBranchAtHead("velnor/formula/fresh", expected)).toBe(false);
      expect(env.ledger.created.branches).toEqual([]);
    }
  });

  test("a prefix match is not the branch", async () => {
    const { env } = fakeEnv(route([endpointIs(/matching-refs\/heads\/velnor\/formula\/fresh$/), { stdout: [ref("velnor/formula/fresh-2", head)] }]));
    expect(await makeDispatch(env).recordBranchAtHead("velnor/formula/fresh", head)).toBe(false);
  });
});
