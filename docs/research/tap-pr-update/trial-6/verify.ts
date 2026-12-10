import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { NEGATIVE_PREDICATE_NAMES } from "../trial-5/harness/evaluate-controls.ts";
import { gqlPull, listOf } from "../trial-5/harness/evaluate.ts";
import { codeOwnerRequested } from "../trial-5/harness/evaluate-owned.ts";
import { cleanupOk, projectionOf } from "../trial-5/harness/lab.ts";
import { APP_PERMISSIONS, BOT_LOGIN, EXPERIMENT_WORKFLOW_PREFIX, NEG_BRANCH, OWNER_EMAIL, OWNER_LOGIN, OWNER_NAME, PLANNED_BRANCHES, SETUP_SHA, WAIT_BOUNDS, WORKFLOW_FIX_PULL_REQUEST, WORKFLOW_SCOPE, arr, containsSecret, isSha, obj, same, str } from "../trial-5/harness/lib.ts";
import type { CommandRecord, Json, Obj } from "../trial-5/harness/lib.ts";
import { MEASUREMENT_NAMES } from "../trial-5/harness/report.ts";

type Status = "pass" | "fail" | "not_run";
type Evidence = { status: Status; reason: string; observed: Obj | null };
export type Verification = { ok: true; verdict: "PASS" | "FAIL" } | { ok: false; problems: string[] };

const CHAIN = [1, 3, 4, 5, 6, 7];
const IN_FLIGHT_STATUSES = ["queued", "in_progress", "waiting", "requested", "pending"];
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

const ID_KEYS = ["SETUP_SHA", "RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"];
const PASS_ID_KEYS = ID_KEYS;
const PULL_REQUEST_KEYS = ["FRESH_PR", "RERUN_PR", "STRICT_A_PR", "STRICT_B_PR", "OWNED_PR", "NEG_PR"];
const DISPATCH_LABELS = ["fresh", "rerun-a", "rerun-b", "rerun-c", "strict-a-open", "strict-b-open", "strict-a-merge", "strict-b-merge", "owned-1", "owned-2", "owned-3", "owned-neg", "direct-control"];
const ID_DISPATCHES: Record<string, string> = { FIRST_RUN: "fresh", FRESH_RUN: "fresh", FRESH_PR: "fresh", RERUN_PR: "rerun-a", RERUN_RUN_C: "rerun-c", STRICT_A_PR: "strict-a-open", STRICT_A_RUN: "strict-a-open", STRICT_B_PR: "strict-b-open", STRICT_B_RUN: "strict-b-open", OWNED_PR: "owned-1", NEG_PR: "owned-neg", DIRECT_RUN: "direct-control" };

function dispatchWaitCategories(): Record<string, keyof typeof WAIT_BOUNDS> {
  const categories: Record<string, keyof typeof WAIT_BOUNDS> = {};
  for (const label of DISPATCH_LABELS) {
    categories[`dispatch-run:${label}`] = "queue";
    categories[`dispatch-log:${label}`] = "log_retrieval";
  }
  return categories;
}

const WAIT_CATEGORY_BY_NAME: Record<string, keyof typeof WAIT_BOUNDS> = {
  ...dispatchWaitCategories(),
  "fresh:merge": "queue",
  "rerun-a:checks": "queue",
  "rerun-c:merge": "queue",
  "strict:both-clean": "queue",
  "strict-a:merged-visible": "reporting",
  "strict-b:merge": "queue",
  "owned-1:checks": "queue",
  "owned-3:checks": "queue",
  "owned:phase-1": "window",
  "owned:phase-2": "reporting",
  "owned:phase-3": "window",
  "owned:request-disabled-visible": "reporting",
  "owned:approval-visible": "reporting",
  "owned:dismissal-visible": "reporting",
  "neg:checks": "queue",
  "neg:merged-visible": "reporting",
  "direct-app:rule-suite-visible": "reporting",
  "direct-owner:rule-suite-visible": "reporting",
  "watchdog:poll": "watchdog_recheck",
  "watchdog:recheck": "watchdog_recheck",
};
const EXPECTED_MEASUREMENT_WAITS: Record<string, string[]> = {
  "fresh.json": ["fresh:merge"],
  "rerun.json": ["rerun-a:checks", "rerun-c:merge"],
  "strict.json": ["strict:both-clean", "strict-a:merged-visible", "strict-b:merge"],
  "owned.json": ["owned-1:checks", "owned:phase-1", "owned:request-disabled-visible", "owned:approval-visible", "owned:phase-2", "owned:dismissal-visible", "owned-3:checks", "owned:phase-3", "neg:checks", "neg:merged-visible"],
  "direct.json": ["direct-app:rule-suite-visible", "direct-owner:rule-suite-visible"],
};

function waitCategoryForName(name: string): keyof typeof WAIT_BOUNDS | undefined {
  const exact = Object.hasOwn(WAIT_CATEGORY_BY_NAME, name) ? WAIT_CATEGORY_BY_NAME[name] : undefined;
  if (exact !== undefined) return exact;
  if (/^cleanup:cancel:[1-9][0-9]*$/.test(name) || /^cleanup:force-cancel:[1-9][0-9]*$/.test(name)) return "cancel_confirm";
  return undefined;
}

export const REQUIRED_PREDICATES: Record<string, string[]> = {
  "dispatch.json": ["measurement_complete"],
  "branch-rules.json": ["rule_types_exact", "rule_ids_match", "pull_request_parameters", "no_classic_protection", "lists_readable"],
  "fresh.json": ["author", "both_workflow_runs_success_no_approval", "required_checks_attached_success", "enabled_path_exact_head", "merged_by_bot", "timeline_actor_identity", "no_human_review", "merged_within_window", "merge_commit_recorded", "squash_commit_shape", "proposal_commit_identity", "lists_readable", "measurement_complete"],
  "rerun.json": ["a_opened_enabled", "a_enabled_while_pending", "a_other_required_failed", "a_open_blocked", "b_terminal_record", "b_same_pr", "b_same_head", "b_same_title", "b_same_request", "b_path_none", "c_disable_before_push", "c_lease_equals_a_head", "c_push_success", "c_new_head", "c_same_pr", "c_record_headline", "c_both_workflows_new_head", "c_title", "c_merged", "c_squash_subject", "lists_readable", "measurement_complete"],
  "strict.json": ["same_base", "opened_without_request", "both_clean", "a_merged_directly", "b_stale_after_a", "b_rebuilt_with_lease", "b_parent_is_a_merge", "a_file_in_parent", "b_fresh_checks", "b_enabled_while_pending", "b_merged", "no_person_update", "lists_readable", "measurement_complete"],
  "owned.json": ["owned_opened_enabled", "p1_required_green", "p1_sampling", "p1_reads_blocked", "p1_code_owner_requested", "p1_no_review_at_end", "p1_base_unchanged", "owned_request_disabled", "t2_approval_bound_to_h1", "t2_visible_within_bound", "p2_pass_read", "p2_no_request_between", "p2_sampling", "p2_base_unchanged", "owned_new_head", "t3d_visible_within_bound", "p3_required_green", "p3_sampling", "p3_reads_blocked", "p3_no_approval_at_end", "p3_base_unchanged", ...NEGATIVE_PREDICATE_NAMES, "lists_readable", "measurement_complete"],
  "direct.json": ["app_push_rejected", "app_rule_suite_pull_request_fail", "owner_push_rejected", "owner_rule_suite_pull_request_fail", "lists_readable", "measurement_complete"],
};
const RULESET_ASSERTIONS = ["active", "ref_exact", "tuple_ok", "norm_equal", "base_head_is_codeowners_commit", "base_change_is_codeowners_only"];
const FIX_MARKERS = ["settle_pr_read", "read_pr_settled", "read_rest_settled", "lagging_read_object", "unknown_retry_seven_attempts", "negative_control_case", "no_workflows_permission"];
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
    if (!valid) problems.push(containsSecret(line) ? "ids.env has an invalid line containing a credential" : `ids.env has an invalid line: ${line.slice(0, 40)}`);
    else ids[key] = value;
  }
  return ids;
}

function falsePredicates(file: Evidence): string[] {
  const predicates = Object.entries(obj(file.observed?.predicates)).filter(([, entry]) => obj(entry).value !== true).map(([name]) => name);
  const assertions = Object.entries(obj(file.observed?.assertions)).filter(([, value]) => value !== true).map(([name]) => name);
  return [...predicates, ...assertions];
}

function waitWithinPlannedBound(value: Json, expectedBound: keyof typeof WAIT_BOUNDS | undefined, expectedName?: string): boolean {
  const wait = obj(value);
  if (expectedBound === undefined || wait.bound !== expectedBound || (expectedName !== undefined && wait.name !== expectedName)) return false;
  const seconds = WAIT_BOUNDS[wait.bound as keyof typeof WAIT_BOUNDS].seconds;
  return wait.bound_seconds === seconds && typeof wait.waited_seconds === "number" && Number.isFinite(wait.waited_seconds) && wait.waited_seconds >= 0 && wait.waited_seconds <= seconds;
}

function unmet(name: string, file: Evidence): boolean {
  const observed = file.observed ?? {};
  const dispatches = arr(observed.dispatches).map(obj);
  return (
    falsePredicates(file).length > 0 ||
    arr(observed.waits).some((value) => {
      const wait = obj(value);
      return wait.outcome !== "satisfied" || !waitWithinPlannedBound(value, waitCategoryForName(str(wait.name)));
    }) ||
    arr(observed.expired_dispatch_waits).length > 0 ||
    arr(observed.reasons).length > 0 ||
    (name === "queue-times.json" && arr(observed.unreadable).some((entry) => str(entry).trim() !== "")) ||
    dispatches.some((entry) => {
      const runWaitName = `dispatch-run:${str(entry.label)}`;
      const logWaitName = `dispatch-log:${str(entry.label)}`;
      return entry.accepted !== true || obj(entry.run).status !== "completed" || obj(entry.wait).outcome !== "satisfied" || !waitWithinPlannedBound(entry.wait, waitCategoryForName(runWaitName), runWaitName) || obj(entry.log_wait).outcome !== "satisfied" || !waitWithinPlannedBound(entry.log_wait, waitCategoryForName(logWaitName), logWaitName);
    }) ||
    ((name === "cleanup.json" || name === "cleanup-armed.json") && !cleanupOk(observed)) ||
    (name === "lab-after.json" && observed.projections_equal !== true)
  );
}

function noCollision(observed: Obj, refs: Json | undefined, pulls: Json | undefined, rulesets: Json | undefined, inflight: Json | undefined): boolean {
  const refEntries = Object.entries(obj(refs));
  const inflightStatuses = obj(inflight);
  return (
    PLANNED_BRANCHES.every((branch) => Array.isArray(obj(refs)[branch])) &&
    refEntries.every(([, found]) => Array.isArray(found) && found.length === 0) &&
    Array.isArray(pulls) && pulls.length === 0 &&
    Array.isArray(rulesets) && !rulesets.some((entry) => obj(entry).name === "tap-experiment") &&
    IN_FLIGHT_STATUSES.every((status) => Object.hasOwn(inflightStatuses, status) && inflightStatuses[status] === 0) &&
    Object.values(inflightStatuses).every((count) => count === 0) &&
    arr(observed.reasons).length === 0
  );
}

function preflightProblems(file: Evidence): string[] {
  const observed = file.observed ?? {};
  const prerequisites = obj(observed.prerequisites);
  const collision = obj(observed.collision_check);
  const installation = obj(prerequisites.lab_app_installation);
  const permissions = obj(installation.permissions);
  const production = obj(prerequisites.production_app_installation);
  const identity = obj(prerequisites.workflow_identity);
  const markers = obj(prerequisites.fix_markers_on_main);
  const problems: string[] = [];
  if (obj(prerequisites.owner_user).login !== OWNER_LOGIN) problems.push(`preflight.json does not record the credential as ${OWNER_LOGIN}`);
  if (!same(permissions, APP_PERMISSIONS) || installation.suspended_at !== null) problems.push("preflight.json does not record the lab App installation as active with exactly contents write, pull_requests write and metadata read (no workflows)");
  if (!same(obj(production.permissions), permissions)) problems.push("preflight.json does not record the lab App installation's permissions equal to those of tailrocks-tap-bot");
  if (!arr(prerequisites.owner_scopes).includes(WORKFLOW_SCOPE)) problems.push(`preflight.json does not record the owner credential's OAuth scopes with ${WORKFLOW_SCOPE}`);
  if (identity.pull_request !== WORKFLOW_FIX_PULL_REQUEST || identity.merged !== true || !isSha(identity.merge_commit_sha) || !isSha(identity.installed_blob) || identity.installed_blob !== identity.merge_commit_blob) problems.push(`preflight.json does not show the installed tap-experiment.yml equal to the file at the merge commit of pull request ${WORKFLOW_FIX_PULL_REQUEST}`);
  if (prerequisites.setup_sha_vs_main !== "identical" && prerequisites.setup_sha_vs_main !== "ahead") problems.push("preflight.json does not show the setup commit identical to or ahead of main");
  if (!FIX_MARKERS.every((name) => markers[name] === true)) problems.push("preflight.json does not record every fix marker on the lab workflow");
  if (!noCollision(observed, collision.branch_refs, collision.experiment_open_pull_requests, collision.rulesets, prerequisites.in_flight_tap_experiment_runs)) problems.push("preflight.json passes although it records a collision or no collision inventory");
  return problems;
}

// The negative-control predicates are re-read from the raw receipts, whatever the recorded predicate values say: a PASS needs a
// pull request authored by the App, and a commit that the owner made, signed off, pushed (the push exited zero and a ref read shows
// the branch at it) and that the RECORD names. A receipt that is missing or unreadable fails closed.
function negativeControlProblems(file: Evidence): string[] {
  const problems: string[] = [];
  const author = obj(commandJson(file, "neg.pr")?.user).login;
  if (author !== BOT_LOGIN) problems.push(`owned.json is pass although the negative-control pull request was authored by ${typeof author === "string" ? author : "an unreadable user"}, not ${BOT_LOGIN}`);
  const ownerCommit = str(lastCommand(file, "neg.commit-sha")?.stdout).trim();
  if (!isSha(ownerCommit) || commandRecord(file, "owned-neg")?.resultingHead !== ownerCommit) problems.push("owned.json is pass although the negative-control RECORD head is not the commit the owner pushed");
  const push = lastCommand(file, "neg.push");
  if (push === undefined || push.exit_code !== 0) problems.push("owned.json is pass although the receipt of the owner's negative-control push is missing or did not exit zero");
  const branchRead = lastCommand(file, `branch.read.${NEG_BRANCH}`);
  const refs = branchRead?.exit_code === 0 ? parseJsonArray(branchRead.stdout) : null;
  const branchHead = refs !== null && refs.length === 1 ? str(obj(obj(refs[0]).object).sha) : "";
  if (!isSha(ownerCommit) || refs === null || refs.length !== 1 || obj(refs[0]).ref !== `refs/heads/${NEG_BRANCH}` || branchHead !== ownerCommit) problems.push("owned.json is pass although no ref read shows the negative-control branch at the commit the owner pushed");
  const head = commandJson(file, "neg.head-commit");
  const commit = obj(head?.commit);
  const identityOk = [commit.author, commit.committer].every((who) => obj(who).name === OWNER_NAME && obj(who).email === OWNER_EMAIL);
  const lines = str(commit.message).split(/\r?\n/);
  if (head === null || head.sha !== ownerCommit || !identityOk || lines[0] !== "experiment negative control" || !lines.includes(`Signed-off-by: ${OWNER_NAME} <${OWNER_EMAIL}>`)) problems.push(`owned.json is pass although the negative-control head commit is not the owner's commit (author and committer ${OWNER_NAME} <${OWNER_EMAIL}>, subject "experiment negative control", signed off by the owner)`);
  // The two timeline predicates are recomputed from the raw neg.graphql (and neg.reviews) receipts with the evaluator's own logic;
  // a recorded value that differs, or a receipt that is missing or unreadable, fails closed.
  const gql = commandJson(file, "neg.graphql");
  const recorded = obj(file.observed?.predicates);
  if (gql === null) {
    problems.push("owned.json is pass although the negative-control timeline receipt (neg.graphql) is missing or unreadable");
  } else {
    const pull = gqlPull(gql);
    const prHead = str(obj(commandJson(file, "neg.pr")?.head).sha);
    const reviewsCommand = lastCommand(file, "neg.reviews");
    const reviews = reviewsCommand === undefined ? null : listOf(reviewsCommand as unknown as CommandRecord);
    const blocked = isSha(prHead) && pull.mergeStateStatus === "BLOCKED" && pull.state === "OPEN" && pull.headRefOid === prHead && reviews !== null && reviews.ok && !reviews.value.some((review) => review.state === "APPROVED");
    for (const [name, value] of [["neg_code_owner_requested", codeOwnerRequested(pull)], ["neg_blocked_no_approval", blocked]] as const) {
      if (obj(recorded[name]).value !== value) problems.push(`owned.json is pass although the recorded ${name} differs from the value recomputed from the raw negative-control receipts (${value})`);
    }
  }
  return problems;
}

function parseJsonArray(text: Json | undefined): Json[] | null {
  if (typeof text !== "string") return null;
  try {
    const value = JSON.parse(text) as Json;
    return Array.isArray(value) ? value : null;
  } catch {
    return null;
  }
}

function lastCommand(file: Evidence | undefined, tag: string): Obj | undefined {
  return arr(file?.observed?.commands).map(obj).filter((entry) => entry.tag === tag).at(-1);
}

function recheckProblems(file: Evidence): string[] {
  const observed = file.observed ?? {};
  return noCollision(observed, observed.branch_refs, observed.experiment_open_pull_requests, observed.rulesets, observed.in_flight_tap_experiment_runs) ? [] : ["collision-recheck.json passes although it records a collision or no collision inventory"];
}

function dispatchProblems(file: Evidence): string[] {
  const observed = file.observed ?? {};
  const first = obj(observed.first_dispatch);
  const entries = arr(observed.dispatches).map(obj);
  const firstEntry = entries[0];
  const labels = entries.map((entry) => str(entry.label));
  const problems: string[] = [];
  if (firstEntry === undefined || first.label !== DISPATCH_LABELS[0] || first.accepted !== firstEntry.accepted) problems.push("dispatch.json does not identify the first attempted dispatch");
  if (firstEntry?.http_status !== undefined && first.http_status !== firstEntry.http_status) problems.push("dispatch.json first dispatch HTTP status contradicts its dispatch entry");
  if (firstEntry?.body !== undefined && !same(first.body as Json, firstEntry.body as Json)) problems.push("dispatch.json first dispatch body contradicts its dispatch entry");
  if (first.accepted === true) {
    if (first.http_status !== 200 || typeof obj(first.body).workflow_run_id !== "number" || typeof obj(first.body).run_url !== "string" || typeof obj(first.body).html_url !== "string") problems.push("dispatch.json does not show the first dispatch accepted with HTTP 200, workflow_run_id, run_url and html_url");
  } else if (file.status !== "fail" || typeof first.http_status !== "number" || first.http_status < 400 || first.http_status > 599) {
    problems.push("dispatch.json does not show a rejected first dispatch with an HTTP error status");
  }
  if (labels.some((label, index) => label !== DISPATCH_LABELS[index]) || labels.length > DISPATCH_LABELS.length) problems.push("dispatch.json does not list the reached dispatches once, in order");
  return problems;
}

function commandJson(file: Evidence | undefined, tag: string): Obj | null {
  const command = arr(file?.observed?.commands).map(obj).filter((entry) => entry.tag === tag).at(-1);
  if (command === undefined || typeof command.stdout !== "string") return null;
  try {
    return obj(JSON.parse(command.stdout) as Json);
  } catch {
    return null;
  }
}

function commandRecord(file: Evidence | undefined, label: string): Obj | null {
  const command = arr(file?.observed?.commands).map(obj).filter((entry) => entry.tag === `dispatch.${label}.log`).at(-1);
  if (typeof command?.stdout !== "string") return null;
  for (const line of command.stdout.split(/\r?\n/)) {
    const match = /Z RECORD (\{.*\})\s*$/.exec(line);
    if (match === null) continue;
    try {
      return obj(JSON.parse(match[1]!) as Json);
    } catch {
      return null;
    }
  }
  return null;
}

function measurementDispatch(file: Evidence | undefined, key: string): Obj | null {
  const value = obj(file?.observed?.[key]);
  return Object.keys(value).length === 0 ? null : value;
}

function measurementRecord(file: Evidence | undefined, label: string): Obj | null {
  const record = commandRecord(file, label);
  return record === null ? null : { record };
}

function rerunStoppedWithoutPullRequest(files: Record<string, Evidence>): boolean {
  const measurement = files["rerun.json"];
  const dispatch = arr(files["dispatch.json"]?.observed?.dispatches).map(obj).find((entry) => entry.label === "rerun-a");
  const measured = obj(measurement?.observed?.a);
  const measuredRecord = obj(measured.record);
  const dispatchRecord = obj(dispatch?.record);
  return measurement?.status === "fail"
    && dispatch?.accepted === true
    && obj(dispatch.run).status === "completed"
    && obj(dispatch.wait).outcome === "satisfied"
    && obj(dispatch.log_wait).outcome === "satisfied"
    && measured.run_id === obj(dispatch.run).id
    && measuredRecord.pullRequestNumber === null
    && isSha(measuredRecord.resultingHead)
    && measuredRecord.pullRequestNumber === dispatchRecord.pullRequestNumber
    && measuredRecord.resultingHead === dispatchRecord.resultingHead;
}

function idProblems(files: Record<string, Evidence>, ids: Record<string, string>, verdict: "PASS" | "FAIL", firstFailed: number | undefined): string[] {
  const problems: string[] = [];
  const dispatchFile = files["dispatch.json"];
  const entries = arr(dispatchFile?.observed?.dispatches).map(obj);
  const byLabel = new Map(entries.map((entry) => [str(entry.label), entry]));
  const reachedCount = verdict === "PASS" ? DISPATCH_LABELS.length : firstFailed === 6 && files["owned.json"]?.status === "fail" ? arr(dispatchFile?.observed?.dispatches).length : firstFailed === undefined ? 0 : firstFailed <= 1 ? 0 : firstFailed === 2 ? DISPATCH_LABELS.length : firstFailed === 4 && rerunStoppedWithoutPullRequest(files) ? 2 : ({ 3: 1, 4: 4, 5: 8, 6: 12, 7: 13 } as Record<number, number>)[firstFailed] ?? 0;
  const measurementDispatches: Record<string, Obj | null> = {
    FIRST_RUN: measurementDispatch(files["fresh.json"], "dispatch"),
    FRESH_RUN: measurementDispatch(files["fresh.json"], "dispatch"),
    FRESH_PR: measurementDispatch(files["fresh.json"], "dispatch"),
    FRESH_HEAD: measurementDispatch(files["fresh.json"], "dispatch"),
    RERUN_PR: measurementDispatch(files["rerun.json"], "a"),
    RERUN_RUN_C: measurementDispatch(files["rerun.json"], "c"),
    STRICT_A_PR: measurementDispatch(files["strict.json"], "strict_a_open"),
    STRICT_A_RUN: measurementDispatch(files["strict.json"], "strict_a_open"),
    STRICT_B_PR: measurementDispatch(files["strict.json"], "strict_b_open"),
    STRICT_B_RUN: measurementDispatch(files["strict.json"], "strict_b_open"),
    OWNED_PR: measurementRecord(files["owned.json"], "owned-1"),
    NEG_PR: measurementRecord(files["owned.json"], "owned-neg"),
    DIRECT_RUN: measurementDispatch(files["direct.json"], "app"),
  };
  const propertyFor: Record<string, "run_id" | "pullRequestNumber" | "resultingHead"> = {
    FIRST_RUN: "run_id", FRESH_RUN: "run_id", FRESH_PR: "pullRequestNumber", RERUN_PR: "pullRequestNumber", RERUN_RUN_C: "run_id", STRICT_A_PR: "pullRequestNumber", STRICT_A_RUN: "run_id", STRICT_B_PR: "pullRequestNumber", STRICT_B_RUN: "run_id", OWNED_PR: "pullRequestNumber", NEG_PR: "pullRequestNumber", DIRECT_RUN: "run_id",
  };
  for (const [key, label] of Object.entries(ID_DISPATCHES)) {
    const value = ids[key];
    if (value === undefined) continue;
    const index = DISPATCH_LABELS.indexOf(label);
    if (index >= reachedCount) continue;
    const entry = byLabel.get(label);
    const prop = propertyFor[key];
    const dispatchValue = prop === "run_id" ? obj(entry?.run).id : obj(entry?.record)[prop ?? ""];
    if (entry === undefined || String(dispatchValue) !== value) problems.push(`ids.env ${key} disagrees with dispatch.json ${label}`);
    const measured = measurementDispatches[key];
    const measuredValue = prop === "run_id" ? measured?.run_id : obj(measured?.record)[prop ?? ""];
    const strictEarlyReturn = key.startsWith("STRICT_") && files["strict.json"]?.status === "fail" && measured === null;
    if (measured === null || measured === undefined) {
      if (!strictEarlyReturn) problems.push(`ids.env ${key} has no matching measurement evidence`);
    } else if (String(measuredValue) !== value) problems.push(`ids.env ${key} disagrees with its measurement evidence`);
  }
  if (ids.RULESET_ID !== undefined && String(files["ruleset.json"]?.observed?.ruleset_id) !== ids.RULESET_ID) problems.push("ids.env RULESET_ID disagrees with its measurement evidence");
  const recordGroups: Record<string, string[]> = {
    FRESH_PR: ["fresh"],
    RERUN_PR: ["rerun-a", "rerun-b", "rerun-c"],
    STRICT_A_PR: ["strict-a-open", "strict-a-merge"],
    STRICT_B_PR: ["strict-b-open", "strict-b-merge"],
    OWNED_PR: ["owned-1", "owned-2", "owned-3"],
    NEG_PR: ["owned-neg"],
  };
  for (const [key, labels] of Object.entries(recordGroups)) {
    const value = ids[key];
    if (value === undefined) continue;
    for (const label of labels) {
      if (DISPATCH_LABELS.indexOf(label) >= reachedCount) continue;
      const record = obj(byLabel.get(label)?.record);
      if (record.pullRequestNumber !== undefined && String(record.pullRequestNumber) !== value) problems.push(`ids.env ${key} disagrees with dispatch.json ${label}`);
      const measuredRecord = label.startsWith("owned-") ? commandRecord(files["owned.json"], label) : null;
      if (measuredRecord !== null && measuredRecord.pullRequestNumber !== undefined && String(measuredRecord.pullRequestNumber) !== value) problems.push(`ids.env ${key} disagrees with its measurement evidence`);
    }
  }
  const headBindings: Record<string, { label: string; file: string; tag: string; path: string }> = {
    FRESH_HEAD: { label: "fresh", file: "fresh.json", tag: "fresh.pr", path: "head" },
    NEG_HEAD: { label: "owned-neg", file: "owned.json", tag: "neg.created", path: "head" },
    STRICT_B_HEAD_NEW: { label: "strict-b-merge", file: "strict.json", tag: "strict-b.pr", path: "head" },
  };
  for (const [key, binding] of Object.entries(headBindings)) {
    const value = ids[key];
    if (value === undefined) continue;
    const index = DISPATCH_LABELS.indexOf(binding.label);
    if (index >= reachedCount) continue;
    const entry = byLabel.get(binding.label);
    const dispatchHead = obj(entry?.record).resultingHead;
    if (entry === undefined || dispatchHead !== value) problems.push(`ids.env ${key} disagrees with dispatch.json ${binding.label}`);
    const measured = commandJson(files[binding.file], binding.tag);
    if (measured === null || obj(measured[binding.path]).sha !== value) problems.push(`ids.env ${key} disagrees with its measurement evidence`);
    if (key === "NEG_HEAD") {
      const record = commandRecord(files["owned.json"], "owned-neg");
      if (record !== null && record.resultingHead !== value) problems.push("ids.env NEG_HEAD disagrees with its measurement evidence");
    }
  }
  const mergeBindings: Record<string, { file: string; tag: string }> = {
    FRESH_MERGE: { file: "fresh.json", tag: "fresh.pr" },
    STRICT_A_MERGE: { file: "strict.json", tag: "strict-a.pr" },
  };
  for (const [key, binding] of Object.entries(mergeBindings)) {
    const value = ids[key];
    if (value === undefined) continue;
    const command = commandJson(files[binding.file], binding.tag);
    if (command === null || command.merge_commit_sha !== value) problems.push(`ids.env ${key} disagrees with its measurement evidence`);
  }
  return problems;
}

function failureCause(name: string, file: Evidence): string | undefined {
  if ((name === "preflight.json" || name === "cleanup-armed.json" || name === "collision-recheck.json") && unmet(name, file)) {
    const predicate = falsePredicates(file)[0];
    if (name === "cleanup-armed.json" && predicate !== undefined) return predicate;
    const reason = arr(file.observed?.reasons).map(str).find((entry) => entry !== "");
    return reason ?? predicate ?? (file.reason || undefined);
  }
  const predicate = falsePredicates(file)[0];
  if (predicate !== undefined) return predicate;
  const observed = file.observed ?? {};
  const expired = arr(observed.waits).map(obj).find((wait) => wait.outcome !== "satisfied");
  if (expired !== undefined) return str(expired.name) || file.reason;
  if (arr(observed.expired_dispatch_waits).length > 0) return str(observed.expired_dispatch_waits[0]) || file.reason;
  const failedDispatch = arr(observed.dispatches).map(obj).find((entry) => entry.accepted !== true);
  if (failedDispatch !== undefined) return str(failedDispatch.label) || file.reason;
  return undefined;
}

function dispatchPrefixProblems(files: Record<string, Evidence>, verdict: "PASS" | "FAIL", firstFailed: number | undefined): string[] {
  const file = files["dispatch.json"];
  if (file === undefined || file.status === "not_run") return [];
  const entries = arr(file.observed?.dispatches).map(obj);
  const labels = entries.map((entry) => str(entry.label));
  const failedDispatch = entries.findIndex((entry) => entry.accepted !== true || obj(entry.run).status !== "completed" || obj(entry.wait).outcome !== "satisfied" || obj(entry.log_wait).outcome !== "satisfied");
  if (file.status === "fail" && failedDispatch < 0) return ["dispatch.json is fail without a rejected or incomplete dispatch"];
  const strictCleanWaitExpired = firstFailed === 5 && files["strict.json"]?.status === "fail" && arr(files["strict.json"]?.observed?.waits).some((wait) => str(obj(wait).name) === "strict:both-clean" && obj(wait).outcome === "expired");
  const rerunStoppedEarly = firstFailed === 4 && rerunStoppedWithoutPullRequest(files);
  const count = file.status === "fail" ? failedDispatch + 1 : verdict === "PASS" ? DISPATCH_LABELS.length : strictCleanWaitExpired ? 6 : rerunStoppedEarly ? 2 : firstFailed === 6 && files["owned.json"]?.status === "fail" ? entries.length : firstFailed === undefined ? 0 : firstFailed <= 1 ? 0 : ({ 3: 1, 4: 4, 5: 8, 6: 12, 7: 13 } as Record<number, number>)[firstFailed] ?? 0;
  const validEarlyOwnedPrefix = firstFailed === 6 && files["owned.json"]?.status === "fail" && count >= 9 && count <= 12;
  if ((!validEarlyOwnedPrefix && labels.length !== count) || !same(labels, DISPATCH_LABELS.slice(0, count))) return [verdict === "PASS" ? "dispatch.json does not list every planned dispatch once, in order" : `dispatch.json does not list exactly the dispatch prefix through measurement ${String(firstFailed)}`];
  return [];
}

function passProblems(name: string, file: Evidence): string[] {
  const observed = file.observed ?? {};
  const problems: string[] = [];
  const waits = arr(observed.waits).map(obj);
  const missingWaits = (EXPECTED_MEASUREMENT_WAITS[name] ?? []).filter((expected) => !waits.some((wait) => wait.name === expected));
  if (missingWaits.length > 0) problems.push(`${name} is pass without wait receipts for ${missingWaits.join(", ")}`);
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
  if (name === "owned.json") problems.push(...negativeControlProblems(file));
  if (name === "collision-recheck.json") problems.push(...recheckProblems(file));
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
  const missingStrictIds = ["STRICT_A_PR", "STRICT_B_PR"].filter((key) => ids[key] === undefined);
  const strict = files["strict.json"];
  const strictOpeningPrs = strict?.status === "fail" && strict.reason === "an opening dispatch produced no pull request record"
    ? missingStrictIds.flatMap((key) => {
      const label = key === "STRICT_A_PR" ? "strict-a-open" : "strict-b-open";
      const entry = arr(files["dispatch.json"]?.observed?.dispatches).map(obj).find((dispatch) => dispatch.label === label);
      const number = obj(entry?.record).pullRequestNumber;
      return entry?.accepted === true && typeof number === "number" ? [number] : [];
    })
    : [];
  const expectedPrs = [...new Set([...idPrs, ...strictOpeningPrs])];
  const problems: string[] = [];
  const dispatchRunIds = arr(files["dispatch.json"]?.observed?.dispatches).map(obj).map((entry) => obj(entry.run).id);
  const measurementRunIds = ["fresh.json", "rerun.json", "strict.json", "direct.json"].flatMap((name) => Object.values(obj(files[name]?.observed)).map(obj).filter((value) => Object.hasOwn(value, "run_id")).map((value) => value.run_id));
  const heads = arr(created.heads).filter((value): value is string => typeof value === "string" && isSha(value));
  const recordedBranches = new Set(arr(created.branches).filter((value): value is string => typeof value === "string"));
  const discoveredRunIds = arr(cleanup.commands).map(obj).flatMap((command) => {
    const tag = str(command.tag);
    const head = heads.find((candidate) => tag === `cleanup.runs-for-head.${candidate.slice(0, 12)}`);
    if (head === undefined || typeof command.stdout !== "string") return [];
    try {
      const receipt: unknown = JSON.parse(command.stdout);
      const pages = Array.isArray(receipt) ? receipt : [receipt];
      if (!pages.every((page) => typeof page === "object" && page !== null && !Array.isArray(page) && Array.isArray((page as Obj).workflow_runs))) return [];
      const runs = pages.flatMap((page) => arr((page as Obj).workflow_runs));
      const terminalRuns = arr(cleanup.runs).map(obj);
      return runs.map(obj).filter((run) => run.head_sha === head && str(run.name).startsWith(EXPERIMENT_WORKFLOW_PREFIX) && recordedBranches.has(str(run.head_branch)) && terminalRuns.some((terminal) => terminal.id === run.id && terminal.status === "completed")).map((run) => run.id);
    } catch {
      return [];
    }
  });
  const ownedRunIds = new Set([...dispatchRunIds, ...measurementRunIds, ...discoveredRunIds].filter((value): value is number => typeof value === "number"));
  const cleanupRuns = arr(cleanup.runs).map(obj);
  const cancellations = arr(cleanup.actions).map(obj).filter((action) => action.action === "cancel run" || action.action === "force-cancel run");
  const orphanedCancellations = cancellations.filter((action) => !ownedRunIds.has(action.id as number));
  const unconfirmedCancellations = cancellations.filter((action) => !cleanupRuns.some((run) => run.id === action.id && run.status === "completed"));
  if (orphanedCancellations.length > 0) problems.push("cleanup.json cancelled a run that the trial did not create");
  if (unconfirmedCancellations.length > 0) problems.push("cleanup.json does not confirm every cancelled run completed");
  if (cleanup.projection_compared !== true || cleanup.projections_equal !== true) problems.push("cleanup.json does not compare the lab projection before and after");
  if (!same(prs.map(Number).sort((a, b) => a - b), expectedPrs.sort((a, b) => a - b))) problems.push("cleanup.json closed pull requests that are not exactly the pull requests of the dispatch RECORDs in ids.env");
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
  if (containsSecret(result)) problems.push("result.md contains a credential");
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
  const verdict = Object.values(statuses).every((status) => status === "pass") ? "PASS" : "FAIL";
  const firstFailed = Object.keys(MEASUREMENT_NAMES).map(Number).find((number) => statuses[number] === "fail");
  const wrote = files["ruleset.json"]!.status !== "not_run";
  problems.push(...armingProblems(files), ...sequenceProblems(files, statuses, wrote), ...summaryProblems(summary, statuses));
  for (const [name, file] of Object.entries(files)) {
    if (file.status === "pass") problems.push(...passProblems(name, file));
    if (file.status === "fail" && !unmet(name, file)) problems.push(`${name} is fail although its evidence records no unmet predicate, wait or prerequisite`);
  }
  if (files["dispatch.json"] !== undefined && files["dispatch.json"]!.status !== "not_run") problems.push(...dispatchProblems(files["dispatch.json"]!));
  problems.push(...dispatchPrefixProblems(files, verdict, firstFailed), ...idProblems(files, ids, verdict, firstFailed));
  if (files["lab-before.json"]?.status !== "pass") problems.push("lab-before.json is not a pass: the lab before the trial was not recorded");
  if (ids.SETUP_SHA !== SETUP_SHA) problems.push("ids.env does not name the setup commit of the plan");
  if (wrote) problems.push(...cleanupProblems(files, ids));
  else problems.push(...unchangedProblems(files), ...(Object.keys(ids).length > 1 ? ["ids.env names a resource although no write to the lab was made"] : []));

  const verdicts = result.split(/\r?\n/).filter((line) => line.startsWith("Verdict:"));
  if (verdicts.length !== 1 || verdicts[0] !== `Verdict: ${verdict}`) problems.push(`result.md does not carry exactly one line Verdict: ${verdict}`);
  if (verdict === "PASS") {
    const missing = PASS_ID_KEYS.filter((key) => ids[key] === undefined);
    if (missing.length > 0) problems.push(`ids.env lacks ${missing.join(", ")} for a PASS`);
  } else {
    const evidenceFiles = MEASUREMENT_FILES[firstFailed ?? 0] ?? [];
    const failedCause = evidenceFiles.flatMap((name) => files[name] === undefined ? [] : [failureCause(name, files[name]!)].filter((cause): cause is string => cause !== undefined))[0];
    const expectedLine = `Failed predicate: measurement ${String(firstFailed)} (${failedCause ?? ""})`;
    const resultLines = result.split(/\r?\n/).filter((line) => line.startsWith("Failed predicate:"));
    if (failedCause === undefined || resultLines.length !== 1 || resultLines[0] !== expectedLine) problems.push(`result.md does not name the failed predicate of measurement ${String(firstFailed)}`);
  }
  return problems.length === 0 ? { ok: true, verdict } : { ok: false, problems };
}

export function readEvidence(directory: string): Record<string, string> {
  return Object.fromEntries(readdirSync(directory, { withFileTypes: true }).filter((entry) => entry.isFile()).map((entry) => [entry.name, readFileSync(join(directory, entry.name), "utf8")]));
}

if (import.meta.main) {
  const root = process.argv[2] ?? fileURLToPath(new URL("./", import.meta.url));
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
