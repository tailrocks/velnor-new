import { describe, expect, test } from "bun:test";
import { runOwned } from "./owned.ts";
import type { Dispatch, OwnedIo } from "./owned.ts";
import { H1, H3, blocked, cmd, iso, ownedReceipts, review, run, swap } from "./owned-fixtures.ts";
import type { CommandRecord, Json, Obj, WaitRecord } from "./lib.ts";

const wait = (name: string, outcome: WaitRecord["outcome"] = "satisfied"): WaitRecord => ({ name, measures: "m", started_at: "t", ended_at: "t", waited_seconds: 1, outcome, bound: "reporting", bound_seconds: 900, polls: 1, ended_by: "x" });

function harness(overrides: Partial<OwnedIo> = {}, log: CommandRecord[] = ownedReceipts()) {
  let t = 0;
  const calls: string[] = [];
  const approvals: Array<[number, string]> = [];
  const dispatch = (label: string, rec: Obj | null): Dispatch => ({ post: { run_id: 1, label }, done: rec === null ? null : { label, wait: wait(`dispatch-run:${label}`) as unknown as Json }, rec });
  const io: OwnedIo = {
    clock: { now: () => t, sleep: async (ms) => void (t += ms) },
    log: () => log,
    commands: () => [] as Json,
    proposal: async (label) => {
      calls.push(`proposal:${label}`);
      if (label === "owned-1") return dispatch(label, { pullRequestNumber: 434, path: "enabled", resultingHead: H1 });
      if (label === "owned-2") return dispatch(label, { pullRequestNumber: 434, path: "none", resultingHead: H1, attemptedSha: null });
      return dispatch(label, { pullRequestNumber: 434, resultingHead: H3 });
    },
    setId: () => undefined,
    recordHead: () => undefined,
    waitChecks: async (prefix) => {
      calls.push(`checks:${prefix}`);
      return wait(`${prefix}:checks`);
    },
    collectHead: async (prefix) => {
      calls.push(`collect:${prefix}`);
      return { success: true, at: Date.parse(iso(100)) };
    },
    readPull: async () => void calls.push("readPull"),
    samplePhase: async (name) => {
      calls.push(`sample:${name}`);
      return wait(name);
    },
    sampleApprovedPhase: async () => {
      calls.push("sample:phase-2");
      return wait("owned:phase-2");
    },
    readTimeline: async () => {
      calls.push("readTimeline");
      return blocked(H1, false);
    },
    readReviews: async () => cmd("owned.reviews", [[review("APPROVED", H1), review("DISMISSED", H1)]] as Json),
    approve: async (pr, head) => {
      calls.push("approve");
      approvals.push([pr, head]);
      return cmd("owned.approve", { user: { login: "donbeave" }, state: "APPROVED", commit_id: head }, iso(810));
    },
    negativeControl: async () => {
      calls.push("negativeControl");
      return { predicates: {}, complete: true };
    },
    conclude: (reason, predicates, waits, stoppedAt) => ({ status: stoppedAt === null && Object.values(predicates).every((entry) => entry.value) ? "pass" : "fail", reason: stoppedAt ?? reason, observed: { predicates: predicates as unknown as Json, waits: waits as unknown as Json, stoppedAt } }),
    ...overrides,
  };
  return { io, calls, approvals };
}

describe("owned measurement orchestration", () => {
  test("a complete run approves H1 once, after the gate, and passes", async () => {
    const { io, calls, approvals } = harness();
    const result = await runOwned(io);
    expect(result.status).toBe("pass");
    expect(approvals).toEqual([[434, H1]]);
    expect(calls.indexOf("approve")).toBeGreaterThan(calls.indexOf("proposal:owned-2"));
    expect(calls.indexOf("approve")).toBeLessThan(calls.indexOf("proposal:owned-3"));
    expect(calls.at(-1)).toBe("negativeControl");
  });

  test("approve is never called when the second dispatch run failed", async () => {
    const log = swap(ownedReceipts(), "dispatch.owned-2.run", iso(801), run("owned-2", 800, "failure"));
    const { io, calls, approvals } = harness({}, log);
    const result = await runOwned(io);
    expect(approvals).toEqual([]);
    expect(calls).not.toContain("approve");
    expect(calls).not.toContain("proposal:owned-3");
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("the approval gate refused");
  });

  test("approve is never called when the second dispatch pushed a new head", async () => {
    const log = swap(ownedReceipts(), "owned-2.pr", iso(0), cmd("owned-2.pr", { head: { sha: H3 } }));
    const { io, approvals } = harness({}, log);
    expect((await runOwned(io)).status).toBe("fail");
    expect(approvals).toEqual([]);
  });

  test("approve is never called when no read of H1 ever shows the request disabled", async () => {
    const log = swap(ownedReceipts(), "owned.read", iso(805), cmd("owned.read", { data: { repository: { pullRequest: blocked(H1, true) } } }, iso(805)));
    const { io, approvals } = harness({ readTimeline: async () => blocked(H1, true) }, log);
    const result = await runOwned(io);
    expect(approvals).toEqual([]);
    expect(result.status).toBe("fail");
    expect((result.observed.waits as unknown as WaitRecord[]).some((entry) => entry.name === "owned:request-disabled-visible" && entry.outcome === "expired")).toBe(true);
  });

  test("a failed approval command stops the measurement before the third dispatch", async () => {
    const { io, calls } = harness({ approve: async () => cmd("owned.approve", null, iso(810), 1) });
    const result = await runOwned(io);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("the approval command failed");
    expect(calls).not.toContain("proposal:owned-3");
  });

  test("an approval that never becomes visible stops the measurement as expired", async () => {
    const { io, calls } = harness({ readReviews: async () => cmd("owned.reviews", [[]] as Json) });
    const result = await runOwned(io);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("the approval was not visible");
    expect(calls).not.toContain("proposal:owned-3");
  });

  test("a rejected first dispatch fails without approving or sampling", async () => {
    const { io, calls, approvals } = harness({ proposal: async (label) => ({ post: { label }, done: null, rec: null }) });
    const result = await runOwned(io);
    expect(result.status).toBe("fail");
    expect(approvals).toEqual([]);
    expect(calls).toEqual([]);
  });

  test("a rejected third dispatch stops after the approval phase", async () => {
    const { io, calls } = harness({
      proposal: async (label): Promise<Dispatch> => {
        if (label === "owned-3") return { post: { label }, done: null, rec: null };
        if (label === "owned-2") return { post: { label }, done: { label }, rec: { pullRequestNumber: 434, path: "none", resultingHead: H1, attemptedSha: null } };
        return { post: { label }, done: { label }, rec: { pullRequestNumber: 434, path: "enabled", resultingHead: H1 } };
      },
    });
    const result = await runOwned(io);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("the third owned dispatch was not accepted");
    expect(calls).not.toContain("negativeControl");
  });

  test("a negative control that did not reach its admin merge fails the measurement", async () => {
    const { io } = harness({ negativeControl: async () => ({ predicates: {}, complete: false }) });
    const result = await runOwned(io);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("the negative control did not reach its administrator merge");
  });
});
