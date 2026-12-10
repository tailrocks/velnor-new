import { describe, expect, test } from "bun:test";
import { AFTER_MERGE, NEGATIVE_WORKFLOW, OWNER_ENV, makeControls } from "./controls.ts";
import { makeDispatch } from "./dispatch.ts";
import { NEGATIVE_PREDICATE_NAMES } from "./evaluate-controls.ts";
import { fakeEnv, route } from "./fake-env.ts";
import { LOCAL, MERGED, OTHER, TIP, negativeRoutes } from "./negative-lab.ts";
import type { NegativeScenario as Scenario } from "./negative-lab.ts";
import { failedNames } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { NEG_BRANCH as BRANCH } from "./lib.ts";
import type { WaitRecord } from "./lib.ts";

function negativeLab(scenario: Scenario = {}) {
  return fakeEnv(route(...negativeRoutes(scenario), [(call) => call.kind === "run", { stdout: "" }]));
}

function failedOf(predicates: Predicates): string[] {
  return failedNames(predicates);
}

async function runNegative(scenario: Scenario = {}) {
  const lab = negativeLab(scenario);
  const waits: WaitRecord[] = [];
  const controls = makeControls(lab.env, makeDispatch(lab.env));
  const result = await controls.negativeControl("owned", waits);
  const merges = lab.calls.filter((call) => call.kind === "run" && call.argv.includes("merge"));
  return { lab, result, merges, waits };
}

describe("the rule-suite wait never passes on an unreadable listing", () => {
  const BEFORE = "a".repeat(40);
  const AFTER = "b".repeat(40);
  const suite = { id: 31, ref: "refs/heads/tap-experiment", before_sha: BEFORE, after_sha: AFTER };

  async function suiteWaitWith(listing: { exit_code?: number; stdout: unknown }) {
    const lab = fakeEnv(route([(call) => /rule-suites\?ref=/.test(call.endpoint), listing as { exit_code?: number; stdout: string }], [(call) => /rule-suites\/31$/.test(call.endpoint), { stdout: { id: 31 } }]));
    const wait = await makeControls(lab.env, makeDispatch(lab.env)).suiteWait("direct-owner", "direct.suites-owner", "direct.suite-owner", BEFORE, AFTER);
    return { lab, wait };
  }

  test("a listing that shows the suite satisfies the wait", async () => {
    const { wait } = await suiteWaitWith({ stdout: [[suite]] });
    expect(wait.outcome).toBe("satisfied");
  });

  for (const [name, listing] of [
    ["a failed read", { exit_code: 1, stdout: { message: "Server Error" } }],
    ["a body that is not a list", { exit_code: 0, stdout: { message: "not a list" } }],
    ["a listing without the suite", { exit_code: 0, stdout: [[]] }],
  ] as const) {
    test(`${name} ends the wait expired at the reporting bound, which fails the measurement`, async () => {
      const { wait, lab } = await suiteWaitWith(listing);
      expect([wait.outcome, wait.bound, wait.bound_seconds]).toEqual(["expired", "reporting", 900]);
      expect(lab.calls.some((call) => /rule-suites\/31$/.test(call.endpoint))).toBe(false);
    });
  }
});

describe("an unreadable negative-control list never reaches the administrator merge", () => {
  test("an unreadable workflow-runs list fails lists_readable and blocks the merge", async () => {
    const lab = fakeEnv(route([(call) => call.tag === "neg.runs", { exit_code: 1, stdout: { message: "Server Error" } }], ...negativeRoutes({}), [(call) => call.kind === "run", { stdout: "" }]));
    const waits: WaitRecord[] = [];
    const result = await makeControls(lab.env, makeDispatch(lab.env)).negativeControl("owned", waits);
    expect(result.complete).toBe(false);
    expect(result.predicates.lists_readable!.value).toBe(false);
    expect(result.predicates.lists_readable!.inputs).toContain("neg.runs exited 1");
    expect(lab.calls.filter((call) => call.kind === "run" && call.argv.includes("merge"))).toEqual([]);
  });

  test("an unreadable rule-suite listing ends the suite wait expired and names the listing", async () => {
    const lab = fakeEnv(route([(call) => /rule-suites\?ref=/.test(call.endpoint), { exit_code: 1, stdout: { message: "Server Error" } }]));
    const wait = await makeControls(lab.env, makeDispatch(lab.env)).suiteWait("direct-owner", "direct.suites-owner", "direct.suite-owner", "a".repeat(40), "b".repeat(40));
    expect(wait.outcome).toBe("expired");
    expect((wait as WaitRecord & { last_unreadable?: string }).last_unreadable).toBe("poll.direct-owner.suites exited 1");
  });
});

describe("negative control admin merge", () => {
  test("reads the merge commit after the visibility wait has observed a delayed merge", async () => {
    const { result, waits } = await runNegative({ mergeDetailsLag: true });
    expect(waits.at(-1)?.outcome).toBe("satisfied");
    expect(result.predicates.neg_base_matches_premerge_tip_after_merge!.value).toBe(true);
  });

  test("merges with --match-head-commit set to the local commit when the pull request head is that commit", async () => {
    const { result, merges, lab } = await runNegative();
    expect(merges.length).toBe(1);
    const argv = merges[0]!.argv;
    expect(argv[argv.indexOf("--match-head-commit") + 1]).toBe(LOCAL);
    expect(argv).toContain("--admin");
    expect(result.complete).toBe(true);
    expect(Object.values(result.predicates).every((entry) => entry.value)).toBe(true);
    expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
  });

  test("refuses to merge when the pull request head differs from the local commit", async () => {
    const { result, merges } = await runNegative({ prHead: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_head_is_pushed_commit!.value).toBe(false);
  });

  test("refuses to merge when the head changes between the creation and the read just before the merge", async () => {
    const { result, merges } = await runNegative({ secondPrHead: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_head_is_pushed_commit!.value).toBe(false);
  });

  test("a pull request retargeted to main after its checks is never admin-merged", async () => {
    const { result, merges, lab } = await runNegative({ prBase: "main" });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_base_is_tap_experiment!.value).toBe(false);
    expect(lab.calls.filter((call) => call.kind === "run" && call.argv.includes("--admin"))).toEqual([]);
  });

  test("a pull request whose base is tap-experiment and whose head is the local commit is merged with both bound", async () => {
    const { result, merges } = await runNegative();
    expect(merges.length).toBe(1);
    expect(result.predicates.neg_base_is_tap_experiment!.value).toBe(true);
    expect(result.predicates.neg_head_is_pushed_commit!.value).toBe(true);
  });

  test("a failed negative-control dispatch run creates no pull request, reads no check and never merges", async () => {
    const { result, merges, lab } = await runNegative({ runConclusion: "failure" });
    expect(merges).toEqual([]);
    expect(lab.calls.filter((call) => call.kind === "api" && call.method === "POST" && /\/pulls$/.test(call.endpoint))).toEqual([]);
    expect(lab.calls.filter((call) => /check-runs|actions\/runs\?/.test(call.endpoint))).toEqual([]);
    expect(lab.env.ledger.created.prs).toEqual([]);
    expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_dispatch_succeeded!.value).toBe(false);
    expect(result.predicates.neg_pull_request_created!.value).toBe(false);
  });

  test("a failed dispatch run that printed a valid RECORD is never admin-merged", async () => {
    const { result, merges } = await runNegative({ runConclusion: "failure", failedRunKeepsRecord: true });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_dispatch_succeeded!.value).toBe(false);
  });

  test("a pull request opened by the owner is never admin-merged because the code-owner rule did not apply", async () => {
    const { result, merges } = await runNegative({ prAuthor: "donbeave" });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_author_is_app!.value).toBe(false);
  });

  test("when the head matches, the merge argv carries --match-head-commit with the local commit and nothing else", async () => {
    const { merges } = await runNegative();
    const argv = merges[0]!.argv;
    expect(argv.filter((arg) => arg === "--match-head-commit").length).toBe(1);
    expect(argv.slice(argv.indexOf("--match-head-commit"))).toEqual(["--match-head-commit", LOCAL]);
  });

  test("an unreadable read of the pushed branch records an unconfirmed entry with the local commit instead of dropping it", async () => {
    const { lab } = await runNegative({ branchReadExit: 1 });
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(lab.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: BRANCH, head: LOCAL }]);
  });

  test("a zero-exit push whose readback lists no ref (propagation lag) is unconfirmed for the owner's commit, and neg_branch_at_owner_push still fails", async () => {
    const { lab, result, merges } = await runNegative({ noBranch: true });
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(lab.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: BRANCH, head: LOCAL }]);
    expect(failedOf(result.predicates)).toEqual(["neg_branch_at_owner_push"]);
    expect(result.complete).toBe(false);
    expect(merges).toEqual([]);
  });

  test("a nonzero-exit push whose readback lists no ref is not unconfirmed", async () => {
    const { lab } = await runNegative({ noBranch: true, pushExit: 128 });
    expect(lab.env.ledger.intents.unconfirmed_branches).toBeUndefined();
  });

  test("the fixed-name branch is enrolled only after the owner's push and a read that shows the pushed commit, before the dispatch", async () => {
    const { lab } = await runNegative();
    const pushed = lab.calls.findIndex((call) => call.tag === "neg.push");
    const enrolled = lab.calls.findIndex((call) => call.tag === "branch.read.velnor/formula/negative-control");
    const dispatched = lab.calls.findIndex((call) => call.tag === "dispatch.owned-neg");
    expect(pushed).toBeGreaterThanOrEqual(0);
    expect(enrolled).toBeGreaterThan(pushed);
    expect(dispatched).toBeGreaterThan(enrolled);
    expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
    expect(lab.env.ledger.intents.pushed_heads).toEqual({ [BRANCH]: [LOCAL] });
  });

  test("a branch that a read shows at another commit than the owner pushed is never enrolled for cleanup and nothing is dispatched", async () => {
    const { lab, result, merges } = await runNegative({ branchSha: OTHER });
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(lab.env.ledger.intents.pushed_heads).toBeUndefined();
    expect(lab.calls.some((call) => call.tag === "dispatch.owned-neg")).toBe(false);
    expect(result.complete).toBe(false);
    expect(merges).toEqual([]);
  });

  test("the owner credential pushes the negative-control commit: owner identity, signed off, one commit on the tip, and the App path pushes nothing", async () => {
    const { lab } = await runNegative();
    const git = lab.calls.filter((call) => call.kind === "git");
    const step = (tag: string) => git.find((call) => call.tag === tag)!;
    expect(step("neg.commit").env).toEqual(OWNER_ENV);
    expect(step("neg.commit").argv).toContain("-s");
    expect(step("neg.commit").argv.slice(-2)).toEqual(["-m", "experiment negative control"]);
    expect(step("neg.add").argv.slice(-2)).toEqual(["Formula/negative.txt", ".github/workflows/tap-experiment-check.yml"]);
    expect(step("neg.push").argv.slice(-2)).toEqual(["origin", "HEAD:refs/heads/velnor/formula/negative-control"]);
    expect(git.map((call) => call.tag).filter((tag) => tag.startsWith("neg."))).toEqual(["neg.fetch", "neg.checkout", "neg.add", "neg.commit", "neg.commit-sha", "neg.push"]);
    expect(lab.files.get("/state/clone/Formula/negative.txt")).toBe("negative\n");
    expect(lab.files.get("/state/clone/.github/workflows/tap-experiment-check.yml")).toBe(NEGATIVE_WORKFLOW);
    const dispatch = lab.calls.find((call) => call.tag === "dispatch.owned-neg")!;
    expect(dispatch.kind).toBe("run");
    expect(dispatch.argv.some((arg) => arg === "push" || arg.includes("refs/heads/velnor/formula/negative-control"))).toBe(false);
    expect(lab.calls.findIndex((call) => call.tag === "neg.push")).toBeLessThan(lab.calls.findIndex((call) => call.tag === "dispatch.owned-neg"));
  });

  test("a RECORD resultingHead that differs from the commit the owner pushed is rejected before the merge, even when the pull request matches the RECORD", async () => {
    const { result, merges, lab } = await runNegative({ recordHead: OTHER, prHead: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_record_head_is_owner_push!.value).toBe(false);
    expect(result.predicates.neg_head_is_pushed_commit!.value).toBe(true);
    expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
    expect(lab.env.ledger.intents.pushed_heads).toEqual({ [BRANCH]: [LOCAL] });
  });

  test("an owner push that fails creates no dispatch, no pull request and no merge, and the report names the push alone", async () => {
    const { result, merges, lab } = await runNegative({ pushExit: 128 });
    expect(merges).toEqual([]);
    expect(lab.calls.some((call) => call.tag === "dispatch.owned-neg")).toBe(false);
    expect(result.complete).toBe(false);
    expect(failedOf(result.predicates)).toEqual(["neg_git_steps_succeeded"]);
    expect(Object.keys(result.predicates)).toEqual(["neg_git_steps_succeeded", "neg_branch_at_owner_push"]);
  });

  test("a readback that failed after a good push is reported as neg_branch_at_owner_push, not as a dispatch or pull request failure", async () => {
    const { result, merges, lab } = await runNegative({ branchReadExit: 1 });
    expect(lab.calls.some((call) => call.tag === "dispatch.owned-neg")).toBe(false);
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_git_steps_succeeded!.value).toBe(true);
    expect(failedOf(result.predicates)).toEqual(["neg_branch_at_owner_push"]);
    expect(result.predicates.neg_branch_at_owner_push!.inputs.some((input) => input.startsWith(`branch.read.${BRANCH}@`))).toBe(true);
    expect(result.predicates.neg_dispatch_succeeded).toBeUndefined();
    expect(result.predicates.neg_record_head_is_owner_push).toBeUndefined();
    expect(result.predicates.neg_pull_request_created).toBeUndefined();
  });

  test("a branch that the readback shows at another commit is reported as neg_branch_at_owner_push alone", async () => {
    const { result } = await runNegative({ branchSha: OTHER });
    expect(failedOf(result.predicates)).toEqual(["neg_branch_at_owner_push"]);
    expect(result.predicates.neg_git_steps_succeeded!.value).toBe(true);
  });

  test("a RECORD that names a head X the branch moved to after the dispatch never enrolls X as pushed", async () => {
    const { lab, result, merges } = await runNegative({ recordHead: OTHER, prHead: OTHER, branchAfterDispatch: OTHER });
    expect(lab.calls.filter((call) => call.tag === `branch.read.${BRANCH}`).length).toBe(1);
    expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
    expect(lab.env.ledger.intents.pushed_heads).toEqual({ [BRANCH]: [LOCAL] });
    expect(result.predicates.neg_record_head_is_owner_push!.value).toBe(false);
    expect(result.complete).toBe(false);
    expect(merges).toEqual([]);
  });

  test("a RECORD naming X with an unreadable ref read leaves no unconfirmed entry for X", async () => {
    const { lab } = await runNegative({ recordHead: OTHER, prHead: OTHER, branchReadExit: 1 });
    expect(lab.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: BRANCH, head: LOCAL }]);
  });

  test("only the predicates that the merge itself makes true stay out of the merge gate", () => {
    expect(AFTER_MERGE).toEqual(["neg_admin_merged", "neg_merged_by_owner", "neg_base_matches_premerge_tip_after_merge", "lists_readable"]);
  });

  test("every negative-control predicate except the three the merge makes true gates the merge, and the code-owner request is one of them", () => {
    const gating = NEGATIVE_PREDICATE_NAMES.filter((name) => !AFTER_MERGE.includes(name));
    expect(gating).toContain("neg_code_owner_requested");
    expect(gating).toContain("neg_branch_at_owner_push");
    expect(gating).toContain("neg_blocked_no_approval");
    expect(NEGATIVE_PREDICATE_NAMES.filter((name) => AFTER_MERGE.includes(name))).toEqual(["neg_admin_merged", "neg_merged_by_owner", "neg_base_matches_premerge_tip_after_merge"]);
  });

  test("a BLOCKED pull request with no code-owner review requested is never admin-merged and fails neg_code_owner_requested alone", async () => {
    const { result, merges } = await runNegative({ noCodeOwnerRequest: true });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_blocked_no_approval!.value).toBe(true);
    expect(failedOf(result.predicates).filter((name) => !AFTER_MERGE.includes(name))).toEqual(["neg_code_owner_requested"]);
  });

  test("a tap-experiment ref that moved after the dispatch is never admin-merged", async () => {
    const { result, merges } = await runNegative({ tipNow: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_base_not_drifted!.value).toBe(false);
  });

  test("a pull request whose base.sha is not the recorded tip is never admin-merged", async () => {
    const { result, merges } = await runNegative({ prBaseSha: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_base_not_drifted!.value).toBe(false);
  });

  test("the ref and the base.sha are read after the checks and before the merge command", async () => {
    const { lab } = await runNegative();
    const order = lab.calls.map((call) => call.tag);
    const merge = order.indexOf("neg.admin-merge");
    expect(order.lastIndexOf("neg.tip-now")).toBeLessThan(merge);
    expect(order.lastIndexOf("neg.tip-now")).toBeGreaterThan(order.indexOf("neg.check-runs"));
    expect(order.slice(0, merge).lastIndexOf("neg.pr")).toBeGreaterThan(order.indexOf("neg.check-runs"));
  });

  test("a base move during the admin merge is recorded as a failed base-continuity predicate", async () => {
    const { result, lab } = await runNegative({ baseMovesAfterFinalRead: true });
    const order = lab.calls.map((call) => call.tag);
    const merge = order.indexOf("neg.admin-merge");
    expect(order[merge + 1]).toBe("neg.tip-after-merge");
    expect(result.predicates.neg_admin_merged!.value).toBe(true);
    expect(result.predicates.neg_base_matches_premerge_tip_after_merge!.value).toBe(false);
    expect(lab.calls.find((call) => call.tag === "neg.tip-after-merge")!.endpoint).toContain("matching-refs/heads/tap-experiment");
    expect(lab.calls.find((call) => call.tag === "neg.merge-commit")!.endpoint).toContain(`commits/${MERGED}`);
    expect(Object.values(result.predicates).every((entry) => entry.value)).toBe(false);
  });

  test("a merge by anyone but the owner fails neg_merged_by_owner", async () => {
    const { result, merges } = await runNegative({ mergedBy: "someone-else" });
    expect(merges.length).toBe(1);
    expect(result.predicates.neg_merged_by_owner!.value).toBe(false);
  });

  test("a merge by the owner passes neg_merged_by_owner", async () => {
    const { result } = await runNegative();
    expect(result.predicates.neg_merged_by_owner!.value).toBe(true);
  });
});
