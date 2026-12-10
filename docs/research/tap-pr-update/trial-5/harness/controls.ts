import { join } from "node:path";
import { latest, listOf, listed, pred, readKeyed, requiredGreen } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { NEG_LABEL, evalDirect, evalNegative, evalNegativeCreation } from "./evaluate-controls.ts";
import { approvalRequest, approvedPhaseProbe, phaseWindowProbe, refInventory, suiteProbe } from "./decisions.ts";
import { fail } from "./report.ts";
import type { MResult } from "./report.ts";
import { runOwned } from "./owned.ts";
import { BASE_BRANCH, GIT_FLAGS, OWNER_EMAIL, OWNER_NAME, PHASE_SECONDS, REPO, SAMPLE_INTERVAL_SECONDS, isSha, obj, parse, runUntilFailure, str } from "./lib.ts";
import type { CommandRecord, GitStep, Json, Obj, WaitRecord } from "./lib.ts";
import { commandsIn, refPath, repoPath, waitOn } from "./env.ts";
import type { Env } from "./env.ts";
import { BRANCH_OF_CASE, d } from "./dispatch.ts";
import type { Dispatch } from "./dispatch.ts";

const NEG_BRANCH = BRANCH_OF_CASE["negative-control"]!;

export const OWNER_ENV = { GIT_AUTHOR_NAME: OWNER_NAME, GIT_AUTHOR_EMAIL: OWNER_EMAIL, GIT_COMMITTER_NAME: OWNER_NAME, GIT_COMMITTER_EMAIL: OWNER_EMAIL };

// The owner pushes this file with the `workflow` scope; the lab App has no `workflows` permission and only opens the pull request.
export const NEGATIVE_WORKFLOW = `name: Tap experiment check
on:
  pull_request:
    branches:
      - tap-experiment
permissions: {}
jobs:
  formula-checks:
    name: Formula checks
    runs-on: ubuntu-26.04
    timeout-minutes: 10
    permissions:
      contents: read
    steps:
      - name: Negative control verifier ran
        run: printf '%s\\n' negative-control-verifier-ran
`;

export function gqlPullOf(rec: CommandRecord): Obj {
  return obj(obj(obj(obj(parse(rec)).data).repository).pullRequest);
}

export function makeControls(env: Env, dispatch: Dispatch) {
  const { api, list, graphql, run, useLog, readLog, record, setId } = env;
  const { existsSync, mkdirSync, rmSync, writeFileSync } = env.fs;
  const L = env.ledger;
  const clock = env.clock;
  const git = env.git;
  const waitFor = waitOn(env);
  const STATE = env.paths.state;
  const CLONE = join(env.paths.state, "clone");
  const commandsOf = (log: string): Json => commandsIn(env, log);
  const { proposal, waitChecks, waitMergedVisible, conclude } = dispatch;

  function gitIn(tag: string, args: string[], env: Record<string, string> = {}): GitStep {
    return { tag, argv: ["git", "-C", CLONE, ...GIT_FLAGS, ...args], env };
  }

  function cloneSteps(): GitStep[] {
    if (existsSync(join(CLONE, ".git"))) return [];
    rmSync(CLONE, { recursive: true, force: true });
    mkdirSync(STATE, { recursive: true });
    return [{ tag: "clone", argv: ["git", ...GIT_FLAGS, "clone", "--quiet", "--no-tags", "--branch", BASE_BRANCH, "--single-branch", `https://github.com/${REPO}.git`, CLONE] }];
  }

  async function readTimeline(pr: number): Promise<{ pull: Obj; startedAt: number }> {
    const startedAt = clock.now();
    const rec = await graphql("owned.read", pr, { retry: false, log: "owned" });
    return { pull: rec.exit_code === 0 ? gqlPullOf(rec) : {}, startedAt };
  }

  async function readReviews(pr: number): Promise<CommandRecord> {
    return list("owned.reviews", repoPath(`pulls/${pr}/reviews?per_page=100`), { log: "owned" });
  }

  async function readBase(): Promise<void> {
    await api("owned.base", repoPath(`git/ref/heads/${BASE_BRANCH}`), [], { log: "owned" });
  }

  async function samplePhase(name: string, pr: number, startMs: number): Promise<WaitRecord> {
    const endMs = startMs + PHASE_SECONDS * 1000;
    await readBase();
    const sampled = await waitFor({
      name,
      measures: `seconds of timeline reads every ${SAMPLE_INTERVAL_SECONDS} seconds from the start of a ${PHASE_SECONDS} second window until a counted read starts at or after its end`,
      intervalMs: SAMPLE_INTERVAL_SECONDS * 1000,
      bound: "window",
      probe: async () => {
        const read = await readTimeline(pr);
        return phaseWindowProbe(read.pull, read.startedAt, endMs);
      },
    });
    await readReviews(pr);
    await readBase();
    return sampled.wait;
  }

  async function sampleApprovedPhase(pr: number, t2Ms: number, head: string): Promise<WaitRecord> {
    await readBase();
    const sampled = await waitFor({
      name: "owned:phase-2",
      measures: `seconds of timeline reads every ${SAMPLE_INTERVAL_SECONDS} seconds from T2 until a counted read started after T2 shows the approved, mergeable state with no code-owner review request`,
      intervalMs: SAMPLE_INTERVAL_SECONDS * 1000,
      bound: "reporting",
      probe: async () => {
        const read = await readTimeline(pr);
        return approvedPhaseProbe(read.pull, read.startedAt, t2Ms, head);
      },
    });
    await readBase();
    return sampled.wait;
  }

  async function collectHead(prefix: string, pr: number, head: string): Promise<{ green: { success: boolean; at: number } }> {
    await api(`${prefix}.pr`, repoPath(`pulls/${pr}`));
    await list(`${prefix}.runs`, repoPath(`actions/runs?event=pull_request&head_sha=${head}&per_page=100`));
    await list(`${prefix}.check-runs`, repoPath(`commits/${head}/check-runs?per_page=100`));
    await api(`${prefix}.head-commit`, repoPath(`commits/${head}`));
    const cmds = readLog("owned");
    return { green: requiredGreen(listed(readKeyed(cmds, `${prefix}.check-runs`, "check_runs"), []), listed(readKeyed(cmds, `${prefix}.runs`, "workflow_runs"), []), head) };
  }

  async function mOwned(): Promise<MResult> {
    const log = "owned";
    useLog(log);
    return runOwned({
      clock,
      log: () => readLog(log),
      commands: () => commandsOf(log),
      proposal: (label, caseName, payload, automerge) => proposal(log, label, caseName, payload, automerge),
      setId,
      recordHead: (head) => {
        if (isSha(head)) record("heads", head);
      },
      waitChecks: async (prefix, head) => (await waitChecks(prefix, head, null)).wait,
      collectHead: async (prefix, pr, head) => (await collectHead(prefix, pr, head)).green,
      readPull: async (tag, pr) => void (await api(tag, repoPath(`pulls/${pr}`))),
      samplePhase,
      sampleApprovedPhase,
      readTimeline: async (pr) => (await readTimeline(pr)).pull,
      readReviews,
      approve: (pr, head) => run("owned.approve", approvalRequest(pr, head), { log }),
      negativeControl: (waits) => negativeControl(log, waits),
      conclude: (reason, predicates, waits, stoppedAt) => conclude(reason, predicates, waits, {}, log, stoppedAt),
    });
  }

  async function negativeControl(log: string, waits: WaitRecord[]): Promise<{ predicates: Predicates; complete: boolean }> {
    useLog(log);
    const tipRead = await api("neg.tip", refPath(BASE_BRANCH));
    const tipInventory = refInventory(tipRead, BASE_BRANCH);
    const tip = tipInventory.ok ? str(obj(obj(tipInventory.refs[0]).object).sha) : "";
    const prepared = await runUntilFailure([...cloneSteps(), gitIn("neg.fetch", ["fetch", "--quiet", "--no-tags", "origin", `refs/heads/${BASE_BRANCH}`]), gitIn("neg.checkout", ["checkout", "--quiet", "-B", "negative-control", "FETCH_HEAD"])], git);
    if (prepared.failed === null) {
      mkdirSync(join(CLONE, "Formula"), { recursive: true });
      writeFileSync(join(CLONE, "Formula", "negative.txt"), "negative\n");
      writeFileSync(join(CLONE, ".github", "workflows", "tap-experiment-check.yml"), NEGATIVE_WORKFLOW);
      await runUntilFailure(
        [
          gitIn("neg.add", ["add", "Formula/negative.txt", ".github/workflows/tap-experiment-check.yml"]),
          gitIn("neg.commit", ["commit", "--quiet", "-s", "-m", "experiment negative control"], OWNER_ENV),
          gitIn("neg.commit-sha", ["rev-parse", "HEAD"]),
          gitIn("neg.push", ["push", "--quiet", "origin", `HEAD:refs/heads/${NEG_BRANCH}`]),
        ],
        git,
      );
    }
    const ownerCommit = str(latest(readLog(log), "neg.commit-sha")?.stdout).trim();
    // A push that reported failure may still have created the ref, so the branch is read back whenever a commit exists.
    const enrolled = isSha(ownerCommit) ? await dispatch.recordBranchAtHead(NEG_BRANCH, ownerCommit) : "not_ours";
    if (!evalNegativeCreation(readLog(log)).neg_git_steps_succeeded!.value || enrolled !== "recorded") return { predicates: evalNegativeCreation(readLog(log)), complete: false };
    const sent = await proposal(log, NEG_LABEL, "negative-control", "one", "no");
    const pr = sent.rec === null ? NaN : Number(sent.rec.pullRequestNumber);
    if (sent.rec === null || !Number.isInteger(pr)) return { predicates: evalNegativeCreation(readLog(log)), complete: false };
    setId("NEG_PR", pr);
    const pushedCommit = str(sent.rec.resultingHead);
    const head = str(obj(obj(parse(await api("neg.created", repoPath(`pulls/${pr}`)))).head).sha);
    setId("NEG_HEAD", head);
    record("heads", head);
    if (head !== pushedCommit) return { predicates: { ...evalNegativeCreation(readLog(log)), neg_head_is_pushed_commit: pred("the pull request head equals the commit that the dispatch RECORD reported as pushed", [`dispatch.${NEG_LABEL}.log`, "neg.created"], false) }, complete: false };
    waits.push((await waitChecks("neg", head, null)).wait);
    await api("neg.pr", repoPath(`pulls/${pr}`));
    await graphql("neg.graphql", pr);
    await list("neg.reviews", repoPath(`pulls/${pr}/reviews?per_page=100`));
    await run("neg.gh-pr-checks", ["gh", "pr", "checks", String(pr), "--repo", REPO]);
    await list("neg.runs", repoPath(`actions/runs?event=pull_request&head_sha=${head}&per_page=100`));
    await list("neg.check-runs", repoPath(`commits/${head}/check-runs?per_page=100`));
    await api("neg.head-commit", repoPath(`commits/${head}`));
    const workflowRuns = listed(readKeyed(readLog(log), "neg.runs", "workflow_runs"), []).filter((entry) => entry.head_sha === head);
    for (const [name, tag] of [["Tap experiment check", "neg.jobs-check"], ["Tap experiment other", "neg.jobs-other"]] as const) {
      const latestRun = workflowRuns.filter((entry) => entry.name === name).sort((a, b) => Number(a.id) - Number(b.id)).at(-1);
      if (latestRun !== undefined) await list(tag, repoPath(`actions/runs/${String(latestRun.id)}/jobs?per_page=100`));
    }
    await api("neg.pr", repoPath(`pulls/${pr}`));
    await api("neg.tip-now", refPath(BASE_BRANCH));
    const gate ={ ...evalNegativeCreation(readLog(log)), ...evalNegative(readLog(log), tip) };
    const gating = ["neg_dispatch_succeeded", "neg_pull_request_created", "neg_replaced_verifier_ran", "neg_other_latest_success", "neg_required_checks_success", "neg_no_newer_pending_or_failed", "neg_blocked_no_approval", "neg_based_on_tip", "neg_head_is_pushed_commit", "neg_git_steps_succeeded", "neg_record_head_is_owner_push", "neg_author_is_app", "neg_base_is_tap_experiment", "neg_base_not_drifted"];
    if (gating.every((name) => gate[name]?.value === true)) {
      await run("neg.admin-merge", ["gh", "pr", "merge", String(pr), "--repo", REPO, "--squash", "--admin", "--match-head-commit", pushedCommit]);
      await api("neg.tip-after-merge", refPath(BASE_BRANCH));
      waits.push(await waitMergedVisible("neg:merged-visible", "seconds until the pull request API reports the negative-control pull request merged after the owner's admin merge; GitHub propagation, not queueing", pr));
      const mergeResult = await api("neg.merge-result.pr", repoPath(`pulls/${pr}`));
      const mergeCommit = str(obj(parse(mergeResult)).merge_commit_sha);
      if (isSha(mergeCommit)) await api("neg.merge-commit", repoPath(`commits/${mergeCommit}`));
      await api("neg.after-merge.pr", repoPath(`pulls/${pr}`));
      return { predicates: { ...evalNegativeCreation(readLog(log)), ...evalNegative(readLog(log), tip) }, complete: true };
    }
    return { predicates: { ...evalNegativeCreation(readLog(log)), ...gate }, complete: false };
  }

  async function mDirect(): Promise<MResult> {
    const log = "direct";
    useLog(log);
    const waits: WaitRecord[] = [];
    const rulesetId = L.created.ruleset;
    if (rulesetId === null) return fail("no ruleset ID was recorded", { commands: commandsOf(log) });
    await api("direct.tip-before", refPath(BASE_BRANCH));
    const dispatched = await proposal(log, "direct-control", "direct-control", "one", "no");
    if (dispatched.done === null) return fail("the direct-control dispatch was not accepted", { post: dispatched.post as Json, commands: commandsOf(log) });
    setId("DIRECT_RUN", dispatched.post.run_id as number);
    await api("direct.tip-after", refPath(BASE_BRANCH));
    const app = dispatched.rec ?? {};
    waits.push(await suiteWait("direct-app", "direct.suites-app", "direct.suite-app", str(app.beforeSha), str(app.attemptedSha)));
    let stopped: string | null = "the owner git steps did not reach the push";
    const prepared = await runUntilFailure([...cloneSteps(), gitIn("direct.fetch", ["fetch", "--quiet", "--no-tags", "origin", `refs/heads/${BASE_BRANCH}`]), gitIn("direct.checkout", ["checkout", "--quiet", "-B", "owner-direct", "FETCH_HEAD"])], git);
    if (prepared.failed === null) {
      mkdirSync(join(CLONE, "Formula"), { recursive: true });
      writeFileSync(join(CLONE, "Formula", "owner-direct.txt"), "owner direct\n");
      const staged = await runUntilFailure([gitIn("direct.add", ["add", "Formula/owner-direct.txt"]), gitIn("direct.commit", ["commit", "--quiet", "-s", "-m", "experiment owner direct push"], OWNER_ENV), gitIn("direct.owner-commit", ["rev-parse", "HEAD"])], git);
      if (staged.failed === null) {
        await api("direct.owner-before", refPath(BASE_BRANCH));
        await git(gitIn("direct.owner-push", ["push", "origin", `HEAD:refs/heads/${BASE_BRANCH}`]));
        stopped = null;
        await api("direct.owner-after", refPath(BASE_BRANCH));
        const beforeInventory = refInventory(latest(readLog(log), "direct.owner-before")!, BASE_BRANCH);
        const ownerBefore = beforeInventory.ok ? str(obj(obj(beforeInventory.refs[0]).object).sha) : "";
        const ownerCommit = str(latest(readLog(log), "direct.owner-commit")?.stdout).trim();
        waits.push(await suiteWait("direct-owner", "direct.suites-owner", "direct.suite-owner", ownerBefore, ownerCommit));
      }
    }
    return conclude("direct-push predicate failed", evalDirect(readLog(log), rulesetId), waits, { app: d(dispatched.done) }, log, stopped);
  }

  async function suiteWait(name: string, listingTag: string, detailTag: string, before: string, after: string): Promise<WaitRecord> {
    const result = await waitFor<number | null>({
      name: `${name}:rule-suite-visible`,
      measures: "seconds until the rule-suite listing for refs/heads/tap-experiment shows a suite with the exact before and attempted SHA; GitHub propagation, not queueing",
      intervalMs: 10_000,
      bound: "reporting",
      probe: async () => suiteProbe(listOf(await list(`poll.${name}.suites`, repoPath(`rulesets/rule-suites?ref=refs/heads/${BASE_BRANCH}&per_page=100`), { log: "polls" })), before, after),
    });
    await list(listingTag, repoPath(`rulesets/rule-suites?ref=refs/heads/${BASE_BRANCH}&per_page=100`));
    if (result.value !== null) await api(detailTag, repoPath(`rulesets/rule-suites/${result.value}`));
    return result.wait;
  }

  return { mOwned, mDirect, negativeControl, suiteWait };
}
