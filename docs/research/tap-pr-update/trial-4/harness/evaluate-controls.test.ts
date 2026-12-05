import { describe, expect, test } from "bun:test";
import { failedNames } from "./evaluate.ts";
import { evalDirect, evalNegative, evalOwned, evalStrict } from "./evaluate-controls.ts";
import { BOT_EMAIL } from "./lib.ts";
import type { CommandRecord, Json } from "./lib.ts";

const sha = (char: string): string => char.repeat(40);
const T0 = Date.parse("2026-12-05T10:00:00Z");
const iso = (offsetSeconds: number): string => new Date(T0 + offsetSeconds * 1000).toISOString();
const REF = "refs/heads/tap-experiment";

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
const checks = (names: Array<[string, number, string, string]>): Json => [{ check_runs: names.map(([name, app, conclusion, completed], index) => ({ id: index + 1, name, app: { id: app }, status: "completed", conclusion, completed_at: completed })) }];
const requiredChecks = (conclusion = "success", otherCompleted = iso(100)): Json =>
  checks([
    ["Formula checks", 15368, conclusion, iso(60)],
    ["Other required", 15368, conclusion, otherCompleted],
    ["DCO", 974774, conclusion, iso(30)],
  ]);
const runs = (head: string): Json => [{ workflow_runs: [{ id: 1, name: "Tap experiment check", event: "pull_request", head_sha: head, status: "completed", conclusion: "success" }, { id: 2, name: "Tap experiment other", event: "pull_request", head_sha: head, status: "completed", conclusion: "success" }] }];
const bot = { __typename: "Bot", login: "tailrocks-lab-tap-bot" };

function strictReceipts(): CommandRecord[] {
  const [T, MA, MB, OLDB, NEWB] = [sha("1"), sha("2"), sha("3"), sha("4"), sha("5")];
  return [
    cmd("strict.tip-a", ref(T)),
    cmd("strict.tip-b", ref(T)),
    cmd("strict.tip-after-a", ref(MA)),
    record("strict-a-open", { pullRequestNumber: 1, path: "none", events: [{ type: "fetch_ref", sha: T }] }),
    record("strict-b-open", { pullRequestNumber: 2, path: "none", events: [{ type: "fetch_ref", sha: T }] }),
    cmd("strict-a.clean", gql({ mergeStateStatus: "CLEAN", autoMergeRequest: null })),
    cmd("strict-b.clean", gql({ mergeStateStatus: "CLEAN", autoMergeRequest: null })),
    cmd("strict-b.clean-rest", { head: { sha: OLDB } }),
    record("strict-a-merge", { path: "merged_directly" }),
    cmd("strict-a.pr", { merged: true, merge_commit_sha: MA, head: { sha: sha("6") } }),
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

describe("strict queue evaluator", () => {
  test("a rebuilt, merged queue passes every predicate", () => {
    expect(failedNames(evalStrict(strictReceipts()))).toEqual([]);
  });

  test("a rebuilt head whose parent is not the strict-a merge fails", () => {
    const broken = replace(strictReceipts(), cmd("strict-b.new-head-commit", { sha: sha("5"), parents: [{ sha: sha("1") }] }));
    expect(failedNames(evalStrict(broken))).toContain("b_parent_is_a_merge");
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

function ownedReceipts(): CommandRecord[] {
  const [H1, H3] = [sha("a"), sha("b")];
  const blocked = gql({ state: "OPEN", mergeStateStatus: "BLOCKED", reviewDecision: "REVIEW_REQUIRED", mergedAt: null });
  return [
    record("owned-1", { path: "enabled", expectedHeadOid: H1, resultingHead: H1 }),
    cmd("owned-1.pr", { head: { sha: H1 } }),
    cmd("owned-1.check-runs", requiredChecks("success", iso(100))),
    cmd("owned.sample", blocked, { at: iso(110) }),
    cmd("owned.sample", blocked, { at: iso(400) }),
    cmd("owned.sample", blocked, { at: iso(705) }),
    record("owned-2", { path: "none", attemptedSha: null }),
    cmd("owned-2.pr", { head: { sha: H1 } }),
    cmd("owned-2.graphql", gql({ autoMergeRequest: null })),
    cmd("owned.approve", null),
    cmd("owned.after-approve.graphql", gql({ reviewDecision: "APPROVED", state: "OPEN" })),
    cmd("owned.after-approve.pr", { merged: false }),
    cmd("owned.after-approve.reviews", [[{ state: "APPROVED", user: { login: "donbeave" } }]]),
    record("owned-3", { resultingHead: H3 }),
    cmd("owned-3.pr", { head: { sha: H3 } }),
    cmd("owned-3.graphql", gql({ headRefOid: H3, reviewDecision: "REVIEW_REQUIRED", state: "OPEN" })),
    cmd("owned-3.reviews", [[{ state: "DISMISSED", user: { login: "donbeave" } }]]),
  ];
}

describe("code-owner evaluator", () => {
  test("a blocked window, approval and dismissal pass", () => {
    expect(failedNames(evalOwned(ownedReceipts()))).toEqual([]);
  });

  test("a sample that shows the pull request clean fails the window", () => {
    const clean = gql({ state: "OPEN", mergeStateStatus: "CLEAN", reviewDecision: "REVIEW_REQUIRED", mergedAt: null });
    const broken = [...ownedReceipts(), cmd("owned.sample", clean, { at: iso(500) })];
    expect(failedNames(evalOwned(broken))).toContain("owned_blocked_for_window");
  });

  test("samples that stop before the window ends fail the window", () => {
    const early = ownedReceipts().filter((entry) => !(entry.tag === "owned.sample" && entry.at === iso(705)));
    expect(failedNames(evalOwned(early))).toContain("owned_blocked_for_window");
  });

  test("an approval that is not dismissed fails the stale-approval check", () => {
    const broken = replace(ownedReceipts(), cmd("owned-3.reviews", [[{ state: "APPROVED", user: { login: "donbeave" } }]]));
    expect(failedNames(evalOwned(broken))).toContain("owned_stale_dismissed");
  });
});

function negativeReceipts(): CommandRecord[] {
  const [HEAD, TIP] = [sha("c"), sha("d")];
  return [
    cmd("neg.pr", { head: { sha: HEAD } }),
    cmd("neg.check-runs", requiredChecks()),
    cmd("neg.runs", [{ workflow_runs: [{ id: 7, name: "Tap experiment check", event: "pull_request", head_sha: HEAD, status: "completed", conclusion: "success" }, { id: 8, name: "Tap experiment other", event: "pull_request", head_sha: HEAD, status: "completed", conclusion: "success" }] }]),
    cmd("neg.jobs-check", [{ jobs: [{ run_id: 7, name: "Formula checks", conclusion: "success", steps: [{ name: "Negative control verifier ran", conclusion: "success" }] }] }]),
    cmd("neg.graphql", gql({ mergeStateStatus: "BLOCKED", reviewDecision: "REVIEW_REQUIRED", state: "OPEN", headRefOid: HEAD })),
    cmd("neg.head-commit", { sha: HEAD, parents: [{ sha: TIP }] }),
    cmd("neg.admin-merge", null),
    cmd("neg.after-merge.pr", { merged: true, head: { sha: HEAD } }),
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
    const broken = replace(negativeReceipts(), cmd("neg.runs", [{ workflow_runs: [{ id: 7, name: "Tap experiment check", event: "pull_request", head_sha: sha("c"), status: "completed", conclusion: "success" }, { id: 8, name: "Tap experiment other", event: "pull_request", head_sha: sha("c"), status: "completed", conclusion: "success" }, { id: 9, name: "Tap experiment other", event: "pull_request", head_sha: sha("c"), status: "completed", conclusion: "failure" }] }]));
    expect(failedNames(evalNegative(broken, sha("d")))).toContain("neg_no_newer_pending_or_failed");
  });

  test("a pull request that is already clean is not blocked", () => {
    const broken = replace(negativeReceipts(), cmd("neg.graphql", gql({ mergeStateStatus: "CLEAN", reviewDecision: "APPROVED", state: "OPEN", headRefOid: sha("c") })));
    expect(failedNames(evalNegative(broken, sha("d")))).toContain("neg_blocked_review_required");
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
