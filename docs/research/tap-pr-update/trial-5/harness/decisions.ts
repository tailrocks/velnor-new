import { requiredAllCompleted } from "./evaluate.ts";
import { approvalAllowed, approvedPass, isCounted, ownerReview } from "./evaluate-owned.ts";
import { API_VERSION, REPO, WAIT_BOUNDS, obj } from "./lib.ts";
import type { CommandRecord, Obj, WaitBound } from "./lib.ts";

export type Probe<T> = { done: boolean; value: T; ended_by?: string; expired?: WaitBound };
export type Approval = { approved: false } | { approved: true; record: CommandRecord };

export async function approveWhenAllowed(cmds: CommandRecord[], approve: () => Promise<CommandRecord>): Promise<Approval> {
  if (!approvalAllowed(cmds)) return { approved: false };
  return { approved: true, record: await approve() };
}

export function dispatchProbe(state: Obj): Probe<Obj> {
  return { done: state.status === "completed", value: state };
}

export async function mergeProbe(rest: Obj, loadChecks: () => Promise<Obj[]>, nowMs: number): Promise<Probe<boolean>> {
  if (rest.merged === true) return { done: true, value: true, ended_by: "pull request merged" };
  if (rest.state === "closed") return { done: true, value: false, ended_by: "pull request closed without a merge" };
  const settled = requiredAllCompleted(await loadChecks());
  const seconds = WAIT_BOUNDS.merge_observation.seconds;
  if (settled.all_completed && nowMs - settled.max_completed > seconds * 1000) return { done: true, value: false, ended_by: `${seconds} seconds passed after the last required check completed with no merge`, expired: "merge_observation" };
  return { done: false, value: false };
}

export function checksProbe(checks: Obj[], only: string | null): Probe<null> {
  if (only === null) return { done: requiredAllCompleted(checks).all_completed, value: null };
  const found = checks.filter((entry) => entry.name === only && obj(entry.app).id === 15368);
  return { done: found.length > 0 && found.every((entry) => entry.status === "completed"), value: null };
}

export function bothCleanProbe(states: string[]): Probe<null> {
  return { done: states.length > 0 && states.every((state) => state === "CLEAN"), value: null, ended_by: "one poll read both pull requests CLEAN" };
}

export function phaseWindowProbe(pull: Obj, startedAtMs: number, endMs: number): Probe<null> {
  return { done: isCounted(pull) && startedAtMs >= endMs, value: null, ended_by: "a counted read started at or after the end of the window" };
}

export function approvedPhaseProbe(pull: Obj, startedAtMs: number, t2Ms: number, head: string): Probe<null> {
  return { done: isCounted(pull) && startedAtMs > t2Ms && approvedPass({ at: startedAtMs, pull }, head), value: null, ended_by: "a counted read after T2 showed the approved, mergeable state" };
}

export function reviewVisibleProbe(reviews: Obj[], head: string, state: "APPROVED" | "DISMISSED"): Probe<null> {
  return { done: reviews.some((review) => ownerReview(review, head, state)), value: null, ended_by: `a reviews read listed the ${state} review` };
}

export function disabledProbe(pull: Obj, head: string): Probe<null> {
  return { done: pull.headRefOid === head && pull.autoMergeRequest === null, value: null, ended_by: "a timeline read of H1 showed autoMergeRequest null" };
}

export function approvalRequest(pr: number, head: string): string[] {
  return ["gh", "api", `repos/${REPO}/pulls/${pr}/reviews`, "--method", "POST", "-f", "event=APPROVE", "-f", `commit_id=${head}`, "-H", API_VERSION];
}

export function mergedProbe(rest: Obj): Probe<null> {
  return { done: rest.merged === true, value: null, ended_by: "the pull request API reported merged" };
}

function runnerNeutral(contentBase64: string): string | null {
  if (contentBase64 === "") return null;
  return Buffer.from(contentBase64, "base64").toString("utf8").replace(/ubuntu-2[46]\.04/g, "ubuntu-RUNNER");
}

export function sameWorkflow(mainBase64: string, setupBase64: string): boolean {
  const main = runnerNeutral(mainBase64.replace(/\s/g, ""));
  const setup = runnerNeutral(setupBase64.replace(/\s/g, ""));
  return main !== null && setup !== null && main === setup;
}

export function suiteProbe(suites: Obj[], before: string, after: string): Probe<number | null> {
  const suite = suites.find((entry) => entry.ref === "refs/heads/tap-experiment" && entry.before_sha === before && entry.after_sha === after);
  return { done: suite !== undefined, value: suite === undefined ? null : Number(suite.id) };
}
