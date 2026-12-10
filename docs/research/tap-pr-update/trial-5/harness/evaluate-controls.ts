import { APP_LOGIN, J, bothWorkflows, checkRun, gqlPull, latest, listed, listsReadable, parseRecord, pred, readKeyed, readList, recordOf, requiredCompleted, requiredGreen, runsFor, src, time, workflowsGreen } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { codeOwnerRequested } from "./evaluate-owned.ts";
import { BOT_EMAIL, BOT_LOGIN, NEG_BRANCH, OWNER_LOGIN, arr, isSha, now, obj, str } from "./lib.ts";
import type { CommandRecord, Obj } from "./lib.ts";

const TIP_REF = "refs/heads/tap-experiment";

function refSha(cmds: CommandRecord[], tag: string, ref: string, unreadable: string[]): string {
  const found = listed(readList(cmds, tag), unreadable).filter((entry) => entry.ref === ref);
  return found.length === 1 ? str(obj(found[0]!.object).sha) : "";
}

function onlyBot(commits: Obj[]): boolean {
  return (
    commits.length > 0 &&
    commits.every((entry) => {
      const inner = obj(entry.commit);
      return obj(inner.author).email === BOT_EMAIL && obj(inner.committer).email === BOT_EMAIL;
    })
  );
}

function parentOf(commit: Obj): string {
  return arr(commit.parents).length === 1 ? str(obj(arr(commit.parents)[0]).sha) : "";
}

export function evalStrict(cmds: CommandRecord[]): Predicates {
  const at = now();
  const unreadable: string[] = [];
  const tipA = refSha(cmds, "strict.tip-a", TIP_REF, unreadable);
  const tipB = refSha(cmds, "strict.tip-b", TIP_REF, unreadable);
  const tipAfterA = refSha(cmds, "strict.tip-after-a", TIP_REF, unreadable);
  const openA = recordOf(cmds, "strict-a-open") ?? {};
  const openB = recordOf(cmds, "strict-b-open") ?? {};
  const mergeA = recordOf(cmds, "strict-a-merge") ?? {};
  const mergeB = recordOf(cmds, "strict-b-merge") ?? {};
  const openCommitA = obj(J(cmds, "strict-a.open-commit"));
  const openCommitB = obj(J(cmds, "strict-b.open-commit"));
  const mergeDispatchAt = Date.parse(latest(cmds, "dispatch.strict-a-merge")?.at ?? "");
  const cleanReadAt = (tag: string): number => Date.parse(latest(cmds, tag)?.at ?? "");
  const cleanA = gqlPull(J(cmds, "strict-a.clean"));
  const cleanB = gqlPull(J(cmds, "strict-b.clean"));
  const finalA = obj(J(cmds, "strict-a.pr"));
  const finalB = obj(J(cmds, "strict-b.pr"));
  const gqlA = gqlPull(J(cmds, "strict-a.graphql"));
  const gqlB = gqlPull(J(cmds, "strict-b.graphql"));
  const squashA = obj(J(cmds, "strict-a.squash-commit"));
  const squashB = obj(J(cmds, "strict-b.squash-commit"));
  const oldBHead = str(obj(obj(J(cmds, "strict-b.clean-rest")).head).sha);
  const newBHead = str(obj(finalB.head).sha);
  const newHeadCommit = obj(J(cmds, "strict-b.new-head-commit"));
  const aFile = latest(cmds, "strict-b.a-file-in-parent");
  const checks = listed(readKeyed(cmds, "strict-b.check-runs", "check_runs"), unreadable);
  const required = requiredCompleted(checks);
  const runs = runsFor(cmds, "strict-b.runs", newBHead, unreadable);
  const other = checkRun(checks, "Other required", 15368);
  const requestAt = time(obj(gqlB.autoMergeRequest).enabledAt);
  const timeline = arr(obj(gqlB.timelineItems).nodes).map(obj);
  const squashEnabledAt = timeline.filter((event) => event.__typename === "AutoSquashEnabledEvent").map((event) => time(event.createdAt));
  const enabledAt = Number.isFinite(requestAt) ? requestAt : squashEnabledAt.length > 0 ? Math.min(...squashEnabledAt) : Number.NaN;
  const reviewsA = readList(cmds, "strict-a.reviews");
  const reviewsB = readList(cmds, "strict-b.reviews");
  const commitsA = readList(cmds, "strict-a.commits");
  const commitsB = readList(cmds, "strict-b.commits");
  for (const read of [reviewsA, reviewsB, commitsA, commitsB]) if (!read.ok) unreadable.push(read.reason);
  const aMerge = str(finalA.merge_commit_sha);
  const out: Predicates = {};
  out.same_base = pred("the tap-experiment tip read before the strict-a dispatch equals the tip read before the strict-b dispatch, and the opening commit of each proposal is the opening RECORD head with that tip as its only parent", src(cmds, "strict.tip-a", "strict.tip-b", "dispatch.strict-a-open.log", "dispatch.strict-b-open.log", "strict-a.open-commit", "strict-b.open-commit"), isSha(tipA) && tipA === tipB && isSha(openA.resultingHead) && openCommitA.sha === openA.resultingHead && parentOf(openCommitA) === tipA && isSha(openB.resultingHead) && openCommitB.sha === openB.resultingHead && parentOf(openCommitB) === tipA, at);
  out.opened_without_request = pred("both opening dispatches (automerge=no) recorded path none and a distinct pull request each", src(cmds, "dispatch.strict-a-open.log", "dispatch.strict-b-open.log"), openA.path === "none" && openB.path === "none" && typeof openA.pullRequestNumber === "number" && typeof openB.pullRequestNumber === "number" && openA.pullRequestNumber !== openB.pullRequestNumber, at);
  out.both_clean = pred("a read of each pull request on its opening head recorded mergeStateStatus CLEAN with no auto-merge request before the strict-a merge dispatch started", src(cmds, "strict-a.clean", "strict-b.clean", "dispatch.strict-a-merge"), cleanA.mergeStateStatus === "CLEAN" && cleanB.mergeStateStatus === "CLEAN" && cleanA.autoMergeRequest === null && cleanB.autoMergeRequest === null && cleanA.headRefOid === openA.resultingHead && cleanB.headRefOid === openB.resultingHead && cleanReadAt("strict-a.clean") < mergeDispatchAt && cleanReadAt("strict-b.clean") < mergeDispatchAt, at);
  out.a_merged_directly = pred("strict-a with automerge=yes recorded path merged_directly, is merged by the bot, and its merge commit has one parent equal to the shared base tip", src(cmds, "dispatch.strict-a-merge.log", "strict-a.pr", "strict-a.squash-commit", "strict-a.graphql"), mergeA.path === "merged_directly" && finalA.merged === true && isSha(aMerge) && squashA.sha === aMerge && parentOf(squashA) === tipA && obj(gqlA.mergedBy).login === APP_LOGIN, at);
  out.b_stale_after_a = pred("after strict-a merged the tap-experiment tip equals the strict-a merge commit and differs from strict-b's old base", src(cmds, "strict.tip-after-a", "strict-a.pr"), isSha(tipAfterA) && tipAfterA === aMerge && tipAfterA !== tipA, at);
  out.b_rebuilt_with_lease = pred("strict-b with automerge=yes pushed with a lease equal to its old head, produced a new head, and enabled auto-merge on it with the exact expected head", src(cmds, "dispatch.strict-b-merge.log", "strict-b.clean-rest", "strict-b.pr"), isSha(oldBHead) && mergeB.leaseSha === oldBHead && isSha(mergeB.resultingHead) && mergeB.resultingHead !== oldBHead && mergeB.resultingHead === newBHead && mergeB.path === "enabled" && mergeB.expectedHeadOid === newBHead && arr(mergeB.events).map(obj).some((event) => event.type === "push" && event.exitCode === 0), at);
  out.b_parent_is_a_merge = pred("the rebuilt strict-b head has one parent and it is the strict-a merge commit", src(cmds, "strict-b.new-head-commit", "strict-a.pr"), newHeadCommit.sha === newBHead && isSha(aMerge) && parentOf(newHeadCommit) === aMerge, at);
  out.a_file_in_parent = pred("Formula/strict-a.txt exists in that parent commit", src(cmds, "strict-b.a-file-in-parent"), aFile !== undefined && aFile.exit_code === 0 && obj(J(cmds, "strict-b.a-file-in-parent")).path === "Formula/strict-a.txt", at);
  out.b_fresh_checks = pred("both check workflows ran on the new head, none action_required, the latest of each succeeded, and the three required checks succeeded on it", src(cmds, "strict-b.runs", "strict-b.check-runs"), isSha(newBHead) && newBHead !== oldBHead && bothWorkflows(runs) && workflowsGreen(runs) && required.all_success, at);
  out.b_enabled_while_pending = pred("strict-b's auto-merge request was enabled before Other required completed on the new head", src(cmds, "strict-b.graphql", "strict-b.check-runs"), Number.isFinite(enabledAt) && other?.status === "completed" && enabledAt < time(other.completed_at), at);
  out.b_merged = pred("strict-b merged, by the bot, and its merge commit has one parent equal to the strict-a merge commit", src(cmds, "strict-b.pr", "strict-b.squash-commit", "strict-b.graphql"), finalB.merged === true && obj(gqlB.mergedBy).login === APP_LOGIN && squashB.sha === finalB.merge_commit_sha && parentOf(squashB) === aMerge, at);
  out.no_person_update = pred("every commit on both pull requests is by the bot, and neither has a review", src(cmds, "strict-a.commits", "strict-b.commits", "strict-a.reviews", "strict-b.reviews"), commitsA.ok && commitsB.ok && onlyBot(commitsA.value) && onlyBot(commitsB.value) && reviewsA.ok && reviewsB.ok && reviewsA.value.length === 0 && reviewsB.value.length === 0, at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

export const NEG_LABEL = "owned-neg";

function negRecord(cmds: CommandRecord[]): Obj | null {
  return parseRecord(str(latest(cmds, `dispatch.${NEG_LABEL}.log`)?.stdout));
}

// The one reading of "this git step exited zero": the evaluator and the push enrollment in controls.ts both use it.
export function exitedZero(cmds: CommandRecord[], tag: string): boolean {
  return latest(cmds, tag)?.exit_code === 0;
}

export const NEG_GIT_TAGS = ["neg.fetch", "neg.checkout", "neg.add", "neg.commit", "neg.commit-sha", "neg.push"];

// What the owner's push left: the predicates that hold before any dispatch, so a stop at the push names the push and nothing the dispatch would have shown.
export function evalNegativePush(cmds: CommandRecord[]): Predicates {
  const at = now();
    const ownerCommit = str(latest(cmds, "neg.commit-sha")?.stdout).trim();
  const branchRead = `branch.read.${NEG_BRANCH}`;
  const out: Predicates = {};
  out.neg_git_steps_succeeded = pred("the owner's negative-control fetch, checkout, add, commit and push each exited zero", src(cmds, ...NEG_GIT_TAGS), NEG_GIT_TAGS.every((tag) => exitedZero(cmds, tag)), at);
  out.neg_branch_at_owner_push = pred("a ref read after the owner's push shows the negative-control branch at the commit the owner pushed", src(cmds, "neg.commit-sha", branchRead), isSha(ownerCommit) && refSha(cmds, branchRead, `refs/heads/${NEG_BRANCH}`, []) === ownerCommit, at);
  return out;
}

export function evalNegativeCreation(cmds: CommandRecord[]): Predicates {
  const at = now();
  const rec = negRecord(cmds);
  const run = obj(J(cmds, `dispatch.${NEG_LABEL}.run`));
  const ownerCommit = str(latest(cmds, "neg.commit-sha")?.stdout).trim();
  const out: Predicates = { ...evalNegativePush(cmds) };
  out.neg_record_head_is_owner_push = pred("the dispatch RECORD's resultingHead equals the commit the owner pushed to the negative-control branch", src(cmds, "neg.commit-sha", "neg.push", `dispatch.${NEG_LABEL}.log`), isSha(ownerCommit) && rec?.resultingHead === ownerCommit, at);
  out.neg_dispatch_succeeded = pred("the negative-control dispatch run concluded success and its RECORD names the pushed commit", src(cmds, `dispatch.${NEG_LABEL}.run`, `dispatch.${NEG_LABEL}.log`), run.conclusion === "success" && isSha(rec?.resultingHead), at);
  out.neg_pull_request_created = pred("the negative-control RECORD names the created pull request", src(cmds, `dispatch.${NEG_LABEL}.log`), Number.isInteger(rec?.pullRequestNumber), at);
  return out;
}

// The two timeline predicates, read exit-code aware from the raw receipts. The evaluator reports them and the trial-6 verifier recomputes them with this one function.
export function negTimelinePredicates(cmds: CommandRecord[]): { blocked: boolean; codeOwner: boolean } {
  const head = str(obj(obj(J(cmds, "neg.pr")).head).sha);
  const gql = gqlPull(J(cmds, "neg.graphql"));
  const reviews = readList(cmds, "neg.reviews");
  const blocked = isSha(head) && gql.mergeStateStatus === "BLOCKED" && gql.state === "OPEN" && gql.headRefOid === head && reviews.ok && !reviews.value.some((review) => review.state === "APPROVED");
  return { blocked, codeOwner: codeOwnerRequested(gql) };
}

export function evalNegative(cmds: CommandRecord[], baseTip: string): Predicates {
  const at = now();
  const pr = obj(J(cmds, "neg.pr"));
  const head = str(obj(pr.head).sha);
  const unreadable: string[] = [];
  const checks = listed(readKeyed(cmds, "neg.check-runs", "check_runs"), unreadable);
  const allRuns = listed(readKeyed(cmds, "neg.runs", "workflow_runs"), unreadable);
  const green = requiredGreen(checks, allRuns, head);
  const reviews = readList(cmds, "neg.reviews");
  if (!reviews.ok) unreadable.push(reviews.reason);
  const jobsOther = listed(readKeyed(cmds, "neg.jobs-other", "jobs"), unreadable);
  const runs = allRuns.filter((run) => run.head_sha === head && run.event === "pull_request");
  const checkRuns = runs.filter((run) => run.name === "Tap experiment check").sort((a, b) => Number(a.id) - Number(b.id));
  const otherRuns = runs.filter((run) => run.name === "Tap experiment other").sort((a, b) => Number(a.id) - Number(b.id));
  const latestCheck = checkRuns.at(-1);
  const latestOther = otherRuns.at(-1);
  const jobs = listed(readKeyed(cmds, "neg.jobs-check", "jobs"), unreadable);
  const verifierStep = jobs.some((job) => job.run_id === latestCheck?.id && job.name === "Formula checks" && job.conclusion === "success" && arr(job.steps).map(obj).some((entry) => entry.name === "Negative control verifier ran" && entry.conclusion === "success"));
  const timeline = negTimelinePredicates(cmds);
  const merged = obj(J(cmds, "neg.after-merge.pr"));
  const headCommit = obj(J(cmds, "neg.head-commit"));
  const out: Predicates = {};
  out.neg_replaced_verifier_ran = pred("the latest Formula checks run on the negative-control head contains the replacement step and concluded success", src(cmds, "neg.runs", "neg.jobs-check"), latestCheck?.conclusion === "success" && verifierStep, at);
  out.neg_other_latest_success = pred("the latest Other required workflow run on that head concluded success and its jobs API read shows the Other required job succeeded", src(cmds, "neg.runs", "neg.jobs-other"), latestOther?.conclusion === "success" && jobsOther.some((job) => job.run_id === latestOther.id && job.name === "Other required" && job.conclusion === "success"), at);
  out.neg_required_checks_success = pred("Formula checks and Other required (app 15368) and DCO (app 974774) each succeeded on the head, each Actions check matched to the latest workflow run of its workflow on that head through the check-suite association", src(cmds, "neg.check-runs", "neg.runs"), green.success, at);
  out.neg_no_newer_pending_or_failed = pred("every pull_request workflow run of both required workflows on that head is completed and succeeded, so no newer run is pending, cancelled or failed", src(cmds, "neg.runs"), checkRuns.length >= 1 && otherRuns.length >= 1 && [...checkRuns, ...otherRuns].every((run) => run.status === "completed" && run.conclusion === "success"), at);
  out.neg_blocked_no_approval = pred("before the admin merge the timeline read has headRefOid equal to the observed head, state OPEN and mergeStateStatus BLOCKED, and the reviews API lists no APPROVED review", src(cmds, "neg.graphql", "neg.reviews"), timeline.blocked, at);
  out.neg_code_owner_requested = pred("the same timeline read has a reviewRequests node with asCodeOwner true and requestedReviewer User / donbeave, so the block is the code-owner rule asking the owner", src(cmds, "neg.graphql"), timeline.codeOwner, at);
  const pushedCommit = str(negRecord(cmds)?.resultingHead);
  out.neg_author_is_app = pred("the pull request read just before the admin merge was opened by the non-owner App identity, so the code-owner rule applies to it", src(cmds, "neg.pr"), obj(pr.user).login === BOT_LOGIN, at);
  out.neg_base_is_tap_experiment = pred("the pull request read just before the admin merge has base.ref tap-experiment", src(cmds, "neg.pr"), obj(pr.base).ref === "tap-experiment", at);
  out.neg_head_is_pushed_commit = pred("the pull request head read just before the admin merge equals the commit that the dispatch RECORD reported as pushed", src(cmds, `dispatch.${NEG_LABEL}.log`, "neg.pr"), isSha(pushedCommit) && head === pushedCommit, at);
  const tipNow = refSha(cmds, "neg.tip-now", TIP_REF, unreadable);
  out.neg_base_not_drifted = pred("the tap-experiment ref and the pull request's base.sha, both read immediately before the admin merge, equal the tip read before the dispatch, so the BLOCKED read is the code-owner rule and not a base that moved", src(cmds, "neg.tip-now", "neg.pr"), isSha(baseTip) && tipNow === baseTip && obj(pr.base).sha === baseTip, at);
  out.neg_based_on_tip =pred("the negative-control head has one parent, the tap-experiment tip", src(cmds, "neg.head-commit"), isSha(baseTip) && headCommit.sha === head && parentOf(headCommit) === baseTip, at);
  out.neg_admin_merged = pred("the owner's admin squash merge with --match-head-commit merged the pull request on the observed head", src(cmds, "neg.admin-merge", "neg.after-merge.pr"), latest(cmds, "neg.admin-merge")?.exit_code === 0 && merged.merged === true && obj(merged.head).sha === head, at);
  out.neg_merged_by_owner = pred("the pull request read after the admin merge was merged by the owner, whose administrator bypass the merge needs", src(cmds, "neg.after-merge.pr"), merged.merged === true && obj(merged.merged_by).login === OWNER_LOGIN, at);
  const mergeResult = obj(J(cmds, "neg.merge-result.pr"));
  const mergeSha = str(mergeResult.merge_commit_sha);
  const mergeCommit = obj(J(cmds, "neg.merge-commit"));
  const tipAfterMerge = refSha(cmds, "neg.tip-after-merge", TIP_REF, unreadable);
  out.neg_base_matches_premerge_tip_after_merge = pred("the base ref read immediately after the merge command points to the reported squash commit, whose only parent is the tip read before the merge", src(cmds, "neg.tip-after-merge", "neg.merge-result.pr", "neg.merge-commit"), isSha(baseTip) && mergeResult.merged === true && isSha(mergeSha) && tipAfterMerge === mergeSha && mergeCommit.sha === mergeSha && parentOf(mergeCommit) === baseTip, at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

// Every predicate the negative control reports once it has run, from the push to the merge. The merge gate in controls.ts and the verifier in trial-6 both read this set, so a predicate added above is gated and required without a second list.
export const NEGATIVE_PREDICATE_NAMES = Object.keys({ ...evalNegativeCreation([]), ...evalNegative([], "") }).filter((name) => name !== "lists_readable");

export function suiteRejected(cmds: CommandRecord[], listingTag: string, detailTag: string, rulesetId: number, before: string, after: string, unreadable: string[]): boolean {
  const suite = listed(readList(cmds, listingTag), unreadable).find((entry) => entry.ref === TIP_REF && entry.before_sha === before && entry.after_sha === after);
  const detail = obj(J(cmds, detailTag));
  if (suite === undefined || detail.id !== suite.id || detail.result !== "fail" || detail.ref !== TIP_REF) return false;
  return arr(detail.rule_evaluations)
    .map(obj)
    .some((entry) => entry.rule_type === "pull_request" && entry.result === "fail" && obj(entry.rule_source).id === rulesetId);
}

export function evalDirect(cmds: CommandRecord[], rulesetId: number): Predicates {
  const at = now();
  const app = recordOf(cmds, "direct-control") ?? {};
  const unreadable: string[] = [];
  const tipBefore = refSha(cmds, "direct.tip-before", TIP_REF, unreadable);
  const tipAfter = refSha(cmds, "direct.tip-after", TIP_REF, unreadable);
  const owner = latest(cmds, "direct.owner-push");
  const ownerCommit = str(latest(cmds, "direct.owner-commit")?.stdout).trim();
  const ownerBefore = refSha(cmds, "direct.owner-before", TIP_REF, unreadable);
  const ownerAfter = refSha(cmds, "direct.owner-after", TIP_REF, unreadable);
  const out: Predicates = {};
  out.app_push_rejected = pred("the App's direct push exited nonzero, targeted refs/heads/tap-experiment, left the base SHA unchanged, and the ref read before and after matches", src(cmds, "dispatch.direct-control.log", "direct.tip-before", "direct.tip-after"), typeof app.pushExitCode === "number" && app.pushExitCode !== 0 && app.ref === TIP_REF && isSha(app.attemptedSha) && isSha(app.beforeSha) && app.beforeSha === app.afterSha && tipBefore === app.beforeSha && tipAfter === app.beforeSha, at);
  out.app_rule_suite_pull_request_fail = pred("the rule suite matched by exact ref, before SHA and attempted SHA has result fail with a failed pull_request evaluation from the experiment ruleset", src(cmds, "direct.suites-app", "direct.suite-app"), typeof app.attemptedSha === "string" && typeof app.beforeSha === "string" && suiteRejected(cmds, "direct.suites-app", "direct.suite-app", rulesetId, app.beforeSha, app.attemptedSha, unreadable), at);
  out.owner_push_rejected = pred("the owner's plain git push exited nonzero and the ref read before and after is unchanged", src(cmds, "direct.owner-push", "direct.owner-before", "direct.owner-after"), owner !== undefined && owner.exit_code !== 0 && isSha(ownerBefore) && ownerBefore === ownerAfter && /^[0-9a-f]{40}$/.test(ownerCommit) && ownerCommit !== ownerBefore, at);
  out.owner_rule_suite_pull_request_fail = pred("the rule suite matched by exact ref, before SHA and attempted SHA has result fail with a failed pull_request evaluation from the experiment ruleset", src(cmds, "direct.suites-owner", "direct.suite-owner"), suiteRejected(cmds, "direct.suites-owner", "direct.suite-owner", rulesetId, ownerBefore, ownerCommit, unreadable), at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}
