import { allTrue, failedNames, pred } from "./evaluate.ts";
import type { Predicate, Predicates } from "./evaluate.ts";
import { WAIT_BOUNDS, arr, now, obj, str } from "./lib.ts";
import type { Json, Ledger, Obj, WaitRecord } from "./lib.ts";

export const MEASUREMENT_NAMES: Record<number, string> = {
  1: "lab state and ruleset",
  2: "dispatch contract",
  3: "fresh proposal",
  4: "re-proposal",
  5: "strict queue",
  6: "code-owner controls",
  7: "direct-push controls",
  8: "cleanup",
};

export type MResult = { status: "pass" | "fail"; reason?: string; observed: Obj; failed_predicates?: string[] };
export type MeasurementFile = { status: "pass" | "fail" | "not_run"; reason?: string; observed: Obj | null };

export function completion(stops: string[]): Predicate {
  return pred("every planned step of the measurement ran; an early return names the step it stopped at", stops, stops.length === 0);
}

export function fail(reason: string, observed: Obj): MResult {
  return { status: "fail", reason, observed: { ...observed, predicates: { measurement_complete: completion([reason]) } as unknown as Json }, failed_predicates: ["measurement_complete"] };
}

function expiredLabel(name: string, boundSeconds: Json | undefined, lastUnreadable: Json | undefined): string {
  return `${name} (${String(boundSeconds)} seconds)${typeof lastUnreadable === "string" ? `, last poll unreadable: ${lastUnreadable}` : ""}`;
}

export function stripWait(entry: Obj): Obj {
  const { wait: _wait, log_wait: _logWait, ...rest } = entry;
  return rest;
}

export function finish(reason: string, planned: Predicates, waits: WaitRecord[], extra: Obj, commands: Json, stoppedAt: string | null, dispatchWaits: WaitRecord[] = []): MResult {
  const predicates: Predicates = { ...planned, measurement_complete: completion(stoppedAt === null ? [] : [stoppedAt]) };
  const expiredDispatch = dispatchWaits.filter((wait) => wait.outcome === "expired");
  const expired = [...expiredDispatch, ...waits.filter((wait) => wait.outcome === "expired")];
  const failed = failedNames(predicates);
  const observed: Obj = { ...extra, predicates: predicates as unknown as Json, waits: waits as unknown as Json, expired_dispatch_waits: expiredDispatch.map((wait) => wait.name), evaluated_at: now(), commands };
  if (failed.length === 0 && expired.length === 0 && allTrue(predicates)) return { status: "pass", observed };
  const parts: string[] = [];
  if (failed.length > 0) parts.push(`${reason}: ${failed.join(", ")}`);
  if (expired.length > 0) parts.push(`expired waits: ${expired.map((wait) => expiredLabel(wait.name, wait.bound_seconds, wait.last_unreadable)).join(", ")}`);
  return { status: "fail", reason: parts.join("; "), observed, failed_predicates: failed };
}

type SummaryEntry = {
  name: string;
  status: "pass" | "fail" | "not_run";
  reason: string | null;
  failed_predicates: string[];
  expired_waits: Json[];
  cause: string | null;
};

function falseKeys(value: Json | undefined, pick: (item: Json) => Json | undefined): string[] {
  return Object.entries(obj(value))
    .filter(([, item]) => pick(item) === false)
    .map(([key]) => key);
}

export function measurementOfDispatch(label: string): number | null {
  if (label === "fresh") return 3;
  if (label.startsWith("rerun-")) return 4;
  if (label.startsWith("strict-")) return 5;
  if (label.startsWith("owned-")) return 6;
  if (label === "direct-control") return 7;
  return null;
}

export function expiredDispatchWaits(dispatchFile: MeasurementFile | undefined): Record<number, Json[]> {
  const byMeasurement: Record<number, Json[]> = {};
  for (const entry of arr(dispatchFile?.observed?.dispatches).map(obj)) {
    const owner = measurementOfDispatch(str(entry.label));
    if (owner === null) continue;
    for (const wait of [obj(entry.wait), obj(entry.log_wait)]) {
      if (wait.outcome !== "expired") continue;
      const expired: Json = { name: wait.name as Json, waited_seconds: wait.waited_seconds as Json, bound_seconds: wait.bound_seconds as Json, ...(wait.last_unreadable === undefined ? {} : { last_unreadable: wait.last_unreadable as Json }) };
      (byMeasurement[owner] ??= []).push(expired);
      (byMeasurement[2] ??= []).push(expired);
    }
  }
  return byMeasurement;
}

function entryOf(number: number, files: MeasurementFile[], dispatchExpired: Json[]): SummaryEntry {
  const failedFiles = files.filter((file) => file.status === "fail");
  const failedPredicates = failedFiles.flatMap((file) => [...falseKeys(file.observed?.predicates, (item) => obj(item).value), ...falseKeys(file.observed?.assertions, (item) => item)]);
  const expired = [...dispatchExpired, ...failedFiles.flatMap((file) =>
    arr(file.observed?.waits)
      .map(obj)
      .filter((wait) => wait.outcome === "expired")
      .map((wait): Json => ({ name: wait.name as Json, waited_seconds: wait.waited_seconds as Json, bound_seconds: wait.bound_seconds as Json, ...(wait.last_unreadable === undefined ? {} : { last_unreadable: wait.last_unreadable as Json }) })),
  )];
  const status = failedFiles.length > 0 || dispatchExpired.length > 0 ? "fail" : files.some((file) => file.status === "not_run") ? "not_run" : "pass";
  const reasons = files.filter((file) => file.status !== "pass").map((file) => str(file.reason));
  const parts: string[] = [];
  if (failedPredicates.length > 0) parts.push(`failed predicates: ${failedPredicates.join(", ")}`);
  if (expired.length > 0) parts.push(`expired waits: ${expired.map((wait) => expiredLabel(str(obj(wait).name), obj(wait).bound_seconds, obj(wait).last_unreadable)).join(", ")}`);
  if (status === "fail" && parts.length === 0) parts.push(reasons.filter((reason) => reason !== "").join("; "));
  return {
    name: MEASUREMENT_NAMES[number] ?? "",
    status,
    reason: reasons.length === 0 ? null : reasons.join("; "),
    failed_predicates: failedPredicates,
    expired_waits: expired,
    cause: status === "fail" ? parts.join("; ") : null,
  };
}

export function summarize(files: Record<number, MeasurementFile[]>, context: { continued_past: number[]; deviations: Json[]; summarized_at: string }): Obj {
  const entries: Record<string, SummaryEntry> = {};
  const dispatchExpired = expiredDispatchWaits(files[2]?.[0]);
  for (const number of Object.keys(MEASUREMENT_NAMES).map(Number)) entries[String(number)] = entryOf(number, files[number] ?? [{ status: "not_run", reason: "no evidence file was written", observed: null }], dispatchExpired[number] ?? []);
  const numbers = Object.keys(entries).map(Number);
  const failed = numbers.filter((number) => entries[String(number)]!.status === "fail");
  const notRun = numbers.filter((number) => entries[String(number)]!.status === "not_run");
  return {
    verdict: failed.length === 0 && notRun.length === 0 ? "PASS" : "FAIL",
    first_failed_measurement: failed[0] ?? null,
    failed_measurements: failed,
    not_run_measurements: notRun,
    continued_past: context.continued_past,
    deviations: context.deviations,
    measurements: entries as unknown as Json,
    bounds: Object.fromEntries(Object.entries(WAIT_BOUNDS).map(([key, bound]) => [key, { seconds: bound.seconds, applies_to: bound.applies_to }])),
    summarized_at: context.summarized_at,
  };
}

export function duplicateWaits(files: Json[]): string[] {
  const seen = new Map<string, number>();
  const walk = (value: Json): void => {
    if (Array.isArray(value)) {
      value.forEach(walk);
      return;
    }
    if (value === null || typeof value !== "object") return;
    if (typeof value.name === "string" && typeof value.started_at === "string" && typeof value.waited_seconds === "number" && typeof value.outcome === "string") {
      const key = `${value.name}@${value.started_at}`;
      seen.set(key, (seen.get(key) ?? 0) + 1);
      return;
    }
    Object.values(value).forEach(walk);
  };
  files.forEach(walk);
  return [...seen.entries()].filter(([, count]) => count > 1).map(([key]) => key);
}

type DispatchSteps = Record<string, Json>;

export function dispatchStatus(steps: DispatchSteps): { status: "pass" | "fail" | "not_run"; reason?: string } {
  const keys = Object.keys(steps).filter((key) => key.startsWith("post:"));
  if (keys.length === 0) return { status: "not_run", reason: "Measurement 1 failed or a prerequisite failed before any dispatch." };
  const first = obj(steps[keys[0]!]);
  if (first.accepted !== true) return { status: "fail", reason: `the first dispatch was not accepted (HTTP ${String(first.http_status)})` };
  for (const key of keys) {
    const label = key.slice(5);
    const post = obj(steps[key]);
    if (post.accepted !== true) return { status: "fail", reason: `dispatch ${label} was not accepted (HTTP ${String(post.http_status)})` };
    const done = steps[`done:${label}`];
    if (done === undefined) return { status: "fail", reason: `dispatch ${label} has no terminal result` };
    if (obj(obj(done).wait).outcome === "expired" || obj(obj(done).log_wait).outcome === "expired" || obj(done).status !== "completed") return { status: "fail", reason: `dispatch ${label} did not reach a terminal result within its wait` };
  }
  return { status: "pass" };
}

export function dispatchEntries(steps: DispatchSteps, receipt: (label: string) => { argv: string[]; exit_code: number; stdout: string; stderr: string; body: Json } | null): Json[] {
  return Object.keys(steps)
    .filter((key) => key.startsWith("post:"))
    .map((key): Json => {
      const label = key.slice(5);
      const post = obj(steps[key]);
      const doneValue = steps[`done:${label}`];
      const done = doneValue === undefined ? null : obj(doneValue);
      const rec = receipt(label);
      return {
        label,
        argv: rec?.argv ?? null,
        exit_code: rec?.exit_code ?? null,
        http_status: post.http_status ?? null,
        body: rec?.body ?? null,
        raw: rec?.stdout ?? null,
        stderr: rec?.stderr ?? null,
        accepted: post.accepted ?? false,
        run: done === null ? null : { id: done.run_id as Json, event: done.event as Json, head_sha: done.head_sha as Json, status: done.status as Json, conclusion: done.conclusion as Json, created_at: done.created_at as Json },
        wait: done === null ? null : (done.wait as Json),
        log_wait: done === null ? null : (done.log_wait as Json),
        record: done === null ? null : (done.record as Json),
      };
    });
}

export function dispatchFile(entries: Json[], failedAt: number | null, stoppedAt: string | null): Json {
  const first = obj(entries[0]);
  return { first_dispatch: entries.length === 0 ? null : { label: first.label as Json, http_status: first.http_status as Json, body: first.body as Json, accepted: first.accepted as Json }, dispatches: entries, failed_at_measurement: failedAt, predicates: { measurement_complete: completion(stoppedAt === null ? [] : [stoppedAt]) } as unknown as Json };
}

const CACHED_AFTER_MEASUREMENTS = ["queue-times", "cleanup"];

export function continuePast(ledger: Ledger, measurement: number, reason: string, at: string): Ledger {
  if (!Number.isInteger(measurement) || measurement < 3 || measurement > 6) throw new Error("continue-past accepts a measurement from 3 to 6");
  if (reason.trim() === "") throw new Error("continue-past requires a reason");
  const list = arr(ledger.intents.continue_past) as number[];
  if (!list.includes(measurement)) list.push(measurement);
  ledger.intents.continue_past = list;
  const deviations = arr(ledger.intents.deviations).map(obj);
  if (!deviations.some((entry) => entry.kind === "continue_past" && entry.measurement === measurement)) deviations.push({ kind: "continue_past", measurement, reason, at });
  ledger.intents.deviations = deviations;
  for (const name of CACHED_AFTER_MEASUREMENTS) delete ledger.steps[name];
  return ledger;
}
