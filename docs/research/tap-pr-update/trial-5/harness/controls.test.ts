import { afterEach, describe, expect, test } from "bun:test";
import * as nodeFs from "node:fs";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { makeControls } from "./controls.ts";
import { makeDispatch } from "./dispatch.ts";
import type { Env } from "./env.ts";
import { endpointIs, fakeEnv, route } from "./fake-env.ts";
import { LOCAL, MERGED, OTHER, negativeRoutes } from "./negative-lab.ts";
import type { NegativeScenario as Scenario } from "./negative-lab.ts";
import { failedNames } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { NEG_BRANCH as BRANCH } from "./lib.ts";
import type { CommandRecord, GitStep, WaitRecord } from "./lib.ts";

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

  test("the fixed-name branch is enrolled with the owner's commit as its pushed head", async () => {
    const { lab } = await runNegative();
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

  describe("the owner push against a real local git repository", () => {
    const OWNER = { name: "Alexey Zhokhov", email: "alexey@zhokhov.com" };
    const EXPECTED_WORKFLOW = [
      "name: Tap experiment check",
      "on:",
      "  pull_request:",
      "    branches:",
      "      - tap-experiment",
      "permissions: {}",
      "jobs:",
      "  formula-checks:",
      "    name: Formula checks",
      "    runs-on: ubuntu-26.04",
      "    timeout-minutes: 10",
      "    permissions:",
      "      contents: read",
      "    steps:",
      "      - name: Negative control verifier ran",
      "        run: printf '%s\\n' negative-control-verifier-ran",
      "",
    ].join("\n");
    const roots: string[] = [];
    afterEach(() => {
      for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
    });

    function hermetic(root: string, extra: Record<string, string> = {}): Record<string, string> {
      return { PATH: process.env.PATH ?? "", HOME: root, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1", ...extra };
    }

    function gitOut(root: string, cwd: string, args: string[], extra: Record<string, string> = {}): string {
      const result = Bun.spawnSync(["git", ...args], { cwd, env: hermetic(root, extra) });
      if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr.toString()}`);
      return result.stdout.toString();
    }

    function seed() {
      const root = mkdtempSync(join(tmpdir(), "neg-control-"));
      roots.push(root);
      const seedEnv = { GIT_AUTHOR_NAME: "Seed", GIT_AUTHOR_EMAIL: "seed@example.com", GIT_COMMITTER_NAME: "Seed", GIT_COMMITTER_EMAIL: "seed@example.com" };
      const remote = join(root, "remote.git");
      const work = join(root, "work");
      const state = join(root, "state");
      mkdirSync(state, { recursive: true });
      gitOut(root, root, ["init", "--quiet", "--bare", "-b", "tap-experiment", remote]);
      gitOut(root, root, ["init", "--quiet", "-b", "tap-experiment", work]);
      mkdirSync(join(work, ".github", "workflows"), { recursive: true });
      mkdirSync(join(work, "Formula"), { recursive: true });
      writeFileSync(join(work, ".github", "workflows", "tap-experiment-check.yml"), "name: old check\n");
      writeFileSync(join(work, "Formula", "existing.txt"), "existing\n");
      gitOut(root, work, ["add", "."]);
      gitOut(root, work, ["commit", "--quiet", "-m", "first"], seedEnv);
      gitOut(root, work, ["push", "--quiet", remote, "tap-experiment"]);
      gitOut(root, root, ["clone", "--quiet", "--no-tags", "--branch", "tap-experiment", "--single-branch", remote, join(state, "clone")]);
      writeFileSync(join(work, "Formula", "existing.txt"), "existing, then moved on\n");
      gitOut(root, work, ["commit", "--quiet", "-am", "tip"], seedEnv);
      gitOut(root, work, ["push", "--quiet", remote, "tap-experiment"]);
      const tip = gitOut(root, work, ["rev-parse", "HEAD"]).trim();
      return { root, remote, state, tip };
    }

    async function prepare() {
      const { root, remote, state, tip } = seed();
      const refSha = (ref: string): string => {
        const result = Bun.spawnSync(["git", "rev-parse", "--verify", "--quiet", ref], { cwd: remote, env: hermetic(root) });
        return result.exitCode === 0 ? result.stdout.toString().trim() : "";
      };
      const lab = fakeEnv(
        route(
          [endpointIs(/matching-refs\/heads\/tap-experiment$/), () => ({ stdout: [{ ref: "refs/heads/tap-experiment", object: { sha: refSha("refs/heads/tap-experiment") } }] })],
          [endpointIs(/matching-refs\/heads\/velnor\/formula\/negative-control$/), () => ({ stdout: refSha(`refs/heads/${BRANCH}`) === "" ? [] : [{ ref: `refs/heads/${BRANCH}`, object: { sha: refSha(`refs/heads/${BRANCH}`) } }] })],
        ),
      );
      const git = async (step: GitStep): Promise<CommandRecord> => {
        const at = new Date().toISOString();
        const result = Bun.spawnSync(step.argv, { env: hermetic(root, step.env ?? {}) });
        const entry: CommandRecord = { tag: step.tag, at, finished_at: new Date().toISOString(), argv: step.argv, exit_code: result.exitCode, stdout: result.stdout.toString(), stderr: result.stderr.toString() };
        lab.env.appendRecord("owned", entry);
        return entry;
      };
      const env: Env = { ...lab.env, git, fs: { ...nodeFs, mkdirSync: (path, options) => void nodeFs.mkdirSync(path, options) }, paths: { state, raw: join(root, "raw") } };
      const result = await makeControls(env, makeDispatch(env)).negativeControl("owned", []);
      const inspect = (args: string[]): string => gitOut(root, remote, args);
      return { result, lab, tip, inspect, head: refSha(`refs/heads/${BRANCH}`) };
    }

    test("the pushed commit is one owner-signed commit on the experiment tip that adds the formula and replaces the check workflow", async () => {
      const { result, lab, tip, inspect, head } = await prepare();
      expect(head).toMatch(/^[0-9a-f]{40}$/);
      expect(inspect(["rev-list", "--parents", "-n", "1", head]).trim().split(" ")).toEqual([head, tip]);
      expect(inspect(["log", "-1", "--format=%an <%ae>", head]).trim()).toBe(`${OWNER.name} <${OWNER.email}>`);
      expect(inspect(["log", "-1", "--format=%cn <%ce>", head]).trim()).toBe(`${OWNER.name} <${OWNER.email}>`);
      expect(inspect(["log", "-1", "--format=%s", head]).trim()).toBe("experiment negative control");
      const trailers = inspect(["log", "-1", "--format=%B", head]).split("\n").filter((line) => line.startsWith("Signed-off-by:"));
      expect(trailers).toEqual([`Signed-off-by: ${OWNER.name} <${OWNER.email}>`]);
      expect(inspect(["diff-tree", "--no-commit-id", "--name-status", "-r", head]).trim().split("\n").sort()).toEqual([
        "A\tFormula/negative.txt",
        "M\t.github/workflows/tap-experiment-check.yml",
      ]);
      expect(inspect(["show", `${head}:.github/workflows/tap-experiment-check.yml`])).toBe(EXPECTED_WORKFLOW);
      expect(inspect(["show", `${head}:Formula/negative.txt`])).toBe("negative\n");
      expect(result.predicates.neg_git_steps_succeeded!.value).toBe(true);
      expect(result.predicates.neg_branch_at_owner_push!.value).toBe(true);
      expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
      expect(lab.env.ledger.intents.pushed_heads).toEqual({ [BRANCH]: [head] });
    });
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

  describe("each pre-merge negative-control predicate that fails stops the administrator merge and is named in the report", () => {
    const cases: Array<[string, Scenario, string]> = [
      ["the owner push failed", { pushExit: 128 }, "neg_git_steps_succeeded"],
      ["the branch is not at the owner push", { branchSha: OTHER }, "neg_branch_at_owner_push"],
      ["the RECORD head is not the owner push", { recordHead: OTHER, prHead: OTHER }, "neg_record_head_is_owner_push"],
      ["the dispatch run failed", { runConclusion: "failure" }, "neg_dispatch_succeeded"],
      ["the pull request is not BLOCKED", { mergeState: "CLEAN" }, "neg_blocked_no_approval"],
      ["an approved review is present", { approvedReview: true }, "neg_blocked_no_approval"],
      ["no code-owner review was requested", { noCodeOwnerRequest: true }, "neg_code_owner_requested"],
      ["the pull request was not opened by the App", { prAuthor: "someone-else" }, "neg_author_is_app"],
      ["the pull request base is not the experiment branch", { prBase: "main" }, "neg_base_is_tap_experiment"],
      ["the head moved after the first read", { secondPrHead: OTHER }, "neg_head_is_pushed_commit"],
      ["the base ref drifted", { tipNow: OTHER }, "neg_base_not_drifted"],
      ["the pull request base.sha drifted", { prBaseSha: OTHER }, "neg_base_not_drifted"],
    ];
    for (const [label, scenario, name] of cases) {
      test(`${label}: no merge, and ${name} is reported failed`, async () => {
        const { result, merges } = await runNegative(scenario);
        expect(merges).toEqual([]);
        expect(result.complete).toBe(false);
        expect(failedOf(result.predicates)).toContain(name);
      });
    }
  });

  test("a BLOCKED pull request with no code-owner review requested is never admin-merged and fails neg_code_owner_requested alone", async () => {
    const { result, merges } = await runNegative({ noCodeOwnerRequest: true });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_blocked_no_approval!.value).toBe(true);
    expect(failedOf(result.predicates)).toContain("neg_code_owner_requested");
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
