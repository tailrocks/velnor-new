import { describe, expect, test } from "bun:test";
import { failedNames } from "./evaluate.ts";
import { approvalAllowed, evalOwned } from "./evaluate-owned.ts";
import { approveWhenAllowed } from "./decisions.ts";
import type { CommandRecord } from "./lib.ts";
import { H1, H3, base, blocked, cmd, codeOwner, iso, ownedReceipts, read, review, reviews, run, sha, swap, T0, without } from "./owned-fixtures.ts";
describe("an unreadable required-checks list fails the code-owner measurement with the list named", () => {
  const unreadableList = (tag: string, stdout: string, exit: number): CommandRecord[] => ownedReceipts().map((entry) => (entry.tag === tag ? { ...entry, exit_code: exit, stdout } : entry));

  for (const [tag, stdout, exit, reason, dependent] of [
    ["owned-1.check-runs", '{"message":"Server Error"}', 1, "owned-1.check-runs exited 1", "p1_required_green"],
    ["owned-1.runs", "[{}]", 0, "owned-1.runs returned a page without workflow_runs", "p1_required_green"],
    ["owned-3.check-runs", "not json", 0, "owned-3.check-runs did not return a list of pages", "p3_required_green"],
  ] as const) {
    test(`${tag} answering ${stdout.slice(0, 20)} fails lists_readable and ${dependent}`, () => {
      const predicates = evalOwned(unreadableList(tag, stdout, exit));
      expect(failedNames(predicates)).toContain("lists_readable");
      expect(failedNames(predicates)).toContain(dependent);
      expect(predicates.lists_readable!.inputs).toEqual([reason]);
    });
  }

  test("readable lists leave lists_readable true", () => {
    expect(evalOwned(ownedReceipts()).lists_readable).toMatchObject({ value: true, inputs: [] });
  });
});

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

    test("an unreadable reviews read at the end of the first window fails the no-review predicate", () => {
      for (const [exit, stdout] of [[1, '{"message":"Forbidden"}'], [0, '{"message":"Not Found"}']] as const) {
        const broken = swap(ownedReceipts(), "owned.reviews", iso(715), { ...cmd("owned.reviews", null, iso(715), exit), stdout });
        expect(failedNames(evalOwned(broken))).toEqual(["p1_no_review_at_end"]);
      }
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

    test("an unreadable reviews read between the approval and the third run fails the binding, because an approval elsewhere could hide in it", () => {
      for (const [exit, stdout] of [[1, '{"message":"Forbidden"}'], [0, '{"message":"Not Found"}'], [0, "not json"]] as const) {
        const broken = [...ownedReceipts(), { ...cmd("owned.reviews", null, iso(850), exit), stdout }];
        expect(failedNames(evalOwned(broken))).toEqual(["t2_approval_bound_to_h1"]);
      }
    });

    test("an unreadable reviews read after the third run completed does not touch the binding", () => {
      const receipts = [...ownedReceipts(), { ...cmd("owned.reviews", null, iso(920), 1), stdout: '{"message":"Forbidden"}' }];
      expect(failedNames(evalOwned(receipts))).toEqual([]);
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

    test("a disabling read first made more than 900 seconds after the run completed does not count, and one at 900 seconds does", () => {
      const later = (): CommandRecord[] => [...without(ownedReceipts(), (entry) => (entry.tag === "owned.read" && Date.parse(entry.at) >= Date.parse(iso(800)) && Date.parse(entry.at) < Date.parse(iso(900))) || entry.tag === "owned.approve"), cmd("owned.approve", { user: { login: "donbeave" }, state: "APPROVED", commit_id: H1 }, iso(1800))];
      const late = [...later(), read(1701, blocked(H1, false))];
      expect(failedNames(evalOwned(late))).toContain("owned_request_disabled");
      const edge = [...later(), read(1700, blocked(H1, false))];
      expect(failedNames(evalOwned(edge))).not.toContain("owned_request_disabled");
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

    test("an unreadable reviews read at the end of the third window fails the no-approval predicate", () => {
      for (const [exit, stdout] of [[1, '{"message":"Forbidden"}'], [0, "not json"]] as const) {
        const broken = swap(ownedReceipts(), "owned.reviews", iso(1560), { ...cmd("owned.reviews", null, iso(1560), exit), stdout });
        expect(failedNames(evalOwned(broken))).toEqual(["p3_no_approval_at_end"]);
      }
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
