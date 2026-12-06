import { describe, expect, test } from "bun:test";
import { logProbe, recoveredProbe, watchdogProbe, bothCleanProbe, checksProbe, confirmTerminal, createBaseBranch, nextStop, refInventory, disabledProbe, dispatchProbe, mergedProbe, mergeProbe, sameWorkflow, phaseWindowProbe, approvalRequest, approvedPhaseProbe, reviewVisibleProbe, suiteProbe } from "./decisions.ts";
import type { Read } from "./evaluate.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

const NOW = Date.parse("2026-12-06T01:00:00Z");
const ago = (seconds: number): string => new Date(NOW - seconds * 1000).toISOString();
const check = (name: string, app: number, completedSecondsAgo: number | null): Obj => ({ name, app: { id: app }, status: completedSecondsAgo === null ? "in_progress" : "completed", conclusion: completedSecondsAgo === null ? null : "success", completed_at: completedSecondsAgo === null ? null : ago(completedSecondsAgo) });
const required = (secondsAgo: number | null): Obj[] => [check("Formula checks", 15368, secondsAgo), check("Other required", 15368, secondsAgo), check("DCO", 974774, secondsAgo)];
const ok = (value: Obj[]): Read<Obj[]> => ({ ok: true, value });
const unread = (reason: string): Read<Obj[]> => ({ ok: false, reason });
const load = (checks: Obj[]) => async (): Promise<Read<Obj[]>> => ok(checks);

describe("dispatch run wait decision", () => {
  test("a run is done only when its status is completed", () => {
    expect(dispatchProbe({ status: "queued" }).done).toBe(false);
    expect(dispatchProbe({ status: "completed" }).done).toBe(true);
  });
});

describe("merge wait decision", () => {
  test("a merged pull request ends the wait satisfied", async () => {
    expect(await mergeProbe({ merged: true }, load([]), NOW, "merge_observation")).toEqual({ done: true, value: true, ended_by: "pull request merged" });
  });

  test("660 seconds after the last required check with no merge ends the wait as expired against the merge observation bound", async () => {
    const result = await mergeProbe({ merged: false, state: "open" }, load(required(661)), NOW, "merge_observation");
    expect(result.done).toBe(true);
    expect(result.value).toBe(false);
    expect(result.expired).toBe("merge_observation");
  });

  test("under the queue window the 660 second rule never ends the wait and reads no checks", async () => {
    let loaded = 0;
    const result = await mergeProbe({ merged: false, state: "open" }, async () => ((loaded += 1), ok(required(5000))), NOW, "queue");
    expect(result).toEqual({ done: false, value: false });
    expect(loaded).toBe(0);
  });

  test("659 seconds after the last required check the wait continues", async () => {
    expect((await mergeProbe({ merged: false, state: "open" }, load(required(659)), NOW, "merge_observation")).done).toBe(false);
  });

  test("required checks that are not all completed keep the wait open", async () => {
    expect((await mergeProbe({ merged: false, state: "open" }, load([...required(900).slice(0, 2), check("DCO", 974774, null)]), NOW, "merge_observation")).done).toBe(false);
  });

  test("a pull request closed without a merge ends the wait with no merge and no checks read", async () => {
    let loaded = 0;
    const result = await mergeProbe({ merged: false, state: "closed" }, async () => {
      loaded += 1;
      return ok([]);
    }, NOW, "merge_observation");
    expect(result).toEqual({ done: true, value: false, ended_by: "pull request closed without a merge" });
    expect(loaded).toBe(0);
  });
});

describe("required checks wait decision", () => {
  test("all three completed ends the wait, one in progress does not", () => {
    expect(checksProbe(ok(required(10)), null).done).toBe(true);
    expect(checksProbe(ok([...required(10).slice(0, 2), check("DCO", 974774, null)]), null).done).toBe(false);
  });

  test("a named check ends the wait once every run of that name completed", () => {
    expect(checksProbe(ok([check("Other required", 15368, 5)]), "Other required").done).toBe(true);
    expect(checksProbe(ok([check("Other required", 15368, null)]), "Other required").done).toBe(false);
    expect(checksProbe(ok([]), "Other required").done).toBe(false);
  });
});

describe("strict clean wait decision", () => {
  test("only a poll that reads both CLEAN ends the wait", () => {
    expect(bothCleanProbe(["CLEAN", "CLEAN"]).done).toBe(true);
    expect(bothCleanProbe(["CLEAN", "UNSTABLE"]).done).toBe(false);
    expect(bothCleanProbe(["UNSTABLE", "UNSTABLE"]).done).toBe(false);
  });
});

describe("phase window decision", () => {
  const counted = { mergeStateStatus: "BLOCKED" };
  test("a counted read that started at or after the end finishes the window", () => {
    expect(phaseWindowProbe(counted, 1000, 1000).done).toBe(true);
    expect(phaseWindowProbe(counted, 999, 1000).done).toBe(false);
  });

  test("an UNKNOWN read never finishes the window", () => {
    expect(phaseWindowProbe({ mergeStateStatus: "UNKNOWN" }, 2000, 1000).done).toBe(false);
    expect(phaseWindowProbe({}, 2000, 1000).done).toBe(false);
  });
});

describe("approved phase decision", () => {
  const head = "a".repeat(40);
  const pass = { state: "OPEN", mergedAt: null, headRefOid: head, autoMergeRequest: null, mergeStateStatus: "CLEAN", reviewRequests: { nodes: [] } };
  test("a counted read after T2 in the approved mergeable state ends the wait", () => {
    expect(approvedPhaseProbe(pass, 2000, 1000, head).done).toBe(true);
  });

  test("a read that started at or before T2 does not", () => {
    expect(approvedPhaseProbe(pass, 1000, 1000, head).done).toBe(false);
  });

  test("a read that still shows the request or a block does not", () => {
    expect(approvedPhaseProbe({ ...pass, mergeStateStatus: "BLOCKED" }, 2000, 1000, head).done).toBe(false);
    expect(approvedPhaseProbe({ ...pass, autoMergeRequest: { enabledAt: "x" } }, 2000, 1000, head).done).toBe(false);
  });
});

describe("review visibility decision", () => {
  const head = "a".repeat(40);
  const review = (state: string, commit: string): Obj => ({ user: { login: "donbeave" }, state, commit_id: commit });
  test("the wait ends when the owner's review in the wanted state on the wanted head is listed", () => {
    expect(reviewVisibleProbe(ok([review("APPROVED", head)]), head, "APPROVED").done).toBe(true);
    expect(reviewVisibleProbe(ok([review("APPROVED", head)]), head, "DISMISSED").done).toBe(false);
    expect(reviewVisibleProbe(ok([review("APPROVED", "b".repeat(40))]), head, "APPROVED").done).toBe(false);
    expect(reviewVisibleProbe(ok([]), head, "APPROVED").done).toBe(false);
  });
});

describe("disabled request decision", () => {
  const h1 = "a".repeat(40);
  test("the wait ends on a read of H1 that shows autoMergeRequest null, not on a failed read", () => {
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: h1 }, h1, 0).done).toBe(true);
    expect(disabledProbe({ autoMergeRequest: { enabledAt: "x" }, headRefOid: h1 }, h1, 0).done).toBe(false);
    expect(disabledProbe({}, h1, 0).done).toBe(false);
  });

  test("a read made more than 900 seconds after the run completed expires the wait, even when it shows the request disabled", () => {
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: h1 }, h1, 901)).toMatchObject({ done: true, expired: "reporting" });
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: h1 }, h1, 900)).toMatchObject({ done: true });
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: h1 }, h1, 900).expired).toBeUndefined();
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: h1 }, h1, Number.NaN)).toMatchObject({ done: true, expired: "reporting" });
  });

  test("a read of another head does not end the wait, whatever its request", () => {
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: "b".repeat(40) }, h1, 0).done).toBe(false);
  });
});

describe("approval request", () => {
  const h1 = "a".repeat(40);
  test("posts an APPROVE review through the reviews API with commit_id set to H1, and does not use gh pr review", () => {
    const argv = approvalRequest(434, h1);
    expect(argv.slice(0, 2)).toEqual(["gh", "api"]);
    expect(argv).toContain("repos/tailrocks/velnor-lab/pulls/434/reviews");
    expect(argv.slice(argv.indexOf("--method"), argv.indexOf("--method") + 2)).toEqual(["--method", "POST"]);
    expect(argv).toContain("event=APPROVE");
    expect(argv).toContain(`commit_id=${h1}`);
    expect(argv).not.toContain("pr");
    expect(argv).not.toContain("review");
  });
});

describe("watchdog decisions", () => {
  test("a finished trial wins over a stale heartbeat", () => {
    expect(watchdogProbe({ finished: true, heartbeatAgeSeconds: 99999 }, 7200)).toMatchObject({ done: true, value: "finished" });
  });

  test("a heartbeat older than the stale limit is stale, one at the limit or fresher is not, and a missing one is not", () => {
    expect(watchdogProbe({ finished: false, heartbeatAgeSeconds: 7201 }, 7200)).toMatchObject({ done: true, value: "stale" });
    expect(watchdogProbe({ finished: false, heartbeatAgeSeconds: 7200 }, 7200)).toMatchObject({ done: false, value: "waiting" });
    expect(watchdogProbe({ finished: false, heartbeatAgeSeconds: null }, 7200)).toMatchObject({ done: false, value: "waiting" });
  });

  test("the recheck ends only when the heartbeat is fresh again or the trial finished", () => {
    expect(recoveredProbe({ finished: false, heartbeatAgeSeconds: 8000 }, 7200).done).toBe(false);
    expect(recoveredProbe({ finished: false, heartbeatAgeSeconds: 30 }, 7200).done).toBe(true);
    expect(recoveredProbe({ finished: true, heartbeatAgeSeconds: 8000 }, 7200)).toMatchObject({ done: true, value: "finished" });
  });
});

describe("job log decision", () => {
  const rec = (stdout: string): CommandRecord => ({ tag: "t", at: "t", finished_at: "t", argv: [], exit_code: 0, stdout, stderr: "" });
  test("a log with a RECORD ends the wait, one without does not, and a run that is not completed has nothing to wait for", () => {
    expect(logProbe(rec('probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD {"path":"none"}\n'), true).done).toBe(true);
    expect(logProbe(rec("nothing"), true).done).toBe(false);
    expect(logProbe(rec("nothing"), false).done).toBe(true);
  });
});

describe("merged visibility decision", () => {
  test("the wait ends when the pull request reports merged", () => {
    expect(mergedProbe({ merged: true }).done).toBe(true);
    expect(mergedProbe({ merged: false }).done).toBe(false);
    expect(mergedProbe({}).done).toBe(false);
  });
});

describe("installed workflow comparison", () => {
  const b64 = (text: string): string => Buffer.from(text).toString("base64");
  const setup = "name: Tap experiment check\njobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps: []\n";

  test("an installed workflow on ubuntu-26.04 is the setup workflow whichever 2x.04 label the setup commit names", () => {
    const on26 = setup.replace("ubuntu-24.04", "ubuntu-26.04");
    expect(sameWorkflow(b64(on26), b64(setup))).toBe(true);
    expect(sameWorkflow(b64(on26), b64(on26))).toBe(true);
  });

  test("an installed workflow on ubuntu-24.04 is refused", () => {
    expect(sameWorkflow(b64(setup), b64(setup))).toBe(false);
    expect(sameWorkflow(b64(setup), b64(setup.replace("ubuntu-24.04", "ubuntu-26.04")))).toBe(false);
  });

  test("any other difference is not the same workflow", () => {
    expect(sameWorkflow(b64(setup.replace("steps: []", "steps: [x]")), b64(setup))).toBe(false);
    expect(sameWorkflow(b64(setup.replace("ubuntu-24.04", "ubuntu-latest")), b64(setup))).toBe(false);
    expect(sameWorkflow("", b64(setup))).toBe(false);
  });
});

describe("collision inventory", () => {
  const record = (stdout: string, exit = 0): CommandRecord => ({ tag: "t", at: "t", finished_at: "t", argv: [], exit_code: exit, stdout, stderr: "" });
  const ref = (name: string): Obj => ({ ref: `refs/heads/${name}`, object: { sha: "a".repeat(40) } });

  test("an empty list read with exit 0 is an inventory with no ref", () => {
    expect(refInventory(record("[]"), "tap-experiment")).toEqual({ ok: true, refs: [] });
  });

  test("a list with the exact ref is an inventory that holds it, and a prefix match is not the branch", () => {
    const found = refInventory(record(JSON.stringify([ref("tap-experiment"), ref("tap-experiment-2")])), "tap-experiment");
    expect(found).toEqual({ ok: true, refs: [ref("tap-experiment")] });
  });

  test("an error response never reads as an empty list", () => {
    expect(refInventory(record('{"message":"Bad credentials","status":"401"}', 1), "tap-experiment").ok).toBe(false);
    expect(refInventory(record('{"message":"Server Error"}', 1), "tap-experiment").ok).toBe(false);
    expect(refInventory(record("", 1), "tap-experiment").ok).toBe(false);
  });

  test("an object or text response with exit 0 is not an inventory either", () => {
    expect(refInventory(record('{"message":"Not Found"}'), "tap-experiment").ok).toBe(false);
    expect(refInventory(record("not json"), "tap-experiment").ok).toBe(false);
    expect(refInventory(record(""), "tap-experiment").ok).toBe(false);
  });

  test("a list of non-objects is not an inventory", () => {
    expect(refInventory(record("[1,2]"), "tap-experiment").ok).toBe(false);
  });
});

describe("base branch creation", () => {
  const record = (exit: number): CommandRecord => ({ tag: "t", at: "t", finished_at: "t", argv: [], exit_code: exit, stdout: "", stderr: "" });

  test("a failed creation records nothing for cleanup, so a pre-existing branch is never deleted", async () => {
    let recorded = 0;
    const created = await createBaseBranch(async () => record(1), () => void (recorded += 1));
    expect(created).toBe(false);
    expect(recorded).toBe(0);
  });

  test("a successful creation records the branch once", async () => {
    let recorded = 0;
    const created = await createBaseBranch(async () => record(0), () => void (recorded += 1));
    expect(created).toBe(true);
    expect(recorded).toBe(1);
  });
});

describe("advancing the measurement chain", () => {
  const steps = (outcome: "satisfied" | "expired", accepted = true): Record<string, Json> => ({ "post:fresh": { accepted, http_status: 200 }, "done:fresh": { status: "completed", wait: { name: "w", outcome } as unknown as Json } });

  test("the chain stops at measurement 2 as soon as a dispatch wait expired", () => {
    expect(nextStop(null, steps("expired"))).toBe(2);
  });

  test("a satisfied dispatch wait does not stop the chain", () => {
    expect(nextStop(null, steps("satisfied"))).toBeNull();
  });

  test("an earlier stop is kept", () => {
    expect(nextStop(5, steps("expired"))).toBe(5);
  });
});

describe("cancellation confirmation", () => {
  function fake(completesAfterSeconds: number, readMs = 4000) {
    let t = 0;
    const calls = { read: 0, cancel: 0, force: 0 };
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const io = {
      id: 7,
      clock,
      read: async (): Promise<Obj> => {
        calls.read += 1;
        t += readMs;
        return { status: t / 1000 >= completesAfterSeconds ? "completed" : "in_progress" };
      },
      cancel: async () => void (calls.cancel += 1),
      forceCancel: async () => void (calls.force += 1),
    };
    return { io, calls };
  }

  test("a run that is already terminal needs no cancel and records no wait", async () => {
    const { io, calls } = fake(0);
    const result = await confirmTerminal(io);
    expect(result.state.status).toBe("completed");
    expect(result.waits).toEqual([]);
    expect(calls.cancel).toBe(0);
  });

  test("a run that completes inside 120 seconds of fake time satisfies the cancel wait", async () => {
    const { io, calls } = fake(60);
    const result = await confirmTerminal(io);
    expect(result.waits.map((wait) => [wait.name, wait.outcome, wait.bound])).toEqual([["cleanup:cancel:7", "satisfied", "cancel_confirm"]]);
    expect(calls.force).toBe(0);
  });

  test("a run that completes after 120 seconds of fake time expires the cancel wait even though it later reports completed", async () => {
    const { io, calls } = fake(131);
    const result = await confirmTerminal(io);
    expect(result.waits[0]!.name).toBe("cleanup:cancel:7");
    expect(result.waits[0]!.outcome).toBe("expired");
    expect(result.waits[0]!.bound_seconds).toBe(120);
    expect(calls.force).toBe(1);
    expect(result.waits[1]!.name).toBe("cleanup:force-cancel:7");
    expect(result.waits[1]!.outcome).toBe("satisfied");
    expect(result.state.status).toBe("completed");
  });

  test("a run that never completes expires both waits, each by elapsed time and not by attempt count", async () => {
    const { io, calls } = fake(1_000_000);
    const result = await confirmTerminal(io);
    expect(result.waits.map((wait) => wait.outcome)).toEqual(["expired", "expired"]);
    expect(result.state.status).toBe("in_progress");
    for (const entry of result.waits) {
      expect(entry.waited_seconds).toBeGreaterThanOrEqual(120);
      expect(entry.waited_seconds).toBeLessThanOrEqual(125);
    }
    expect(calls.force).toBe(1);
  });

  test("slow reads cannot stretch the bound: 30 second reads allow far fewer than 24 attempts", async () => {
    const { io, calls } = fake(1_000_000, 30_000);
    const result = await confirmTerminal(io);
    expect(result.waits.map((entry) => entry.outcome)).toEqual(["expired", "expired"]);
    expect(calls.read).toBeLessThanOrEqual(12);
  });
});

describe("rule suite decision", () => {
  const suites = [{ id: 1, ref: "refs/heads/tap-experiment", before_sha: "b", after_sha: "a" }];
  test("the wait ends when a suite matches the exact ref, before and after SHA", () => {
    expect(suiteProbe(ok(suites), "b", "a").value).toBe(1);
    expect(suiteProbe(ok(suites), "b", "other").done).toBe(false);
  });
});

describe("a decision over an unreadable list never ends the wait and names the list", () => {
  const head = "a".repeat(40);
  test("each list-reading decision keeps the wait open with the reason", async () => {
    const reason = "poll.x.checks exited 1";
    expect(checksProbe(unread(reason), null)).toEqual({ done: false, value: null, unreadable: reason });
    expect(checksProbe(unread(reason), "Other required")).toEqual({ done: false, value: null, unreadable: reason });
    expect(reviewVisibleProbe(unread(reason), head, "APPROVED")).toEqual({ done: false, value: null, unreadable: reason });
    expect(suiteProbe(unread(reason), "b", "a")).toEqual({ done: false, value: null, unreadable: reason });
    expect(await mergeProbe({ merged: false, state: "open" }, async () => unread(reason), NOW, "merge_observation")).toEqual({ done: false, value: false, unreadable: reason });
  });
});
