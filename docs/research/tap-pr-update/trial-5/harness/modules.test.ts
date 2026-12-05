import { describe, expect, test } from "bun:test";
import { makeDispatch } from "./dispatch.ts";
import { expectedReadback, pred } from "./evaluate.ts";
import { emptyLedger, endpointIs, fakeEnv, route, tagIs } from "./fake-env.ts";
import { healthyLab } from "./healthy-lab.ts";
import { cleanupOk, makeLab } from "./lab.ts";
import { makeTrial } from "./trial.ts";
import { RULESET_PAYLOAD, SETUP_SHA as SETUP, obj } from "./lib.ts";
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

describe("job log retrieval is bounded in elapsed time", () => {
  const record = `probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD {"pullRequestNumber":5,"resultingHead":"${"a".repeat(40)}"}\n`;

  function dispatched(recordOnRead: number, readMs: number, status = "completed") {
    let reads = 0;
    return fakeEnv(
      route(
        [endpointIs(/actions\/runs\/50$/), { stdout: { status, conclusion: "success", event: "workflow_dispatch", head_sha: "m", created_at: "2026-12-06T00:00:00Z" } }],
        [endpointIs(/actions\/runs\/50\/jobs/), { stdout: [[]] }],
        [(call) => call.kind === "run" && call.argv[1] === "run", () => ((reads += 1), { stdout: reads >= recordOnRead ? record : "no record yet", elapsed_ms: readMs })],
      ),
    );
  }

  test("a RECORD that appears on the second read satisfies the log wait", async () => {
    const lab = dispatched(2, 200);
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    expect((done.log_wait as unknown as WaitRecord).outcome).toBe("satisfied");
    expect(done.record_present).toBe(true);
  });

  test("a log that never shows a RECORD expires the wait at its 75 second bound, in elapsed time", async () => {
    const lab = dispatched(1_000_000, 200);
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    const wait = done.log_wait as unknown as WaitRecord;
    expect([wait.outcome, wait.bound, wait.bound_seconds]).toEqual(["expired", "log_retrieval", 75]);
    expect(wait.waited_seconds).toBeGreaterThanOrEqual(75);
    expect(wait.waited_seconds).toBeLessThanOrEqual(80);
    expect(done.record_present).toBe(false);
  });

  test("slow reads that find the RECORD only after the bound still expire the wait", async () => {
    const lab = dispatched(3, 40_000);
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    expect((done.log_wait as unknown as WaitRecord).outcome).toBe("expired");
  });

  test("a run that is not completed is read once and does not wait", async () => {
    const lab = dispatched(1_000_000, 200, "in_progress");
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    expect(lab.calls.filter((call) => call.kind === "run" && call.argv[1] === "run").length).toBe(1);
    expect((done.log_wait as unknown as WaitRecord).outcome).toBe("satisfied");
  });

  test("an expired log wait fails the measurement through conclude and keeps its record only in the dispatch evidence", async () => {
    const lab = dispatched(1_000_000, 200);
    const dispatch = makeDispatch(lab.env);
    await dispatch.dispatchDone("fresh", "fresh", { run_id: 50 });
    const result = dispatch.conclude("fresh proposal predicate failed", { a: pred("r", [], true) }, [], {}, "fresh", null);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("expired waits: dispatch-log:fresh (75 seconds)");
    expect(JSON.stringify(result.observed.waits)).not.toContain("dispatch-log");
  });
});

describe("the watchdog waits through waitFor on the injected clock", () => {
  const isoAt = (ms: number): string => new Date(ms).toISOString();
  const T0 = Date.parse("2026-12-06T00:00:00Z");

  function watched(setup: (lab: ReturnType<typeof fakeEnv>) => void, hooks: Parameters<typeof fakeEnv>[2] = {}) {
    const lab = fakeEnv(healthyLab(), emptyLedger(), hooks);
    setup(lab);
    return lab;
  }

  test("a heartbeat that stays stale through the recheck fires the cleanup once and marks the trial finished", async () => {
    const lab = watched((l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0 - 8000 * 1000)));
    await makeTrial(lab.env).watchdog();
    const fired = JSON.parse(String(lab.files.get("/state/watchdog-fired.json"))) as { ok: boolean };
    expect(fired.ok).toBe(true);
    expect(lab.files.has("/state/finished")).toBe(true);
  });

  test("a heartbeat that recovers during the recheck does not fire the cleanup", async () => {
    let recovered = false;
    const lab = watched(
      (l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0 - 8000 * 1000)),
      {
        onSleep: ({ now, write }) => {
          if (!recovered) write("/state/heartbeat", isoAt(now));
          recovered = true;
          if (now > T0 + 300_000) write("/state/finished", "done");
        },
      },
    );
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
    expect(lab.writes()).toEqual([]);
  });

  test("a trial that finished ends the watchdog without any cleanup", async () => {
    const lab = watched((l) => l.env.fs.writeFileSync("/state/finished", "done"));
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
    expect(lab.calls).toEqual([]);
  });

  test("a trial that finishes while the watchdog polls ends it", async () => {
    const lab = watched(() => undefined, { onSleep: ({ now, write }) => (now > T0 + 90_000 ? write("/state/finished", "done") : undefined) });
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
  });
});

describe("the base branch head is verified at every step of the setup", () => {
  const COMMIT = "c".repeat(40);
  const OTHER = "d".repeat(40);
  const before = { settings: { allow_auto_merge: false } };

  type Stage = { afterCreate?: string; afterOwners?: string; afterRuleset?: string; files?: string[]; aheadBy?: number; behindBy?: number };

  function setupLab(stage: Stage = {}) {
    return fakeEnv(
      route(
        [(call) => call.method === "PATCH", { stdout: {} }],
        [endpointIs(/git\/refs$/), { stdout: {} }],
        [tagIs(/^setup\.ref-after-create$/), { stdout: { object: { sha: stage.afterCreate ?? SETUP } } }],
        [tagIs(/^setup\.ref-after-owners$/), { stdout: { object: { sha: stage.afterOwners ?? COMMIT } } }],
        [tagIs(/^setup\.read-ref$/), { stdout: { object: { sha: stage.afterRuleset ?? COMMIT } } }],
        [tagIs(/^setup\.codeowners$/), { stdout: { commit: { sha: COMMIT } } }],
        [(call) => call.method === "POST" && /rulesets$/.test(call.endpoint), { stdout: { id: 77 } }],
        [tagIs(/^setup\.readback-ruleset$/), { stdout: { ...(expectedReadback(RULESET_PAYLOAD) as Obj), id: 77 } }],
        [tagIs(/^setup\.read-codeowners$/), { stdout: { sha: "b".repeat(40), path: "CODEOWNERS" } }],
        [tagIs(/^setup\.compare-base$/), { stdout: { ahead_by: stage.aheadBy ?? 1, behind_by: stage.behindBy ?? 0, files: (stage.files ?? ["CODEOWNERS"]).map((filename) => ({ filename })) } }],
      ),
    );
  }

  const assertionsOf = (result: { ruleset: { observed: Obj } }): Obj => obj(result.ruleset.observed.assertions);

  test("a setup in which nobody touched the branch asserts the exact head and the one CODEOWNERS change", async () => {
    const lab = setupLab();
    const result = await makeLab(lab.env).setup(before);
    expect(assertionsOf(result)).toMatchObject({ base_head_is_codeowners_commit: true, base_change_is_codeowners_only: true });
    expect(lab.calls.filter((call) => call.tag === "setup.codeowners").length).toBe(1);
  });

  test("a head that is not the setup commit right after the creation stops before the CODEOWNERS commit and any ruleset", async () => {
    const lab = setupLab({ afterCreate: OTHER });
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.reason).toContain("is not the setup commit");
    expect(lab.calls.some((call) => call.tag === "setup.codeowners")).toBe(false);
    expect(lab.calls.some((call) => /rulesets/.test(call.endpoint))).toBe(false);
    expect(lab.env.ledger.created.branches).toEqual(["tap-experiment"]);
  });

  test("a head that is not the CODEOWNERS commit before the ruleset stops before any ruleset", async () => {
    const lab = setupLab({ afterOwners: OTHER });
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.reason).toContain("is not the CODEOWNERS commit");
    expect(lab.calls.some((call) => /rulesets/.test(call.endpoint))).toBe(false);
  });

  test("a head that moved while the ruleset was created fails measurement 1 on the exact-head assertion", async () => {
    const lab = setupLab({ afterRuleset: OTHER });
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(assertionsOf(result).base_head_is_codeowners_commit).toBe(false);
  });

  test("a commit that carries more than the CODEOWNERS file, or is not one commit ahead of the setup commit, fails measurement 1", async () => {
    for (const stage of [{ files: ["CODEOWNERS", "Formula/x.txt"] }, { aheadBy: 2 }, { behindBy: 1 }, { files: [] }]) {
      const result = await makeLab(setupLab(stage).env).setup(before);
      expect(result.ruleset.status).toBe("fail");
      expect(assertionsOf(result).base_change_is_codeowners_only).toBe(false);
    }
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
