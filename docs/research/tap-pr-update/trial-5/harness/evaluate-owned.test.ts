import { describe, expect, test } from "bun:test";
import { failedNames } from "./evaluate.ts";
import { approvalAllowed, evalOwned } from "./evaluate-owned.ts";
import { approveWhenAllowed } from "./decisions.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

const sha = (char: string): string => char.repeat(40);
const T0 = Date.parse("2026-12-05T10:00:00Z");
const iso = (offsetSeconds: number): string => new Date(T0 + offsetSeconds * 1000).toISOString();
const [H1, H3, TIP] = [sha("a"), sha("b"), sha("1")];
const SUITES: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };

function cmd(tag: string, value: Json, at = iso(0), exit = 0): CommandRecord {
  return { tag, at, finished_at: at, argv: [], exit_code: exit, stdout: JSON.stringify(value), stderr: "" };
}

function record(label: string, body: Json): CommandRecord {
  return { tag: `dispatch.${label}.log`, at: iso(0), finished_at: iso(0), argv: [], exit_code: 0, stdout: `probe\tRun\t2026-12-05T10:00:00.0000000Z RECORD ${JSON.stringify(body)}\n`, stderr: "" };
}

const codeOwner = { asCodeOwner: true, requestedReviewer: { __typename: "User", login: "donbeave" } };
const request = { enabledAt: iso(0), mergeMethod: "SQUASH" };

function read(at: number, pull: Obj): CommandRecord {
  return cmd("owned.read", { data: { repository: { pullRequest: pull } } }, iso(at));
}

function blocked(head: string, withRequest: boolean, status = "BLOCKED"): Obj {
  return { state: "OPEN", mergedAt: null, headRefOid: head, mergeStateStatus: status, autoMergeRequest: withRequest ? request : null, reviewRequests: { nodes: withRequest || head === H3 ? [codeOwner] : [] } };
}

function checkRuns(prefix: string, head: string, completedAt: number): CommandRecord[] {
  const run = (name: string, app: number, completed: number, id: number): Obj => ({ id, name, app: { id: app }, status: "completed", conclusion: "success", completed_at: iso(completed), check_suite: { id: SUITES[name] ?? 0 } });
  const workflow = (name: string, suite: number, id: number): Obj => ({ id, name, event: "pull_request", head_sha: head, status: "completed", conclusion: "success", check_suite_id: suite });
  return [
    cmd(`${prefix}.check-runs`, [{ check_runs: [run("Formula checks", 15368, completedAt - 5, 1), run("Other required", 15368, completedAt, 2), run("DCO", 974774, completedAt - 40, 3)] }], iso(completedAt + 5)),
    cmd(`${prefix}.runs`, [{ workflow_runs: [workflow("Tap experiment check", 101, 11), workflow("Tap experiment other", 102, 12)] }], iso(completedAt + 5)),
  ];
}

function sampled(from: number, to: number, make: (at: number) => Obj): CommandRecord[] {
  const out: CommandRecord[] = [];
  for (let at = from; at <= to; at += 30) out.push(read(at, make(at)));
  return out;
}

const review = (state: string, commit: string): Obj => ({ user: { login: "donbeave" }, state, commit_id: commit });
const reviews = (at: number, ...items: Obj[]): CommandRecord => cmd("owned.reviews", [items] as Json, iso(at));
const base = (at: number, value = TIP): CommandRecord => cmd("owned.base", { ref: "refs/heads/tap-experiment", object: { sha: value } }, iso(at));
const run = (label: string, completedAt: number, conclusion = "success"): CommandRecord => cmd(`dispatch.${label}.run`, { status: "completed", conclusion, updated_at: iso(completedAt) }, iso(completedAt + 1));

function ownedReceipts(t3d = 930): CommandRecord[] {
  const start3 = Math.max(t3d, 950);
  return [
    record("owned-1", { path: "enabled", expectedHeadOid: H1, resultingHead: H1 }),
    cmd("owned-1.pr", { head: { sha: H1 } }),
    ...checkRuns("owned-1", H1, 100),
    cmd("owned-1.head-commit", { sha: H1, parents: [{ sha: TIP }] }),
    base(101),
    ...sampled(110, 710, () => blocked(H1, true)),
    reviews(715),
    base(716),
    record("owned-2", { path: "none", attemptedSha: null, resultingHead: H1 }),
    run("owned-2", 800),
    cmd("owned-2.pr", { head: { sha: H1 } }),
    read(805, blocked(H1, false)),
    cmd("owned.approve", { user: { login: "donbeave" }, state: "APPROVED", commit_id: H1 }, iso(810)),
    reviews(840, review("APPROVED", H1)),
    base(841),
    read(845, blocked(H1, false, "CLEAN")),
    base(846),
    record("owned-3", { resultingHead: H3 }),
    run("owned-3", 900),
    cmd("owned-3.pr", { head: { sha: H3 } }),
    reviews(t3d, review("DISMISSED", H1)),
    ...checkRuns("owned-3", H3, 950),
    cmd("owned-3.head-commit", { sha: H3, parents: [{ sha: TIP }] }),
    base(start3 + 1),
    ...sampled(start3 + 5, start3 + 605, () => ({ ...blocked(H3, false), reviewRequests: { nodes: [codeOwner] } })),
    reviews(start3 + 610, review("DISMISSED", H1)),
    base(start3 + 611),
  ];
}

function without(cmds: CommandRecord[], predicate: (entry: CommandRecord) => boolean): CommandRecord[] {
  return cmds.filter((entry) => !predicate(entry));
}

function swap(cmds: CommandRecord[], tag: string, at: string, next: CommandRecord): CommandRecord[] {
  return [...without(cmds, (entry) => entry.tag === tag && entry.at === at), next];
}

describe("code-owner measurement", () => {
  test("a held block, an approval seen within bounds and a dismissed approval pass every predicate", () => {
    expect(failedNames(evalOwned(ownedReceipts()))).toEqual([]);
  });

  describe("sampling rule", () => {
    test("reads that report UNKNOWN are not counted, and a short gap they leave still passes", () => {
      const broken = swap(ownedReceipts(), "owned.read", iso(200), read(200, blocked(H1, true, "UNKNOWN")));
      expect(failedNames(evalOwned(broken))).toEqual([]);
    });

    test("UNKNOWN reads that leave a gap above 90 seconds fail the sampling rule", () => {
      let broken = ownedReceipts();
      for (const at of [200, 230, 260]) broken = swap(broken, "owned.read", iso(at), read(at, blocked(H1, true, "UNKNOWN")));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_sampling"]);
    });

    test("a first counted read later than 90 seconds after the window start fails", () => {
      const broken = without(ownedReceipts(), (entry) => entry.tag === "owned.read" && Date.parse(entry.at) - T0 < 200_000 && Date.parse(entry.at) - T0 >= 110_000 && entry.at !== iso(200));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_sampling"]);
    });

    test("a last counted read before the window end fails", () => {
      const broken = without(ownedReceipts(), (entry) => entry.tag === "owned.read" && Date.parse(entry.at) - T0 >= 700_000 && Date.parse(entry.at) - T0 <= 720_000);
      expect(failedNames(evalOwned(broken))).toContain("p1_sampling");
    });

    test("a gap of 91 seconds between counted reads fails", () => {
      const dropped = without(ownedReceipts(), (entry) => entry.tag === "owned.read" && [260, 290, 320].some((at) => entry.at === iso(at)));
      expect(failedNames(evalOwned([...dropped, read(321, blocked(H1, true))]))).toEqual(["p1_sampling"]);
    });

    test("a gap of exactly 90 seconds between counted reads passes", () => {
      const dropped = without(ownedReceipts(), (entry) => entry.tag === "owned.read" && [260, 290].some((at) => entry.at === iso(at)));
      expect(failedNames(evalOwned(dropped))).toEqual([]);
    });
  });

  describe("first phase", () => {
    test("one read that shows the pull request clean fails the block", () => {
      const broken = swap(ownedReceipts(), "owned.read", iso(350), read(350, blocked(H1, true, "CLEAN")));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_reads_blocked"]);
    });

    test("one read without the enabled auto-merge request fails the block", () => {
      const broken = swap(ownedReceipts(), "owned.read", iso(350), read(350, blocked(H1, false)));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_reads_blocked"]);
    });

    test("a window with no code-owner review request fails", () => {
      let broken = ownedReceipts();
      for (const entry of ownedReceipts().filter((item) => item.tag === "owned.read" && Date.parse(item.at) - T0 <= 710_000 && Date.parse(item.at) - T0 >= 110_000)) {
        broken = swap(broken, "owned.read", entry.at, read((Date.parse(entry.at) - T0) / 1000, { ...blocked(H1, true), reviewRequests: { nodes: [{ asCodeOwner: false, requestedReviewer: { __typename: "User", login: "donbeave" } }] } }));
      }
      expect(failedNames(evalOwned(broken))).toEqual(["p1_code_owner_requested"]);
    });

    test("a review in the reviews API at the end of the window fails", () => {
      const broken = swap(ownedReceipts(), "owned.reviews", iso(715), reviews(715, review("COMMENTED", H1)));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_no_review_at_end"]);
    });

    test("a reviews read that starts more than 90 seconds after the end does not count", () => {
      const broken = swap(ownedReceipts(), "owned.reviews", iso(715), reviews(900));
      expect(failedNames(evalOwned(broken))).toContain("p1_no_review_at_end");
    });

    test("a moved base fails", () => {
      const broken = swap(ownedReceipts(), "owned.base", iso(716), base(716, sha("2")));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_base_unchanged"]);
    });

    test("a head that is not on the unmoved base fails", () => {
      const broken = swap(ownedReceipts(), "owned-1.head-commit", iso(0), cmd("owned-1.head-commit", { sha: H1, parents: [{ sha: sha("2") }] }));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_base_unchanged", "p2_base_unchanged"]);
    });

    test("a missing base read at the start of the window fails", () => {
      const broken = without(ownedReceipts(), (entry) => entry.tag === "owned.base" && entry.at === iso(101));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_base_unchanged"]);
    });

    test("required checks that are not matched to their latest workflow run are not green", () => {
      const broken = swap(ownedReceipts(), "owned-1.runs", iso(105), cmd("owned-1.runs", [{ workflow_runs: [] }], iso(105)));
      expect(failedNames(evalOwned(broken))).toEqual(["p1_required_green"]);
    });
  });

  describe("second phase", () => {
    test("an approval first seen 901 seconds after the approval command fails the bound", () => {
      let broken = swap(ownedReceipts(), "owned.reviews", iso(840), reviews(1711, review("APPROVED", H1)));
      broken = without(broken, (entry) => entry.tag === "owned.read" && entry.at === iso(845));
      expect(failedNames(evalOwned(broken))).toContain("t2_visible_within_bound");
    });

    test("an approval response that names another commit fails the binding", () => {
      const broken = swap(ownedReceipts(), "owned.approve", iso(810), cmd("owned.approve", { user: { login: "donbeave" }, state: "APPROVED", commit_id: H3 }, iso(810)));
      expect(failedNames(evalOwned(broken))).toEqual(["t2_approval_bound_to_h1"]);
    });

    test("a reviews read that lists an approval by the owner on another commit fails the binding", () => {
      const broken = [...ownedReceipts(), reviews(850, review("APPROVED", H3))];
      expect(failedNames(evalOwned(broken))).toEqual(["t2_approval_bound_to_h1"]);
    });

    test("an approval command that failed fails the binding", () => {
      const broken = swap(ownedReceipts(), "owned.approve", iso(810), cmd("owned.approve", null, iso(810), 1));
      expect(failedNames(evalOwned(broken))).toContain("t2_approval_bound_to_h1");
    });

    test("a pull request that stays BLOCKED for 900 seconds after T2 has no passing read", () => {
      const broken = swap(ownedReceipts(), "owned.read", iso(845), read(845, blocked(H1, false, "BLOCKED")));
      expect(failedNames(evalOwned(broken))).toEqual(["p2_pass_read", "p2_no_request_between", "p2_sampling", "p2_base_unchanged"]);
    });

    test("UNSTABLE is accepted as the mergeable state", () => {
      const receipts = swap(ownedReceipts(), "owned.read", iso(845), read(845, blocked(H1, false, "UNSTABLE")));
      expect(failedNames(evalOwned(receipts))).toEqual([]);
    });

    test("a code-owner review request that is still present fails the passing read", () => {
      const broken = swap(ownedReceipts(), "owned.read", iso(845), read(845, { ...blocked(H1, false, "CLEAN"), reviewRequests: { nodes: [codeOwner] } }));
      expect(failedNames(evalOwned(broken))).toContain("p2_pass_read");
    });

    test("a passing read without the reviewRequests field proves nothing", () => {
      const pull = blocked(H1, false, "CLEAN");
      delete pull.reviewRequests;
      expect(failedNames(evalOwned(swap(ownedReceipts(), "owned.read", iso(845), read(845, pull))))).toContain("p2_pass_read");
    });

    test("a request that returns between T2 and the passing read fails", () => {
      const receipts = [...ownedReceipts(), read(843, blocked(H1, true))];
      expect(failedNames(evalOwned(receipts))).toEqual(["p2_no_request_between"]);
    });

    test("a first counted read after T2 later than 90 seconds fails the sampling rule", () => {
      const receipts = swap(ownedReceipts(), "owned.read", iso(845), read(935, blocked(H1, false, "CLEAN")));
      expect(failedNames(evalOwned(receipts))).toContain("p2_sampling");
    });

    test("a disable that no read confirms after the run completed fails", () => {
      const receipts = swap(ownedReceipts(), "owned.read", iso(805), read(805, blocked(H1, true)));
      expect(failedNames(evalOwned(receipts))).toEqual(["owned_request_disabled"]);
    });

    test("a second dispatch run that concluded failure does not count as a disable", () => {
      const receipts = swap(ownedReceipts(), "dispatch.owned-2.run", iso(801), run("owned-2", 800, "failure"));
      expect(failedNames(evalOwned(receipts))).toEqual(["owned_request_disabled"]);
    });
  });

  describe("approval gate", () => {
    test("the approval is allowed when the second dispatch succeeded, kept the head and a later read shows no request", () => {
      expect(approvalAllowed(ownedReceipts())).toBe(true);
    });

    test("the approval is refused when the second dispatch run failed", () => {
      expect(approvalAllowed(swap(ownedReceipts(), "dispatch.owned-2.run", iso(801), run("owned-2", 800, "failure")))).toBe(false);
    });

    test("the approval is refused when no read after the run shows autoMergeRequest null", () => {
      expect(approvalAllowed(swap(ownedReceipts(), "owned.read", iso(805), read(805, blocked(H1, true))))).toBe(false);
    });

    test("the approval is refused when the second dispatch pushed a new head", () => {
      expect(approvalAllowed(swap(ownedReceipts(), "owned-2.pr", iso(0), cmd("owned-2.pr", { head: { sha: H3 } })))).toBe(false);
    });

    test("the approval is allowed when the first read after the run still shows the request and a later read shows none", () => {
      const receipts = [...swap(ownedReceipts(), "owned.read", iso(805), read(802, blocked(H1, true))), read(807, blocked(H1, false))];
      expect(approvalAllowed(receipts)).toBe(true);
      expect(failedNames(evalOwned(receipts))).toEqual([]);
    });

    test("the approval is refused when the only read that shows no request is of another head", () => {
      expect(approvalAllowed(swap(ownedReceipts(), "owned.read", iso(805), read(805, blocked(H3, false))))).toBe(false);
    });

    test("a read of another head does not make up for a read of H1 that still shows the request", () => {
      const receipts = [...swap(ownedReceipts(), "owned.read", iso(805), read(805, blocked(H1, true))), read(807, blocked(H3, false))];
      expect(approvalAllowed(receipts)).toBe(false);
      expect(failedNames(evalOwned(receipts))).toEqual(["owned_request_disabled"]);
    });

    test("a read from before the run completed does not count", () => {
      expect(approvalAllowed(swap(ownedReceipts(), "owned.read", iso(805), read(790, blocked(H1, false))))).toBe(false);
    });

    test("approve is not called when the gate refuses", async () => {
      let calls = 0;
      const approve = async (): Promise<CommandRecord> => {
        calls += 1;
        return cmd("owned.approve", null);
      };
      const refused = await approveWhenAllowed(swap(ownedReceipts(), "dispatch.owned-2.run", iso(801), run("owned-2", 800, "failure")), approve);
      expect(refused).toEqual({ approved: false });
      expect(calls).toBe(0);
    });

    test("approve is called once, and its record returned, when the gate allows", async () => {
      let calls = 0;
      const approve = async (): Promise<CommandRecord> => {
        calls += 1;
        return cmd("owned.approve", null, iso(810));
      };
      const allowed = await approveWhenAllowed(ownedReceipts(), approve);
      expect(calls).toBe(1);
      expect(allowed.approved).toBe(true);
      expect(allowed.approved && allowed.record.tag).toBe("owned.approve");
    });
  });

  describe("third phase", () => {
    test("a third head equal to the first fails", () => {
      const broken = swap(ownedReceipts(), "owned-3.pr", iso(0), cmd("owned-3.pr", { head: { sha: H1 } }));
      expect(failedNames(evalOwned(broken))).toContain("owned_new_head");
    });

    test("a dismissal first seen more than 900 seconds after the run completed fails the bound", () => {
      const receipts = [...without(ownedReceipts(), (entry) => entry.tag === "owned.reviews" && Date.parse(entry.at) - T0 >= 900_000), reviews(1801, review("DISMISSED", H1))];
      expect(failedNames(evalOwned(receipts))).toContain("t3d_visible_within_bound");
    });

    test("a read that shows the new head clean fails the block", () => {
      const broken = swap(ownedReceipts(), "owned.read", iso(1105), read(1105, blocked(H3, false, "CLEAN")));
      expect(failedNames(evalOwned(broken))).toEqual(["p3_reads_blocked"]);
    });

    test("an approval on the new head at the end of the window fails", () => {
      const broken = swap(ownedReceipts(), "owned.reviews", iso(1560), reviews(1560, review("APPROVED", H3)));
      expect(failedNames(evalOwned(broken))).toEqual(["p3_no_approval_at_end"]);
    });

    test("the window starts at the later of the dismissal and the green checks", () => {
      expect(failedNames(evalOwned(ownedReceipts(1000)))).toEqual([]);
      const early = [...without(ownedReceipts(), (entry) => entry.tag === "owned.reviews" && entry.at === iso(930)), reviews(1000, review("DISMISSED", H1))];
      expect(failedNames(evalOwned(early))).toContain("p3_sampling");
    });

    test("required checks on the new head that do not match their workflow run are not green", () => {
      const broken = swap(ownedReceipts(), "owned-3.runs", iso(955), cmd("owned-3.runs", [{ workflow_runs: [] }], iso(955)));
      expect(failedNames(evalOwned(broken))).toEqual(["p3_required_green"]);
    });
  });
});
