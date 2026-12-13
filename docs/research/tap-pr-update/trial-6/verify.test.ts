import { describe, expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { evalBranchRules, evalFresh, evalRerunA, evalRerunB, evalRerunC } from "../trial-5/harness/evaluate.ts";
import type { Predicates } from "../trial-5/harness/evaluate.ts";
import { evalDirect, evalNegative, evalNegativeCreation, evalStrict } from "../trial-5/harness/evaluate-controls.ts";
import { evalOwned } from "../trial-5/harness/evaluate-owned.ts";
import { endpointIs, fakeEnv, tagIs } from "../trial-5/harness/fake-env.ts";
import { healthyLab } from "../trial-5/harness/healthy-lab.ts";
import { NEG_BRANCH, OWNER_EMAIL, OWNER_LOGIN, OWNER_NAME, PLANNED_BRANCHES, SETUP_SHA, arr } from "../trial-5/harness/lib.ts";
import type { Json, Obj } from "../trial-5/harness/lib.ts";
import { summarize } from "../trial-5/harness/report.ts";
import type { MeasurementFile } from "../trial-5/harness/report.ts";
import { makeTrial } from "../trial-5/harness/trial.ts";
import { REQUIRED_PREDICATES, verifyTrial } from "./verify.ts";

const SHA = (digit: string): string => digit.repeat(40);
const PASS_RESULT = "# Trial 6\n\nVerdict: PASS\n";

function predicates(names: string[]): Json {
  return Object.fromEntries(names.map((name) => [name, { value: true, rule: name, inputs: [], evaluated_at: "2026-12-08T00:00:00Z" }]));
}

const satisfied: Json = { name: "dispatch-run:fresh", outcome: "satisfied", bound: "queue", bound_seconds: 21600, waited_seconds: 12 };
const logSatisfied: Json = { name: "dispatch-log:fresh", outcome: "satisfied", bound: "log_retrieval", bound_seconds: 75, waited_seconds: 12 };
const lab: Obj = {
  settings: { allow_auto_merge: false, default_branch: "main" },
  actions: { enabled: true },
  rulesets: [{ id: 5, name: "protect-main" }],
  ruleset_inventory: [{ id: 5, name: "protect-main" }],
  open_pull_requests: [],
  experiment_refs: Object.fromEntries(PLANNED_BRANCHES.map((branch) => [branch, []])),
};
const noInflight = (): Json => ({ queued: 0, in_progress: 0, waiting: 0, requested: 0, pending: 0 });
const emptyExperimentRefs = (): Obj => Object.fromEntries(PLANNED_BRANCHES.map((branch) => [branch, []]));
const cleanObserved = (): Obj => ({
  created: { ruleset: 77, branches: ["tap-experiment", "velnor/formula/fresh"], prs: [11, 12, 13, 14, 15, 16], runs: [1, 2], heads: [] },
  actions: [],
  waits: [],
  unreadable: [],
  runs_terminal: true,
  prs_not_open: true,
  ruleset_deleted: true,
  remaining_recorded_refs: [],
  projection_compared: true,
  projections_equal: true,
  projection_after: projectionOfLab(),
  predicates: predicates(["measurement_complete"]),
});

function projectionOfLab(): Json {
  return { settings: lab.settings!, actions: lab.actions!, rulesets: lab.rulesets!, ruleset_inventory: lab.ruleset_inventory!, open_pull_requests: lab.open_pull_requests!, experiment_refs: lab.experiment_refs! };
}

function negGraphql(codeOwner: boolean): Json {
  return { data: { repository: { pullRequest: { state: "OPEN", mergeStateStatus: "BLOCKED", headRefOid: SHA("5"), reviewRequests: { nodes: codeOwner ? [{ asCodeOwner: true, requestedReviewer: { __typename: "User", login: OWNER_LOGIN } }] : [] } } } } };
}

function waitReceipt(name: string, bound: string, boundSeconds: number, waitedSeconds = 12): Json {
  return { name, outcome: "satisfied", bound, bound_seconds: boundSeconds, waited_seconds: waitedSeconds };
}

function measured(names: string[], waits: Json[]): Obj {
  return { predicates: predicates(names), waits, expired_dispatch_waits: [] };
}

const pass = (observed: Obj): Obj => ({ status: "pass", observed });

type Fixture = { files: Record<string, Obj>; ids: Record<string, string>; result: string; summary?: Obj };

function passing(): Fixture {
  const files: Record<string, Obj> = {
    "preflight.json": pass({
      checked_at: "2026-12-08T00:00:00Z",
      prerequisites: {
        setup_sha_vs_main: "identical",
        owner_user: { login: "donbeave", id: 139017 },
        owner_scopes: ["admin:org", "repo", "workflow"],
        lab_app_installation: { app_slug: "tailrocks-lab-tap-bot", suspended_at: null, repository_selection: "selected", permissions: { contents: "write", metadata: "read", pull_requests: "write" } },
        production_app_installation: { app_slug: "tailrocks-tap-bot", suspended_at: null, repository_selection: "all", permissions: { contents: "write", metadata: "read", pull_requests: "write" } },
        workflow_identity: { pull_request: 446, merged: true, merge_commit_sha: SHA("c"), installed_blob: SHA("b"), merge_commit_blob: SHA("b") },
        fix_markers_on_main: { settle_pr_read: true, read_pr_settled: true, read_rest_settled: true, lagging_read_object: true, unknown_retry_seven_attempts: true, negative_control_case: true, no_workflows_permission: true },
        in_flight_tap_experiment_runs: noInflight(),
      },
      collision_check: { rulesets: lab.rulesets!, branch_refs: emptyExperimentRefs(), experiment_open_pull_requests: [] },
      reasons: [],
      commands: [],
    }),
    "lab-before.json": pass({ ...lab, experiment_refs: emptyExperimentRefs(), captured_at: "2026-12-08T00:00:00Z", commands: [] }),
    "cleanup-armed.json": pass(cleanObserved()),
    "collision-recheck.json": pass({ checked_at: "2026-12-08T00:00:00Z", in_flight_tap_experiment_runs: noInflight(), rulesets: lab.rulesets!, branch_refs: emptyExperimentRefs(), experiment_open_pull_requests: [], reasons: [], commands: [] }),
    "ruleset.json": pass({ ruleset_id: 77, assertions: { active: true, ref_exact: true, tuple_ok: true, norm_equal: true, base_head_is_codeowners_commit: true, base_change_is_codeowners_only: true }, predicates: predicates(["measurement_complete"]) }),
    "branch-rules.json": pass({ predicates: predicates(REQUIRED_PREDICATES["branch-rules.json"]!) }),
    "dispatch.json": pass({
      first_dispatch: { label: "fresh", http_status: 200, body: { workflow_run_id: 1, run_url: "u", html_url: "h" }, accepted: true },
      dispatches: ["fresh", "rerun-a", "rerun-b", "rerun-c", "strict-a-open", "strict-b-open", "strict-a-merge", "strict-b-merge", "owned-1", "owned-2", "owned-3", "owned-neg", "direct-control"].map((label, index) => {
        const runIds: Record<string, number> = { fresh: 1, "rerun-c": 3, "strict-a-open": 4, "strict-b-open": 5, "direct-control": 6 };
        const pullRequests: Record<string, number> = { fresh: 11, "rerun-a": 12, "rerun-b": 12, "rerun-c": 12, "strict-a-open": 13, "strict-a-merge": 13, "strict-b-open": 14, "strict-b-merge": 14, "owned-1": 15, "owned-2": 15, "owned-3": 15, "owned-neg": 16 };
        const heads: Record<string, string> = { fresh: SHA("1"), "strict-b-merge": SHA("4"), "owned-neg": SHA("5") };
        return { label, accepted: true, run: { id: runIds[label] ?? index + 20, status: "completed", conclusion: "success" }, record: { pullRequestNumber: pullRequests[label] ?? null, resultingHead: heads[label] ?? SHA("a") }, wait: { ...satisfied as Obj, name: `dispatch-run:${label}` }, log_wait: { ...logSatisfied as Obj, name: `dispatch-log:${label}` } };
      }),
      predicates: predicates(["measurement_complete"]),
    }),
    "fresh.json": pass({ ...measured(REQUIRED_PREDICATES["fresh.json"]!, [waitReceipt("fresh:merge", "queue", 21600)]), dispatch: { run_id: 1, record: { pullRequestNumber: 11, resultingHead: SHA("1") } }, commands: [{ tag: "fresh.pr", stdout: JSON.stringify({ number: 11, head: { sha: SHA("1") }, merge_commit_sha: SHA("2") }) }] }),
    "rerun.json": pass({ ...measured(REQUIRED_PREDICATES["rerun.json"]!, [waitReceipt("rerun-a:checks", "queue", 21600), waitReceipt("rerun-c:merge", "queue", 21600)]), a: { run_id: 2, record: { pullRequestNumber: 12, resultingHead: SHA("a") } }, c: { run_id: 3, record: { pullRequestNumber: 12, resultingHead: SHA("a") } } }),
    "strict.json": pass({ ...measured(REQUIRED_PREDICATES["strict.json"]!, [waitReceipt("strict:both-clean", "queue", 21600), waitReceipt("strict-a:merged-visible", "reporting", 900), waitReceipt("strict-b:merge", "queue", 21600)]), strict_a_open: { run_id: 4, record: { pullRequestNumber: 13, resultingHead: SHA("a") } }, strict_b_open: { run_id: 5, record: { pullRequestNumber: 14, resultingHead: SHA("a") } }, commands: [{ tag: "strict-a.pr", stdout: JSON.stringify({ number: 13, head: { sha: SHA("a") }, merge_commit_sha: SHA("3") }) }, { tag: "strict-b.pr", stdout: JSON.stringify({ number: 14, head: { sha: SHA("4") }, merge_commit_sha: SHA("b") }) }] }),
    "owned.json": pass({ ...measured(REQUIRED_PREDICATES["owned.json"]!, [
      waitReceipt("owned-1:checks", "queue", 21600),
      waitReceipt("owned:phase-1", "window", 1500),
      waitReceipt("owned:request-disabled-visible", "reporting", 900),
      waitReceipt("owned:approval-visible", "reporting", 900),
      waitReceipt("owned:phase-2", "reporting", 900),
      waitReceipt("owned:dismissal-visible", "reporting", 900),
      waitReceipt("owned-3:checks", "queue", 21600),
      waitReceipt("owned:phase-3", "window", 1500),
      waitReceipt("neg:checks", "queue", 21600),
      waitReceipt("neg:merged-visible", "reporting", 900),
    ]), commands: [
      { tag: "dispatch.owned-1.log", stdout: `probe\tRun\t2026-12-08T00:00:00.0000000Z RECORD {"pullRequestNumber":15,"resultingHead":"${SHA("a")}"}` },
      { tag: "dispatch.owned-2.log", stdout: `probe\tRun\t2026-12-08T00:00:00.0000000Z RECORD {"pullRequestNumber":15,"resultingHead":"${SHA("a")}"}` },
      { tag: "dispatch.owned-3.log", stdout: `probe\tRun\t2026-12-08T00:00:00.0000000Z RECORD {"pullRequestNumber":15,"resultingHead":"${SHA("a")}"}` },
      { tag: "dispatch.owned-neg.log", stdout: `probe\tRun\t2026-12-08T00:00:00.0000000Z RECORD {"pullRequestNumber":16,"resultingHead":"${SHA("5")}"}` },
      { tag: "neg.created", stdout: JSON.stringify({ number: 16, head: { sha: SHA("5") } }) },
      { tag: "neg.commit-sha", stdout: `${SHA("5")}\n`, exit_code: 0 },
      { tag: "neg.push", stdout: "", exit_code: 0 },
      { tag: `branch.read.${NEG_BRANCH}`, stdout: JSON.stringify([{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: SHA("5") } }]), exit_code: 0 },
      { tag: "neg.head-commit", stdout: JSON.stringify({ sha: SHA("5"), commit: { author: { name: OWNER_NAME, email: OWNER_EMAIL }, committer: { name: OWNER_NAME, email: OWNER_EMAIL }, message: `experiment negative control\n\nSigned-off-by: ${OWNER_NAME} <${OWNER_EMAIL}>` } }), exit_code: 0 },
      { tag: "neg.pr", stdout: JSON.stringify({ number: 16, head: { sha: SHA("5") }, user: { login: "tailrocks-lab-tap-bot[bot]" } }), exit_code: 0 },
      { tag: "neg.graphql", stdout: JSON.stringify(negGraphql(true)), exit_code: 0 },
      { tag: "neg.reviews", stdout: "[]", exit_code: 0 },
    ] }),
    "direct.json": pass({ ...measured(REQUIRED_PREDICATES["direct.json"]!, [waitReceipt("direct-app:rule-suite-visible", "reporting", 900), waitReceipt("direct-owner:rule-suite-visible", "reporting", 900)]), app: { run_id: 6 } }),
    "cleanup.json": pass(cleanObserved()),
    "lab-after.json": pass({ projection: projectionOfLab(), projection_before: projectionOfLab(), projections_equal: true }),
  };
  const ids: Record<string, string> = {
    SETUP_SHA,
    RULESET_ID: "77",
    FIRST_RUN: "1",
    FRESH_RUN: "1",
    FRESH_PR: "11",
    FRESH_HEAD: SHA("1"),
    FRESH_MERGE: SHA("2"),
    RERUN_PR: "12",
    RERUN_RUN_C: "3",
    STRICT_A_PR: "13",
    STRICT_A_RUN: "4",
    STRICT_A_MERGE: SHA("3"),
    STRICT_B_PR: "14",
    STRICT_B_RUN: "5",
    STRICT_B_HEAD_NEW: SHA("4"),
    OWNED_PR: "15",
    NEG_PR: "16",
    NEG_HEAD: SHA("5"),
    DIRECT_RUN: "6",
  };
  return { files, ids, result: PASS_RESULT };
}

function failingAt(measurement: 3 | 4 | 5 | 6 | 7): Fixture {
  const fixture = passing();
  const names: Record<number, string> = { 3: "fresh.json", 4: "rerun.json", 5: "strict.json", 6: "owned.json", 7: "direct.json" };
  const failedName = names[measurement]!;
  const broken = structuredClone(fixture.files[failedName]!) as Obj;
  const observed = broken.observed as Obj;
  const first = REQUIRED_PREDICATES[failedName]![0]!;
  (obj(observed.predicates)[first] as Obj).value = false;
  fixture.files[failedName] = { status: "fail", reason: `predicate failed: ${first}`, observed };
  for (const later of [3, 4, 5, 6, 7].filter((number) => number > measurement)) fixture.files[names[later]!] = { status: "not_run", reason: `Measurement ${measurement} failed; this measurement was not run.`, observed: null };
  const dispatchCount: Record<number, number> = { 3: 1, 4: 4, 5: 8, 6: 12, 7: 13 };
  const dispatchObserved = obj(fixture.files["dispatch.json"]!.observed);
  dispatchObserved.dispatches = (dispatchObserved.dispatches as Json[]).slice(0, dispatchCount[measurement]!);
  fixture.files["dispatch.json"]!.observed = dispatchObserved;
  const unreached: Record<number, string[]> = { 3: ["RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"], 4: ["STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"], 5: ["OWNED_PR", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"], 6: ["NEG_PR", "NEG_HEAD", "DIRECT_RUN"], 7: [] };
  for (const key of unreached[measurement]!) delete fixture.ids[key];
  const created = obj(obj(fixture.files["cleanup.json"]!.observed).created);
  created.prs = Object.entries(fixture.ids).filter(([key]) => key.endsWith("_PR")).map(([, value]) => Number(value));
  fixture.result = `# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement ${measurement} (${first})\n`;
  return fixture;
}

function failingAtFirstDispatch(): Fixture {
  const fixture = passing();
  const body = { message: "Validation Failed" };
  const complete = obj(predicates(["measurement_complete"]));
  obj(complete.measurement_complete).value = false;
  fixture.files["dispatch.json"] = {
    status: "fail",
    reason: "the first dispatch was not accepted (HTTP 422)",
    observed: {
      first_dispatch: { label: "fresh", http_status: 422, body, accepted: false },
      dispatches: [{ label: "fresh", http_status: 422, body, accepted: false, run: null, wait: null, log_wait: null, record: null }],
      predicates: complete,
    },
  };
  for (const name of ["fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json"]) fixture.files[name] = { status: "not_run", reason: "Measurement 2 failed (dispatch contract); this measurement was not run.", observed: null };
  fixture.ids = { SETUP_SHA, RULESET_ID: "77" };
  const created = obj(obj(fixture.files["cleanup.json"]!.observed).created);
  created.branches = ["tap-experiment"];
  created.prs = [];
  created.runs = [];
  created.heads = [];
  fixture.result = "# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 2 (measurement_complete)\n";
  return fixture;
}

function failingAtStrictOpeningDispatch(): Fixture {
  const fixture = failingAt(5);
  const dispatch = obj(fixture.files["dispatch.json"]!.observed);
  const dispatches = (dispatch.dispatches as Json[]).slice(0, 6).map(obj);
  const rejected = dispatches[5]!;
  Object.assign(rejected, { accepted: false, http_status: 422, run: null, record: null, wait: null, log_wait: null });
  dispatch.dispatches = dispatches as Json[];
  dispatch.predicates = {
    measurement_complete: {
      value: false,
      rule: "every planned step of the measurement ran; an early return names the step it stopped at",
      inputs: ["dispatch strict-b-open was not accepted (HTTP 422)"],
      evaluated_at: "2026-12-08T00:00:00Z",
    },
  };
  fixture.files["dispatch.json"] = { status: "fail", reason: "dispatch strict-b-open was not accepted (HTTP 422)", observed: dispatch };
  fixture.files["strict.json"] = {
    status: "fail",
    reason: "an opening dispatch produced no pull request record",
    observed: {
      commands: [],
      predicates: {
        measurement_complete: {
          value: false,
          rule: "every planned step of the measurement ran; an early return names the step it stopped at",
          inputs: ["an opening dispatch produced no pull request record"],
          evaluated_at: "2026-12-08T00:00:00Z",
        },
      },
    },
  };
  for (const key of ["STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW"]) delete fixture.ids[key];
  obj(obj(fixture.files["cleanup.json"]!.observed).created).prs = [11, 12, 13];
  fixture.result = "# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 2 (measurement_complete)\n";
  return fixture;
}

function obj(value: Json | undefined): Obj {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};
}

function summaryOf(files: Record<string, Obj>): Obj {
  const file = (name: string): MeasurementFile => (files[name] ?? { status: "not_run", reason: "absent", observed: null }) as unknown as MeasurementFile;
  const optional = ["cleanup-armed.json", "collision-recheck.json"].filter((name) => files[name] !== undefined).map(file);
  return summarize(
    { 1: [file("preflight.json"), ...optional, file("ruleset.json"), file("branch-rules.json")], 2: [file("dispatch.json")], 3: [file("fresh.json")], 4: [file("rerun.json")], 5: [file("strict.json")], 6: [file("owned.json")], 7: [file("direct.json")], 8: [file("cleanup.json"), file("lab-after.json")] },
    { continued_past: [], deviations: [], summarized_at: "2026-12-08T00:00:00Z" },
  );
}

function render(fixture: Fixture): Record<string, string> {
  const texts: Record<string, string> = Object.fromEntries(Object.entries(fixture.files).map(([name, value]) => [name, JSON.stringify(value)]));
  texts["summary.json"] = JSON.stringify(fixture.summary ?? summaryOf(fixture.files));
  texts["ids.env"] = `${Object.entries(fixture.ids).map(([key, value]) => `${key}=${value}`).join("\n")}\n`;
  return texts;
}

function verify(fixture: Fixture, change: (texts: Record<string, string>) => void = () => undefined): ReturnType<typeof verifyTrial> {
  const texts = render(fixture);
  change(texts);
  return verifyTrial(texts, fixture.result);
}

function problemsOf(outcome: ReturnType<typeof verifyTrial>): string[] {
  return outcome.ok ? [] : outcome.problems;
}

function expectRejected(outcome: ReturnType<typeof verifyTrial>, fragment: string): void {
  expect(outcome.ok).toBe(false);
  expect(problemsOf(outcome).some((problem) => problem.includes(fragment))).toBe(true);
}

describe("a complete PASS", () => {
  test("is accepted when measurements 1 to 8 pass", () => {
    expect(verify(passing())).toEqual({ ok: true, verdict: "PASS" });
  });

  test("is rejected when result.md says FAIL or carries no single verdict line", () => {
    for (const result of ["Verdict: FAIL\n", "no verdict\n", "Verdict: PASS\nVerdict: PASS\n"]) expectRejected(verify({ ...passing(), result }), "Verdict: PASS");
  });

  test("is rejected when result.md contains a credential", () => {
    const fixture = passing();
    fixture.result = `${PASS_RESULT}Token: ghp_${"a".repeat(30)}\n`;
    expectRejected(verify(fixture), "result.md contains a credential");
  });

  test("is rejected without the ids of the resources it created", () => {
    const fixture = passing();
    delete fixture.ids.NEG_HEAD;
    expectRejected(verify(fixture), "ids.env lacks NEG_HEAD");
  });

  test("a run ID or pull request number that contradicts dispatch and measurement evidence is rejected", () => {
    expectRejected(verify(passing(), (texts) => { texts["ids.env"] = texts["ids.env"]!.replace("FRESH_RUN=1", "FRESH_RUN=999999"); }), "ids.env FRESH_RUN disagrees with dispatch.json fresh");
    const fixture = passing();
    fixture.ids.FRESH_PR = "99";
    expectRejected(verify(fixture), "ids.env FRESH_PR disagrees with dispatch.json fresh");
  });

  test("a ruleset ID that agrees with cleanup but contradicts its measurement is rejected", () => {
    const fixture = passing();
    fixture.ids.RULESET_ID = "99";
    obj(obj(fixture.files["cleanup.json"]!.observed).created).ruleset = 99;
    expectRejected(verify(fixture), "ids.env RULESET_ID disagrees with its measurement evidence");
  });

  test("a recorded dispatch ID is rejected when its measurement evidence is missing", () => {
    const fixture = passing();
    delete obj(fixture.files["fresh.json"]!.observed).dispatch;
    expectRejected(verify(fixture), "ids.env FIRST_RUN has no matching measurement evidence");
  });

  test("a transient failed API read is superseded by the final measurement command", () => {
    const fixture = passing();
    (obj(fixture.files["fresh.json"]!.observed).commands as Json[]).unshift({ tag: "fresh.pr", stdout: JSON.stringify({ message: "Server Error" }) });
    expect(verify(fixture)).toEqual({ ok: true, verdict: "PASS" });
    const finalFailure = passing();
    (obj(finalFailure.files["fresh.json"]!.observed).commands as Json[]).push({ tag: "fresh.pr", stdout: JSON.stringify({ number: 11, head: { sha: SHA("a") }, merge_commit_sha: SHA("2") }) });
    expectRejected(verify(finalFailure), "ids.env FRESH_HEAD disagrees with its measurement evidence");
  });

  test("an owned pull request ID uses its final log read and requires its record", () => {
    const retried = passing();
    (obj(retried.files["owned.json"]!.observed).commands as Json[]).unshift({ tag: "dispatch.owned-1.log", stdout: `probe\tRun\t2026-12-08T00:00:00.0000000Z RECORD {"pullRequestNumber":99,"resultingHead":"${SHA("a")}"}` });
    expect(verify(retried)).toEqual({ ok: true, verdict: "PASS" });
    const missing = passing();
    obj(missing.files["owned.json"]!.observed).commands = (obj(missing.files["owned.json"]!.observed).commands as Json[]).filter((command) => obj(command).tag !== "dispatch.owned-1.log");
    expectRejected(verify(missing), "ids.env OWNED_PR has no matching measurement evidence");
  });
});

describe("the evidence files a PASS requires", () => {
  for (const name of ["preflight.json", "lab-before.json", "ruleset.json", "branch-rules.json", "dispatch.json", "fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json", "cleanup.json", "lab-after.json", "summary.json", "ids.env", "cleanup-armed.json"]) {
    test(`${name} is required`, () => {
      expectRejected(verify(passing(), (texts) => void delete texts[name]), name);
    });
  }

  test("a file the plan does not name is rejected", () => {
    expectRejected(verify(passing(), (texts) => void (texts["extra.json"] = "{}")), "extra.json is not an evidence file");
  });

  test("a file that is not JSON, has no status, or has a status without its reason or observed value is rejected", () => {
    expectRejected(verify(passing(), (texts) => void (texts["fresh.json"] = "{not json")), "fresh.json is not JSON");
    expectRejected(verify(passing(), (texts) => void (texts["fresh.json"] = JSON.stringify({ observed: {} }))), "fresh.json has no status");
    const fixture = passing();
    fixture.files["fresh.json"] = { status: "fail", observed: {} };
    expectRejected(verify(fixture), "fresh.json is fail without a reason");
    fixture.files["fresh.json"] = { status: "not_run", reason: "Measurement 1 failed", observed: {} };
    expectRejected(verify(fixture), "observed value that does not fit status not_run");
  });

  test("a credential anywhere in the raw evidence is rejected", () => {
    expectRejected(verify(passing(), (texts) => void (texts["lab-before.json"] = `{"status":"pass","observed":{"token":"ghp_${"a".repeat(30)}"}}`)), "lab-before.json contains a credential");
  });

  test("a credential pasted as an IDs line is rejected without echoing it", () => {
    const token = `ghp_${"a".repeat(36)}`;
    const outcome = verify(passing(), (texts) => void (texts["ids.env"] = `${token}\n`));
    expectRejected(outcome, "ids.env contains a credential");
    expect(problemsOf(outcome).join("\n")).not.toContain(token);
  });
});

describe("missing or contradictory measurement evidence", () => {
  test("a pass file whose predicate is false is rejected", () => {
    const fixture = passing();
    (obj(obj(fixture.files["owned.json"]!.observed).predicates).neg_author_is_app as Obj).value = false;
    expectRejected(verify(fixture), "owned.json is pass although its evidence records an unmet");
  });

  test("a negative-control pull request that the owner authored is rejected even when its predicates say pass", () => {
    const fixture = passing();
    const commands = arr(obj(fixture.files["owned.json"]!.observed).commands).map(obj);
    commands.find((entry) => entry.tag === "neg.pr")!.stdout = JSON.stringify({ number: 16, head: { sha: SHA("5") }, user: { login: "donbeave" } });
    expectRejected(verify(fixture), "owned.json is pass although the negative-control pull request was authored by donbeave");
  });

  test("a negative-control pull request without a readable author is rejected", () => {
    const fixture = passing();
    const commands = arr(obj(fixture.files["owned.json"]!.observed).commands).map(obj);
    commands.find((entry) => entry.tag === "neg.pr")!.stdout = JSON.stringify({ number: 16, head: { sha: SHA("5") } });
    expectRejected(verify(fixture), "authored by an unreadable user");
  });

  test("a RECORD head that is not the commit the owner pushed is rejected even when its predicates say pass", () => {
    const fixture = passing();
    const commands = arr(obj(fixture.files["owned.json"]!.observed).commands).map(obj);
    commands.find((entry) => entry.tag === "neg.commit-sha")!.stdout = `${SHA("6")}\n`;
    expectRejected(verify(fixture), "the negative-control RECORD head is not the commit the owner pushed");
  });

  describe("the owner's push and commit are re-read from the raw receipts", () => {
    const commandsOf = (fixture: Fixture): Obj[] => arr(obj(fixture.files["owned.json"]!.observed).commands).map(obj);
    const receipt = (fixture: Fixture, tag: string): Obj => commandsOf(fixture).find((entry) => entry.tag === tag)!;
    const removeReceipt = (fixture: Fixture, tag: string): void => {
      const observed = obj(fixture.files["owned.json"]!.observed);
      observed.commands = commandsOf(fixture).filter((entry) => entry.tag !== tag);
    };
    const headCommit = (fixture: Fixture): Obj => obj(JSON.parse(String(receipt(fixture, "neg.head-commit").stdout)) as Json);
    const setHeadCommit = (fixture: Fixture, change: (commit: Obj) => void): void => {
      const value = headCommit(fixture);
      change(value);
      receipt(fixture, "neg.head-commit").stdout = JSON.stringify(value);
    };
    const PUSH = "the receipt of the owner's negative-control push is missing or did not exit zero";
    const BRANCH_READ = "no ref read shows the negative-control branch at the commit the owner pushed";
    const COMMIT = "the negative-control head commit is not the owner's commit";

    test("the owner's receipts as recorded are accepted", () => {
      expect(verify(passing())).toEqual({ ok: true, verdict: "PASS" });
    });

    const RECOMPUTED = "differs from the value recomputed from the raw negative-control receipts";

    test("a recorded code-owner request that the timeline receipt does not show is rejected", () => {
      const fixture = passing();
      receipt(fixture, "neg.graphql").stdout = JSON.stringify(negGraphql(false));
      expectRejected(verify(fixture), `the recorded neg_code_owner_requested ${RECOMPUTED}`);
    });

    test("a recorded BLOCKED read that the timeline receipt does not show is rejected", () => {
      const fixture = passing();
      const value = negGraphql(true) as Obj;
      obj(obj(obj(value.data).repository).pullRequest).mergeStateStatus = "CLEAN";
      receipt(fixture, "neg.graphql").stdout = JSON.stringify(value);
      expectRejected(verify(fixture), `the recorded neg_blocked_no_approval ${RECOMPUTED}`);
    });

    test("a recorded no-approval read that the reviews receipt contradicts is rejected", () => {
      const fixture = passing();
      receipt(fixture, "neg.reviews").stdout = JSON.stringify([{ state: "APPROVED" }]);
      expectRejected(verify(fixture), `the recorded neg_blocked_no_approval ${RECOMPUTED}`);
    });

    test("a missing or unreadable timeline receipt is rejected", () => {
      const missing = passing();
      removeReceipt(missing, "neg.graphql");
      expectRejected(verify(missing), "the negative-control timeline receipt (neg.graphql) is missing or unreadable");
      const garbled = passing();
      receipt(garbled, "neg.graphql").stdout = "not json";
      expectRejected(verify(garbled), "the negative-control timeline receipt (neg.graphql) is missing or unreadable");
    });

    test("a timeline receipt that exited nonzero is rejected even when its JSON parses", () => {
      const fixture = passing();
      receipt(fixture, "neg.graphql").exit_code = 1;
      expectRejected(verify(fixture), "the negative-control timeline receipt (neg.graphql) is missing or unreadable");
    });

    test("a push that exited nonzero is rejected", () => {
      const fixture = passing();
      receipt(fixture, "neg.push").exit_code = 128;
      expectRejected(verify(fixture), PUSH);
    });

    test("a missing push receipt is rejected", () => {
      const fixture = passing();
      removeReceipt(fixture, "neg.push");
      expectRejected(verify(fixture), PUSH);
    });

    for (const [name, change] of [
      ["shows another commit", (entry: Obj) => (entry.stdout = JSON.stringify([{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: SHA("9") } }]))],
      ["failed", (entry: Obj) => (entry.exit_code = 1)],
      ["shows no ref", (entry: Obj) => (entry.stdout = "[]")],
      ["shows two refs", (entry: Obj) => (entry.stdout = JSON.stringify([{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: SHA("5") } }, { ref: `refs/heads/${NEG_BRANCH}-2`, object: { sha: SHA("5") } }]))],
      ["shows another ref", (entry: Obj) => (entry.stdout = JSON.stringify([{ ref: "refs/heads/velnor/formula/owned", object: { sha: SHA("5") } }]))],
      ["is not JSON", (entry: Obj) => (entry.stdout = "not json")],
    ] as const) {
      test(`a branch readback that ${name} is rejected`, () => {
        const fixture = passing();
        change(receipt(fixture, `branch.read.${NEG_BRANCH}`));
        expectRejected(verify(fixture), BRANCH_READ);
      });
    }

    test("a missing branch readback is rejected", () => {
      const fixture = passing();
      removeReceipt(fixture, `branch.read.${NEG_BRANCH}`);
      expectRejected(verify(fixture), BRANCH_READ);
    });

    for (const [name, change] of [
      ["a commit of another SHA", (commit: Obj) => (commit.sha = SHA("9"))],
      ["another author name", (commit: Obj) => (obj(obj(commit.commit).author).name = "Someone Else")],
      ["another author email", (commit: Obj) => (obj(obj(commit.commit).author).email = "someone@example.com")],
      ["another committer name", (commit: Obj) => (obj(obj(commit.commit).committer).name = "GitHub")],
      ["another committer email", (commit: Obj) => (obj(obj(commit.commit).committer).email = "noreply@github.com")],
      ["no sign-off", (commit: Obj) => (obj(commit.commit).message = "experiment negative control")],
      ["a sign-off of another identity", (commit: Obj) => (obj(commit.commit).message = "experiment negative control\n\nSigned-off-by: Someone Else <someone@example.com>")],
      ["another subject", (commit: Obj) => (obj(commit.commit).message = `experiment owner direct push\n\nSigned-off-by: ${OWNER_NAME} <${OWNER_EMAIL}>`)],
      ["no message", (commit: Obj) => delete obj(commit.commit).message],
    ] as const) {
      test(`a head commit with ${name} is rejected`, () => {
        const fixture = passing();
        setHeadCommit(fixture, change);
        expectRejected(verify(fixture), COMMIT);
      });
    }

    test("a missing head commit receipt is rejected", () => {
      const fixture = passing();
      removeReceipt(fixture, "neg.head-commit");
      expectRejected(verify(fixture), COMMIT);
    });
  });

  test("a pass file without a predicate the plan requires is rejected", () => {
    for (const [name, predicate] of [["owned.json", "neg_merged_by_owner"], ["owned.json", "neg_base_not_drifted"], ["owned.json", "neg_record_head_is_owner_push"], ["owned.json", "neg_git_steps_succeeded"], ["owned.json", "neg_branch_at_owner_push"], ["owned.json", "neg_code_owner_requested"], ["strict.json", "b_merged"], ["fresh.json", "measurement_complete"], ["branch-rules.json", "no_classic_protection"]] as const) {
      const fixture = passing();
      delete obj(obj(fixture.files[name]!.observed).predicates)[predicate];
      expectRejected(verify(fixture), `${name} is pass without true evidence for ${predicate}`);
    }
  });

  test("a pass file whose wait expired is rejected", () => {
    const fixture = passing();
    obj(fixture.files["fresh.json"]!.observed).waits = [{ name: "fresh:merge", outcome: "expired", bound: "queue", bound_seconds: 21600 }];
    expectRejected(verify(fixture), "fresh.json is pass although");
  });

  test("a passing measurement without its required wait receipt is rejected", () => {
    const fixture = passing();
    delete obj(fixture.files["fresh.json"]!.observed).waits;
    expectRejected(verify(fixture), "fresh.json is pass without wait receipts for fresh:merge");
  });

  test("a satisfied wait that exceeds its planned bound is rejected", () => {
    const fixture = passing();
    obj(fixture.files["fresh.json"]!.observed).waits = [waitReceipt("fresh:merge", "queue", 21600, 21601)];
    expectRejected(verify(fixture), "fresh.json is pass although");
  });

  test("a satisfied wait without a planned bound is rejected", () => {
    const fixture = passing();
    const wait = { ...waitReceipt("fresh:merge", "queue", 21600) as Obj };
    delete wait.bound;
    obj(fixture.files["fresh.json"]!.observed).waits = [wait];
    expectRejected(verify(fixture), "fresh.json is pass although");
  });

  test("a dispatch log wait cannot claim the queue bound", () => {
    const fixture = passing();
    const first = (obj(fixture.files["dispatch.json"]!.observed).dispatches as Json[])[0] as Obj;
    first.log_wait = waitReceipt("dispatch-log:fresh", "queue", 21600, 20000);
    expectRejected(verify(fixture), "dispatch.json is pass although");
  });

  test("an observed wait cannot claim a longer category than its operation", () => {
    const fixture = passing();
    obj(fixture.files["owned.json"]!.observed).waits = [waitReceipt("owned:phase-1", "queue", 21600, 2000)];
    expectRejected(verify(fixture), "owned.json is pass although");
  });

  test("an observed wait with an unknown name is rejected", () => {
    const fixture = passing();
    obj(fixture.files["fresh.json"]!.observed).waits = [waitReceipt("unknown:operation", "queue", 21600)];
    expectRejected(verify(fixture), "fresh.json is pass although");
  });

  test("a pass dispatch.json with a rejected dispatch or a missing label is rejected", () => {
    const rejected = passing();
    ((obj(rejected.files["dispatch.json"]!.observed).dispatches as Json[])[3] as Obj).accepted = false;
    expectRejected(verify(rejected), "dispatch.json is pass although");
    const missing = passing();
    (obj(missing.files["dispatch.json"]!.observed).dispatches as Json[]).pop();
    expectRejected(verify(missing), "dispatch.json does not list every planned dispatch");
  });

  test("a pass ruleset.json without every readback assertion is rejected", () => {
    const fixture = passing();
    delete obj(obj(fixture.files["ruleset.json"]!.observed).assertions).norm_equal;
    expectRejected(verify(fixture), "ruleset.json is pass without every readback assertion true");
  });

  test("a fail file that records no unmet predicate, wait or prerequisite is rejected", () => {
    const fixture = failingAt(5);
    (obj(obj(fixture.files["strict.json"]!.observed).predicates)[REQUIRED_PREDICATES["strict.json"]![0]!] as Obj).value = true;
    expectRejected(verify(fixture), "strict.json is fail although its evidence records no unmet");
  });

  test("a summary that says PASS over a failed file, or FAIL over passing files, is rejected", () => {
    const failed = failingAt(5);
    failed.summary = { ...summaryOf(passing().files) };
    expectRejected(verify(failed), "summary.json verdict PASS contradicts");
    const passed = passing();
    passed.summary = { ...summaryOf(failingAt(5).files) };
    expectRejected(verify(passed), "summary.json verdict FAIL contradicts");
  });

  test("a summary entry or failed-measurement list that differs from the files is rejected", () => {
    const fixture = failingAt(5);
    const summary = summaryOf(fixture.files);
    obj(obj(summary.measurements)["5"]).status = "pass";
    fixture.summary = summary;
    expectRejected(verify(fixture), "summary.json entry 5 contradicts");
    const lists = failingAt(5);
    lists.summary = { ...summaryOf(lists.files), first_failed_measurement: 4 };
    expectRejected(verify(lists), "summary.json lists failed or not_run measurements that differ");
  });

  test("a summary that records a continue-past deviation or other wait bounds is rejected", () => {
    const deviated = passing();
    deviated.summary = { ...summaryOf(deviated.files), continued_past: [5] };
    expectRejected(verify(deviated), "continue-past deviation");
    const bounds = passing();
    bounds.summary = { ...summaryOf(bounds.files), bounds: {} };
    expectRejected(verify(bounds), "wait bounds of the plan");
  });
});

describe("a mid-trial FAIL", () => {
  for (const measurement of [3, 4, 5, 6, 7] as const) {
    test(`at measurement ${measurement} is accepted when every later measurement is not_run and cleanup passed`, () => {
      expect(verify(failingAt(measurement))).toEqual({ ok: true, verdict: "FAIL" });
    });
  }

  test("accepts a rerun-a RECORD without a pull request number as an early return after two dispatches", () => {
    const fixture = failingAt(4);
    fixture.files["rerun.json"] = {
      status: "fail",
      reason: "observation a did not produce a pull request record",
      observed: {
        a: { run_id: 2, record: { pullRequestNumber: null, resultingHead: SHA("a") } },
        commands: [],
        predicates: { measurement_complete: { value: false, rule: "every planned step of the measurement ran; an early return names the step it stopped at", inputs: ["observation a did not produce a pull request record"], evaluated_at: "2026-12-08T00:00:00Z" } },
      },
    };
    const dispatch = obj(fixture.files["dispatch.json"]!.observed);
    const dispatches = dispatch.dispatches as Json[];
    dispatches[1] = { ...obj(dispatches[1]), run: { id: 2, status: "completed", conclusion: "success" }, record: { pullRequestNumber: null, resultingHead: SHA("a") } };
    dispatch.dispatches = dispatches.slice(0, 2);
    delete fixture.ids.RERUN_PR;
    delete fixture.ids.RERUN_RUN_C;
    obj(obj(fixture.files["cleanup.json"]!.observed).created).prs = [11];
    fixture.result = "# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 4 (measurement_complete)\n";
    expect(verify(fixture)).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("rejects a two-dispatch rerun prefix without the null pull request RECORD evidence", () => {
    const fixture = failingAt(4);
    const observed = obj(fixture.files["rerun.json"]!.observed);
    observed.a = { run_id: 2, record: { pullRequestNumber: 12, resultingHead: SHA("a") } };
    const dispatch = obj(fixture.files["dispatch.json"]!.observed);
    dispatch.dispatches = (dispatch.dispatches as Json[]).slice(0, 2);
    expectRejected(verify(fixture), "dispatch.json does not list exactly the dispatch prefix through measurement 4");
  });

  test("is rejected when a later measurement ran", () => {
    const fixture = failingAt(5);
    fixture.files["owned.json"] = passing().files["owned.json"]!;
    expectRejected(verify(fixture), "measurement 6 ran after measurement 5 stopped the trial");
  });

  test("strict opening IDs remain bound to successful dispatches after an early return", () => {
    const fixture = failingAt(5);
    fixture.files["strict.json"] = {
      status: "fail",
      reason: "strict-b-merge was rejected",
      observed: {
        commands: [],
        predicates: { measurement_complete: { value: false, rule: "measurement incomplete", inputs: ["strict-b-merge rejected"], evaluated_at: "2026-12-08T00:00:00Z" } },
      },
    };
    delete fixture.ids.STRICT_A_MERGE;
    delete fixture.ids.STRICT_B_HEAD_NEW;
    fixture.result = "# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 5 (measurement_complete)\n";
    expect(verify(fixture)).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("requires exactly the dispatch prefix reached through the failed measurement", () => {
    const missing = failingAt(5);
    (obj(missing.files["dispatch.json"]!.observed).dispatches as Json[]).pop();
    expectRejected(verify(missing), "dispatch.json does not list exactly the dispatch prefix through measurement 5");
    const extra = failingAt(5);
    const dispatches = obj(extra.files["dispatch.json"]!.observed).dispatches as Json[];
    dispatches.push((obj(passing().files["dispatch.json"]!.observed).dispatches as Json[])[8]!);
    expectRejected(verify(extra), "dispatch.json does not list exactly the dispatch prefix through measurement 5");
  });

  test("rejects a strict-b opening attempted after strict-a opening fails", () => {
    const fixture = failingAtFirstDispatch();
    const dispatches = (obj(passing().files["dispatch.json"]!.observed).dispatches as Json[]).slice(0, 6).map(obj);
    Object.assign(dispatches[4]!, { accepted: false, http_status: 422, run: null, wait: null, log_wait: null, record: null });
    Object.assign(dispatches[5]!, { accepted: true });
    const observed = obj(fixture.files["dispatch.json"]!.observed);
    observed.dispatches = dispatches as Json[];
    observed.predicates = { measurement_complete: { value: false, rule: "every planned step ran", inputs: ["strict-a-open failed"], evaluated_at: "2026-12-08T00:00:00Z" } };
    fixture.files["dispatch.json"] = { status: "fail", reason: "strict-a-open was rejected", observed };
    expectRejected(verify(fixture), "dispatch.json does not list exactly the dispatch prefix");
  });

  test("accepts the six dispatches reached when the strict both-clean wait expires", () => {
    const fixture = failingAt(5);
    fixture.files["strict.json"] = {
      status: "fail",
      reason: "strict:both-clean expired",
      observed: {
        ...obj(fixture.files["strict.json"]!.observed),
        waits: [{ name: "strict:both-clean", outcome: "expired" }],
      },
    };
    (obj(fixture.files["dispatch.json"]!.observed).dispatches as Json[]).splice(6);
    delete fixture.ids.STRICT_A_MERGE;
    delete fixture.ids.STRICT_B_HEAD_NEW;
    obj(obj(fixture.files["cleanup.json"]!.observed).created).prs = Object.entries(fixture.ids).filter(([key]) => key.endsWith("_PR")).map(([, value]) => Number(value));
    expect(verify(fixture)).toEqual({ ok: true, verdict: "FAIL" });
    (obj(fixture.files["dispatch.json"]!.observed).dispatches as Json[]).pop();
    expectRejected(verify(fixture), "dispatch.json does not list exactly the dispatch prefix through measurement 5");
  });

  test("accepts dispatch evidence ending at the first failed owned proposal", () => {
    const fixture = failingAt(6);
    const owned = fixture.files["owned.json"]!.observed as Obj;
    const firstPredicate = REQUIRED_PREDICATES["owned.json"]![0]!;
    (obj(owned.predicates)[firstPredicate] as Obj).value = false;
    fixture.files["owned.json"] = { status: "fail", reason: `predicate failed: ${firstPredicate}`, observed: owned };
    (obj(fixture.files["dispatch.json"]!.observed).dispatches as Json[]).splice(9);
    delete fixture.ids.NEG_PR;
    delete fixture.ids.NEG_HEAD;
    delete fixture.ids.DIRECT_RUN;
    fixture.result = `# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 6 (${firstPredicate})\n`;
    expect(verify(fixture)).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("is rejected when a not_run reason names no earlier failed measurement", () => {
    for (const reason of ["skipped", "Measurement 7 failed", "Measurement 3 failed (fresh proposal)"]) {
      const fixture = failingAt(5);
      fixture.files["owned.json"] = { status: "not_run", reason, observed: null };
      expectRejected(verify(fixture), "owned.json is not_run without naming an earlier failed measurement");
    }
  });

  test("is rejected when result.md names another measurement or no failed predicate", () => {
    const other = failingAt(5);
    other.result = "Verdict: FAIL\nFailed predicate: measurement 4\n";
    expectRejected(verify(other), "does not name the failed predicate of measurement 5");
    const none = failingAt(5);
    none.result = "Verdict: FAIL\n";
    expectRejected(verify(none), "does not name the failed predicate of measurement 5");
  });

  test("is rejected when result.md names the failed measurement with the wrong predicate", () => {
    const fixture = failingAt(5);
    fixture.result = "Verdict: FAIL\nFailed predicate: measurement 5 (wrong predicate)\n";
    expectRejected(verify(fixture), "does not name the failed predicate of measurement 5");
  });

  test("is rejected when a measurement failure has only a general reason", () => {
    const fixture = failingAt(5);
    (obj(obj(fixture.files["strict.json"]!.observed).predicates)[REQUIRED_PREDICATES["strict.json"]![0]!] as Obj).value = true;
    obj(fixture.files["strict.json"]!.observed).reasons = ["general reason"];
    fixture.result = "Verdict: FAIL\nFailed predicate: measurement 5 (general reason)\n";
    expectRejected(verify(fixture), "does not name the failed predicate of measurement 5");
  });

  test("is rejected when cleanup did not pass after the lab was written", () => {
    const fixture = failingAt(5);
    fixture.files["cleanup.json"] = { status: "fail", reason: "cleanup did not restore the lab", observed: { ...cleanObserved(), remaining_recorded_refs: [{ ref: "refs/heads/velnor/formula/owned" }] } };
    fixture.files["lab-after.json"] = { status: "fail", reason: "after projection differs", observed: { projection: projectionOfLab(), projection_before: projectionOfLab(), projections_equal: false } };
    expectRejected(verify(fixture), "cleanup did not pass after a write to the lab");
  });

  test("is rejected when cleanup claims a pass while a recorded branch remains or the lab differs", () => {
    const remaining = failingAt(5);
    (remaining.files["cleanup.json"]!.observed as Obj).remaining_recorded_refs = [{ ref: "refs/heads/velnor/formula/owned" }];
    expectRejected(verify(remaining), "cleanup.json is pass although");
    const differs = failingAt(5);
    (differs.files["lab-after.json"]!.observed as Obj).projection = { ...projectionOfLab() as Obj, rulesets: [] };
    expectRejected(verify(differs), "the lab after cleanup differs from the lab before the trial");
    const afterCleanup = failingAt(5);
    (afterCleanup.files["cleanup.json"]!.observed as Obj).projection_after = { ...projectionOfLab() as Obj, settings: { allow_auto_merge: true } };
    expectRejected(verify(afterCleanup), "the lab after cleanup differs from the lab before the trial");
  });
});

describe("a rejected first dispatch", () => {
  test("is accepted as a dispatch-contract FAIL with the attempted dispatch recorded", () => {
    expect(verify(failingAtFirstDispatch())).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("is rejected without the attempted first dispatch evidence", () => {
    const fixture = failingAtFirstDispatch();
    obj(fixture.files["dispatch.json"]!.observed).dispatches = [];
    expectRejected(verify(fixture), "dispatch.json does not identify the first attempted dispatch");
  });
});

describe("cleanup ownership", () => {
  test("rejects a cancelled dispatch-owned run without a completed cleanup confirmation", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    cleanup.actions = [{ action: "cancel run", id: 1, exit_code: 0 }];
    cleanup.runs = [{ id: 1, status: "in_progress", conclusion: null }];
    cleanup.runs_terminal = true;
    expectRejected(verify(fixture), "cleanup.json does not confirm every cancelled run completed");
  });

  test("accepts a cancelled run from paginated discovery for a recorded head and branch", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    const created = obj(cleanup.created);
    created.heads = [SHA("d")];
    (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
    cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify([{ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "tap-experiment", head_sha: SHA("d"), status: "completed", conclusion: "cancelled" }] }]) }];
    cleanup.runs = [{ id: 900, status: "completed", conclusion: "cancelled" }];
    expect(verify(fixture)).toEqual({ ok: true, verdict: "PASS" });
  });

  test("accepts pre-cancellation discovery with terminal cancellation confirmation", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    obj(cleanup.created).heads = [SHA("d")];
    (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
    cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify([{ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "tap-experiment", head_sha: SHA("d"), status: "in_progress", conclusion: null }] }]) }];
    cleanup.runs = [{ id: 900, status: "completed", conclusion: "cancelled" }];
    expect(verify(fixture)).toEqual({ ok: true, verdict: "PASS" });
  });

  test("accepts a cancelled run from single-page discovery for a recorded head and branch", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    obj(cleanup.created).heads = [SHA("d")];
    (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
    cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify({ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "tap-experiment", head_sha: SHA("d"), status: "completed", conclusion: "cancelled" }] }) }];
    cleanup.runs = [{ id: 900, status: "completed", conclusion: "cancelled" }];
    expect(verify(fixture)).toEqual({ ok: true, verdict: "PASS" });
  });

  for (const [shape, stdout] of [
    ["a page without workflow_runs", JSON.stringify([{ runs: [{ id: 900 }] }])],
    ["a nested page array", JSON.stringify([[{ workflow_runs: [{ id: 900 }] }]])],
    ["a bare run list", JSON.stringify([{ id: 900, name: "Tap experiment check" }])],
    ["a string", JSON.stringify("workflow_runs")],
    ["text that is not JSON", "workflow_runs: 900"],
  ] as const) {
    test(`does not take ownership of a cancelled run from ${shape}`, () => {
      const fixture = passing();
      const cleanup = obj(fixture.files["cleanup.json"]!.observed);
      obj(cleanup.created).heads = [SHA("d")];
      (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
      cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout }];
      cleanup.runs = [{ id: 900, status: "completed", conclusion: "cancelled" }];
      expectRejected(verify(fixture), "cleanup.json cancelled a run that the trial did not create");
    });
  }

  for (const [ending, terminal, accepted] of [
    ["finished naturally while cleanup cancelled it", { id: 900, status: "completed", conclusion: "success" }, true],
    ["still running after cleanup", { id: 900, status: "in_progress", conclusion: null }, false],
  ] as const) {
    test(`${accepted ? "accepts" : "rejects"} a discovered owned run that ${ending}`, () => {
      const fixture = passing();
      const cleanup = obj(fixture.files["cleanup.json"]!.observed);
      obj(cleanup.created).heads = [SHA("d")];
      (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
      cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify([{ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "tap-experiment", head_sha: SHA("d"), status: "in_progress", conclusion: null }] }]) }];
      cleanup.runs = [terminal];
      if (accepted) expect(verify(fixture)).toEqual({ ok: true, verdict: "PASS" });
      else expectRejected(verify(fixture), "cleanup.json cancelled a run that the trial did not create");
    });
  }

  test("rejects a discovered run that is not cancelled and absent from dispatch evidence", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    obj(cleanup.created).heads = [SHA("d")];
    (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
    cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify([{ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "tap-experiment", head_sha: SHA("d"), status: "in_progress", conclusion: null }] }]) }];
    expectRejected(verify(fixture), "cleanup.json cancelled a run that the trial did not create");
  });

  test("rejects a cancelled discovered run on a different head SHA", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    obj(cleanup.created).heads = [SHA("d")];
    (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
    cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify([{ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "tap-experiment", head_sha: SHA("e"), status: "completed", conclusion: "cancelled" }] }]) }];
    cleanup.runs = [{ id: 900, status: "completed", conclusion: "cancelled" }];
    expectRejected(verify(fixture), "cleanup.json cancelled a run that the trial did not create");
  });

  test("rejects a cancelled discovered run on a different branch", () => {
    const fixture = passing();
    const cleanup = obj(fixture.files["cleanup.json"]!.observed);
    obj(cleanup.created).heads = [SHA("d")];
    (cleanup.actions as Json[]).push({ action: "cancel run", id: 900 });
    cleanup.commands = [{ tag: `cleanup.runs-for-head.${SHA("d").slice(0, 12)}`, stdout: JSON.stringify([{ workflow_runs: [{ id: 900, name: "Tap experiment check", head_branch: "foreign-branch", head_sha: SHA("d"), status: "completed", conclusion: "cancelled" }] }]) }];
    cleanup.runs = [{ id: 900, status: "completed", conclusion: "cancelled" }];
    expectRejected(verify(fixture), "cleanup.json cancelled a run that the trial did not create");
  });

  test("rejects cancellation of a run absent from dispatch evidence", () => {
    const fixture = passing();
    obj(obj(fixture.files["cleanup.json"]!.observed).created).runs = [999999];
    (obj(fixture.files["cleanup.json"]!.observed).actions as Json[]).push({ action: "cancel run", id: 999999 });
    expectRejected(verify(fixture), "cleanup.json cancelled a run that the trial did not create");
  });

  test("strict opening cleanup uses the successful dispatch RECORD when the other opening has none", () => {
    expect(verify(failingAtStrictOpeningDispatch())).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("rejects a cleanup PR recorded by a failed strict opening dispatch", () => {
    const fixture = failingAtStrictOpeningDispatch();
    const dispatches = (obj(fixture.files["dispatch.json"]!.observed).dispatches as Json[]).map(obj);
    const failedOpening = dispatches.find((dispatch) => dispatch.label === "strict-b-open")!;
    failedOpening.record = { pullRequestNumber: 14 };
    (obj(obj(fixture.files["cleanup.json"]!.observed).created).prs as Json[]).push(14);
    expectRejected(verify(fixture), "closed pull requests that are not exactly the pull requests of the dispatch RECORDs");
  });

  test("an unrecorded closed pull request is rejected after a strict opening returns early", () => {
    const fixture = failingAtStrictOpeningDispatch();
    (obj(obj(fixture.files["cleanup.json"]!.observed).created).prs as Json[]).push(99);
    expectRejected(verify(fixture), "closed pull requests that are not exactly the pull requests of the dispatch RECORDs");
  });

  test("a pull request that cleanup closed but no dispatch RECORD named is rejected", () => {
    const fixture = failingAt(5);
    (obj(obj(fixture.files["cleanup.json"]!.observed).created).prs as Json[]).push(99);
    expectRejected(verify(fixture), "closed pull requests that are not exactly the pull requests of the dispatch RECORDs");
  });

  test("a RECORD pull request that cleanup did not close is rejected", () => {
    const fixture = failingAt(5);
    obj(obj(fixture.files["cleanup.json"]!.observed).created).prs = [11, 12, 13];
    expectRejected(verify(fixture), "closed pull requests that are not exactly the pull requests of the dispatch RECORDs");
  });

  test("a branch the plan does not name, or a kept branch, is rejected", () => {
    const foreign = failingAt(5);
    (obj(obj(foreign.files["cleanup.json"]!.observed).created).branches as Json[]).push("main");
    expectRejected(verify(foreign), "deleted a branch that the plan does not name");
    const kept = failingAt(5);
    (kept.files["cleanup.json"]!.observed as Obj).actions = [{ action: "keep branch", branch: "velnor/formula/negative-control" }];
    expectRejected(verify(kept), "kept a recorded branch");
  });

  test("a ruleset ID that cleanup and ids.env disagree on is rejected", () => {
    const fixture = failingAt(5);
    fixture.ids.RULESET_ID = "78";
    expectRejected(verify(fixture), "disagree on the ruleset ID");
  });
});

describe("the guards of the preflight", () => {
  function preflightOf(fixture: Fixture): Obj {
    return obj(obj(fixture.files["preflight.json"]!.observed).prerequisites);
  }

  test("a credential of another user is rejected", () => {
    const fixture = passing();
    obj(preflightOf(fixture).owner_user).login = "someone-else";
    expectRejected(verify(fixture), "does not record the credential as donbeave");
  });

  test("a PASS whose setup commit diverged from main is rejected", () => {
    const fixture = passing();
    preflightOf(fixture).setup_sha_vs_main = "diverged";
    expectRejected(verify(fixture), "setup commit identical to or ahead of main");
  });

  for (const name of ["contents", "pull_requests"]) {
    test(`an installation granted ${name} read only is rejected`, () => {
      const fixture = passing();
      obj(obj(preflightOf(fixture).lab_app_installation).permissions)[name] = "read";
      expectRejected(verify(fixture), "does not record the lab App installation as active");
    });
  }

  for (const [name, level] of [["workflows", "write"], ["workflows", "read"], ["actions", "write"]] as const) {
    test(`an installation that also grants ${name} ${level} is rejected, because production's App lacks the permission`, () => {
      const fixture = passing();
      obj(obj(preflightOf(fixture).lab_app_installation).permissions)[name] = level;
      expectRejected(verify(fixture), "exactly contents write, pull_requests write and metadata read (no workflows)");
    });
  }

  test("a lab App whose permissions differ from the recorded tailrocks-tap-bot permissions is rejected even when they are the exact set", () => {
    const fixture = passing();
    obj(obj(preflightOf(fixture).production_app_installation).permissions).issues = "write";
    expectRejected(verify(fixture), "equal to those of tailrocks-tap-bot");
  });

  test("a preflight that recorded no production installation is rejected", () => {
    const fixture = passing();
    preflightOf(fixture).production_app_installation = null;
    expectRejected(verify(fixture), "equal to those of tailrocks-tap-bot");
  });

  test("an owner credential whose recorded scopes lack workflow is rejected", () => {
    const fixture = passing();
    preflightOf(fixture).owner_scopes = ["admin:org", "repo"];
    expectRejected(verify(fixture), "OAuth scopes with workflow");
  });

  test("a preflight that recorded no owner scopes is rejected", () => {
    const fixture = passing();
    preflightOf(fixture).owner_scopes = null;
    expectRejected(verify(fixture), "OAuth scopes with workflow");
  });

  test("a lab workflow that still requests the workflows permission is rejected", () => {
    const fixture = passing();
    obj(preflightOf(fixture).fix_markers_on_main).no_workflows_permission = false;
    expectRejected(verify(fixture), "does not record every fix marker on the lab workflow");
  });

  test("an installed workflow that differs from the file at the merge commit of pull request 446 is rejected", () => {
    const fixture = passing();
    obj(preflightOf(fixture).workflow_identity).merge_commit_blob = SHA("d");
    expectRejected(verify(fixture), "equal to the file at the merge commit of pull request 446");
    const unmerged = passing();
    obj(preflightOf(unmerged).workflow_identity).merged = false;
    expectRejected(verify(unmerged), "equal to the file at the merge commit of pull request 446");
  });

  test("a preflight that passes while recording a collision or an incomplete in-flight inventory is rejected", () => {
    const fixture = passing();
    obj(preflightOf(fixture).in_flight_tap_experiment_runs).queued = 1;
    expectRejected(verify(fixture), "passes although it records a collision");
    const branch = passing();
    obj(obj(obj(branch.files["preflight.json"]!.observed).collision_check).branch_refs)["velnor/formula/negative-control"] = [{ ref: "refs/heads/velnor/formula/negative-control" }];
    expectRejected(verify(branch), "passes although it records a collision");
  });

  for (const inventory of ["preflight", "recheck"] as const) {
    for (const status of ["queued", "in_progress", "waiting", "requested", "pending"] as const) {
      test(`${inventory} rejects an in-flight inventory missing ${status}`, () => {
        const fixture = passing();
        const inflight = inventory === "preflight"
          ? obj(preflightOf(fixture).in_flight_tap_experiment_runs)
          : obj(obj(fixture.files["collision-recheck.json"]!.observed).in_flight_tap_experiment_runs);
        delete inflight[status];
        expectRejected(verify(fixture), "passes although it records a collision");
      });
    }
  }

  test("a repeated collision check that records a collision, or is missing, is rejected", () => {
    const collided = passing();
    collided.files["collision-recheck.json"]!.observed = { ...(collided.files["collision-recheck.json"]!.observed as Obj), experiment_open_pull_requests: [{ number: 3 }] };
    expectRejected(verify(collided), "collision-recheck.json passes although it records a collision");
    const missing = passing();
    delete missing.files["collision-recheck.json"];
    expectRejected(verify(missing), "collision-recheck.json exists exactly when the armed cleanup passed");
  });

  test("a failed optional queue-time read is accepted as telemetry without changing the measurement verdict", () => {
    const fixture = passing();
    fixture.files["queue-times.json"] = { status: "fail", reason: "unreadable: queue.runs exited 1", observed: { unreadable: ["queue.runs exited 1"], commands: [] } };
    expect(verify(fixture)).toEqual({ ok: true, verdict: "PASS" });
    const contradictory = passing();
    contradictory.files["queue-times.json"] = { status: "fail", reason: "unreadable: read failed", observed: { unreadable: [], commands: [] } };
    expectRejected(verify(contradictory), "queue-times.json is fail although");
    const contradictoryMeasurement = passing();
    (obj(obj(contradictoryMeasurement.files["fresh.json"]!.observed).predicates)[REQUIRED_PREDICATES["fresh.json"]![0]!] as Obj).value = false;
    contradictoryMeasurement.files["queue-times.json"] = fixture.files["queue-times.json"]!;
    expectRejected(verify(contradictoryMeasurement), "fresh.json is pass although");
    const missingMeasurement = passing();
    delete missingMeasurement.files["fresh.json"];
    missingMeasurement.files["queue-times.json"] = fixture.files["queue-times.json"]!;
    expectRejected(verify(missingMeasurement), "fresh.json is missing");
  });
});

describe("a trial that aborted before any write", () => {
  const failResult = (texts: Record<string, string>): string => {
    for (const name of ["preflight.json", "cleanup-armed.json", "collision-recheck.json"]) {
      const entry = JSON.parse(texts[name]!) as Obj;
      const observed = obj(entry.observed as Json);
      if (entry.status !== "fail") continue;
      const predicate = Object.entries(obj(observed.predicates as Json)).find(([, value]) => obj(value).value === false)?.[0];
      const reason = name === "cleanup-armed.json"
        ? predicate ?? (observed.reasons as string[] | undefined)?.[0] ?? String(entry.reason)
        : (observed.reasons as string[] | undefined)?.[0] ?? String(entry.reason);
      return `# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 1 (${reason})\n`;
    }
    throw new Error("aborted evidence has no failed prerequisite");
  };

  const collision = [endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), { stdout: [{ ref: "refs/heads/tap-experiment", object: { sha: SHA("a") } }] }] as NonNullable<Parameters<typeof healthyLab>[0]>[number];

  async function evidence(overrides: NonNullable<Parameters<typeof healthyLab>[0]>, armed = false): Promise<Record<string, string>> {
    const trial = fakeEnv(healthyLab(overrides));
    if (armed) trial.env.fs.writeFileSync("/state/watchdog.hb", new Date(Date.parse("2026-12-06T00:00:00Z")).toISOString());
    await makeTrial(trial.env).trial();
    expect(trial.writes()).toEqual([]);
    const texts = Object.fromEntries([...trial.files.entries()].filter(([path]) => path.startsWith("/raw/")).map(([path, value]) => [path.slice("/raw/".length), String(value)]));
    const failed = armed && JSON.parse(texts["cleanup-armed.json"]!).status === "fail"
      ? "cleanup-armed.json"
      : JSON.parse(texts["preflight.json"]!).status === "fail" ? "preflight.json" : "collision-recheck.json";
    expect((JSON.parse(texts[failed]!) as Obj).status).toBe("fail");
    return texts;
  }

  test("a preflight collision is accepted as a FAIL when the lab is shown unchanged", async () => {
    const texts = await evidence([collision]);
    expect(verifyTrial(texts, failResult(texts))).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("a failing armed cleanup is accepted as a FAIL when the lab is shown unchanged", async () => {
    const texts = await evidence([[tagIs(/^cleanup\.after\.repo$/), { exit_code: 1, stdout: { message: "Server Error" } }]], true);
    const cleanup = JSON.parse(texts["cleanup-armed.json"]!) as Obj;
    const recorded = Object.entries(obj(obj(cleanup.observed as Json).predicates)).find(([, value]) => obj(value).value === false)?.[0];
    expect(recorded).toBe("measurement_complete");
    expect(verifyTrial(texts, failResult(texts))).toEqual({ ok: true, verdict: "FAIL" });
    const generic = `# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 1 (${String(cleanup.reason)})\n`;
    expectRejected(verifyTrial(texts, generic), "does not name the failed predicate of measurement 1");
  });

  test("a collision that appeared after the preflight is accepted as a FAIL when the lab is shown unchanged", async () => {
    const texts = await evidence([[tagIs(/^recheck\.refs\.velnor\/formula\/negative-control$/), { stdout: [{ ref: "refs/heads/velnor/formula/negative-control", object: { sha: SHA("a") } }] }]], true);
    expect(verifyTrial(texts, failResult(texts))).toEqual({ ok: true, verdict: "FAIL" });
  });

  test("a prerequisite FAIL is rejected when result.md names a cause absent from the evidence", async () => {
    const texts = await evidence([collision]);
    const result = "# Trial 6\n\nVerdict: FAIL\nFailed predicate: measurement 1 (synthetic predicate)\n";
    expectRejected(verifyTrial(texts, result), "does not name the failed predicate of measurement 1");
  });

  test("an abort whose lab-after.json shows another lab than lab-before.json is rejected", async () => {
    const texts = await evidence([collision]);
    const after = JSON.parse(texts["lab-after.json"]!) as Obj;
    (after.observed as Obj).projection = { ...((after.observed as Obj).projection as Obj), settings: { allow_auto_merge: true } };
    texts["lab-after.json"] = JSON.stringify(after);
    expectRejected(verifyTrial(texts, failResult(texts)), "lab-after.json");
  });

  test("an abort that recorded no read of the lab after it is rejected", async () => {
    const texts = await evidence([collision]);
    texts["lab-after.json"] = JSON.stringify({ status: "not_run", reason: "Measurement 1 failed", observed: null });
    expectRejected(verifyTrial(texts, failResult(texts)), "lab-after.json");
  });

  test("an abort whose lab changed is recorded by the harness as a failing lab-after.json, which is rejected", async () => {
    const texts = await evidence([collision, [tagIs(/^unchanged\.repo$/), { stdout: { permissions: { admin: true }, allow_auto_merge: true, default_branch: "main" } }]]);
    expect((JSON.parse(texts["lab-after.json"]!) as Obj).status).toBe("fail");
    expectRejected(verifyTrial(texts, failResult(texts)), "lab-after.json");
  });

  test("an abort that names a resource in ids.env, or reports a write, is rejected", async () => {
    const texts = await evidence([collision]);
    texts["ids.env"] = `${texts["ids.env"]}RULESET_ID=77\n`;
    expectRejected(verifyTrial(texts, failResult(texts)), "ids.env names a resource");
  });

  test("an abort whose later measurement claims to have run is rejected", async () => {
    const texts = await evidence([collision]);
    texts["fresh.json"] = JSON.stringify({ status: "pass", observed: {} });
    expectRejected(verifyTrial(texts, failResult(texts)), "measurement 3 ran after measurement 1 stopped the trial");
  });

  test("an abort verdict of PASS is rejected", async () => {
    expectRejected(verifyTrial(await evidence([collision]), PASS_RESULT), "Verdict: FAIL");
  });
});

describe("the required predicates are the ones the harness evaluators emit", () => {
  const names = (...parts: Predicates[]): string[] => [...new Set(parts.flatMap((part) => Object.keys(part)))].sort();
  const withComplete = (...parts: Predicates[]): string[] => [...names(...parts), "measurement_complete"].sort();
  const sorted = (file: string): string[] => [...REQUIRED_PREDICATES[file]!].sort();

  test("fresh, re-proposal, strict, owned, direct and branch-rules", () => {
    expect(sorted("fresh.json")).toEqual(withComplete(evalFresh([])));
    expect(sorted("rerun.json")).toEqual(withComplete(evalRerunA([]), evalRerunB([]), evalRerunC([])));
    expect(sorted("strict.json")).toEqual(withComplete(evalStrict([])));
    expect(sorted("owned.json")).toEqual(withComplete(evalOwned([]), evalNegativeCreation([]), evalNegative([], "")));
    expect(sorted("direct.json")).toEqual(withComplete(evalDirect([], 1)));
    expect(sorted("branch-rules.json")).toEqual(names(evalBranchRules([], 1)));
  });
});

describe("the command line", () => {
  test("exits non-zero with a diagnostic on stderr when the raw evidence is absent", () => {
    const directory = mkdtempSync(join(tmpdir(), "trial-6-verify-"));
    try {
      mkdirSync(join(directory, "raw"));
      writeFileSync(join(directory, "result.md"), "# Trial 6\n\nVerdict: FAIL\n");
      const result = Bun.spawnSync({ cmd: [process.execPath, fileURLToPath(new URL("./verify.ts", import.meta.url)), directory], stdout: "pipe", stderr: "pipe" });
      expect(result.exitCode).toBe(1);
      expect(result.stdout.toString()).toBe("");
      expect(result.stderr.toString()).toContain("evidence check failed");
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });
});
