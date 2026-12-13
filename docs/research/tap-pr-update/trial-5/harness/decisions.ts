import { parseRecord, requiredAllCompleted } from "./evaluate.ts";
import type { Read } from "./evaluate.ts";
import { approvalAllowed, approvedPass, isCounted, ownerReview } from "./evaluate-owned.ts";
import { API_VERSION, BASE_BRANCH, REPO, WAIT_BOUNDS, obj, waitFor } from "./lib.ts";
import { dispatchStatus } from "./report.ts";
import type { Clock, CommandRecord, Json, Obj, WaitBound, WaitRecord } from "./lib.ts";

export type Probe<T> = { done: boolean; value: T; ended_by?: string; expired?: WaitBound; unreadable?: string };
export type Approval = { approved: false } | { approved: true; record: CommandRecord };

export async function approveWhenAllowed(cmds: CommandRecord[], approve: () => Promise<CommandRecord>): Promise<Approval> {
  if (!approvalAllowed(cmds)) return { approved: false };
  return { approved: true, record: await approve() };
}

export function withValue<T, V>(decision: Probe<T>, value: V): Probe<V> {
  return { ...decision, value };
}

export function terminalProbe(read: Obj): Probe<Obj> {
  return { done: read.status === "completed", value: read };
}

export function dispatchProbe(state: Obj): Probe<Obj> {
  return { done: state.status === "completed", value: state };
}

export async function mergeProbe(rest: Obj, loadChecks: () => Promise<Read<Obj[]>>, nowMs: number, window: "merge_observation" | "queue"): Promise<Probe<boolean>> {
  if (rest.merged === true) return { done: true, value: true, ended_by: "pull request merged" };
  if (rest.state === "closed") return { done: true, value: false, ended_by: "pull request closed without a merge" };
  if (window === "queue") return { done: false, value: false };
  const checks = await loadChecks();
  if (!checks.ok) return { done: false, value: false, unreadable: checks.reason };
  const settled = requiredAllCompleted(checks.value);
  const seconds = WAIT_BOUNDS.merge_observation.seconds;
  if (settled.all_completed && nowMs - settled.max_completed > seconds * 1000) return { done: true, value: false, ended_by: `${seconds} seconds passed after the last required check completed with no merge`, expired: "merge_observation" };
  return { done: false, value: false };
}

export function checksProbe(read: Read<Obj[]>, only: string | null): Probe<null> {
  if (!read.ok) return { done: false, value: null, unreadable: read.reason };
  const checks = read.value;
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

export function reviewVisibleProbe(read: Read<Obj[]>, head: string, state: "APPROVED" | "DISMISSED"): Probe<null> {
  if (!read.ok) return { done: false, value: null, unreadable: read.reason };
  return { done: read.value.some((review) => ownerReview(review, head, state)), value: null, ended_by: `a reviews read listed the ${state} review` };
}

export function disabledProbe(pull: Obj, head: string, secondsSinceRunCompleted: number): Probe<null> {
  const bound = WAIT_BOUNDS.reporting.seconds;
  if (!(secondsSinceRunCompleted <= bound)) return { done: true, value: null, ended_by: `the request was not confirmed disabled within ${bound} seconds of the run completing`, expired: "reporting" };
  return { done: pull.headRefOid === head && pull.autoMergeRequest === null, value: null, ended_by: "a timeline read of H1 showed autoMergeRequest null" };
}

export function approvalRequest(pr: number, head: string): string[] {
  return ["gh", "api", `repos/${REPO}/pulls/${pr}/reviews`, "--method", "POST", "-f", "event=APPROVE", "-f", `commit_id=${head}`, "-H", API_VERSION];
}

export function logProbe(rec: CommandRecord, runCompleted: boolean): Probe<CommandRecord> {
  return { done: !runCompleted || parseRecord(rec.stdout) !== null, value: rec, ended_by: "the job log showed its RECORD line, or the run is not completed and has no log to wait for" };
}

export type WatchdogState = { finished: boolean; heartbeatAgeSeconds: number | null };
export type WatchdogVerdict = "finished" | "stale" | "waiting";

export function watchdogVerdict(state: WatchdogState, staleSeconds: number): WatchdogVerdict {
  if (state.finished) return "finished";
  return state.heartbeatAgeSeconds !== null && state.heartbeatAgeSeconds > staleSeconds ? "stale" : "waiting";
}

export function watchdogProbe(state: WatchdogState, staleSeconds: number): Probe<WatchdogVerdict> {
  const verdict = watchdogVerdict(state, staleSeconds);
  return { done: verdict !== "waiting", value: verdict, ended_by: `the watchdog saw ${verdict}` };
}

export function recoveredProbe(state: WatchdogState, staleSeconds: number): Probe<WatchdogVerdict> {
  const verdict = watchdogVerdict(state, staleSeconds);
  return { done: verdict !== "stale", value: verdict, ended_by: `the heartbeat is ${verdict === "finished" ? "finished" : "fresh again"}` };
}

export function mergedProbe(rest: Obj): Probe<null> {
  return { done: rest.merged === true, value: null, ended_by: "the pull request API reported merged" };
}

function runnerNeutral(contentBase64: string, label: RegExp): string | null {
  if (contentBase64 === "") return null;
  return Buffer.from(contentBase64, "base64").toString("utf8").replace(label, "ubuntu-RUNNER");
}

export function sameWorkflow(mainBase64: string, setupBase64: string): boolean {
  const main = runnerNeutral(mainBase64.replace(/\s/g, ""), /ubuntu-26\.04/g);
  const setup = runnerNeutral(setupBase64.replace(/\s/g, ""), /ubuntu-2[46]\.04/g);
  return main !== null && setup !== null && main === setup;
}

export function deletableBranch(branch: string, sha: string, confirmedHead: string): boolean {
  return branch === BASE_BRANCH || (confirmedHead !== "" && sha === confirmedHead);
}

export type Inventory = { ok: true; refs: Obj[] } | { ok: false; reason: string };

export function refInventory(rec: CommandRecord, branch: string): Inventory {
  if (rec.exit_code !== 0) return { ok: false, reason: `the matching-refs read for ${branch} exited ${rec.exit_code}` };
  let value: Json;
  try {
    value = JSON.parse(rec.stdout) as Json;
  } catch {
    return { ok: false, reason: `the matching-refs read for ${branch} did not return JSON` };
  }
  if (!Array.isArray(value) || !value.every((entry) => typeof entry === "object" && entry !== null && !Array.isArray(entry))) return { ok: false, reason: `the matching-refs read for ${branch} did not return a list of refs` };
  return { ok: true, refs: (value as Obj[]).filter((entry) => entry.ref === `refs/heads/${branch}`) };
}

export async function createBaseBranch(create: () => Promise<CommandRecord>, recordForCleanup: () => void): Promise<boolean> {
  const created = await create();
  if (created.exit_code !== 0) return false;
  recordForCleanup();
  return true;
}

export function headOf(rec: CommandRecord): string {
  try {
    const sha = obj(obj(JSON.parse(rec.stdout) as Json).object).sha;
    return rec.exit_code === 0 && typeof sha === "string" ? sha : "";
  } catch {
    return "";
  }
}

export function isOnlyCodeownersChange(compare: Obj): boolean {
  const files = Array.isArray(compare.files) ? compare.files.map((file) => obj(file).filename) : [];
  return compare.ahead_by === 1 && compare.behind_by === 0 && files.length === 1 && files[0] === "CODEOWNERS";
}

export function nextStop(failedAt: number | null, steps: Record<string, Json>): number | null {
  if (failedAt !== null) return failedAt;
  return dispatchStatus(steps).status === "fail" ? 2 : null;
}

export async function confirmTerminal(o: { id: number; read: () => Promise<Obj>; cancel: () => Promise<unknown>; forceCancel: () => Promise<unknown>; clock?: Clock }): Promise<{ state: Obj; waits: WaitRecord[] }> {
  let state = await o.read();
  if (state.status === "completed") return { state, waits: [] };
  const confirm = async (name: string, measures: string): Promise<WaitRecord> => {
    const result = await waitFor<Obj>({
      name,
      measures,
      intervalMs: 5_000,
      bound: "cancel_confirm",
      clock: o.clock,
      probe: async () => {
        const read = await o.read();
        return terminalProbe(read);
      },
    });
    state = result.value;
    return result.wait;
  };
  await o.cancel();
  const waits = [await confirm(`cleanup:cancel:${o.id}`, "seconds from the cancel request until the run reports completed")];
  if (waits[0]!.outcome === "satisfied") return { state, waits };
  await o.forceCancel();
  waits.push(await confirm(`cleanup:force-cancel:${o.id}`, "seconds from the force-cancel request until the run reports completed"));
  return { state, waits };
}

export function suiteProbe(read: Read<Obj[]>, before: string, after: string): Probe<number | null> {
  if (!read.ok) return { done: false, value: null, unreadable: read.reason };
  const suite = read.value.find((entry) => entry.ref === "refs/heads/tap-experiment" && entry.before_sha === before && entry.after_sha === after);
  return { done: suite !== undefined, value: suite === undefined ? null : Number(suite.id) };
}
