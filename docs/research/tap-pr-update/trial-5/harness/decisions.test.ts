import { describe, expect, test } from "bun:test";
import { bothCleanProbe, checksProbe, disabledProbe, dispatchProbe, mergedProbe, mergeProbe, sameWorkflow, phaseWindowProbe, approvalRequest, approvedPhaseProbe, reviewVisibleProbe, suiteProbe } from "./decisions.ts";
import type { Obj } from "./lib.ts";

const NOW = Date.parse("2026-12-06T01:00:00Z");
const ago = (seconds: number): string => new Date(NOW - seconds * 1000).toISOString();
const check = (name: string, app: number, completedSecondsAgo: number | null): Obj => ({ name, app: { id: app }, status: completedSecondsAgo === null ? "in_progress" : "completed", conclusion: completedSecondsAgo === null ? null : "success", completed_at: completedSecondsAgo === null ? null : ago(completedSecondsAgo) });
const required = (secondsAgo: number | null): Obj[] => [check("Formula checks", 15368, secondsAgo), check("Other required", 15368, secondsAgo), check("DCO", 974774, secondsAgo)];
const load = (checks: Obj[]) => async (): Promise<Obj[]> => checks;

describe("dispatch run wait decision", () => {
  test("a run is done only when its status is completed", () => {
    expect(dispatchProbe({ status: "queued" }).done).toBe(false);
    expect(dispatchProbe({ status: "completed" }).done).toBe(true);
  });
});

describe("merge wait decision", () => {
  test("a merged pull request ends the wait satisfied", async () => {
    expect(await mergeProbe({ merged: true }, load([]), NOW)).toEqual({ done: true, value: true, ended_by: "pull request merged" });
  });

  test("660 seconds after the last required check with no merge ends the wait as expired against the merge observation bound", async () => {
    const result = await mergeProbe({ merged: false, state: "open" }, load(required(661)), NOW);
    expect(result.done).toBe(true);
    expect(result.value).toBe(false);
    expect(result.expired).toBe("merge_observation");
  });

  test("659 seconds after the last required check the wait continues", async () => {
    expect((await mergeProbe({ merged: false, state: "open" }, load(required(659)), NOW)).done).toBe(false);
  });

  test("required checks that are not all completed keep the wait open", async () => {
    expect((await mergeProbe({ merged: false, state: "open" }, load([...required(900).slice(0, 2), check("DCO", 974774, null)]), NOW)).done).toBe(false);
  });

  test("a pull request closed without a merge ends the wait with no merge and no checks read", async () => {
    let loaded = 0;
    const result = await mergeProbe({ merged: false, state: "closed" }, async () => {
      loaded += 1;
      return [];
    }, NOW);
    expect(result).toEqual({ done: true, value: false, ended_by: "pull request closed without a merge" });
    expect(loaded).toBe(0);
  });
});

describe("required checks wait decision", () => {
  test("all three completed ends the wait, one in progress does not", () => {
    expect(checksProbe(required(10), null).done).toBe(true);
    expect(checksProbe([...required(10).slice(0, 2), check("DCO", 974774, null)], null).done).toBe(false);
  });

  test("a named check ends the wait once every run of that name completed", () => {
    expect(checksProbe([check("Other required", 15368, 5)], "Other required").done).toBe(true);
    expect(checksProbe([check("Other required", 15368, null)], "Other required").done).toBe(false);
    expect(checksProbe([], "Other required").done).toBe(false);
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
    expect(reviewVisibleProbe([review("APPROVED", head)], head, "APPROVED").done).toBe(true);
    expect(reviewVisibleProbe([review("APPROVED", head)], head, "DISMISSED").done).toBe(false);
    expect(reviewVisibleProbe([review("APPROVED", "b".repeat(40))], head, "APPROVED").done).toBe(false);
    expect(reviewVisibleProbe([], head, "APPROVED").done).toBe(false);
  });
});

describe("disabled request decision", () => {
  const h1 = "a".repeat(40);
  test("the wait ends on a read of H1 that shows autoMergeRequest null, not on a failed read", () => {
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: h1 }, h1).done).toBe(true);
    expect(disabledProbe({ autoMergeRequest: { enabledAt: "x" }, headRefOid: h1 }, h1).done).toBe(false);
    expect(disabledProbe({}, h1).done).toBe(false);
  });

  test("a read of another head does not end the wait, whatever its request", () => {
    expect(disabledProbe({ autoMergeRequest: null, headRefOid: "b".repeat(40) }, h1).done).toBe(false);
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

  test("workflows that differ only by the Ubuntu runner label are the same installed workflow", () => {
    expect(sameWorkflow(b64(setup.replace("ubuntu-24.04", "ubuntu-26.04")), b64(setup))).toBe(true);
    expect(sameWorkflow(b64(setup), b64(setup))).toBe(true);
  });

  test("any other difference is not the same workflow", () => {
    expect(sameWorkflow(b64(setup.replace("steps: []", "steps: [x]")), b64(setup))).toBe(false);
    expect(sameWorkflow(b64(setup.replace("ubuntu-24.04", "ubuntu-latest")), b64(setup))).toBe(false);
    expect(sameWorkflow("", b64(setup))).toBe(false);
  });
});

describe("rule suite decision", () => {
  const suites = [{ id: 1, ref: "refs/heads/tap-experiment", before_sha: "b", after_sha: "a" }];
  test("the wait ends when a suite matches the exact ref, before and after SHA", () => {
    expect(suiteProbe(suites, "b", "a").value).toBe(1);
    expect(suiteProbe(suites, "b", "other").done).toBe(false);
  });
});
