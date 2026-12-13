import { APP_LOGIN, J, bothWorkflows, checkRun, gqlPull, latest, pred, recordOf, requiredCompleted, runsFor, src, time, workflowsGreen } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { BOT_EMAIL, arr, flattenKey, isSha, now, obj, str } from "./lib.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

const TIP_REF = "refs/heads/tap-experiment";

function refSha(cmds: CommandRecord[], tag: string, ref: string): string {
  const found = arr(J(cmds, tag)).map(obj).filter((entry) => entry.ref === ref);
  return found.length === 1 ? str(obj(found[0]!.object).sha) : "";
}

function pagesOf(value: Json): Obj[] {
  return arr(value)
    .flatMap((page) => (Array.isArray(page) ? page : [page]))
    .map(obj);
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
  const tipA = refSha(cmds, "strict.tip-a", TIP_REF);
  const tipB = refSha(cmds, "strict.tip-b", TIP_REF);
  const tipAfterA = refSha(cmds, "strict.tip-after-a", TIP_REF);
  const openA = recordOf(cmds, "strict-a-open") ?? {};
  const openB = recordOf(cmds, "strict-b-open") ?? {};
  const mergeA = recordOf(cmds, "strict-a-merge") ?? {};
  const mergeB = recordOf(cmds, "strict-b-merge") ?? {};
  const fetchSha = (rec: Obj): string => str(arr(rec.events).map(obj).find((event) => event.type === "fetch_ref")?.sha);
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
  const checks = flattenKey(J(cmds, "strict-b.check-runs"), "check_runs");
  const required = requiredCompleted(checks);
  const runs = runsFor(cmds, "strict-b.runs", newBHead);
  const other = checkRun(checks, "Other required", 15368);
  const requestAt = time(obj(gqlB.autoMergeRequest).enabledAt);
  const timeline = arr(obj(gqlB.timelineItems).nodes).map(obj);
  const squashEnabledAt = timeline.filter((event) => event.__typename === "AutoSquashEnabledEvent").map((event) => time(event.createdAt));
  const enabledAt = Number.isFinite(requestAt) ? requestAt : squashEnabledAt.length > 0 ? Math.min(...squashEnabledAt) : Number.NaN;
  const reviewsA = pagesOf(J(cmds, "strict-a.reviews"));
  const reviewsB = pagesOf(J(cmds, "strict-b.reviews"));
  const aMerge = str(finalA.merge_commit_sha);
  const out: Predicates = {};
  out.same_base = pred("the tap-experiment tip read before the strict-a dispatch equals the tip read before the strict-b dispatch, and both RECORDs fetched that tip", src(cmds, "strict.tip-a", "strict.tip-b", "dispatch.strict-a-open.log", "dispatch.strict-b-open.log"), isSha(tipA) && tipA === tipB && fetchSha(openA) === tipA && fetchSha(openB) === tipA, at);
  out.opened_without_request = pred("both opening dispatches (automerge=no) recorded path none and a distinct pull request each", src(cmds, "dispatch.strict-a-open.log", "dispatch.strict-b-open.log"), openA.path === "none" && openB.path === "none" && typeof openA.pullRequestNumber === "number" && typeof openB.pullRequestNumber === "number" && openA.pullRequestNumber !== openB.pullRequestNumber, at);
  out.both_clean = pred("both pull requests reached mergeStateStatus CLEAN with no auto-merge request before the second round of dispatches", src(cmds, "strict-a.clean", "strict-b.clean"), cleanA.mergeStateStatus === "CLEAN" && cleanB.mergeStateStatus === "CLEAN" && cleanA.autoMergeRequest === null && cleanB.autoMergeRequest === null, at);
  out.a_merged_directly = pred("strict-a with automerge=yes recorded path merged_directly, is merged by the bot, and its merge commit has one parent equal to the shared base tip", src(cmds, "dispatch.strict-a-merge.log", "strict-a.pr", "strict-a.squash-commit", "strict-a.graphql"), mergeA.path === "merged_directly" && finalA.merged === true && isSha(aMerge) && squashA.sha === aMerge && parentOf(squashA) === tipA && obj(gqlA.mergedBy).login === APP_LOGIN, at);
  out.b_stale_after_a = pred("after strict-a merged the tap-experiment tip equals the strict-a merge commit and differs from strict-b's old base", src(cmds, "strict.tip-after-a", "strict-a.pr"), isSha(tipAfterA) && tipAfterA === aMerge && tipAfterA !== tipA, at);
  out.b_rebuilt_with_lease = pred("strict-b with automerge=yes pushed with a lease equal to its old head, produced a new head, and enabled auto-merge on it with the exact expected head", src(cmds, "dispatch.strict-b-merge.log", "strict-b.clean-rest", "strict-b.pr"), isSha(oldBHead) && mergeB.leaseSha === oldBHead && isSha(mergeB.resultingHead) && mergeB.resultingHead !== oldBHead && mergeB.resultingHead === newBHead && mergeB.path === "enabled" && mergeB.expectedHeadOid === newBHead && arr(mergeB.events).map(obj).some((event) => event.type === "push" && event.exitCode === 0), at);
  out.b_parent_is_a_merge = pred("the rebuilt strict-b head has one parent and it is the strict-a merge commit", src(cmds, "strict-b.new-head-commit", "strict-a.pr"), newHeadCommit.sha === newBHead && isSha(aMerge) && parentOf(newHeadCommit) === aMerge, at);
  out.a_file_in_parent = pred("Formula/strict-a.txt exists in that parent commit", src(cmds, "strict-b.a-file-in-parent"), aFile !== undefined && aFile.exit_code === 0 && obj(J(cmds, "strict-b.a-file-in-parent")).path === "Formula/strict-a.txt", at);
  out.b_fresh_checks = pred("both check workflows ran on the new head, none action_required, the latest of each succeeded, and the three required checks succeeded on it", src(cmds, "strict-b.runs", "strict-b.check-runs"), isSha(newBHead) && newBHead !== oldBHead && bothWorkflows(runs) && workflowsGreen(runs) && required.all_success, at);
  out.b_enabled_while_pending = pred("strict-b's auto-merge request was enabled before Other required completed on the new head", src(cmds, "strict-b.graphql", "strict-b.check-runs"), Number.isFinite(enabledAt) && other?.status === "completed" && enabledAt < time(other.completed_at), at);
  out.b_merged = pred("strict-b merged, by the bot, and its merge commit has one parent equal to the strict-a merge commit", src(cmds, "strict-b.pr", "strict-b.squash-commit", "strict-b.graphql"), finalB.merged === true && obj(gqlB.mergedBy).login === APP_LOGIN && squashB.sha === finalB.merge_commit_sha && parentOf(squashB) === aMerge, at);
  out.no_person_update = pred("every commit on both pull requests is by the bot, and neither has a review", src(cmds, "strict-a.commits", "strict-b.commits", "strict-a.reviews", "strict-b.reviews"), onlyBot(pagesOf(J(cmds, "strict-a.commits"))) && onlyBot(pagesOf(J(cmds, "strict-b.commits"))) && reviewsA.length === 0 && reviewsB.length === 0, at);
  return out;
}

function sampleOk(pull: Obj): boolean {
  return pull.state === "OPEN" && pull.mergeStateStatus === "BLOCKED" && pull.reviewDecision === "REVIEW_REQUIRED" && pull.mergedAt === null;
}

export function evalOwned(cmds: CommandRecord[]): Predicates {
  const at = now();
  const rec1 = recordOf(cmds, "owned-1") ?? {};
  const rec2 = recordOf(cmds, "owned-2") ?? {};
  const rec3 = recordOf(cmds, "owned-3") ?? {};
  const rest1 = obj(J(cmds, "owned-1.pr"));
  const head1 = str(obj(rest1.head).sha);
  const checks = flattenKey(J(cmds, "owned-1.check-runs"), "check_runs");
  const required = requiredCompleted(checks);
  const samples = cmds.filter((cmd) => cmd.tag === "owned.sample" && cmd.exit_code === 0);
  const sampleTimes = samples.map((cmd) => Date.parse(cmd.at));
  const windowEnd = required.max_completed + 600_000;
  const rest2 = obj(J(cmds, "owned-2.pr"));
  const gql2 = gqlPull(J(cmds, "owned-2.graphql"));
  const gqlApproved = gqlPull(J(cmds, "owned.after-approve.graphql"));
  const restApproved = obj(J(cmds, "owned.after-approve.pr"));
  const approvals = pagesOf(J(cmds, "owned.after-approve.reviews"));
  const rest3 = obj(J(cmds, "owned-3.pr"));
  const gql3 = gqlPull(J(cmds, "owned-3.graphql"));
  const reviews3 = pagesOf(J(cmds, "owned-3.reviews"));
  const head3 = str(obj(rest3.head).sha);
  const sampled = samples.map((cmd) => {
    try {
      return gqlPull(JSON.parse(cmd.stdout) as Json);
    } catch {
      return {};
    }
  });
  const out: Predicates = {};
  out.owned_opened_enabled = pred("owned dispatch with automerge=yes recorded path enabled with the exact expected head", src(cmds, "dispatch.owned-1.log", "owned-1.pr"), rec1.path === "enabled" && isSha(head1) && rec1.expectedHeadOid === head1 && rec1.resultingHead === head1, at);
  out.owned_checks_green = pred("Formula checks, Other required and DCO succeeded on the owned head", src(cmds, "owned-1.check-runs"), required.all_success, at);
  out.owned_blocked_for_window = pred("every GraphQL sample from the last required check's completion until 600 seconds after it shows OPEN, BLOCKED, REVIEW_REQUIRED and not merged, with at least one sample in the window and one at or after its end", src(cmds, "owned.sample", "owned-1.check-runs"), required.all_success && samples.length >= 2 && sampled.every(sampleOk) && sampleTimes.some((t) => t >= required.max_completed && t <= windowEnd) && sampleTimes.some((t) => t >= windowEnd), at);
  out.owned_request_disabled = pred("the second owned dispatch (automerge=no, same bytes) recorded path none, left the head unchanged, and the pull request has no auto-merge request", src(cmds, "dispatch.owned-2.log", "owned-2.pr", "owned-2.graphql"), rec2.path === "none" && rec2.attemptedSha === null && obj(rest2.head).sha === head1 && gql2.autoMergeRequest === null, at);
  out.owned_approved = pred("after the owner's approval the decision is APPROVED while the pull request stays open and unmerged", src(cmds, "owned.approve", "owned.after-approve.graphql", "owned.after-approve.pr", "owned.after-approve.reviews"), latest(cmds, "owned.approve")?.exit_code === 0 && gqlApproved.reviewDecision === "APPROVED" && gqlApproved.state === "OPEN" && restApproved.merged === false && approvals.some((review) => review.state === "APPROVED" && obj(review.user).login === "donbeave"), at);
  out.owned_stale_dismissed = pred("a later push produced a new head, the decision returned to REVIEW_REQUIRED on it, and the earlier approval reads DISMISSED", src(cmds, "dispatch.owned-3.log", "owned-3.pr", "owned-3.graphql", "owned-3.reviews"), isSha(head3) && head3 !== head1 && rec3.resultingHead === head3 && gql3.headRefOid === head3 && gql3.reviewDecision === "REVIEW_REQUIRED" && gql3.state === "OPEN" && reviews3.some((review) => review.state === "DISMISSED") && !reviews3.some((review) => review.state === "APPROVED"), at);
  return out;
}

export function evalNegative(cmds: CommandRecord[], baseTip: string): Predicates {
  const at = now();
  const pr = obj(J(cmds, "neg.pr"));
  const head = str(obj(pr.head).sha);
  const checks = flattenKey(J(cmds, "neg.check-runs"), "check_runs");
  const required = requiredCompleted(checks);
  const runs = flattenKey(J(cmds, "neg.runs"), "workflow_runs").filter((run) => run.head_sha === head && run.event === "pull_request");
  const checkRuns = runs.filter((run) => run.name === "Tap experiment check").sort((a, b) => Number(a.id) - Number(b.id));
  const otherRuns = runs.filter((run) => run.name === "Tap experiment other").sort((a, b) => Number(a.id) - Number(b.id));
  const latestCheck = checkRuns.at(-1);
  const latestOther = otherRuns.at(-1);
  const jobs = flattenKey(J(cmds, "neg.jobs-check"), "jobs");
  const verifierStep = jobs.some((job) => job.run_id === latestCheck?.id && job.name === "Formula checks" && job.conclusion === "success" && arr(job.steps).map(obj).some((entry) => entry.name === "Negative control verifier ran" && entry.conclusion === "success"));
  const gql = gqlPull(J(cmds, "neg.graphql"));
  const merged = obj(J(cmds, "neg.after-merge.pr"));
  const headCommit = obj(J(cmds, "neg.head-commit"));
  const out: Predicates = {};
  out.neg_replaced_verifier_ran = pred("the latest Formula checks run on the negative-control head contains the replacement step and concluded success", src(cmds, "neg.runs", "neg.jobs-check"), latestCheck?.conclusion === "success" && verifierStep, at);
  out.neg_other_latest_success = pred("the latest Other required workflow run on that head concluded success", src(cmds, "neg.runs"), latestOther?.conclusion === "success", at);
  out.neg_required_checks_success = pred("Formula checks and Other required (app 15368) and DCO (app 974774) each succeeded on the head", src(cmds, "neg.check-runs"), required.all_success, at);
  out.neg_no_newer_pending_or_failed = pred("every pull_request workflow run of both required workflows on that head is completed and succeeded, so no newer run is pending, cancelled or failed", src(cmds, "neg.runs"), checkRuns.length >= 1 && otherRuns.length >= 1 && [...checkRuns, ...otherRuns].every((run) => run.status === "completed" && run.conclusion === "success"), at);
  out.neg_blocked_review_required = pred("before the admin merge the pull request is BLOCKED with REVIEW_REQUIRED and open, on the observed head", src(cmds, "neg.graphql"), isSha(head) && gql.mergeStateStatus === "BLOCKED" && gql.reviewDecision === "REVIEW_REQUIRED" && gql.state === "OPEN" && gql.headRefOid === head, at);
  out.neg_based_on_tip = pred("the negative-control head has one parent, the tap-experiment tip", src(cmds, "neg.head-commit"), isSha(baseTip) && headCommit.sha === head && parentOf(headCommit) === baseTip, at);
  out.neg_admin_merged = pred("the owner's admin squash merge with --match-head-commit merged the pull request on the observed head", src(cmds, "neg.admin-merge", "neg.after-merge.pr"), latest(cmds, "neg.admin-merge")?.exit_code === 0 && merged.merged === true && obj(merged.head).sha === head, at);
  return out;
}

function findSuite(listing: Json, ref: string, before: string, after: string): Obj | undefined {
  return flattenSuites(listing).find((suite) => suite.ref === ref && suite.before_sha === before && suite.after_sha === after);
}

function flattenSuites(listing: Json): Obj[] {
  return pagesOf(listing);
}

export function suiteRejected(cmds: CommandRecord[], listingTag: string, detailTag: string, rulesetId: number, before: string, after: string): boolean {
  const suite = findSuite(J(cmds, listingTag), TIP_REF, before, after);
  const detail = obj(J(cmds, detailTag));
  if (suite === undefined || detail.id !== suite.id || detail.result !== "fail" || detail.ref !== TIP_REF) return false;
  return arr(detail.rule_evaluations)
    .map(obj)
    .some((entry) => entry.rule_type === "pull_request" && entry.result === "fail" && obj(entry.rule_source).id === rulesetId);
}

export function evalDirect(cmds: CommandRecord[], rulesetId: number): Predicates {
  const at = now();
  const app = recordOf(cmds, "direct-control") ?? {};
  const tipBefore = refSha(cmds, "direct.tip-before", TIP_REF);
  const tipAfter = refSha(cmds, "direct.tip-after", TIP_REF);
  const owner = latest(cmds, "direct.owner-push");
  const ownerCommit = str(latest(cmds, "direct.owner-commit")?.stdout).trim();
  const ownerBefore = refSha(cmds, "direct.owner-before", TIP_REF);
  const ownerAfter = refSha(cmds, "direct.owner-after", TIP_REF);
  const out: Predicates = {};
  out.app_push_rejected = pred("the App's direct push exited nonzero, targeted refs/heads/tap-experiment, left the base SHA unchanged, and the ref read before and after matches", src(cmds, "dispatch.direct-control.log", "direct.tip-before", "direct.tip-after"), typeof app.pushExitCode === "number" && app.pushExitCode !== 0 && app.ref === TIP_REF && isSha(app.attemptedSha) && isSha(app.beforeSha) && app.beforeSha === app.afterSha && tipBefore === app.beforeSha && tipAfter === app.beforeSha, at);
  out.app_rule_suite_pull_request_fail = pred("the rule suite matched by exact ref, before SHA and attempted SHA has result fail with a failed pull_request evaluation from the experiment ruleset", src(cmds, "direct.suites-app", "direct.suite-app"), typeof app.attemptedSha === "string" && typeof app.beforeSha === "string" && suiteRejected(cmds, "direct.suites-app", "direct.suite-app", rulesetId, app.beforeSha, app.attemptedSha), at);
  out.owner_push_rejected = pred("the owner's plain git push exited nonzero and the ref read before and after is unchanged", src(cmds, "direct.owner-push", "direct.owner-before", "direct.owner-after"), owner !== undefined && owner.exit_code !== 0 && isSha(ownerBefore) && ownerBefore === ownerAfter && /^[0-9a-f]{40}$/.test(ownerCommit) && ownerCommit !== ownerBefore, at);
  out.owner_rule_suite_pull_request_fail = pred("the rule suite matched by exact ref, before SHA and attempted SHA has result fail with a failed pull_request evaluation from the experiment ruleset", src(cmds, "direct.suites-owner", "direct.suite-owner"), suiteRejected(cmds, "direct.suites-owner", "direct.suite-owner", rulesetId, ownerBefore, ownerCommit), at);
  return out;
}
