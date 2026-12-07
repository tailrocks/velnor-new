import { describe, expect, test } from "bun:test";
import { makeControls } from "./controls.ts";
import { makeDispatch } from "./dispatch.ts";
import { OTHER } from "./negative-lab.ts";
import { H1, H3 } from "./owned-fixtures.ts";
import { ownedLab } from "./owned-lab.ts";
import type { OwnedScenario } from "./owned-lab.ts";
import type { Obj, WaitRecord } from "./lib.ts";

async function measure(scenario: OwnedScenario = {}) {
  const lab = ownedLab(scenario);
  const result = await makeControls(lab.env, makeDispatch(lab.env)).mOwned();
  const approvals = lab.calls.filter((call) => call.tag === "owned.approve");
  const dispatches = lab.calls.filter((call) => /^dispatch\.owned-[123]$/.test(call.tag)).map((call) => call.tag.slice(9));
  const merges = lab.calls.filter((call) => call.kind === "run" && call.argv.includes("merge"));
  const predicates = result.observed.predicates as Record<string, { value: boolean; inputs: string[] }>;
  const waits = (result.observed.waits ?? []) as unknown as WaitRecord[];
  return { lab, result, approvals, dispatches, merges, predicates, waits };
}

describe("owned measurement through the real orchestration, with only the I/O faked", () => {
  test("a complete run approves H1 through the reviews API once, between the second and third dispatch, and passes", async () => {
    const { result, approvals, dispatches, merges, predicates, lab } = await measure();
    expect(Object.entries(predicates).filter(([, entry]) => !entry.value).map(([name]) => name)).toEqual([]);
    expect(result.status).toBe("pass");
    expect(dispatches).toEqual(["owned-1", "owned-2", "owned-3"]);
    expect(approvals.length).toBe(1);
    expect(approvals[0]!.argv).toContain(`commit_id=${H1}`);
    expect(approvals[0]!.argv).toContain("event=APPROVE");
    expect(lab.calls.indexOf(approvals[0]!)).toBeGreaterThan(lab.calls.findIndex((call) => call.tag === "dispatch.owned-2"));
    expect(lab.calls.indexOf(approvals[0]!)).toBeLessThan(lab.calls.findIndex((call) => call.tag === "dispatch.owned-3"));
    expect(merges.length).toBe(1);
    expect(predicates.measurement_complete!.value).toBe(true);
  });

  test("the branch of the owned proposal is recorded for cleanup after a read shows it at the dispatched head", async () => {
    const { lab } = await measure();
    expect(lab.env.ledger.created.branches).toEqual(expect.arrayContaining(["velnor/formula/owned", "velnor/formula/negative-control"]));
  });

  test("branch reads that keep failing fail the measurement with the stop named and leave an unconfirmed entry for each pushed head", async () => {
    const { result, predicates, lab } = await measure({ branchReadsFail: true });
    expect(result.status).toBe("fail");
    expect(result.failed_predicates).toEqual(["measurement_complete"]);
    expect(predicates.measurement_complete!.inputs).toEqual(["branch enrollment unconfirmed: velnor/formula/owned"]);
    expect(lab.env.ledger.created.branches).not.toContain("velnor/formula/owned");
    expect(lab.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: "velnor/formula/owned", head: H1 }, { branch: "velnor/formula/owned", head: H3 }]);
  });

  test("a second dispatch run that failed means the owner never approves and no third dispatch happens", async () => {
    const { result, approvals, dispatches, merges, predicates } = await measure({ secondRunConclusion: "failure" });
    expect(approvals).toEqual([]);
    expect(dispatches).toEqual(["owned-1", "owned-2"]);
    expect(merges).toEqual([]);
    expect(result.status).toBe("fail");
    expect(predicates.measurement_complete!.value).toBe(false);
    expect(predicates.measurement_complete!.inputs).toEqual(["the approval gate refused"]);
  });

  test("a read of another head that never shows the request disabled on H1 expires the wait and the owner never approves", async () => {
    const { result, approvals, waits } = await measure({ reads: (state) => (state.disabled ? { state: "OPEN", mergedAt: null, headRefOid: H3, mergeStateStatus: "BLOCKED", autoMergeRequest: null, reviewRequests: { nodes: [] } } : null) });
    expect(approvals).toEqual([]);
    expect(result.status).toBe("fail");
    expect(waits.some((wait) => wait.name === "owned:request-disabled-visible" && wait.outcome === "expired")).toBe(true);
    expect(String(result.reason)).toContain("expired waits: owned:request-disabled-visible (900 seconds)");
  });

  test("a disablement first confirmed more than 900 seconds after the run completed fails, however the delay arose", async () => {
    const { result, approvals, waits, predicates } = await measure({ readPullMs: 901_000 });
    expect(approvals).toEqual([]);
    expect(result.status).toBe("fail");
    const wait = waits.find((entry) => entry.name === "owned:request-disabled-visible")!;
    expect([wait.outcome, wait.bound]).toEqual(["expired", "reporting"]);
    expect(predicates.measurement_complete!.inputs).toEqual(["the approval gate refused"]);
  });

  test("a disablement confirmed 800 seconds after the run completed still passes", async () => {
    const { result, approvals } = await measure({ readPullMs: 800_000 });
    expect(result.status).toBe("pass");
    expect(approvals.length).toBe(1);
  });

  test("an approval command that fails stops the measurement before the third dispatch", async () => {
    const { result, dispatches, predicates } = await measure({ approveExit: 1 });
    expect(dispatches).toEqual(["owned-1", "owned-2"]);
    expect(result.status).toBe("fail");
    expect(predicates.measurement_complete!.inputs).toEqual(["the approval command failed"]);
  });

  test("an approval that never becomes visible expires its wait and stops before the third dispatch", async () => {
    const { result, dispatches, waits } = await measure({ neverApproved: true });
    expect(dispatches).toEqual(["owned-1", "owned-2"]);
    expect(waits.find((wait) => wait.name === "owned:approval-visible")!.outcome).toBe("expired");
    expect(result.status).toBe("fail");
  });

  test("an approval recorded on another commit fails the binding predicate", async () => {
    const { result, predicates } = await measure({ approvalCommit: OTHER });
    expect(predicates.t2_approval_bound_to_h1!.value).toBe(false);
    expect(result.status).toBe("fail");
  });

  test("an expired dispatch wait fails the measurement through the real conclude although every later read looks complete", async () => {
    const { result, predicates } = await measure({ firstRunStuck: true });
    expect(result.status).toBe("fail");
    expect(String(result.reason)).toContain("dispatch-run:owned-1 (21600 seconds)");
    expect(result.observed.expired_dispatch_waits).toContain("dispatch-run:owned-1");
    expect(JSON.stringify(result.observed.waits)).not.toContain("dispatch-run:owned-1");
    expect(predicates).toBeDefined();
  });

  test("a negative control whose pull request head differs from the local commit is refused by the real negative control and fails the measurement", async () => {
    const { result, merges, predicates } = await measure({ negative: { prHead: OTHER } });
    expect(merges).toEqual([]);
    expect(result.status).toBe("fail");
    expect(predicates.neg_head_is_pushed_commit!.value).toBe(false);
    expect(predicates.measurement_complete!.inputs).toEqual(["the negative control did not reach its administrator merge"]);
  });

  test("a negative control whose push failed creates no pull request and fails the measurement", async () => {
    const { result, lab, predicates } = await measure({ negative: { runConclusion: "failure" } });
    expect(lab.calls.filter((call) => call.kind === "api" && call.method === "POST" && /\/pulls$/.test(call.endpoint))).toEqual([]);
    expect(result.status).toBe("fail");
    expect(predicates.neg_dispatch_succeeded!.value).toBe(false);
  });

  test("a first dispatch that the API rejects fails without any approval", async () => {
    const lab = ownedLab();
    const original = lab.env.run;
    lab.env.run = async (tag, argv, opts) => (tag === "dispatch.owned-1" ? { tag, at: "t", finished_at: "t", argv, exit_code: 1, stdout: "HTTP/2.0 422 Unprocessable Entity\r\n\r\n{}", stderr: "" } : original(tag, argv, opts));
    const result = await makeControls(lab.env, makeDispatch(lab.env)).mOwned();
    expect(result.status).toBe("fail");
    expect(lab.calls.filter((call) => call.tag === "owned.approve")).toEqual([]);
    expect(result.observed).toBeDefined();
    expect(Object.keys(result.observed as Obj)).toContain("commands");
  });
});
