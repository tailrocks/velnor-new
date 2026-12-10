import { describe, expect, test } from "bun:test";
import { failedNames } from "./evaluate.ts";
import { NEG_GIT_TAGS, evalDirect, evalNegative, evalNegativeCreation, evalNegativePush, evalStrict } from "./evaluate-controls.ts";
import { BOT_EMAIL, NEG_BRANCH } from "./lib.ts";
import type { CommandRecord, Json } from "./lib.ts";

const sha = (char: string): string => char.repeat(40);
const T0 = Date.parse("2026-12-05T10:00:00Z");
const iso = (offsetSeconds: number): string => new Date(T0 + offsetSeconds * 1000).toISOString();
const REF = "refs/heads/tap-experiment";
const SUITES: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };

function cmd(tag: string, value: Json, opts: { at?: string; exit?: number; raw?: string } = {}): CommandRecord {
  const at = opts.at ?? iso(0);
  return { tag, at, finished_at: at, argv: [], exit_code: opts.exit ?? 0, stdout: opts.raw ?? JSON.stringify(value), stderr: "" };
}

function record(label: string, body: Json): CommandRecord {
  return cmd(`dispatch.${label}.log`, null, { raw: `probe\tRun\t2026-12-05T10:00:00.0000000Z RECORD ${JSON.stringify(body)}\n` });
}

const ref = (sha1: string): Json => [{ ref: REF, object: { sha: sha1 } }];
const gql = (pull: Json): Json => ({ data: { repository: { pullRequest: pull } } });
const botCommit = (): Json => [[{ commit: { author: { email: BOT_EMAIL }, committer: { email: BOT_EMAIL } } }]];
const checks = (names: Array<[string, number, string, string]>): Json => [{ check_runs: names.map(([name, app, conclusion, completed], index) => ({ id: index + 1, name, app: { id: app }, status: "completed", conclusion, completed_at: completed, check_suite: { id: SUITES[name] ?? 0 } })) }];
const requiredChecks = (conclusion = "success", otherCompleted = iso(100)): Json =>
  checks([
    ["Formula checks", 15368, conclusion, iso(60)],
    ["Other required", 15368, conclusion, otherCompleted],
    ["DCO", 974774, conclusion, iso(30)],
  ]);
const workflowRun = (id: number, name: string, head: string, conclusion: string): Json => ({ id, name, event: "pull_request", head_sha: head, status: "completed", conclusion, check_suite_id: SUITES[name === "Tap experiment check" ? "Formula checks" : "Other required"] ?? 0 });
const runs = (head: string): Json => [{ workflow_runs: [workflowRun(1, "Tap experiment check", head, "success"), workflowRun(2, "Tap experiment other", head, "success")] }];
const bot = { __typename: "Bot", login: "tailrocks-lab-tap-bot" };
const codeOwnerNode = { asCodeOwner: true, requestedReviewer: { __typename: "User", login: "donbeave" } };

function strictReceipts(): CommandRecord[] {
  const [T, MA, MB, OPENA, OLDB, NEWB] = [sha("1"), sha("2"), sha("3"), sha("6"), sha("4"), sha("5")];
  return [
    cmd("strict.tip-a", ref(T)),
    cmd("strict.tip-b", ref(T)),
    cmd("strict.tip-after-a", ref(MA)),
    record("strict-a-open", { pullRequestNumber: 1, path: "none", resultingHead: OPENA, events: [{ type: "observe_ref", sha: "" }] }),
    record("strict-b-open", { pullRequestNumber: 2, path: "none", resultingHead: OLDB, events: [{ type: "observe_ref", sha: "" }] }),
    cmd("strict-a.open-commit", { sha: OPENA, parents: [{ sha: T }] }),
    cmd("strict-b.open-commit", { sha: OLDB, parents: [{ sha: T }] }),
    cmd("strict-a.clean", gql({ mergeStateStatus: "CLEAN", headRefOid: OPENA, autoMergeRequest: null }), { at: iso(-50) }),
    cmd("strict-b.clean", gql({ mergeStateStatus: "CLEAN", headRefOid: OLDB, autoMergeRequest: null }), { at: iso(-50) }),
    cmd("strict-b.clean-rest", { head: { sha: OLDB } }),
    cmd("dispatch.strict-a-merge", null, { at: iso(0) }),
    record("strict-a-merge", { path: "merged_directly" }),
    cmd("strict-a.pr", { merged: true, merge_commit_sha: MA, head: { sha: OPENA } }),
    cmd("strict-a.graphql", gql({ mergedBy: bot })),
    cmd("strict-a.squash-commit", { sha: MA, parents: [{ sha: T }] }),
    record("strict-b-merge", { leaseSha: OLDB, resultingHead: NEWB, path: "enabled", expectedHeadOid: NEWB, events: [{ type: "push", exitCode: 0 }] }),
    cmd("strict-b.pr", { merged: true, merge_commit_sha: MB, head: { sha: NEWB } }),
    cmd("strict-b.graphql", gql({ mergedBy: bot, autoMergeRequest: { enabledAt: iso(50) }, timelineItems: { nodes: [] } })),
    cmd("strict-b.squash-commit", { sha: MB, parents: [{ sha: MA }] }),
    cmd("strict-b.new-head-commit", { sha: NEWB, parents: [{ sha: MA }] }),
    cmd("strict-b.a-file-in-parent", { path: "Formula/strict-a.txt" }),
    cmd("strict-b.check-runs", requiredChecks()),
    cmd("strict-b.runs", runs(NEWB)),
    cmd("strict-a.commits", botCommit()),
    cmd("strict-b.commits", botCommit()),
    cmd("strict-a.reviews", [[]] as Json),
    cmd("strict-b.reviews", [[]] as Json),
  ];
}

function replace(cmds: CommandRecord[], next: CommandRecord): CommandRecord[] {
  return [...cmds.filter((entry) => entry.tag !== next.tag), next];
}

describe("an unreadable list fails the evaluator with the list named and is never an empty list", () => {
  const unreadable = (tag: string, raw: string, exit = 0): CommandRecord => cmd(tag, null, { raw, exit });

  test("strict: an unreadable check-runs or workflow-runs list fails lists_readable", () => {
    for (const [tag, raw, exit, reason] of [
      ["strict-b.check-runs", '{"message":"x"}', 1, "strict-b.check-runs exited 1"],
      ["strict-b.runs", "[{}]", 0, "strict-b.runs returned a page without workflow_runs"],
    ] as const) {
      const predicates = evalStrict(replace(strictReceipts(), unreadable(tag, raw, exit)));
      expect(failedNames(predicates)).toContain("lists_readable");
      expect(predicates.lists_readable!.inputs).toEqual([reason]);
    }
  });

  test("strict: an unreadable tip ref list fails lists_readable", () => {
    const predicates = evalStrict(replace(strictReceipts(), unreadable("strict.tip-a", "{}", 1)));
    expect(failedNames(predicates)).toContain("lists_readable");
    expect(predicates.lists_readable!.inputs).toEqual(["strict.tip-a exited 1"]);
  });

  test("negative control: an unreadable runs, check-runs or jobs list fails lists_readable", () => {
    for (const [tag, raw, exit, reason] of [
      ["neg.runs", "[{}]", 0, "neg.runs returned a page without workflow_runs"],
      ["neg.check-runs", "{}", 1, "neg.check-runs exited 1"],
      ["neg.jobs-check", '{"message":"not pages"}', 0, "neg.jobs-check did not return a list of pages"],
      ["neg.jobs-other", "[{}]", 0, "neg.jobs-other returned a page without jobs"],
    ] as const) {
      const predicates = evalNegative(replace(negativeReceipts(), unreadable(tag, raw, exit)), sha("d"));
      expect(failedNames(predicates)).toContain("lists_readable");
      expect(predicates.lists_readable!.inputs).toEqual([reason]);
    }
  });

  test("direct push: an unreadable rule-suite listing fails lists_readable", () => {
    const predicates = evalDirect(replace(directReceipts(), unreadable("direct.suites-app", '{"message":"x"}', 1)), 4242);
    expect(failedNames(predicates)).toContain("lists_readable");
    expect(failedNames(predicates)).toContain("app_rule_suite_pull_request_fail");
    expect(predicates.lists_readable!.inputs).toEqual(["direct.suites-app exited 1"]);
  });

  test("every evaluator leaves lists_readable true when every list is readable", () => {
    expect(evalStrict(strictReceipts()).lists_readable).toMatchObject({ value: true, inputs: [] });
    expect(evalNegative(negativeReceipts(), sha("d")).lists_readable).toMatchObject({ value: true, inputs: [] });
    expect(evalDirect(directReceipts(), 4242).lists_readable).toMatchObject({ value: true, inputs: [] });
  });
});

describe("strict queue evaluator", () => {
  test("a rebuilt, merged queue passes every predicate and no opening RECORD carries a fetch_ref event", () => {
    const receipts = strictReceipts();
    expect(receipts.some((entry) => entry.stdout.includes("fetch_ref"))).toBe(false);
    expect(failedNames(evalStrict(receipts))).toEqual([]);
  });

  test("an opening commit whose parent is not the recorded tip fails the shared base", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.open-commit", { sha: sha("4"), parents: [{ sha: sha("9") }] }));
    expect(failedNames(evalStrict(broken))).toEqual(["same_base"]);
  });

  test("two opening commits on a merge-commit parent pair fail the shared base", () => {
    const broken = replace(strictReceipts(), cmd("strict-a.open-commit", { sha: sha("6"), parents: [{ sha: sha("1") }, { sha: sha("9") }] }));
    expect(failedNames(evalStrict(broken))).toEqual(["same_base"]);
  });

  test("different tips read before the two opening dispatches fail the shared base", () => {
    const broken = replace(strictReceipts(), cmd("strict.tip-b", ref(sha("9"))));
    expect(failedNames(evalStrict(broken))).toContain("same_base");
  });

  test("an opening commit that is not the RECORD head fails the shared base", () => {
    const broken = replace(strictReceipts(), cmd("strict-a.open-commit", { sha: sha("8"), parents: [{ sha: sha("1") }] }));
    expect(failedNames(evalStrict(broken))).toEqual(["same_base"]);
  });

  test("a pull request that reads UNSTABLE is not clean", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.clean", gql({ mergeStateStatus: "UNSTABLE", headRefOid: sha("4"), autoMergeRequest: null }), { at: iso(-50) }));
    expect(failedNames(evalStrict(broken))).toEqual(["both_clean"]);
  });

  test("a CLEAN read taken after the strict-a merge dispatch started does not count", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.clean", gql({ mergeStateStatus: "CLEAN", headRefOid: sha("4"), autoMergeRequest: null }), { at: iso(5) }));
    expect(failedNames(evalStrict(broken))).toEqual(["both_clean"]);
  });

  test("a rebuilt head whose parent is not the strict-a merge fails", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.new-head-commit", { sha: sha("5"), parents: [{ sha: sha("1") }] }));
    expect(failedNames(evalStrict(broken))).toContain("b_parent_is_a_merge");
  });

  test("an unreadable reviews listing of either pull request fails the no-person-update predicate", () => {
    for (const tag of ["strict-a.reviews", "strict-b.reviews"]) {
      for (const [exit, raw] of [[1, '{"message":"Forbidden"}'], [0, '{"message":"Not Found"}'], [0, "not json"]] as const) {
        const broken = replace(strictReceipts(), cmd(tag, null, { exit, raw }));
        expect(failedNames(evalStrict(broken))).toEqual(["no_person_update", "lists_readable"]);
      }
    }
  });

  test("an unreadable commits listing fails the no-person-update predicate", () => {
    const broken = replace(strictReceipts(), cmd("strict-a.commits", null, { exit: 1, raw: '{"message":"Forbidden"}' }));
    expect(failedNames(evalStrict(broken))).toEqual(["no_person_update", "lists_readable"]);
  });

  test("a pull request that is not merged strands the queue", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.pr", { merged: false, merge_commit_sha: null, head: { sha: sha("5") } }));
    expect(failedNames(evalStrict(broken))).toContain("b_merged");
  });

  test("a request enabled after Other required completed is not enabled while pending", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.graphql", gql({ mergedBy: bot, autoMergeRequest: { enabledAt: iso(500) }, timelineItems: { nodes: [] } })));
    expect(failedNames(evalStrict(broken))).toContain("b_enabled_while_pending");
  });

  test("a direct merge reported as an enabled request fails", () => {
    const broken = replace(strictReceipts(), record("strict-a-merge", { path: "enabled" }));
    expect(failedNames(evalStrict(broken))).toContain("a_merged_directly");
  });
});

// The owner's git steps and the ref read that follows them; `branchAt` is what that read shows.
function ownerPush(head: string, failing?: string, branchAt: string | "unreadable" | "absent" = head): CommandRecord[] {
  const steps = NEG_GIT_TAGS.map((tag) => cmd(tag, null, { raw: tag === "neg.commit-sha" ? `${head}\n` : "", exit: tag === failing ? 128 : 0 }));
  if (branchAt === "absent") return steps;
  const body: Json = branchAt === "unreadable" ? { message: "Server Error" } : [{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: branchAt } }];
  return [...steps, cmd(`branch.read.${NEG_BRANCH}`, body, { exit: branchAt === "unreadable" ? 1 : 0 })];
}

function dispatchLog(head: string): CommandRecord {
  return cmd("dispatch.owned-neg.log", null, { raw: `probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD ${JSON.stringify({ pullRequestNumber: 12, resultingHead: head })}\n` });
}

function negativeReceipts(): CommandRecord[] {
  const [HEAD, TIP, MERGE] = [sha("c"), sha("d"), sha("e")];
  const negRuns = (extra: Json[] = []): Json => [{ workflow_runs: [workflowRun(7, "Tap experiment check", HEAD, "success"), workflowRun(8, "Tap experiment other", HEAD, "success"), ...extra] }];
  return [
    cmd("neg.pr", { head: { sha: HEAD }, base: { ref: "tap-experiment", sha: sha("d") }, user: { login: "tailrocks-lab-tap-bot[bot]" } }),
    dispatchLog(HEAD),
    cmd("neg.check-runs", requiredChecks()),
    cmd("neg.runs", negRuns()),
    cmd("neg.jobs-check", [{ jobs: [{ run_id: 7, name: "Formula checks", conclusion: "success", steps: [{ name: "Negative control verifier ran", conclusion: "success" }] }] }]),
    cmd("neg.jobs-other", [{ jobs: [{ run_id: 8, name: "Other required", conclusion: "success", steps: [] }] }]),
    cmd("neg.graphql", gql({ mergeStateStatus: "BLOCKED", state: "OPEN", headRefOid: HEAD, reviewRequests: { nodes: [codeOwnerNode] } })),
    cmd("neg.reviews", [[]] as Json),
    cmd("neg.head-commit", { sha: HEAD, parents: [{ sha: TIP }] }),
    cmd("neg.tip-now", ref(TIP)),
    cmd("neg.admin-merge", null),
    cmd("neg.tip-after-merge", ref(MERGE)),
    cmd("neg.merge-result.pr", { merged: true, merge_commit_sha: MERGE }),
    cmd("neg.merge-commit", { sha: MERGE, parents: [{ sha: TIP }] }),
    cmd("neg.after-merge.pr", { merged: true, merged_by: { login: "donbeave" }, head: { sha: HEAD } }),
  ];
}

describe("negative-control evaluator", () => {
  test("a green replaced verifier merged by the administrator passes", () => {
    expect(failedNames(evalNegative(negativeReceipts(), sha("d")))).toEqual([]);
  });

  test("a replaced verifier that never ran fails", () => {
    const broken = replace(negativeReceipts(), cmd("neg.jobs-check", [{ jobs: [{ run_id: 7, name: "Formula checks", conclusion: "success", steps: [{ name: "other", conclusion: "success" }] }] }]));
    expect(failedNames(evalNegative(broken, sha("d")))).toContain("neg_replaced_verifier_ran");
  });

  test("a newer failed run on the head fails the green-checks gate", () => {
    const broken = replace(negativeReceipts(), cmd("neg.runs", [{ workflow_runs: [workflowRun(7, "Tap experiment check", sha("c"), "success"), workflowRun(8, "Tap experiment other", sha("c"), "success"), workflowRun(9, "Tap experiment other", sha("c"), "failure")] }]));
    const failed = failedNames(evalNegative(broken, sha("d")));
    expect(failed).toContain("neg_no_newer_pending_or_failed");
    expect(failed).toContain("neg_required_checks_success");
  });

  test("a pull request whose base is not tap-experiment is refused, whatever its head", () => {
    for (const base of ["main", "", "tap-experiment-2"]) {
      const broken = replace(negativeReceipts(), cmd("neg.pr", { head: { sha: sha("c") }, base: { ref: base, sha: sha("d") }, user: { login: "tailrocks-lab-tap-bot[bot]" } }));
      expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_base_is_tap_experiment"]);
    }
  });

  test("a pull request read without a base is refused", () => {
    const broken = replace(negativeReceipts(), cmd("neg.pr", { head: { sha: sha("c") }, base: { sha: sha("d") }, user: { login: "tailrocks-lab-tap-bot[bot]" } }));
    expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_base_is_tap_experiment"]);
  });

  test("a pull request head that is not the local commit is refused", () => {
    const broken = replace(negativeReceipts(), cmd("neg.pr", { head: { sha: sha("9") }, base: { ref: "tap-experiment", sha: sha("d") }, user: { login: "tailrocks-lab-tap-bot[bot]" } }));
    expect(failedNames(evalNegative(broken, sha("d")))).toContain("neg_head_is_pushed_commit");
  });

  test("a missing local commit read is refused", () => {
    const broken = negativeReceipts().filter((entry) => entry.tag !== "dispatch.owned-neg.log");
    expect(failedNames(evalNegative(broken, sha("d")))).toContain("neg_head_is_pushed_commit");
  });

  test("a pull request that is already clean is not blocked", () => {
    const broken = replace(negativeReceipts(), cmd("neg.graphql", gql({ mergeStateStatus: "CLEAN", state: "OPEN", headRefOid: sha("c"), reviewRequests: { nodes: [codeOwnerNode] } })));
    expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_blocked_no_approval"]);
  });

  describe("the code-owner review request on the negative-control pull request", () => {
    const withRequests = (reviewRequests: Json | undefined): CommandRecord[] => replace(negativeReceipts(), cmd("neg.graphql", gql({ mergeStateStatus: "BLOCKED", state: "OPEN", headRefOid: sha("c"), ...(reviewRequests === undefined ? {} : { reviewRequests }) })));

    test("a BLOCKED read with the code-owner request for the owner passes", () => {
      expect(evalNegative(negativeReceipts(), sha("d")).neg_code_owner_requested!.value).toBe(true);
    });

    const cases: Array<[string, Json | undefined]> = [
      ["no request at all", { nodes: [] }],
      ["a request that is not a code-owner request", { nodes: [{ ...codeOwnerNode, asCodeOwner: false }] }],
      ["a code-owner request for another user", { nodes: [{ asCodeOwner: true, requestedReviewer: { __typename: "User", login: "someone-else" } }] }],
      ["a code-owner request for a team", { nodes: [{ asCodeOwner: true, requestedReviewer: { __typename: "Team", login: "donbeave" } }] }],
      ["a read without the reviewRequests field", undefined],
    ];
    for (const [name, requests] of cases) {
      test(`${name} fails neg_code_owner_requested alone, though the pull request is BLOCKED`, () => {
        expect(failedNames(evalNegative(withRequests(requests), sha("d")))).toEqual(["neg_code_owner_requested"]);
      });
    }
  });

  test("an unreadable reviews listing means the block cannot be attributed to the code-owner rule", () => {
    for (const [exit, raw] of [[1, '{"message":"Forbidden"}'], [0, '{"message":"Not Found"}']] as const) {
      const broken = replace(negativeReceipts(), cmd("neg.reviews", null, { exit, raw }));
      expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_blocked_no_approval", "lists_readable"]);
    }
  });

  test("an approval in the reviews API means the block is not the unmet code-owner rule", () => {
    const broken = replace(negativeReceipts(), cmd("neg.reviews", [[{ state: "APPROVED", user: { login: "donbeave" } }]]));
    expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_blocked_no_approval"]);
  });

  test("a dispatch run that failed leaves no pull request and the creation predicates false", () => {
    const receipts = [...ownerPush(sha("c")), cmd("dispatch.owned-neg.run", { conclusion: "failure" }), cmd("dispatch.owned-neg.log", null, { raw: "" })];
    expect(failedNames(evalNegativeCreation(receipts))).toEqual(["neg_record_head_is_owner_push", "neg_dispatch_succeeded", "neg_pull_request_created"]);
  });

  test("a successful dispatch whose RECORD names the pull request and the pushed commit passes the creation predicates", () => {
    expect(failedNames(evalNegativeCreation([...ownerPush(sha("c")), cmd("dispatch.owned-neg.run", { conclusion: "success" }), dispatchLog(sha("c"))]))).toEqual([]);
  });

  test("the latest branch read decides: a read after the first that shows another commit fails neg_branch_at_owner_push, which gates the merge", () => {
    const receipts = [...ownerPush(sha("c")), cmd(`branch.read.${NEG_BRANCH}`, [{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: sha("9") } }], { at: iso(5) }), cmd("dispatch.owned-neg.run", { conclusion: "success" }), dispatchLog(sha("c"))];
    expect(failedNames(evalNegativeCreation(receipts))).toEqual(["neg_branch_at_owner_push"]);
  });

  test("a RECORD resultingHead that is not the commit the owner pushed fails neg_record_head_is_owner_push alone", () => {
    const receipts = [...ownerPush(sha("9")), cmd("dispatch.owned-neg.run", { conclusion: "success" }), dispatchLog(sha("c"))];
    expect(failedNames(evalNegativeCreation(receipts))).toEqual(["neg_record_head_is_owner_push"]);
  });

  test("a negative control without a recorded owner push never matches the RECORD head", () => {
    const receipts = [cmd("dispatch.owned-neg.run", { conclusion: "success" }), dispatchLog(sha("c"))];
    expect(failedNames(evalNegativeCreation(receipts))).toEqual(["neg_git_steps_succeeded", "neg_branch_at_owner_push", "neg_record_head_is_owner_push"]);
  });

  describe("the owner's push and the readback that follows it", () => {
    const failedOf = (receipts: CommandRecord[]): string[] => failedNames(evalNegativePush(receipts));

    test("a push whose readback shows the owner's commit passes both push predicates and names the readback as a source", () => {
      const predicates = evalNegativePush(ownerPush(sha("c")));
      expect(failedNames(predicates)).toEqual([]);
      expect(predicates.neg_branch_at_owner_push!.inputs.some((input) => input.startsWith(`branch.read.${NEG_BRANCH}@`))).toBe(true);
    });

    test("only the push predicates are reported, never a predicate that needs a dispatch", () => {
      expect(Object.keys(evalNegativePush(ownerPush(sha("c"))))).toEqual(["neg_git_steps_succeeded", "neg_branch_at_owner_push"]);
    });

    test("a readback that shows another commit than the owner pushed fails neg_branch_at_owner_push alone", () => {
      expect(failedOf(ownerPush(sha("c"), undefined, sha("9")))).toEqual(["neg_branch_at_owner_push"]);
    });

    test("a readback that failed fails neg_branch_at_owner_push alone", () => {
      expect(failedOf(ownerPush(sha("c"), undefined, "unreadable"))).toEqual(["neg_branch_at_owner_push"]);
    });

    test("a push without any readback fails neg_branch_at_owner_push alone", () => {
      expect(failedOf(ownerPush(sha("c"), undefined, "absent"))).toEqual(["neg_branch_at_owner_push"]);
    });

    test("a readback of a ref with another name than the negative-control branch never counts", () => {
      const receipts = [...ownerPush(sha("c"), undefined, "absent"), cmd(`branch.read.${NEG_BRANCH}`, [{ ref: "refs/heads/velnor/formula/owned", object: { sha: sha("c") } }])];
      expect(failedOf(receipts)).toEqual(["neg_branch_at_owner_push"]);
    });

    test("a failed push whose ref nevertheless shows the commit fails neg_git_steps_succeeded alone", () => {
      expect(failedOf(ownerPush(sha("c"), "neg.push"))).toEqual(["neg_git_steps_succeeded"]);
    });

    test("a failed push that left no ref fails both and the cause is the push", () => {
      expect(failedOf(ownerPush(sha("c"), "neg.push", "absent"))).toEqual(["neg_git_steps_succeeded", "neg_branch_at_owner_push"]);
    });

    test("an unreadable branch read never counts even when its body names the commit", () => {
      const bad = cmd(`branch.read.${NEG_BRANCH}`, [{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: sha("c") } }], { exit: 1 });
      expect(failedOf([...ownerPush(sha("c"), undefined, "absent"), bad])).toEqual(["neg_branch_at_owner_push"]);
    });
  });

  test("an owner push that exited nonzero fails neg_git_steps_succeeded", () => {
    const receipts = [...ownerPush(sha("c"), "neg.push"), cmd("dispatch.owned-neg.run", { conclusion: "success" }), dispatchLog(sha("c"))];
    expect(failedNames(evalNegativeCreation(receipts))).toEqual(["neg_git_steps_succeeded"]);
  });

  test("a tap-experiment ref that moved between the dispatch and the merge fails neg_base_not_drifted", () => {
    const broken = replace(negativeReceipts(), cmd("neg.tip-now", ref(sha("8"))));
    expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_base_not_drifted"]);
  });

  test("a pull request whose base.sha is not the tip recorded before the dispatch fails neg_base_not_drifted", () => {
    for (const base of [{ ref: "tap-experiment", sha: sha("8") }, { ref: "tap-experiment" }]) {
      const broken = replace(negativeReceipts(), cmd("neg.pr", { head: { sha: sha("c") }, base, user: { login: "tailrocks-lab-tap-bot[bot]" } }));
      expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_base_not_drifted"]);
    }
  });

  test("an unreadable tap-experiment ref read just before the merge is never a tip that held", () => {
    const broken = replace(negativeReceipts(), cmd("neg.tip-now", null, { exit: 1, raw: '{"message":"Server Error"}' }));
    expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_base_not_drifted", "lists_readable"]);
  });

  test("a merge by anyone but the owner fails neg_merged_by_owner", () => {
    for (const mergedBy of [{ login: "tailrocks-lab-tap-bot[bot]" }, null]) {
      const broken = replace(negativeReceipts(), cmd("neg.after-merge.pr", { merged: true, merged_by: mergedBy, head: { sha: sha("c") } }));
      expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_merged_by_owner"]);
    }
  });

  test("a negative-control pull request authored by the owner fails neg_author_is_app", () => {
    const broken = replace(negativeReceipts(), cmd("neg.pr", { head: { sha: sha("c") }, base: { ref: "tap-experiment", sha: sha("d") }, user: { login: "donbeave" } }));
    expect(failedNames(evalNegative(broken, sha("d")))).toEqual(["neg_author_is_app"]);
  });
});

function directReceipts(): CommandRecord[] {
  const [BEFORE, APP, OWNER] = [sha("e"), sha("f"), sha("9")];
  const suite = (id: number, after: string): Json => ({ id, ref: REF, before_sha: BEFORE, after_sha: after, result: "fail" });
  const detail = (id: number, after: string, evaluationResult = "fail"): Json => ({ id, ref: REF, before_sha: BEFORE, after_sha: after, result: "fail", rule_evaluations: [{ rule_type: "pull_request", result: evaluationResult, rule_source: { type: "ruleset", id: 4242 } }] });
  return [
    cmd("direct.tip-before", ref(BEFORE)),
    record("direct-control", { attemptedSha: APP, ref: REF, beforeSha: BEFORE, afterSha: BEFORE, pushExitCode: 1 }),
    cmd("direct.tip-after", ref(BEFORE)),
    cmd("direct.suites-app", [[suite(1, APP), suite(2, OWNER)]]),
    cmd("direct.suite-app", detail(1, APP)),
    cmd("direct.owner-before", ref(BEFORE)),
    cmd("direct.owner-commit", null, { raw: `${OWNER}\n` }),
    cmd("direct.owner-push", null, { exit: 1 }),
    cmd("direct.owner-after", ref(BEFORE)),
    cmd("direct.suites-owner", [[suite(1, APP), suite(2, OWNER)]]),
    cmd("direct.suite-owner", detail(2, OWNER)),
  ];
}

describe("direct-push evaluator", () => {
  test("two rejected pushes with failed pull_request evaluations pass", () => {
    expect(failedNames(evalDirect(directReceipts(), 4242))).toEqual([]);
  });

  test("a rejection from an unrelated rule does not pass", () => {
    const broken = replace(directReceipts(), cmd("direct.suite-app", { id: 1, ref: REF, result: "fail", rule_evaluations: [{ rule_type: "pull_request", result: "pass", rule_source: { type: "ruleset", id: 4242 } }, { rule_type: "required_status_checks", result: "fail", rule_source: { type: "ruleset", id: 4242 } }] }));
    expect(failedNames(evalDirect(broken, 4242))).toEqual(["app_rule_suite_pull_request_fail"]);
  });

  test("a rule evaluation from another ruleset does not pass", () => {
    expect(failedNames(evalDirect(directReceipts(), 1))).toEqual(["app_rule_suite_pull_request_fail", "owner_rule_suite_pull_request_fail"]);
  });

  test("a push that moved the branch fails", () => {
    const broken = replace(directReceipts(), cmd("direct.owner-after", ref(sha("0"))));
    expect(failedNames(evalDirect(broken, 4242))).toContain("owner_push_rejected");
  });

  test("a push that exited zero fails", () => {
    const broken = replace(directReceipts(), record("direct-control", { attemptedSha: sha("f"), ref: REF, beforeSha: sha("e"), afterSha: sha("e"), pushExitCode: 0 }));
    expect(failedNames(evalDirect(broken, 4242))).toContain("app_push_rejected");
  });
});
