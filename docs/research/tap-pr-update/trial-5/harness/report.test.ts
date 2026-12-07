import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { continuePast, dispatchEntries, dispatchFile, dispatchStatus, duplicateWaits, fail, finish, stripWait, summarize } from "./report.ts";
import type { MeasurementFile } from "./report.ts";
import { WAIT_BOUNDS } from "./lib.ts";
import type { Json, Ledger, Obj, WaitRecord } from "./lib.ts";

const trial4 = new URL("../../trial-4/raw/", import.meta.url);

function raw(name: string): MeasurementFile {
  return JSON.parse(readFileSync(new URL(name, trial4), "utf8")) as MeasurementFile;
}

function wait(name: string, outcome: WaitRecord["outcome"] = "satisfied", seconds = 12): WaitRecord {
  return { name, measures: "m", started_at: "2026-12-06T00:00:00.000Z", ended_at: "2026-12-06T00:00:12.000Z", waited_seconds: seconds, outcome, bound: "reporting", bound_seconds: 900, polls: 2, ended_by: "x" };
}

const predicate = (value: boolean): { value: boolean; evaluated_at: string; rule: string; inputs: string[] } => ({ value, evaluated_at: "2026-12-06T00:00:00.000Z", rule: "r", inputs: [] });

describe("summary over the trial-4 raw files", () => {
  const summary = summarize(
    { 1: [raw("ruleset.json")], 2: [raw("dispatch.json")], 3: [raw("fresh.json")], 4: [raw("rerun.json")], 5: [raw("strict.json")], 6: [raw("owned.json")], 7: [raw("direct.json")], 8: [raw("cleanup.json"), raw("lab-after.json")] },
    { continued_past: [5], deviations: [], summarized_at: "2026-12-06T00:00:00.000Z" },
  ) as { verdict: string; first_failed_measurement: number; failed_measurements: number[]; not_run_measurements: number[]; measurements: Record<string, { status: string; failed_predicates: string[]; expired_waits: Obj[]; cause: string | null }> };

  test("lists all eight measurements, including measurements 2 and 8", () => {
    expect(Object.keys(summary.measurements)).toEqual(["1", "2", "3", "4", "5", "6", "7", "8"]);
    expect(summary.measurements["2"]!.status).toBe("pass");
    expect(summary.measurements["8"]!.status).toBe("pass");
  });

  test("names measurement 5 as the first failure and lists measurements 5 and 6 as failed", () => {
    expect(summary.verdict).toBe("FAIL");
    expect(summary.first_failed_measurement).toBe(5);
    expect(summary.failed_measurements).toEqual([5, 6]);
    expect(summary.not_run_measurements).toEqual([7]);
  });

  test("lists each failed predicate of each failed measurement", () => {
    expect(summary.measurements["5"]!.failed_predicates).toEqual(["same_base", "both_clean"]);
    expect(summary.measurements["6"]!.failed_predicates).toEqual(["owned_blocked_for_window", "owned_approved", "owned_stale_dismissed", "neg_pull_request_created"]);
  });

  test("gives the actual cause of measurement 6: its failed predicates and its expired waits side by side", () => {
    const cause = summary.measurements["6"]!.cause!;
    expect(cause).toContain("failed predicates: owned_blocked_for_window, owned_approved, owned_stale_dismissed, neg_pull_request_created");
    expect(cause).toContain("expired waits: owned:approval-visible (900 seconds), owned:dismissal-visible (900 seconds)");
    expect(summary.measurements["6"]!.expired_waits.length).toBe(2);
    expect(summary.measurements["5"]!.cause).toBe("failed predicates: same_base, both_clean");
  });

  test("lists every wait bound of the plan", () => {
    expect(Object.keys((summary as unknown as { bounds: Obj }).bounds)).toEqual(Object.keys(WAIT_BOUNDS));
  });

  test("passes only when every measurement passes", () => {
    const passing: MeasurementFile = { status: "pass", observed: {} };
    const all = Object.fromEntries([1, 2, 3, 4, 5, 6, 7, 8].map((n) => [n, [passing]]));
    expect(summarize(all, { continued_past: [], deviations: [], summarized_at: "t" }).verdict).toBe("PASS");
    expect(summarize({ ...all, 7: [{ status: "not_run", reason: "r", observed: null }] }, { continued_past: [], deviations: [], summarized_at: "t" }).verdict).toBe("FAIL");
  });

  test("a failed ruleset assertion and a failed branch-rules predicate are listed under measurement 1", () => {
    const ruleset: MeasurementFile = { status: "fail", reason: "ruleset readback does not match the payload: norm_equal", observed: { assertions: { active: true, norm_equal: false } } };
    const rules: MeasurementFile = { status: "fail", reason: "branch rules predicate failed: no_classic_protection", observed: { predicates: { no_classic_protection: predicate(false) } } };
    const result = summarize({ 1: [ruleset, rules] }, { continued_past: [], deviations: [], summarized_at: "t" }) as { measurements: Record<string, { failed_predicates: string[] }> };
    expect(result.measurements["1"]!.failed_predicates).toEqual(["norm_equal", "no_classic_protection"]);
  });
});

describe("expired dispatch waits in the summary", () => {
  const passing: MeasurementFile = { status: "pass", observed: {} };
  const dispatch = (entries: Obj[]): MeasurementFile => ({ status: "fail", reason: "dispatch owned-3 did not reach a terminal result within its wait", observed: { dispatches: entries as unknown as Json } });
  const entry = (label: string, outcome: WaitRecord["outcome"], bound = 21600): Obj => ({ label, wait: { ...wait(`dispatch-run:${label}`, outcome, bound + 1), bound: "queue", bound_seconds: bound } as unknown as Json });
  const all = (dispatchFile: MeasurementFile): Record<number, MeasurementFile[]> => ({ 1: [passing], 2: [dispatchFile], 3: [passing], 4: [passing], 5: [passing], 6: [passing], 7: [passing], 8: [passing] });
  const context = { continued_past: [], deviations: [], summarized_at: "t" };
  type Entry = { status: string; expired_waits: Obj[]; cause: string | null };

  test("an expired dispatch wait is attributed to the measurement that dispatched it", () => {
    const summary = summarize(all(dispatch([entry("fresh", "satisfied"), entry("rerun-c", "satisfied"), entry("owned-3", "expired")])), context) as unknown as { measurements: Record<string, Entry>; failed_measurements: number[] };
    expect(summary.measurements["6"]!.expired_waits).toEqual([{ name: "dispatch-run:owned-3", waited_seconds: 21601, bound_seconds: 21600 }]);
    expect(summary.measurements["6"]!.status).toBe("fail");
    expect(summary.measurements["6"]!.cause).toBe("expired waits: dispatch-run:owned-3 (21600 seconds)");
    expect(summary.measurements["2"]!.expired_waits).toEqual([{ name: "dispatch-run:owned-3", waited_seconds: 21601, bound_seconds: 21600 }]);
    expect(summary.measurements["3"]!.expired_waits).toEqual([]);
    expect(summary.measurements["4"]!.expired_waits).toEqual([]);
    expect(summary.failed_measurements).toEqual([2, 6]);
  });

  test("each dispatch label maps to its own measurement", () => {
    const labels = { fresh: "3", "rerun-a": "4", "rerun-b": "4", "rerun-c": "4", "strict-a-open": "5", "strict-b-merge": "5", "owned-1": "6", "direct-control": "7" } as const;
    for (const [label, measurement] of Object.entries(labels)) {
      const summary = summarize(all(dispatch([entry(label, "expired")])), context) as unknown as { measurements: Record<string, Entry> };
      const holders = Object.entries(summary.measurements).filter(([, value]) => value.expired_waits.length > 0).map(([number]) => number);
      expect(holders).toEqual(["2", measurement]);
    }
  });

  test("satisfied dispatch waits change nothing", () => {
    const summary = summarize(all({ status: "pass", observed: { dispatches: [entry("fresh", "satisfied")] as unknown as Json } }), context) as unknown as { verdict: string };
    expect(summary.verdict).toBe("PASS");
  });
});

describe("failed measurement reporting", () => {
  test("a predicate failure and an expired wait are both reported as causes", () => {
    const result = finish("code-owner predicate failed", { a: predicate(false), b: predicate(true) }, [wait("owned:approval-visible", "expired", 901)], {}, null, null);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("code-owner predicate failed: a; expired waits: owned:approval-visible (900 seconds)");
    expect(result.failed_predicates).toEqual(["a"]);
  });

  test("an expired wait alone fails the measurement", () => {
    const result = finish("x", { a: predicate(true) }, [wait("w", "expired", 901)], {}, null, null);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("expired waits: w (900 seconds)");
  });

  test("satisfied waits and true predicates pass", () => {
    expect(finish("x", { a: predicate(true) }, [wait("w")], {}, null, null).status).toBe("pass");
  });
});

describe("expired dispatch wait of a measurement", () => {
  test("fails the measurement even when every predicate is true and every later read looks complete", () => {
    const dispatchWait = { ...wait("dispatch-run:fresh", "expired", 21601), bound: "queue" as const, bound_seconds: 21600 };
    const result = finish("fresh proposal predicate failed", { a: predicate(true) }, [wait("fresh:merge")], {}, null, null, [dispatchWait]);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("expired waits: dispatch-run:fresh (21600 seconds)");
    expect(result.observed.expired_dispatch_waits).toEqual(["dispatch-run:fresh"]);
    expect(JSON.stringify(result.observed.waits)).not.toContain("dispatch-run:fresh");
  });

  test("a satisfied dispatch wait changes nothing", () => {
    const result = finish("x", { a: predicate(true) }, [], {}, null, null, [wait("dispatch-run:fresh")]);
    expect(result.status).toBe("pass");
    expect(result.observed.expired_dispatch_waits).toEqual([]);
  });
});

describe("measurement completion", () => {
  test("a measurement whose steps all ran records measurement_complete true and passes", () => {
    const result = finish("x", { a: predicate(true) }, [], {}, null, null);
    expect(result.status).toBe("pass");
    expect((result.observed.predicates as Record<string, { value: boolean }>).measurement_complete!.value).toBe(true);
  });

  test("a measurement that stopped early fails even when every predicate it did evaluate is true", () => {
    const result = finish("re-proposal predicate failed", { a_opened_enabled: predicate(true), b_same_pr: predicate(true) }, [], {}, null, "observation b dispatch was not accepted");
    expect(result.status).toBe("fail");
    expect(result.failed_predicates).toEqual(["measurement_complete"]);
    expect(result.reason).toBe("re-proposal predicate failed: measurement_complete");
    expect((result.observed.predicates as Record<string, { inputs: string[] }>).measurement_complete!.inputs).toEqual(["observation b dispatch was not accepted"]);
  });

  test("the summary lists measurement_complete as the failed predicate of a measurement that stopped early", () => {
    const stopped = finish("re-proposal predicate failed", { a_opened_enabled: predicate(true) }, [], {}, null, "observation c dispatch was not accepted");
    const passing: MeasurementFile = { status: "pass", observed: {} };
    const files = { 1: [passing], 2: [passing], 3: [passing], 4: [{ status: stopped.status, reason: stopped.reason, observed: stopped.observed } as MeasurementFile], 5: [passing], 6: [passing], 7: [passing], 8: [passing] };
    const summary = summarize(files, { continued_past: [], deviations: [], summarized_at: "t" }) as unknown as { failed_measurements: number[]; measurements: Record<string, { failed_predicates: string[] }> };
    expect(summary.failed_measurements).toEqual([4]);
    expect(summary.measurements["4"]!.failed_predicates).toEqual(["measurement_complete"]);
  });
});

describe("every early stop records measurement_complete", () => {
  const complete = (observed: Obj): { value: boolean; inputs: string[] } => (observed.predicates as Record<string, { value: boolean; inputs: string[] }>).measurement_complete!;

  test("fail records measurement_complete false naming its reason and keeps what it observed", () => {
    const result = fail("the dispatch produced no record", { commands: [] });
    expect(result.status).toBe("fail");
    expect(result.failed_predicates).toEqual(["measurement_complete"]);
    expect(result.observed.commands).toEqual([]);
    expect(complete(result.observed)).toMatchObject({ value: false, inputs: ["the dispatch produced no record"] });
  });

  test("the dispatch file records measurement_complete true when every dispatch reached a result", () => {
    expect(complete(dispatchFile([], null, null) as Obj)).toMatchObject({ value: true, inputs: [] });
  });

  test("the dispatch file records measurement_complete false naming the stop", () => {
    expect(complete(dispatchFile([], 2, "dispatch fresh was not accepted (HTTP 422)") as Obj)).toMatchObject({ value: false, inputs: ["dispatch fresh was not accepted (HTTP 422)"] });
  });

  test("the summary lists measurement_complete as the failed predicate of measurement 2", () => {
    const passing: MeasurementFile = { status: "pass", observed: {} };
    const dispatch: MeasurementFile = { status: "fail", reason: "dispatch fresh was not accepted (HTTP 422)", observed: dispatchFile([], 2, "dispatch fresh was not accepted (HTTP 422)") as Obj };
    const summary = summarize({ 1: [passing], 2: [dispatch], 3: [passing], 4: [passing], 5: [passing], 6: [passing], 7: [passing], 8: [passing] }, { continued_past: [], deviations: [], summarized_at: "t" }) as unknown as { measurements: Record<string, { failed_predicates: string[] }> };
    expect(summary.measurements["2"]!.failed_predicates).toEqual(["measurement_complete"]);
  });
});

describe("a wait that polled an unreadable list names it", () => {
  test("an expired wait with an unreadable last poll puts the reason in the measurement's failure", () => {
    const expired = { ...wait("fresh:checks", "expired", 21601), last_unreadable: "poll.fresh.checks exited 1", unreadable_polls: 3 };
    const result = finish("fresh proposal predicate failed", { a: predicate(true) }, [expired], {}, null, null);
    expect(result.status).toBe("fail");
    expect(result.reason).toContain("fresh:checks (900 seconds), last poll unreadable: poll.fresh.checks exited 1");
  });
});

describe("wait records are not duplicated", () => {
  test("the trial-4 evidence files repeat dispatch waits", () => {
    const files = ["dispatch.json", "fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json"].filter((name) => existsSync(new URL(name, trial4))).map((name) => raw(name) as unknown as Json);
    expect(duplicateWaits(files).length).toBeGreaterThan(0);
  });

  test("a dispatch wait is saved only in dispatch.json and a measurement file keeps the rest", () => {
    const steps: Record<string, Json> = {
      "post:fresh": { accepted: true, http_status: 200 },
      "done:fresh": { run_id: 1, status: "completed", wait: wait("dispatch-run:fresh") as unknown as Json, record: null },
      "post:strict-a-open": { accepted: true, http_status: 200 },
      "done:strict-a-open": { run_id: 2, status: "completed", wait: wait("dispatch-run:strict-a-open") as unknown as Json, record: null },
    };
    const entries = dispatchEntries(steps, () => ({ argv: [], exit_code: 0, stdout: "", stderr: "", body: {} }));
    const dispatch = dispatchFile(entries, null, null);
    const done = steps["done:fresh"] as Obj;
    const measurement = finish("x", {}, [wait("fresh:merge")], { dispatch: stripWait(done) }, null, null).observed;
    expect(duplicateWaits([dispatch, measurement as unknown as Json])).toEqual([]);
    expect(JSON.stringify(dispatch).split('"dispatch-run:fresh"').length - 1).toBe(1);
  });

  test("the dispatch contract fails on an expired dispatch wait", () => {
    const steps: Record<string, Json> = { "post:a": { accepted: true, http_status: 200 }, "done:a": { status: "completed", wait: wait("w", "expired", 99999) as unknown as Json } };
    expect(dispatchStatus(steps).status).toBe("fail");
    expect(dispatchStatus({}).status).toBe("not_run");
  });
});

describe("recorded intent to continue past a failed measurement", () => {
  const ledger = (): Ledger => ({ version: 1, started_at: "t", created: { ruleset: null, ruleset_intent: false, auto_merge_intent: false, branches: [], prs: [], runs: [], heads: [] }, original: { allow_auto_merge: null, projection: null }, intents: {}, steps: { m5: { status: "fail" }, "queue-times": {}, cleanup: {} } });

  test("records the measurement and a deviation once, and drops the steps derived from the whole run", () => {
    const first = continuePast(ledger(), 5, "harness defect: same_base and both_clean", "2026-12-06T00:00:00.000Z");
    expect(first.intents.continue_past).toEqual([5]);
    expect(first.intents.deviations).toEqual([{ kind: "continue_past", measurement: 5, reason: "harness defect: same_base and both_clean", at: "2026-12-06T00:00:00.000Z" }]);
    expect(Object.keys(first.steps)).toEqual(["m5"]);
    const again = continuePast(first, 5, "harness defect: same_base and both_clean", "2026-12-06T00:05:00.000Z");
    expect(again.intents.continue_past).toEqual([5]);
    expect((again.intents.deviations as Json[]).length).toBe(1);
  });

  test("accepts several measurements and refuses a measurement it cannot continue past", () => {
    const both = continuePast(continuePast(ledger(), 5, "a", "t"), 6, "b", "t");
    expect(both.intents.continue_past).toEqual([5, 6]);
    expect(() => continuePast(ledger(), 2, "a", "t")).toThrow();
    expect(() => continuePast(ledger(), 7, "a", "t")).toThrow();
    expect(() => continuePast(ledger(), 5, "  ", "t")).toThrow();
  });
});
