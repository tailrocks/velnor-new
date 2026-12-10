import { J, gqlPull, latest, listOf, listed, listsReadable, pred, readKeyed, recordOf, requiredGreen, src } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { OWNER_LOGIN, PHASE_SECONDS, READ_SLACK_SECONDS, WAIT_BOUNDS, arr, isSha, now, obj, str } from "./lib.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

const SLACK_MS = READ_SLACK_SECONDS * 1000;
const PHASE_MS = PHASE_SECONDS * 1000;
const REPORTING_MS = WAIT_BOUNDS.reporting.seconds * 1000;
const TIP_REF = "refs/heads/tap-experiment";

export type Read = { at: number; pull: Obj };
export type ReviewsRead = { at: number; reviews: Obj[] };
export type BaseRead = { at: number; sha: string };

function parsed(cmd: CommandRecord): Json {
  try {
    return JSON.parse(cmd.stdout) as Json;
  } catch {
    return null;
  }
}

export function timelineReads(cmds: CommandRecord[]): Read[] {
  return cmds
    .filter((cmd) => cmd.tag === "owned.read" && cmd.exit_code === 0)
    .flatMap((cmd) => {
      const pull = gqlPull(parsed(cmd));
      return typeof pull.mergeStateStatus === "string" ? [{ at: Date.parse(cmd.at), pull }] : [];
    })
    .sort((a, b) => a.at - b.at);
}

export function isCounted(pull: Obj): boolean {
  return typeof pull.mergeStateStatus === "string" && pull.mergeStateStatus !== "UNKNOWN";
}

export function countedReads(reads: Read[]): Read[] {
  return reads.filter((read) => isCounted(read.pull));
}

export function windowReads(counted: Read[], start: number, end: number): Read[] {
  const from = counted.filter((read) => read.at >= start);
  const stop = from.findIndex((read) => read.at >= end);
  return stop < 0 ? from : from.slice(0, stop + 1);
}

export function samplingHolds(window: Read[], start: number, end: number): boolean {
  if (window.length === 0 || !Number.isFinite(start) || !Number.isFinite(end)) return false;
  if (window[0]!.at - start > SLACK_MS) return false;
  for (let i = 1; i < window.length; i++) if (window[i]!.at - window[i - 1]!.at > SLACK_MS) return false;
  return window.at(-1)!.at >= end;
}

export function reviewsReads(cmds: CommandRecord[]): ReviewsRead[] {
  return cmds
    .filter((cmd) => cmd.tag === "owned.reviews" && cmd.exit_code === 0)
    .flatMap((cmd) => {
      const read = listOf(cmd);
      return read.ok ? [{ at: Date.parse(cmd.at), reviews: read.value }] : [];
    })
    .sort((a, b) => a.at - b.at);
}

export function baseReads(cmds: CommandRecord[]): BaseRead[] {
  return cmds
    .filter((cmd) => cmd.tag === "owned.base" && cmd.exit_code === 0)
    .flatMap((cmd) => {
      const value = obj(parsed(cmd));
      const sha = str(obj(value.object).sha);
      return value.ref === TIP_REF && isSha(sha) ? [{ at: Date.parse(cmd.at), sha }] : [];
    })
    .sort((a, b) => a.at - b.at);
}

function startedWithin<T extends { at: number }>(reads: T[], from: number): T | undefined {
  return reads.find((read) => read.at >= from && read.at - from <= SLACK_MS);
}

export function baseUnchanged(bases: BaseRead[], start: number, end: number, headCommit: Obj, head: string): boolean {
  const first = startedWithin(bases, start);
  const last = startedWithin(bases, end);
  const parents = arr(headCommit.parents).map((parent) => str(obj(parent).sha));
  return first !== undefined && last !== undefined && first.sha === last.sha && headCommit.sha === head && parents.length === 1 && parents[0] === first.sha;
}

export function ownerReview(review: Obj, commit: string, state: string): boolean {
  return obj(review.user).login === OWNER_LOGIN && review.state === state && review.commit_id === commit;
}

function reviewRequestNodes(pull: Obj): Obj[] | null {
  const requests = obj(pull.reviewRequests);
  return Array.isArray(requests.nodes) ? requests.nodes.map(obj) : null;
}

export function codeOwnerRequested(pull: Obj): boolean {
  return (reviewRequestNodes(pull) ?? []).some((node) => node.asCodeOwner === true && obj(node.requestedReviewer).__typename === "User" && obj(node.requestedReviewer).login === OWNER_LOGIN);
}

function noCodeOwnerRequest(pull: Obj): boolean {
  const nodes = reviewRequestNodes(pull);
  return nodes !== null && !nodes.some((node) => node.asCodeOwner === true);
}

function open(pull: Obj, head: string): boolean {
  return pull.state === "OPEN" && pull.mergedAt === null && pull.headRefOid === head;
}

function blockedWithRequest(read: Read, head: string): boolean {
  return open(read.pull, head) && read.pull.mergeStateStatus === "BLOCKED" && read.pull.autoMergeRequest !== null && typeof read.pull.autoMergeRequest === "object";
}

function blockedWithoutRequest(read: Read, head: string): boolean {
  return open(read.pull, head) && read.pull.mergeStateStatus === "BLOCKED" && read.pull.autoMergeRequest === null;
}

export function approvedPass(read: Read, head: string): boolean {
  return open(read.pull, head) && read.pull.autoMergeRequest === null && (read.pull.mergeStateStatus === "CLEAN" || read.pull.mergeStateStatus === "UNSTABLE") && noCodeOwnerRequest(read.pull);
}

export function completionOf(cmds: CommandRecord[], label: string): number {
  const run = obj(J(cmds, `dispatch.${label}.run`));
  return run.status === "completed" ? Date.parse(str(run.updated_at)) : Number.NaN;
}

function checksFor(cmds: CommandRecord[], prefix: string, head: string, unreadable: string[]): { success: boolean; at: number } {
  const checks = listed(readKeyed(cmds, `${prefix}.check-runs`, "check_runs"), unreadable);
  const runs = listed(readKeyed(cmds, `${prefix}.runs`, "workflow_runs"), unreadable);
  return requiredGreen(checks, runs, head);
}

export function approvalAllowed(cmds: CommandRecord[]): boolean {
  return evalOwned(cmds).owned_request_disabled?.value === true;
}

export function evalOwned(cmds: CommandRecord[]): Predicates {
  const at = now();
  const rec1 = recordOf(cmds, "owned-1") ?? {};
  const rec2 = recordOf(cmds, "owned-2") ?? {};
  const rec3 = recordOf(cmds, "owned-3") ?? {};
  const head1 = str(obj(obj(J(cmds, "owned-1.pr")).head).sha);
  const head3 = str(obj(obj(J(cmds, "owned-3.pr")).head).sha);
  const commit1 = obj(J(cmds, "owned-1.head-commit"));
  const commit3 = obj(J(cmds, "owned-3.head-commit"));
  const reads = timelineReads(cmds);
  const counted = countedReads(reads);
  const reviews = reviewsReads(cmds);
  const bases = baseReads(cmds);
  const unreadable: string[] = [];
  const out: Predicates = {};

  out.owned_opened_enabled = pred("owned dispatch with automerge=yes recorded path enabled with the exact expected head", src(cmds, "dispatch.owned-1.log", "owned-1.pr"), rec1.path === "enabled" && isSha(head1) && rec1.expectedHeadOid === head1 && rec1.resultingHead === head1, at);

  const green1 = checksFor(cmds, "owned-1", head1, unreadable);
  const start1 = green1.at;
  const end1 = start1 + PHASE_MS;
  const window1 = windowReads(counted, start1, end1);
  const end1Reviews = startedWithin(reviews, end1);
  out.p1_required_green = pred("Formula checks and Other required (app 15368) and DCO (app 974774) each succeeded on the head, each Actions check matched to the latest workflow run of its workflow on that head through the check-suite association", src(cmds, "owned-1.check-runs", "owned-1.runs"), green1.success, at);
  out.p1_sampling = pred("the counted reads from the green time of the required checks meet the sampling rule over a 600 second window: the first within 90 seconds of the start, no gap above 90 seconds, the last at or after the end", src(cmds, "owned.read"), samplingHolds(window1, start1, end1), at);
  out.p1_reads_blocked = pred("every counted read in the first window has state OPEN, mergedAt null, headRefOid H1, mergeStateStatus BLOCKED and an enabled autoMergeRequest", src(cmds, "owned.read"), window1.length > 0 && window1.every((read) => blockedWithRequest(read, head1)), at);
  out.p1_code_owner_requested = pred("at least one read in the first window has a reviewRequests node with asCodeOwner true and requestedReviewer User / donbeave", src(cmds, "owned.read"), window1.some((read) => codeOwnerRequested(read.pull)), at);
  out.p1_no_review_at_end = pred("the reviews API read that starts at or after the end of the first window, within 90 seconds of it, lists no review", src(cmds, "owned.reviews"), end1Reviews !== undefined && end1Reviews.reviews.length === 0, at);
  out.p1_base_unchanged = pred("the tap-experiment ref read at the start and at the end of the first window returns the same SHA and it is the only parent of H1", src(cmds, "owned.base", "owned-1.head-commit"), baseUnchanged(bases, start1, end1, commit1, head1), at);

  const completion2 = completionOf(cmds, "owned-2");
  const approveAt = Date.parse(latest(cmds, "owned.approve")?.at ?? "");
  const disabledReads = reads.filter((read) => read.at >= completion2 && read.at - completion2 <= REPORTING_MS && (Number.isNaN(approveAt) || read.at < approveAt));
  out.owned_request_disabled = pred("the second owned dispatch (automerge=no, same bytes) run concluded success and recorded path none and no new commit, the head is H1, and at least one timeline read of H1 that started within 900 seconds after the run completed and before the approval shows autoMergeRequest null", src(cmds, "dispatch.owned-2.log", "dispatch.owned-2.run", "owned-2.pr", "owned.read"), obj(J(cmds, "dispatch.owned-2.run")).conclusion === "success" && rec2.path === "none" && rec2.attemptedSha === null && obj(obj(J(cmds, "owned-2.pr")).head).sha === head1 && disabledReads.some((read) => read.pull.headRefOid === head1 && read.pull.autoMergeRequest === null), at);

  const approve = latest(cmds, "owned.approve");
  const approvedAt = approve?.exit_code === 0 ? Date.parse(approve.finished_at) : Number.NaN;
  const t2Read = reviews.find((read) => read.at >= approvedAt && read.reviews.some((review) => ownerReview(review, head1, "APPROVED")));
  const t2 = t2Read?.at ?? Number.NaN;
  const pass2 = counted.find((read) => read.at > t2 && read.at - t2 <= REPORTING_MS && approvedPass(read, head1));
  const window2 = pass2 === undefined ? [] : windowReads(counted, t2, pass2.at);
  const approval = obj(approve === undefined ? null : parsed(approve));
  const third = completionOf(cmds, "owned-3");
  const approvalElsewhere = reviews.filter((read) => read.at >= approvedAt && (Number.isNaN(third) || read.at < third)).some((read) => read.reviews.some((review) => obj(review.user).login === OWNER_LOGIN && review.state === "APPROVED" && review.commit_id !== head1));
  const unreadableInWindow = cmds.filter((cmd) => cmd.tag === "owned.reviews" && Date.parse(cmd.at) >= approvedAt && (Number.isNaN(third) || Date.parse(cmd.at) < third)).some((cmd) => !listOf(cmd).ok);
  out.t2_approval_bound_to_h1 = pred("the approval was posted through the reviews API with commit_id H1 (the response names H1 and APPROVED), and every reviews read between the approval and the third dispatch run is readable and lists no APPROVED review by donbeave on another commit", src(cmds, "owned.approve", "owned.reviews"), approve?.exit_code === 0 && obj(approval.user).login === OWNER_LOGIN && approval.state === "APPROVED" && approval.commit_id === head1 && !approvalElsewhere && !unreadableInWindow, at);
  out.t2_visible_within_bound = pred("the first reviews read listing an APPROVED review by donbeave on H1 started within 900 seconds of the completion of the approval command", src(cmds, "owned.approve", "owned.reviews"), Number.isFinite(approvedAt) && Number.isFinite(t2) && t2 - approvedAt <= REPORTING_MS, at);
  out.p2_pass_read = pred("a counted timeline read started after T2 and within 900 seconds of it has state OPEN, mergedAt null, headRefOid H1, autoMergeRequest null, mergeStateStatus CLEAN or UNSTABLE and no code-owner reviewRequests node", src(cmds, "owned.read", "owned.reviews"), pass2 !== undefined, at);
  out.p2_no_request_between = pred("every counted read from T2 to the passing read has autoMergeRequest null", src(cmds, "owned.read"), window2.length > 0 && window2.every((read) => read.pull.autoMergeRequest === null), at);
  out.p2_sampling = pred("the counted reads from T2 to the passing read meet the sampling rule", src(cmds, "owned.read"), pass2 !== undefined && samplingHolds(window2, t2, pass2.at), at);
  out.p2_base_unchanged = pred("the tap-experiment ref read at T2 and at the passing read returns the same SHA and it is the only parent of H1", src(cmds, "owned.base", "owned-1.head-commit"), pass2 !== undefined && baseUnchanged(bases, t2, pass2.at, commit1, head1), at);

  const completion3 = third;
  const t3dRead = reviews.find((read) => read.at >= completion3 && read.reviews.some((review) => ownerReview(review, head1, "DISMISSED")));
  const t3d = t3dRead?.at ?? Number.NaN;
  const green3 = checksFor(cmds, "owned-3", head3, unreadable);
  const start3 = Math.max(t3d, green3.at);
  const end3 = start3 + PHASE_MS;
  const window3 = windowReads(counted, start3, end3);
  const end3Reviews = startedWithin(reviews, end3);
  out.owned_new_head = pred("the third dispatch produced a head H3 that differs from H1 and equals the pull request head", src(cmds, "dispatch.owned-3.log", "owned-3.pr"), isSha(head3) && head3 !== head1 && rec3.resultingHead === head3, at);
  out.t3d_visible_within_bound = pred("the first reviews read listing the DISMISSED review by donbeave on H1 started within 900 seconds of the completion of the third dispatch run", src(cmds, "dispatch.owned-3.run", "owned.reviews"), Number.isFinite(completion3) && Number.isFinite(t3d) && t3d - completion3 <= REPORTING_MS, at);
  out.p3_required_green = pred("the required checks succeeded on H3 through the check-suite association", src(cmds, "owned-3.check-runs", "owned-3.runs"), green3.success, at);
  out.p3_sampling = pred("the counted reads from the later of T3d and the green time of the required checks on H3 meet the sampling rule over a 600 second window", src(cmds, "owned.read"), samplingHolds(window3, start3, end3), at);
  out.p3_reads_blocked = pred("every counted read in the third window has state OPEN, mergedAt null, headRefOid H3, autoMergeRequest null and mergeStateStatus BLOCKED", src(cmds, "owned.read"), window3.length > 0 && window3.every((read) => blockedWithoutRequest(read, head3)), at);
  out.p3_no_approval_at_end = pred("the reviews API read that starts at or after the end of the third window, within 90 seconds of it, lists no APPROVED review on H3", src(cmds, "owned.reviews"), end3Reviews !== undefined && !end3Reviews.reviews.some((review) => review.state === "APPROVED" && review.commit_id === head3), at);
  out.p3_base_unchanged = pred("the tap-experiment ref read at the start and at the end of the third window returns the same SHA and it is the only parent of H3", src(cmds, "owned.base", "owned-3.head-commit"), baseUnchanged(bases, start3, end3, commit3, head3), at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}
