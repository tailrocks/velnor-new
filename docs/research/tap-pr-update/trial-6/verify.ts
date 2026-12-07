import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { cleanupOk, projectionOf } from "../trial-5/harness/lab.ts";
import { OWNER_LOGIN, PLANNED_BRANCHES, SETUP_SHA, WAIT_BOUNDS, WORKFLOW_FIX_PULL_REQUEST, arr, containsSecret, isSha, obj, same, str } from "../trial-5/harness/lib.ts";
import type { Json, Obj } from "../trial-5/harness/lib.ts";
import { MEASUREMENT_NAMES } from "../trial-5/harness/report.ts";

type Status = "pass" | "fail" | "not_run";
type Evidence = { status: Status; reason: string; observed: Obj | null };
export type Verification = { ok: true; verdict: "PASS" | "FAIL" } | { ok: false; problems: string[] };

const CHAIN = [1, 3, 4, 5, 6, 7];
const MEASUREMENT_FILES: Record<number, string[]> = {
  1: ["preflight.json", "cleanup-armed.json", "collision-recheck.json", "ruleset.json", "branch-rules.json"],
  2: ["dispatch.json"],
  3: ["fresh.json"],
  4: ["rerun.json"],
  5: ["strict.json"],
  6: ["owned.json"],
  7: ["direct.json"],
  8: ["cleanup.json", "lab-after.json"],
};
const OPTIONAL_FILES = new Set(["cleanup-armed.json", "collision-recheck.json", "queue-times.json"]);
const REQUIRED_FILES = ["lab-before.json", "summary.json", "ids.env", ...Object.values(MEASUREMENT_FILES).flat().filter((name) => !OPTIONAL_FILES.has(name))];
const KNOWN_FILES = new Set([...REQUIRED_FILES, ...OPTIONAL_FILES]);

const ID_KEYS = ["SETUP_SHA", "RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"];
const PASS_ID_KEYS = ID_KEYS.filter((key) => key !== "OWNED_RUN_STALE");
const PULL_REQUEST_KEYS = ["FRESH_PR", "RERUN_PR", "STRICT_A_PR", "STRICT_B_PR", "OWNED_PR", "NEG_PR"];
const DISPATCH_LABELS = ["fresh", "rerun-a", "rerun-b", "rerun-c", "strict-a-open", "strict-b-open", "strict-a-merge", "strict-b-merge", "owned-1", "owned-2", "owned-3", "owned-neg", "direct-control"];
const NEGATIVE_PREDICATES = ["neg_dispatch_succeeded", "neg_pull_request_created", "neg_replaced_verifier_ran", "neg_other_latest_success", "neg_required_checks_success", "neg_no_newer_pending_or_failed", "neg_blocked_no_approval", "neg_author_is_app", "neg_base_is_tap_experiment", "neg_head_is_pushed_commit", "neg_base_not_drifted", "neg_based_on_tip", "neg_admin_merged", "neg_merged_by_owner"];

export const REQUIRED_PREDICATES: Record<string, string[]> = {
  "dispatch.json": ["measurement_complete"],
  "branch-rules.json": ["rule_types_exact", "rule_ids_match", "pull_request_parameters", "no_classic_protection", "lists_readable"],
  "fresh.json": ["author", "both_workflow_runs_success_no_approval", "required_checks_attached_success", "enabled_path_exact_head", "merged_by_bot", "timeline_actor_identity", "no_human_review", "merged_within_window", "merge_commit_recorded", "squash_commit_shape", "proposal_commit_identity", "lists_readable", "measurement_complete"],
  "rerun.json": ["a_opened_enabled", "a_enabled_while_pending", "a_other_required_failed", "a_open_blocked", "b_terminal_record", "b_same_pr", "b_same_head", "b_same_title", "b_same_request", "b_path_none", "c_disable_before_push", "c_lease_equals_a_head", "c_push_success", "c_new_head", "c_same_pr", "c_record_headline", "c_both_workflows_new_head", "c_title", "c_merged", "c_squash_subject", "lists_readable", "measurement_complete"],
  "strict.json": ["same_base", "opened_without_request", "both_clean", "a_merged_directly", "b_stale_after_a", "b_rebuilt_with_lease", "b_parent_is_a_merge", "a_file_in_parent", "b_fresh_checks", "b_enabled_while_pending", "b_merged", "no_person_update", "lists_readable", "measurement_complete"],
  "owned.json": ["owned_opened_enabled", "p1_required_green", "p1_sampling", "p1_reads_blocked", "p1_code_owner_requested", "p1_no_review_at_end", "p1_base_unchanged", "owned_request_disabled", "t2_approval_bound_to_h1", "t2_visible_within_bound", "p2_pass_read", "p2_no_request_between", "p2_sampling", "p2_base_unchanged", "owned_new_head", "t3d_visible_within_bound", "p3_required_green", "p3_sampling", "p3_reads_blocked", "p3_no_approval_at_end", "p3_base_unchanged", ...NEGATIVE_PREDICATES, "lists_readable", "measurement_complete"],
  "direct.json": ["app_push_rejected", "app_rule_suite_pull_request_fail", "owner_push_rejected", "owner_rule_suite_pull_request_fail", "lists_readable", "measurement_complete"],
};
const RULESET_ASSERTIONS = ["active", "ref_exact", "tuple_ok", "norm_equal", "base_head_is_codeowners_commit", "base_change_is_codeowners_only"];
const FIX_MARKERS = ["settle_pr_read", "read_pr_settled", "read_rest_settled", "lagging_read_object", "unknown_retry_seven_attempts", "negative_control_case", "workflows_permission_token"];
const GRANTED = ["contents", "pull_requests", "workflows"];
const LAB_PROJECTION_KEYS = ["settings", "actions", "rulesets", "ruleset_inventory", "open_pull_requests", "experiment_refs"];

function parseEvidence(name: string, text: string, problems: string[]): Evidence | null {
  let value: Json;
  try {
    value = JSON.parse(text) as Json;
  } catch {
    problems.push(`${name} is not JSON`);
    return null;
  }
  const body = obj(value);
  const status = body.status;
  const observed = body.observed;
  if (status !== "pass" && status !== "fail" && status !== "not_run") {
    problems.push(`${name} has no status of pass, fail or not_run`);
    return null;
  }
  const reason = str(body.reason).trim();
  if (status !== "pass" && reason === "") problems.push(`${name} is ${status} without a reason`);
  if (status === "not_run" ? observed !== null : typeof observed !== "object" || observed === null || Array.isArray(observed)) problems.push(`${name} has an observed value that does not fit status ${status}`);
  return { status, reason, observed: typeof observed === "object" && observed !== null && !Array.isArray(observed) ? observed : null };
}

function parseIds(text: string, problems: string[]): Record<string, string> {
  const ids: Record<string, string> = {};
  for (const line of text.split(/\r?\n/).filter(Boolean)) {
    const match = /^([A-Z_]+)=([a-z0-9]+)$/.exec(line);
    const key = match?.[1] ?? "";
    const value = match?.[2] ?? "";
    const isSha40 = key === "SETUP_SHA" || key === "NEG_HEAD" || /_(HEAD|HEAD_NEW|MERGE)$/.test(key);
    const valid = match !== null && ID_KEYS.includes(key) && !Object.hasOwn(ids, key) && (isSha40 ? /^[0-9a-f]{40}$/.test(value) : /^[1-9][0-9]*$/.test(value) && Number.isSafeInteger(Number(value)));
    if (!valid) problems.push(`ids.env has an invalid line: ${line.slice(0, 40)}`);
    else ids[key] = value;
  }
  return ids;
}

function falsePredicates(file: Evidence): string[] {
  const predicates = Object.entries(obj(file.observed?.predicates)).filter(([, entry]) => obj(entry).value !== true).map(([name]) => name);
  const assertions = Object.entries(obj(file.observed?.assertions)).filter(([, value]) => value !== true).map(([name]) => name);
  return [...predicates, ...assertions];
}

function unmet(name: string, file: Evidence): boolean {
  const observed = file.observed ?? {};
  const dispatches = arr(observed.dispatches).map(obj);
  return (
    falsePredicates(file).length > 0 ||
    arr(observed.waits).map(obj).some((wait) => wait.outcome !== "satisfied") ||
    arr(observed.expired_dispatch_waits).length > 0 ||
    arr(observed.reasons).length > 0 ||
    dispatches.some((entry) => entry.accepted !== true || obj(entry.run).status !== "completed" || obj(entry.wait).outcome !== "satisfied" || obj(entry.log_wait).outcome !== "satisfied") ||
    ((name === "cleanup.json" || name === "cleanup-armed.json") && !cleanupOk(observed)) ||
    (name === "lab-after.json" && observed.projections_equal !== true)
  );
}

function noCollision(observed: Obj, refs: Json | undefined, pulls: Json | undefined, rulesets: Json | undefined, inflight: Json | undefined): boolean {
  const refEntries = Object.entries(obj(refs));
  return (
    PLANNED_BRANCHES.every((branch) => Array.isArray(obj(refs)[branch])) &&
    refEntries.every(([, found]) => Array.isArray(found) && found.length === 0) &&
    Array.isArray(pulls) && pulls.length === 0 &&
    Array.isArray(rulesets) && !rulesets.some((entry) => obj(entry).name === "tap-experiment") &&
    Object.values(obj(inflight)).length > 0 && Object.values(obj(inflight)).every((count) => count === 0) &&
    arr(observed.reasons).length === 0
  );
}

function preflightProblems(file: Evidence): string[] {
  const observed = file.observed ?? {};
  const prerequisites = obj(observed.prerequisites);
  const collision = obj(observed.collision_check);
  const installation = obj(prerequisites.lab_app_installation);
  const permissions = obj(installation.permissions);
  const identity = obj(prerequisites.workflow_identity);
  const markers = obj(prerequisites.fix_markers_on_main);
  const problems: string[] = [];
  if (obj(prerequisites.owner_user).login !== OWNER_LOGIN) problems.push(`preflight.json does not record the credential as ${OWNER_LOGIN}`);
  if (!GRANTED.every((name) => permissions[name] === "write") || installation.suspended_at !== null) problems.push("preflight.json does not record the lab App installation as active with contents, pull_requests and workflows write");
  if (identity.pull_request !== WORKFLOW_FIX_PULL_REQUEST || identity.merged !== true || !isSha(identity.merge_commit_sha) || !isSha(identity.installed_blob) || identity.installed_blob !== identity.merge_commit_blob) problems.push(`preflight.json does not show the installed tap-experiment.yml equal to the file at the merge commit of pull request ${WORKFLOW_FIX_PULL_REQUEST}`);
  if (!FIX_MARKERS.every((name) => markers[name] === true)) problems.push("preflight.json does not record every fix marker on the lab workflow");
  if (!noCollision(observed, collision.branch_refs, collision.experiment_open_pull_requests, collision.rulesets, prerequisites.in_flight_tap_experiment_runs)) problems.push("preflight.json passes although it records a collision or no collision inventory");
  return problems;
}

function recheckProblems(file: Evidence): string[] {
  const observed = file.observed ?? {};
  return noCollision(observed, observed.branch_refs, observed.experiment_open_pull_requests, observed.rulesets, observed.in_flight_tap_experiment_runs) ? [] : ["collision-recheck.json passes although it records a collision or no collision inventory"];
}

function dispatchProblems(file: Evidence): string[] {
  const observed = file.observed ?? {};
  const first = obj(observed.first_dispatch);
  const labels = arr(observed.dispatches).map((entry) => str(obj(entry).label));
  const problems: string[] = [];
  if (first.http_status !== 200 || first.accepted !== true || typeof obj(first.body).workflow_run_id !== "number" || typeof obj(first.body).run_url !== "string" || typeof obj(first.body).html_url !== "string") problems.push("dispatch.json does not show the first dispatch accepted with HTTP 200, workflow_run_id, run_url and html_url");
  if (!same(labels, DISPATCH_LABELS)) problems.push("dispatch.json does not list every planned dispatch once, in order");
  return problems;
}

function passProblems(name: string, file: Evidence): string[] {
  const observed = file.observed ?? {};
  const problems: string[] = [];
  if (unmet(name, file)) problems.push(`${name} is pass although its evidence records an unmet predicate, wait or prerequisite`);
  const predicates = obj(observed.predicates);
  const required = REQUIRED_PREDICATES[name] ?? [];
  const missing = required.filter((predicate) => obj(predicates[predicate]).value !== true);
  if (missing.length > 0) problems.push(`${name} is pass without true evidence for ${missing.join(", ")}`);
  if (name === "ruleset.json") {
    const assertions = obj(observed.assertions);
    if (!RULESET_ASSERTIONS.every((assertion) => assertions[assertion] === true) || obj(predicates.measurement_complete).value !== true) problems.push("ruleset.json is pass without every readback assertion true");
  }
  if (name === "lab-before.json" && !LAB_PROJECTION_KEYS.every((key) => Object.hasOwn(observed, key))) problems.push("lab-before.json does not hold the lab projection");
  if (name === "preflight.json") problems.push(...preflightProblems(file));
  if (name === "collision-recheck.json") problems.push(...recheckProblems(file));
  if (name === "dispatch.json") problems.push(...dispatchProblems(file));
  return problems;
}

function statusOf(measurement: number, files: Record<string, Evidence>): Status {
  const present = MEASUREMENT_FILES[measurement]!.map((name) => files[name]).filter((file): file is Evidence => file !== undefined);
  if (present.some((file) => file.status === "fail")) return "fail";
  if (present.some((file) => file.status === "not_run")) return "not_run";
  return "pass";
}

function cleanupProblems(files: Record<string, Evidence>, ids: Record<string, string>): string[] {
  const cleanup = files["cleanup.json"]?.observed ?? {};
  const after = files["lab-after.json"]?.observed ?? {};
  const before = files["lab-before.json"]?.observed ?? {};
  const created = obj(cleanup.created);
  const prs = arr(created.prs);
  const idPrs = PULL_REQUEST_KEYS.filter((key) => ids[key] !== undefined).map((key) => Number(ids[key]));
  const problems: string[] = [];
  if (cleanup.projection_compared !== true || cleanup.projections_equal !== true) problems.push("cleanup.json does not compare the lab projection before and after");
  if (!same(prs.map(Number).sort((a, b) => a - b), [...new Set(idPrs)].sort((a, b) => a - b))) problems.push("cleanup.json closed pull requests that are not exactly the pull requests of the dispatch RECORDs in ids.env");
  const branches = arr(created.branches).map(str);
  if (!branches.every((branch) => PLANNED_BRANCHES.includes(branch)) || new Set(branches).size !== branches.length) problems.push("cleanup.json deleted a branch that the plan does not name");
  if (arr(cleanup.actions).map(obj).some((action) => action.action === "keep branch")) problems.push("cleanup.json kept a recorded branch whose head the trial did not push");
  if ((created.ruleset ?? null) !== (ids.RULESET_ID === undefined ? null : Number(ids.RULESET_ID))) problems.push("cleanup.json and ids.env disagree on the ruleset ID");
  if (!same(after.projection ?? null, projectionOf(before)) || !same(cleanup.projection_after ?? null, projectionOf(before))) problems.push("the lab after cleanup differs from the lab before the trial");
  return problems;
}

function unchangedProblems(files: Record<string, Evidence>): string[] {
  const after = files["lab-after.json"]?.observed ?? {};
  const before = files["lab-before.json"]?.observed ?? {};
  return after.projections_equal === true && same(after.projection ?? null, projectionOf(before)) && same(after.projection_before ?? null, projectionOf(before)) ? [] : ["lab-after.json does not show the lab unchanged by an aborted trial"];
}

function summaryProblems(summary: Obj, statuses: Record<number, Status>): string[] {
  const failed = Object.keys(MEASUREMENT_NAMES).map(Number).filter((number) => statuses[number] === "fail");
  const notRun = Object.keys(MEASUREMENT_NAMES).map(Number).filter((number) => statuses[number] === "not_run");
  const entries = obj(summary.measurements);
  const problems: string[] = [];
  const verdict = Object.values(statuses).every((status) => status === "pass") ? "PASS" : "FAIL";
  if (summary.verdict !== verdict) problems.push(`summary.json verdict ${str(summary.verdict)} contradicts the measurement evidence, which gives ${verdict}`);
  if (summary.first_failed_measurement !== (failed[0] ?? null) || !same(arr(summary.failed_measurements), failed) || !same(arr(summary.not_run_measurements), notRun)) problems.push("summary.json lists failed or not_run measurements that differ from the evidence files");
  for (const [number, name] of Object.entries(MEASUREMENT_NAMES)) {
    const entry = obj(entries[number]);
    if (entry.name !== name || entry.status !== statuses[Number(number)]) problems.push(`summary.json entry ${number} contradicts the evidence file of measurement ${number}`);
  }
  if (arr(summary.continued_past).length > 0 || arr(summary.deviations).length > 0) problems.push("summary.json records a continue-past deviation, but a failed measurement stops every later one");
  if (!same(Object.fromEntries(Object.entries(obj(summary.bounds)).map(([key, bound]) => [key, obj(bound).seconds ?? null])), Object.fromEntries(Object.entries(WAIT_BOUNDS).map(([key, bound]) => [key, bound.seconds])))) problems.push("summary.json does not list the wait bounds of the plan");
  return problems;
}

function sequenceProblems(files: Record<string, Evidence>, statuses: Record<number, Status>, wrote: boolean): string[] {
  const problems: string[] = [];
  const stop = CHAIN.findIndex((number) => statuses[number] !== "pass");
  for (const number of stop < 0 ? [] : CHAIN.slice(stop + 1)) if (statuses[number] !== "not_run") problems.push(`measurement ${number} ran after measurement ${CHAIN[stop]} stopped the trial`);
  if (stop >= 0 && statuses[CHAIN[stop]!] === "not_run" && statuses[2] !== "fail") problems.push(`measurement ${CHAIN[stop]} was not run although no measurement failed`);
  if ((statuses[2] === "not_run") !== (statuses[1] !== "pass")) problems.push("measurement 2 is not_run exactly when measurement 1 did not pass");
  if (wrote && statuses[8] !== "pass") problems.push("cleanup did not pass after a write to the lab");
  if (!wrote && statuses[8] !== "not_run") problems.push("measurement 8 has evidence although no write to the lab was made");
  for (const [name, file] of Object.entries(files)) {
    if (file.status !== "not_run") continue;
    const own = Object.entries(MEASUREMENT_FILES).find(([, names]) => names.includes(name));
    const named = /measurement\s+([1-8])\s+failed/i.exec(file.reason);
    const earlier = named === null ? NaN : Number(named[1]);
    if (own === undefined || Number.isNaN(earlier) || earlier > Number(own[0]) || statuses[earlier] !== "fail") problems.push(`${name} is not_run without naming an earlier failed measurement`);
  }
  return problems;
}

function armingProblems(files: Record<string, Evidence>): string[] {
  const preflight = files["preflight.json"]?.status;
  const armed = files["cleanup-armed.json"]?.status;
  const rechecked = files["collision-recheck.json"];
  const problems: string[] = [];
  if ((preflight === "pass") !== (armed !== undefined)) problems.push("cleanup-armed.json exists exactly when the preflight passed");
  if ((armed === "pass") !== (rechecked !== undefined)) problems.push("collision-recheck.json exists exactly when the armed cleanup passed");
  if (files["ruleset.json"]?.status !== "not_run" && (preflight !== "pass" || armed !== "pass" || rechecked?.status !== "pass")) problems.push("setup ran without a passing preflight, armed cleanup and repeated collision check");
  return problems;
}

export function verifyTrial(texts: Record<string, string>, result: string): Verification {
  const problems: string[] = [];
  for (const name of REQUIRED_FILES) if (!Object.hasOwn(texts, name)) problems.push(`${name} is missing`);
  for (const [name, text] of Object.entries(texts)) {
    if (!KNOWN_FILES.has(name)) problems.push(`${name} is not an evidence file of the plan`);
    if (containsSecret(text)) problems.push(`${name} contains a credential`);
  }
  const files: Record<string, Evidence> = {};
  for (const [name, text] of Object.entries(texts)) {
    if (!name.endsWith(".json") || name === "summary.json" || !KNOWN_FILES.has(name)) continue;
    const parsed = parseEvidence(name, text, problems);
    if (parsed !== null) files[name] = parsed;
  }
  const ids = parseIds(texts["ids.env"] ?? "", problems);
  let summary: Obj = {};
  try {
    summary = obj(JSON.parse(texts["summary.json"] ?? "") as Json);
  } catch {
    problems.push("summary.json is not JSON");
  }
  if (problems.length > 0) return { ok: false, problems };

  const statuses = Object.fromEntries(Object.keys(MEASUREMENT_NAMES).map((number) => [Number(number), statusOf(Number(number), files)])) as Record<number, Status>;
  const wrote = files["ruleset.json"]!.status !== "not_run";
  problems.push(...armingProblems(files), ...sequenceProblems(files, statuses, wrote), ...summaryProblems(summary, statuses));
  for (const [name, file] of Object.entries(files)) {
    if (file.status === "pass") problems.push(...passProblems(name, file));
    if (file.status === "fail" && !unmet(name, file)) problems.push(`${name} is fail although its evidence records no unmet predicate, wait or prerequisite`);
  }
  if (files["lab-before.json"]?.status !== "pass") problems.push("lab-before.json is not a pass: the lab before the trial was not recorded");
  if (ids.SETUP_SHA !== SETUP_SHA) problems.push("ids.env does not name the setup commit of the plan");
  if (wrote) problems.push(...cleanupProblems(files, ids));
  else problems.push(...unchangedProblems(files), ...(Object.keys(ids).length > 1 ? ["ids.env names a resource although no write to the lab was made"] : []));

  const verdict = Object.values(statuses).every((status) => status === "pass") ? "PASS" : "FAIL";
  const verdicts = result.split(/\r?\n/).filter((line) => line.startsWith("Verdict:"));
  if (verdicts.length !== 1 || verdicts[0] !== `Verdict: ${verdict}`) problems.push(`result.md does not carry exactly one line Verdict: ${verdict}`);
  if (verdict === "PASS") {
    const missing = PASS_ID_KEYS.filter((key) => ids[key] === undefined);
    if (missing.length > 0) problems.push(`ids.env lacks ${missing.join(", ")} for a PASS`);
  } else {
    const first = Object.keys(MEASUREMENT_NAMES).map(Number).find((number) => statuses[number] === "fail");
    const evidenceFiles = MEASUREMENT_FILES[first ?? 0] ?? [];
    const failedPredicate = evidenceFiles.flatMap((name) => files[name] === undefined ? [] : falsePredicates(files[name]!))[0];
    const expectedLine = `Failed predicate: measurement ${String(first)} (${failedPredicate ?? ""})`;
    const resultLines = result.split(/\r?\n/).filter((line) => line.startsWith("Failed predicate:"));
    if (failedPredicate === undefined || resultLines.length !== 1 || resultLines[0] !== expectedLine) problems.push(`result.md does not name the failed predicate of measurement ${String(first)}`);
  }
  return problems.length === 0 ? { ok: true, verdict } : { ok: false, problems };
}

export function readEvidence(directory: string): Record<string, string> {
  return Object.fromEntries(readdirSync(directory, { withFileTypes: true }).filter((entry) => entry.isFile()).map((entry) => [entry.name, readFileSync(join(directory, entry.name), "utf8")]));
}

if (import.meta.main) {
  const root = fileURLToPath(new URL("./", import.meta.url));
  try {
    const outcome = verifyTrial(readEvidence(join(root, "raw")), readFileSync(join(root, "result.md"), "utf8"));
    if (outcome.ok) console.log(`evidence ok ${outcome.verdict}`);
    else {
      for (const problem of outcome.problems) console.error(`evidence check failed: ${problem}`);
      process.exitCode = 1;
    }
  } catch {
    console.error("evidence could not be read");
    process.exitCode = 1;
  }
}
