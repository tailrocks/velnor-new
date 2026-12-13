import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { selectRequiredPair } from "./required-pair.ts";
import type { Measurement, RequiredPair } from "./required-pair.ts";
import { APP_LOGIN, evalBranchRules, evalFresh, evalRerunA, evalRerunB, evalRerunC, expectedReadback, gqlPull, J, listed, normPolicy, parseRecord, readKeyed, readList, REQUIRED_CHECKS, time } from "./trial-5/harness/evaluate.ts";
import type { Predicates } from "./trial-5/harness/evaluate.ts";
import { evalDirect, evalNegative, evalNegativeCreation, evalStrict } from "./trial-5/harness/evaluate-controls.ts";
import { evalOwned } from "./trial-5/harness/evaluate-owned.ts";
import { APP_PERMISSIONS, BOT_EMAIL, BOT_ID, BOT_LOGIN, PRODUCTION_APP_SLUG, REPO, RULESET_PAYLOAD, WORKFLOW_FIX_PULL_REQUEST, arr, isSha, obj, same } from "./trial-5/harness/lib.ts";
import type { CommandRecord } from "./trial-5/harness/lib.ts";
import { REQUIRED_PREDICATES, rawTreeProblems, readEvidence, verifyTrial } from "./trial-6/verify.ts";

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type RecordJson = { [key: string]: Json };
type Check = { name: string; ok: boolean };

const checks: Check[] = [];
const plannedBranches = ["tap-experiment", "velnor/formula/fresh", "velnor/formula/rerun", "velnor/formula/strict-a", "velnor/formula/strict-b", "velnor/formula/owned", "velnor/formula/negative-control"];

function check(name: string, ok: boolean): void {
  checks.push({ name, ok });
}

function record(value: Json | undefined): RecordJson {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  return value;
}

function parseArchivedJson(source: string): Json {
  try {
    return JSON.parse(source) as Json;
  } catch {
    throw new Error("Archived evidence could not be parsed");
  }
}

function list(value: Json | undefined): Json[] {
  return Array.isArray(value) ? value : [];
}

function str(value: Json | undefined): string {
  return typeof value === "string" ? value : "";
}

function num(value: Json | undefined): number | undefined {
  return typeof value === "number" ? value : undefined;
}

function sorted(value: Json): Json {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(Object.entries(value).sort(([a], [b]) => a.localeCompare(b)).map(([key, item]) => [key, sorted(item)]));
}

function equal(left: Json, right: Json): boolean {
  return JSON.stringify(sorted(left)) === JSON.stringify(sorted(right));
}

function flattenPages(value: Json): Json[] {
  return list(value).flatMap((page) => Array.isArray(page) ? page : [page]);
}

function fullSha(value: Json | undefined): boolean {
  return /^[a-f0-9]{40}$/.test(str(value));
}

function labResource(endpoint = ""): string {
  return endpoint === "" ? `repos/${REPO}` : `repos/${REPO}/${endpoint}`;
}

function gh(args: string[]): Json {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) throw new Error("GitHub state could not be read");
  return JSON.parse(result.stdout.toString()) as Json;
}

export function ghAbsent(args: string[]): boolean {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  return result.exitCode !== 0 && result.stderr.toString().includes("HTTP 404");
}

export function ghMaybe(args: string[]): Json | null {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) return null;
  const text = result.stdout.toString();
  if (args[0] === "run") {
    return decodeDispatchReceipt(text);
  }
  try {
    return args.includes("--paginate") ? text.split("\n").filter((line) => line !== "").map((line) => JSON.parse(line) as Json) : JSON.parse(text) as Json;
  } catch {
    return null;
  }
}

function decodeDispatchReceipt(log: string): Json | null {
  const prefix = `probe\t${FRESH_STEP}\t`;
  const lines = log.split("\n");
  const records = lines.filter((line) => line.startsWith(prefix) && line.includes("Z RECORD "));
  const decoded = records.length === 1 ? parseRecord(records[0]!) : null;
  if (decoded === null) return null;
  const inputs: RecordJson = {};
  for (const line of lines) {
    const match = /^probe\tValidate inputs\t\S+Z +(?:\x1b\[[0-9;]+m)*(CASE|PAYLOAD|AUTOMERGE): ([a-z0-9-]+)(?:\x1b\[[0-9;]+m)*\r?$/.exec(line);
    if (match === null) continue;
    const [, key, value] = match;
    if (key === undefined || value === undefined || Object.hasOwn(inputs, key)) return null;
    inputs[key] = value;
  }
  return Object.keys(inputs).length === 3 ? { inputs, record: decoded } : null;
}

function branchInventory(values: Json[]): RecordJson | undefined {
  const refs = new Set(plannedBranches.map((branch) => `refs/heads/${branch}`));
  const state: RecordJson = {};
  for (const value of values) {
    const ref = str(record(value).ref);
    if (ref === "") return undefined;
    if (!refs.has(ref)) continue;
    const sha = record(record(value).object).sha;
    if (!fullSha(sha) || Object.hasOwn(state, ref)) return undefined;
    state[ref] = sha;
  }
  return state;
}

function rulesetInventory(value: Json | undefined): RecordJson | undefined {
  if (!Array.isArray(value)) return undefined;
  const inventory: RecordJson = {};
  const ids = new Set<number>();
  for (const entry of value) {
    const { name, id } = record(entry);
    if (typeof name !== "string" || name === "" || typeof id !== "number" ||
      !Number.isSafeInteger(id) || id <= 0 || Object.hasOwn(inventory, name) || ids.has(id)) return undefined;
    inventory[name] = id;
    ids.add(id);
  }
  return inventory;
}

function normalizedPolicy(value: Json | undefined): Json | undefined {
  const policy = record(value);
  if (typeof policy.name !== "string" || typeof policy.target !== "string" || typeof policy.enforcement !== "string" ||
    policy.conditions === null || typeof policy.conditions !== "object" || Array.isArray(policy.conditions) ||
    !Array.isArray(policy.rules) || !Array.isArray(policy.bypass_actors) ||
    !policy.rules.every((rule) => typeof record(rule).type === "string") ||
    !policy.bypass_actors.every((actor) => {
      const item = record(actor);
      if (typeof item.actor_type !== "string" || typeof item.bypass_mode !== "string") return false;
      if (["Integration", "RepositoryRole", "Team", "User"].includes(item.actor_type)) return typeof item.actor_id === "number" && Number.isSafeInteger(item.actor_id) && item.actor_id > 0;
      if (item.actor_type === "DeployKey") return item.actor_id === null;
      if (item.actor_type === "OrganizationAdmin") return item.actor_id === undefined || item.actor_id === null || typeof item.actor_id === "number" && Number.isSafeInteger(item.actor_id);
      return false;
    })) return undefined;
  const actors = policy.bypass_actors.map((actor) => {
    const item = record(actor);
    if (item.actor_type === "OrganizationAdmin") {
      const { actor_id: _ignored, ...rest } = item;
      return rest;
    }
    if (item.actor_type === "DeployKey") return { ...item, actor_id: null };
    return item;
  });
  const normalize = (item: Json): Json => {
    if (Array.isArray(item)) return item.map(normalize).sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    if (item !== null && typeof item === "object") return Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b)).map(([key, child]) => [key, normalize(child)]));
    return item;
  };
  return normalize({ name: policy.name, target: policy.target, enforcement: policy.enforcement, conditions: policy.conditions, rules: policy.rules, bypass_actors: actors });
}

function matchingRulesetPolicy(expected: Json, observed: Json): boolean {
  const { id, name } = record(expected);
  const live = record(observed);
  const policy = normalizedPolicy(expected);
  return policy !== undefined && live.id === id && live.name === name && equal(policy, normalizedPolicy(live) ?? null);
}

function rulesetNames(value: Json | undefined): Json[] {
  return list(value).map((entry) => typeof entry === "string" ? entry : record(entry).name ?? null);
}

async function isFrozenCapture(dir: string, paths: string[]): Promise<boolean> {
  const rawPath = join(dir, "raw");
  const hashes: Record<string, string> = {
    "cleanup.json": "ee9340306db00b57fb1a2643ac785eaeadfff6b043e9b44356e4c368f70d5b82",
    "direct.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "dispatch.json": "f4fb943761cb59401d9d2bb6d237c3beae650d4d65131084446f5c9470b49f7f",
    "fresh.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "ids.env": "71096abdbe4c27adb86a1fc4bc0b0d219776a6d0ea36705cd4caea1f83982352",
    "lab-after.json": "c053af7f6a76656a57aa3bc477c51632c32c6c0051a7319ff6e02cbca77ea913",
    "lab-before.json": "d533ad7e8325e11eec886d785693a9b6c7d0dd06bb726856a906ccf2d3d5f184",
    "owned.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "preflight.json": "333498ec13d638bcded53d818793dceaecc8384b9ef023c9eca5b51088c98efa",
    "rerun.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "ruleset.json": "95c418aa41c786b41e6b744e994d2f955e7035084bc63346db0624b7d07d9966",
    "setup.json": "637ce99189664868c3ddab125a7d84e476976f5812eb5a141e45e678b0361ede",
    "strict.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
  };
  if (!equal([...paths].sort(), Object.keys(hashes).sort())) return false;
  for (const path of paths) {
    const bytes = await Bun.file(join(rawPath, path)).arrayBuffer();
    if (createHash("sha256").update(new Uint8Array(bytes)).digest("hex") !== hashes[path]) return false;
  }
  const result = await Bun.file(join(dir, "result.md")).arrayBuffer();
  return createHash("sha256").update(new Uint8Array(result)).digest("hex") === "6ca27ff765e8bab35c40a8123b7b255cca3af5ff972235484c4104ca4846bebb";
}

function pullInventory(values: Json[]): RecordJson | undefined {
  const state: RecordJson = {};
  for (const value of values) {
    const pull = record(value);
    const head = record(pull.head);
    const base = record(pull.base);
    if (head.ref === undefined) return undefined;
    const headRef = str(head.ref);
    if (headRef !== "tap-experiment" && !headRef.startsWith("velnor/formula/") && base.ref !== "tap-experiment") continue;
    const id = num(pull.number);
    if (id === undefined || !Number.isSafeInteger(id) || id <= 0 || Object.hasOwn(state, id) ||
      str(base.ref) === "" || !fullSha(head.sha)) return undefined;
    state[id] = { head: headRef, base: base.ref, sha: head.sha };
  }
  return state;
}

type Files = Record<string, RecordJson>;
type ReadScope = { kind: "check run" | "workflow run"; head: string; scope: (entry: RecordJson) => boolean };
type Corroboration = { what: string; args: string[]; expected: Json; mode: "equal" | "includes" | "absent" | "ruleset-policy" | "head-set" | "run-pulls"; scope?: ReadScope; refute?: (live: Json) => string[] };
type ReadAnswer = (args: string[]) => Json | null;
type DispatchReceipt = { kind: "receipt"; inputs: RecordJson; record: RecordJson } | { kind: "error"; problem: string };
const FRESH_STEP = "Reconcile experiment proposal";
const FRESH_ATTEMPT = 1;

const REQUIRED_CHECK_NAMES = ["Formula checks", "Other required", "DCO"];
const EXPERIMENT_WORKFLOWS = [{ name: "Tap experiment check", path: ".github/workflows/tap-experiment-check.yml" }, { name: "Tap experiment other", path: ".github/workflows/tap-experiment-other.yml" }];
const PULL_FIELDS = ["number", "user.login", "created_at", "base.ref"];
const TERMINAL_PULL_FIELDS = [...PULL_FIELDS, "head.sha", "state", "title", "merged_at", "merge_commit_sha", "merged_by.login"];
const CHECK_FIELDS = ["id", "name", "app.id", "head_sha", "status", "conclusion", "started_at", "completed_at", "check_suite.id"];
const RUN_FIELDS = ["id", "name", "path", "event", "head_sha", "status", "conclusion", "created_at", "run_started_at", "check_suite_id", "run_attempt", "head_branch", "head_repository.full_name", "repository.full_name"];
const BRANCH_PULL_JQ = `.[] | {number,created_at,closed_at,head_ref:.head.ref,head_repository:.head.repo.full_name,base_ref:.base.ref}`;
const DISPATCH_RUN_FIELDS = ["id", "event", "head_sha", "status", "conclusion", "created_at"];
const COMMIT_FIELDS = ["sha", "parents.0.sha", "parents.1.sha", "commit.message", "commit.author.email", "commit.committer.email", "commit.committer.date"];
const STRICT_COMMIT_IDENTITY = ["sha", "author.id", "author.login", "committer.id", "committer.login", "commit.author.name", "commit.author.email", "commit.committer.name", "commit.committer.email"];
const REVIEW_FIELDS = ["id", "user.login", "state", "commit_id", "submitted_at"];
const REPOSITORY_SETTINGS = ["allow_auto_merge", "default_branch", "delete_branch_on_merge", "visibility", "allow_squash_merge", "allow_merge_commit", "allow_rebase_merge"];
const ACTIONS_SETTINGS = ["enabled", "allowed_actions", "sha_pinning_required"];
const EXPERIMENT_BRANCHES = ["tap-experiment", "velnor/formula"];
const LIVE_EXPERIMENT_PULLS = `.[] | select(.base.ref == "tap-experiment" or .head.ref == "tap-experiment" or (.head.ref | startswith("velnor/formula/"))) | {number, "head.ref":.head.ref, "base.ref":.base.ref}`;
const HEAD_READS = [
  { file: "fresh.json", pull: "fresh.pr", runs: "fresh.runs", checks: "fresh.check-runs" },
  { file: "rerun.json", pull: "rerun-a.after.rest", runs: "rerun-a.runs", checks: "rerun-a.check-runs" },
  { file: "rerun.json", pull: "rerun-c.after.rest", runs: "rerun-c.runs", checks: "rerun-c.check-runs" },
  { file: "strict.json", pull: "strict-a.pr", runs: "strict-a.runs", checks: "strict-a.check-runs" },
  { file: "strict.json", pull: "strict-b.pr", runs: "strict-b.runs", checks: "strict-b.check-runs" },
  { file: "owned.json", pull: "owned-1.pr", runs: "owned-1.runs", checks: "owned-1.check-runs" },
  { file: "owned.json", pull: "owned-3.pr", runs: "owned-3.runs", checks: "owned-3.check-runs" },
  { file: "owned.json", pull: "neg.pr", runs: "neg.runs", checks: "neg.check-runs" },
];
const HEAD_PULLS = [
  ...HEAD_READS.map(({ file, pull }) => ({ file, pull })),
  { file: "rerun.json", pull: "rerun-b.after.rest" },
  { file: "strict.json", pull: "strict-a.clean-rest" },
  { file: "strict.json", pull: "strict-b.clean-rest" },
  { file: "owned.json", pull: "owned-2.pr" },
  { file: "owned.json", pull: "neg.after-merge.pr" },
];
const [REPO_OWNER, REPO_NAME] = REPO.split("/");
const HEAD_QUERY = `query($number:Int!, $endCursor:String) { repository(owner:"${REPO_OWNER}", name:"${REPO_NAME}") { pullRequest(number:$number) { timelineItems(first:100, after:$endCursor, itemTypes:[HEAD_REF_FORCE_PUSHED_EVENT, PULL_REQUEST_COMMIT]) { pageInfo { hasNextPage endCursor } nodes { ... on HeadRefForcePushedEvent { beforeCommit { oid } afterCommit { oid } } ... on PullRequestCommit { commit { oid } } } } } } }`;
const HEAD_JQ = ".data.repository.pullRequest.timelineItems.nodes[] | (.commit.oid, .beforeCommit.oid, .afterCommit.oid) | select(. != null) | tojson";
const AUTO_MERGE_JQ = `.[] | select(.event | test("^auto_(squash|merge)_(enabled|disabled)$")) | {"created_at":.created_at,"enabled":(.event | endswith("enabled"))}`;
const FRESH_EVENTS_JQ = `.[] | select(.event | test("^auto_(squash|merge)_(enabled|disabled)$")) | {event,created_at,"actor.id":.actor.id,"actor.login":.actor.login,"actor.type":.actor.type}`;
const FRESH_ATTEMPT_FIELDS = ["id", "event", "head_sha", "head_branch", "path", "run_attempt", "status", "conclusion", "repository.full_name", "head_repository.full_name"];
const FRESH_JOB_FIELDS = ["id", "name", "run_id", "run_attempt", "head_sha", "status", "conclusion"];
const NEGATIVE_STEP = "Negative control verifier ran";
const FRESH_REC_FIELDS = ["pullRequestNumber", "path", "expectedHeadOid", "resultingHead"];
const DISPATCH_INPUTS = {
  fresh: ["fresh", "one", "yes"],
  "rerun-a": ["rerun", "hold", "yes"],
  "rerun-b": ["rerun", "hold", "yes"],
  "rerun-c": ["rerun", "three", "yes"],
  "strict-a-open": ["strict-a", "one", "no"],
  "strict-b-open": ["strict-b", "one", "no"],
  "strict-a-merge": ["strict-a", "one", "yes"],
  "strict-b-merge": ["strict-b", "one", "yes"],
  "owned-1": ["owned", "one", "yes"],
  "owned-2": ["owned", "one", "no"],
  "owned-3": ["owned", "three", "no"],
  "owned-neg": ["negative-control", "one", "no"],
  "direct-control": ["direct-control", "one", "no"],
} as const;
const PULL_READS = [
  { file: "fresh.json", tag: "fresh.pr", fields: TERMINAL_PULL_FIELDS },
  { file: "rerun.json", tag: "rerun-c.after.rest", fields: TERMINAL_PULL_FIELDS },
  { file: "strict.json", tag: "strict-a.pr", fields: TERMINAL_PULL_FIELDS },
  { file: "strict.json", tag: "strict-b.pr", fields: TERMINAL_PULL_FIELDS },
  { file: "owned.json", tag: "owned-3.pr", fields: [...PULL_FIELDS, "head.sha"] },
  { file: "owned.json", tag: "neg.after-merge.pr", fields: TERMINAL_PULL_FIELDS },
];
const COMMIT_READS = [
  { file: "fresh.json", tag: "fresh.squash-commit" },
  { file: "fresh.json", tag: "fresh.proposal-commit" },
  { file: "rerun.json", tag: "rerun-c.squash-commit" },
  { file: "strict.json", tag: "strict-a.squash-commit" },
  { file: "strict.json", tag: "strict-b.squash-commit" },
  { file: "strict.json", tag: "strict-b.new-head-commit" },
  { file: "owned.json", tag: "owned-1.head-commit" },
  { file: "owned.json", tag: "owned-3.head-commit" },
  { file: "owned.json", tag: "neg.head-commit" },
  { file: "owned.json", tag: "neg.merge-commit" },
];

function commandsOf(files: Files, name: string): CommandRecord[] {
  return arr(obj(files[name]?.observed).commands) as unknown as CommandRecord[];
}

function fieldAt(value: Json | undefined, field: string): Json {
  let current: Json | undefined = value;
  for (const segment of field.split(".")) {
    if (Array.isArray(current)) current = current[Number(segment)];
    else if (typeof current === "object" && current !== null) current = current[segment];
    else return null;
  }
  return current ?? null;
}

function project(value: Json | undefined, fields: string[]): RecordJson {
  return Object.fromEntries(fields.map((field) => [field, fieldAt(value, field)]));
}

function jqProjection(fields: string[]): string {
  const path = (field: string): string => field.split(".").map((segment) => /^\d+$/.test(segment) ? `[${segment}]` : `.${segment}`).join("");
  return `{${fields.map((field) => `"${field}":${path(field)}`).join(",")}}`;
}

function normalizeFreshRecord(receipt: Json): RecordJson {
  return { ...project(receipt, FRESH_REC_FIELDS), enabledBy: project(record(receipt).enabledBy, ["__typename", "login"]) };
}

function headOf(cmds: CommandRecord[], tag: string): string {
  return str(obj(obj(J(cmds, tag)).head).sha);
}

function enabledAt(pull: RecordJson): string {
  const request = str(obj(pull.autoMergeRequest).enabledAt);
  if (request !== "") return request;
  return arr(obj(pull.timelineItems).nodes).map(obj).filter((node) => node.__typename === "AutoSquashEnabledEvent").map((node) => str(node.createdAt)).sort()[0] ?? "";
}

function negativeBaseTip(cmds: CommandRecord[]): string {
  const refs = listed(readList(cmds, "neg.tip"), []).filter((entry) => entry.ref === "refs/heads/tap-experiment");
  return refs.length === 1 ? str(obj(refs[0]!.object).sha) : "";
}

function recomputed(files: Files, ids: Record<string, string>): Record<string, Predicates> {
  const rulesetId = Number(ids.RULESET_ID);
  const rerun = commandsOf(files, "rerun.json");
  const owned = commandsOf(files, "owned.json");
  return {
    "branch-rules.json": evalBranchRules(commandsOf(files, "branch-rules.json"), rulesetId),
    "fresh.json": evalFresh(commandsOf(files, "fresh.json")),
    "rerun.json": { ...evalRerunA(rerun), ...evalRerunB(rerun), ...evalRerunC(rerun) },
    "strict.json": evalStrict(commandsOf(files, "strict.json")),
    "owned.json": { ...evalNegativeCreation(owned), ...evalOwned(owned), ...evalNegative(owned, negativeBaseTip(owned)) },
    "direct.json": evalDirect(commandsOf(files, "direct.json"), rulesetId),
  };
}

function predicateProblems(files: Files, ids: Record<string, string>): string[] {
  return Object.entries(recomputed(files, ids)).flatMap(([name, predicates]) => {
    const missing = (REQUIRED_PREDICATES[name] ?? []).filter((predicate) => predicate !== "measurement_complete" && predicates[predicate] === undefined);
    const falsified = Object.entries(predicates).filter(([, predicate]) => !predicate.value).map(([predicate]) => predicate);
    return [...missing.map((predicate) => `${name} predicate ${predicate} is not recomputed`), ...falsified.map((predicate) => `${name} predicate ${predicate} recomputes false from the recorded commands`)];
  });
}

function rulesetProblems(files: Files, ids: Record<string, string>): string[] {
  const readback = obj(files["ruleset.json"]?.observed?.readback);
  const pullRule = obj(arr(readback.rules).map(obj).find((rule) => rule.type === "pull_request")?.parameters);
  const refName = obj(obj(readback.conditions).ref_name);
  const tuple = [pullRule.require_code_owner_review, pullRule.dismiss_stale_reviews_on_push, pullRule.required_approving_review_count, pullRule.allowed_merge_methods] as Json;
  const holds = readback.id === Number(ids.RULESET_ID) && readback.enforcement === "active" && same(refName.include as Json, ["refs/heads/tap-experiment"]) && same(refName.exclude as Json, []) && same(tuple, [true, true, 0, ["squash"]]) && same(normPolicy(readback), normPolicy(expectedReadback(RULESET_PAYLOAD)));
  return holds ? [] : ["ruleset.json readback does not match the ruleset of the plan"];
}

function measurementFor(cmds: CommandRecord[], pullTag: string, runsTag: string, checksTag: string): Measurement {
  const unreadable: string[] = [];
  const pull = obj(J(cmds, pullTag));
  return {
    head: headOf(cmds, pullTag),
    pullNumber: Number(pull.number),
    branch: str(obj(pull.head).ref),
    runs: listed(readKeyed(cmds, runsTag, "workflow_runs"), unreadable),
    checks: listed(readKeyed(cmds, checksTag, "check_runs"), unreadable),
  };
}

function pairProblems(label: string, pair: RequiredPair): string[] {
  if (pair.kind === "absent") return [`${label}: no required pair: ${pair.reason}`];
  return [pair.formula, pair.other]
    .filter(({ run, check }) => !(time(run.run_started_at) <= time(check.completed_at)))
    .map(({ run, check }) => `${label}: run ${String(run.id)} started after its check run ${String(check.id)} completed`);
}

function enabledBeforeOther(label: string, pair: RequiredPair, pull: RecordJson): string[] {
  if (pair.kind === "absent") return [];
  return time(enabledAt(pull)) < time(pair.other.check.completed_at) ? [] : [`${label}: auto-merge was not enabled before the selected Other required check completed`];
}

type Enablement = { file: string; pull: string; graphql: string; runs: string; checks: string };
const HELD_RERUN: Enablement = { file: "rerun.json", pull: "rerun-a.after.rest", graphql: "rerun-a.after.graphql", runs: "rerun-a.runs", checks: "rerun-a.check-runs" };
const STRICT_B: Enablement = { file: "strict.json", pull: "strict-b.pr", graphql: "strict-b.graphql", runs: "strict-b.runs", checks: "strict-b.check-runs" };

function enablementPair(files: Files, { file, pull, runs, checks }: Enablement): RequiredPair {
  const cmds = commandsOf(files, file);
  return selectRequiredPair(measurementFor(cmds, pull, runs, checks));
}

function heldRerunProblems(files: Files): string[] {
  const pair = enablementPair(files, HELD_RERUN);
  const held = pair.kind === "pair" && pair.other.check.conclusion !== "failure" ? ["held rerun: the selected Other required check did not fail"] : [];
  return [...pairProblems("held rerun", pair), ...held, ...enabledBeforeOther("held rerun", pair, gqlPull(J(commandsOf(files, HELD_RERUN.file), HELD_RERUN.graphql)))];
}

function strictEnablementProblems(files: Files): string[] {
  const pair = enablementPair(files, STRICT_B);
  return [...pairProblems("strict-b enablement", pair), ...enabledBeforeOther("strict-b enablement", pair, gqlPull(J(commandsOf(files, STRICT_B.file), STRICT_B.graphql)))];
}

function disabledBeforeOther(what: string, live: Json, enabled: string, pair: RequiredPair): string[] {
  if (pair.kind === "absent") return [];
  const completed = time(pair.other.check.completed_at);
  return list(live).map(record)
    .filter((entry) => entry.enabled === false && time(entry.created_at) >= time(enabled) && time(entry.created_at) <= completed)
    .map((entry) => `live ${what} holds a disable at ${str(entry.created_at)} after the enable at ${enabled} and before the selected Other required check completed`);
}

function ownedWaitProblems(files: Files): string[] {
  const cmds = commandsOf(files, "owned.json");
  const waits = arr(files["owned.json"]?.observed?.waits).map(obj);
  return [{ n: 1, checks: "owned-1:checks", phase: "owned:phase-1" }, { n: 3, checks: "owned-3:checks", phase: "owned:phase-3" }].flatMap(({ n, checks, phase }) => {
    const label = `owned wait for H${n}`;
    const pair = selectRequiredPair(measurementFor(cmds, `owned-${n}.pr`, `owned-${n}.runs`, `owned-${n}.check-runs`));
    if (pair.kind === "absent") return pairProblems(label, pair);
    const completed = Math.max(time(pair.formula.check.completed_at), time(pair.other.check.completed_at));
    const waited = time(waits.find((wait) => wait.name === checks)?.ended_at) >= completed && time(waits.find((wait) => wait.name === phase)?.started_at) >= completed;
    return [...pairProblems(label, pair), ...(waited ? [] : [`${label}: the wait ended or the phase started before the selected required checks completed`])];
  });
}

function omittedFromRecord(live: Json, expected: Json, { kind, head, scope }: ReadScope, what: string): string[] {
  const recordedIds = new Set(list(expected).map((entry) => record(entry).id));
  return list(live).map(record)
    .filter((entry) => entry.head_sha === head && scope(entry) && !recordedIds.has(entry.id))
    .map((entry) => `live ${what} holds ${kind} ${String(entry.id)} (${str(entry.name)}) that the recorded read omits`);
}

function matches(live: Json, expected: Json, mode: Corroboration["mode"]): boolean {
  if (mode === "equal") return equal(live, expected);
  if (mode === "ruleset-policy") return matchingRulesetPolicy(expected, live);
  if (mode === "head-set") return Array.isArray(live) && live.length > 0 && live.every(fullSha) && equal([...new Set(live)].sort(), expected);
  if (mode === "run-pulls") return Array.isArray(live) && live.length > 0;
  return Array.isArray(live) && Array.isArray(expected) && expected.length > 0 && expected.every((item) => live.some((candidate) => equal(candidate, item)));
}

function runPullMatches(run: RecordJson, pullNumber: number, branch: string, pulls: Json): boolean {
  if (run.head_branch !== branch || run["head_repository.full_name"] !== REPO || run["repository.full_name"] !== REPO) return false;
  const numbers = run.pull_numbers;
  if (!Array.isArray(numbers)) return false;
  if (numbers.length !== 0) return numbers.every((number) => number === pullNumber);
  const created = time(run.created_at);
  if (!Number.isFinite(created) || !Array.isArray(pulls)) return false;
  const candidates = new Set<number>();
  for (const entry of pulls.map(record)) {
    const number = num(entry.number);
    const opened = time(entry.created_at);
    const closed = entry.closed_at === null ? Infinity : time(entry.closed_at);
    if (number === undefined || !Number.isSafeInteger(number) || number <= 0 ||
      !Number.isFinite(opened) || Number.isNaN(closed) || closed <= opened ||
      entry.head_ref !== branch || entry.head_repository !== REPO || entry.base_ref !== "tap-experiment") return false;
    if (opened === created || closed === created) return false;
    if (opened < created && created < closed) candidates.add(number);
  }
  return candidates.size === 1 && candidates.has(pullNumber);
}

function dispatchAttempt(files: Files, runId: number): { args: string[]; expected: Json; jobs: string[] } {
  const head = freshWorkflowHead(files);
  const attempt = `repos/${REPO}/actions/runs/${runId}/attempts/${FRESH_ATTEMPT}`;
  return {
    args: ["api", attempt, "--jq", jqProjection(FRESH_ATTEMPT_FIELDS)],
    expected: project({ id: runId, event: "workflow_dispatch", head_sha: head, head_branch: "main", path: ".github/workflows/tap-experiment.yml", run_attempt: FRESH_ATTEMPT, status: "completed", conclusion: "success", repository: { full_name: REPO }, head_repository: { full_name: REPO } }, FRESH_ATTEMPT_FIELDS),
    jobs: ["api", `${attempt}/jobs?per_page=100`, "--paginate", "--jq", `.jobs[] | select(.name == "probe") | ${jqProjection(FRESH_JOB_FIELDS)}`],
  };
}

function freshWorkflowHead(files: Files): string {
  const preflight = obj(files["preflight.json"]?.observed);
  return str(obj(obj(preflight.prerequisites).workflow_identity).merge_commit_sha);
}

function liveDispatchReceipt(files: Files, what: string, runId: number, read: ReadAnswer): DispatchReceipt {
  const fail = (problem: string): DispatchReceipt => ({ kind: "error", problem });
  if (!Number.isSafeInteger(runId) || runId <= 0) return fail(`${what} has no valid recorded workflow ID`);
  const { args, expected, jobs } = dispatchAttempt(files, runId);
  const attempt = read(args);
  if (attempt === null || !equal(attempt, expected)) return fail(`live ${what} workflow attempt differs from the recorded`);
  const result = read(jobs);
  const job = record(list(result ?? undefined)[0]);
  if (!Array.isArray(result) || result.length !== 1 || !Number.isSafeInteger(job.id) || Number(job.id) <= 0 ||
    job.name !== "probe" || job.run_id !== record(attempt).id || job.run_attempt !== FRESH_ATTEMPT || job.head_sha !== record(attempt).head_sha ||
    job.status !== "completed" || job.conclusion !== "success") return fail(`live ${what} has no unique successful probe job`);
  const live = record(read(["run", "view", "--repo", REPO, "--job", String(job.id), "--log"]));
  const inputs = record(live.inputs);
  const receipt = record(live.record);
  if (Object.keys(inputs).length !== 3 || Object.keys(receipt).length === 0) return fail(`live ${what} has no readable inputs and RECORD`);
  return { kind: "receipt", inputs, record: receipt };
}

function measurementReceipt(files: Files, label: string, caseName: string, runId: number): Json | null {
  const measurement = caseName.startsWith("strict-") ? "strict" :
    caseName === "negative-control" ? "owned" : caseName === "direct-control" ? "direct" : caseName;
  const logs = commandsOf(files, `${measurement}.json`).filter((command) => command.tag === `dispatch.${label}.log`);
  const log = logs.length === 1 ? logs[0] : undefined;
  if (log?.exit_code !== 0 || !equal(log.argv, ["gh", "run", "view", String(runId), "--repo", REPO, "--log"])) return null;
  return record(decodeDispatchReceipt(log.stdout)).record ?? null;
}

function experimentReceiptProblems(files: Files, ids: Record<string, string>, read: ReadAnswer): string[] {
  const fresh = obj(J(commandsOf(files, "fresh.json"), "fresh.pr"));
  const strict = obj(J(commandsOf(files, "strict.json"), "strict-a.pr"));
  const dispatches = list(files["dispatch.json"]?.observed?.dispatches).map(record);
  const freshHead = str(obj(fresh.head).sha);
  const strictHead = str(obj(strict.head).sha);
  const anchoredReceipts: Record<string, RecordJson> = {
    fresh: { pullRequestNumber: fresh.number ?? null, path: "enabled", expectedHeadOid: freshHead, resultingHead: freshHead, enabledBy: { __typename: "Bot", login: APP_LOGIN } },
    "strict-a-merge": { pullRequestNumber: strict.number ?? null, path: "merged_directly", expectedHeadOid: strictHead, resultingHead: strictHead, enabledBy: null },
  };
  const known = new Set<number>();
  let previousStart = -Infinity;
  return Object.entries(DISPATCH_INPUTS).flatMap(([label, [CASE, PAYLOAD, AUTOMERGE]]) => {
    const candidates = dispatches.filter((entry) => entry.label === label);
    const what = label === "strict-a-merge" ? "strict-a direct dispatch RECORD" : `${label} dispatch RECORD`;
    if (candidates.length !== 1) return [`${what} has no unique recorded run`];
    const entry = candidates[0]!;
    const run = record(entry.run);
    const runId = num(run.id) ?? 0;
    if (label === "fresh" && runId !== Number(ids.FRESH_RUN)) return [`${what} has the wrong recorded workflow ID`];
    if (known.has(runId)) return [`${what} reuses a recorded workflow ID`];
    known.add(runId);
    const started = time(run.created_at);
    if (!Number.isFinite(started) || started <= previousStart) return [`${what} is outside the planned dispatch order`];
    previousStart = started;
    const receipt = liveDispatchReceipt(files, what, runId, read);
    if (receipt.kind === "error") return [receipt.problem];
    const anchored = anchoredReceipts[label];
    if (anchored !== undefined && !equal(normalizeFreshRecord(receipt.record), normalizeFreshRecord(anchored))) {
      return [`live ${what} disagrees with the recorded PR, head or actor`];
    }
    if (!equal(receipt.inputs, { CASE, PAYLOAD, AUTOMERGE })) return [`live ${what} disagrees with the planned inputs`];
    if (!equal(receipt.record, entry.record ?? null)) return [`live ${what} differs from the archived receipt`];
    return equal(receipt.record, measurementReceipt(files, label, CASE, runId)) ? [] : [`live ${what} differs from the measurement receipt`];
  });
}

function corroborations(files: Files, ids: Record<string, string>): { reads: Corroboration[]; problems: string[] } {
  const reads: Corroboration[] = [];
  const problems: string[] = [];
  const recorded = (file: string, tag: string): RecordJson | null => {
    const value = J(commandsOf(files, file), tag);
    if (value === null || typeof value !== "object" || Array.isArray(value)) problems.push(`${file} does not record ${tag}`);
    return value !== null && typeof value === "object" && !Array.isArray(value) ? value : null;
  };
  const add = (what: string, endpoint: string, jq: string, expected: Json, mode: Corroboration["mode"] = "equal", scope?: ReadScope, refute?: Corroboration["refute"]): void => {
    reads.push({ what, args: ["api", labResource(endpoint), ...(endpoint.includes("per_page=100") ? ["--paginate"] : []), "--jq", jq], expected, mode, scope, refute });
  };
  add("setup commit", `commits/${ids.SETUP_SHA}`, jqProjection(["sha"]), { sha: ids.SETUP_SHA ?? null });
  const installations = [
    { id: 187008728, app_id: 5973607, app_slug: APP_LOGIN },
    { id: 187010636, app_id: 5973672, app_slug: PRODUCTION_APP_SLUG },
  ].map((app) => ({
    ...app, owner: REPO_OWNER, target_type: "Organization", repository_selection: "selected",
    suspended_at: null, permissions: APP_PERMISSIONS,
  }));
  const installationJq = `.installations[] | select(.app_slug == "${APP_LOGIN}" or .app_slug == "${PRODUCTION_APP_SLUG}") | {id,app_id,app_slug,owner:.account.login,target_type,repository_selection,suspended_at,permissions}`;
  reads.push({ what: "active lab and production App installations", args: ["api", `orgs/${REPO_OWNER}/installations?per_page=100`, "--paginate", "--jq", installationJq],
    expected: installations, mode: "includes", refute: (live) => list(live).length === installations.length ? [] : ["live App installation inventory contains a duplicate or missing installation"] });
  for (const entry of arr(files["dispatch.json"]?.observed?.dispatches).map(obj)) {
    const run = obj(entry.run);
    add(`dispatch run ${str(entry.label)}`, `actions/runs/${String(run.id)}`, jqProjection(DISPATCH_RUN_FIELDS), project(run, DISPATCH_RUN_FIELDS));
  }
  for (const { file, tag, fields } of PULL_READS) {
    const pull = recorded(file, tag);
    if (pull !== null) add(`pull request of ${tag}`, `pulls/${String(pull.number)}`, jqProjection(fields), project(pull, fields));
  }
  const pullHeads = new Map<number, Set<string>>();
  const headsByBranch = new Map<string, Set<string>>();
  const branchRuns = new Map<string, Map<number, RecordJson[]>>();
  for (const { file, pull } of HEAD_PULLS) {
    const read = recorded(file, pull);
    if (read !== null) {
      const head = headOf(commandsOf(files, file), pull);
      pullHeads.set(Number(read.number), (pullHeads.get(Number(read.number)) ?? new Set<string>()).add(head));
      const branch = str(record(read.head).ref);
      headsByBranch.set(branch, (headsByBranch.get(branch) ?? new Set<string>()).add(head));
    }
  }
  for (const [number, heads] of pullHeads) {
    reads.push({ what: `head history of pull request ${number}`, args: ["api", "graphql", "--paginate", "-F", `number=${number}`, "-f", `query=${HEAD_QUERY}`, "--jq", HEAD_JQ], expected: [...heads].sort(), mode: "head-set" });
  }
  for (const tag of ["strict-a.pr", "strict-b.pr"]) {
    const strictPull = recorded("strict.json", tag);
    if (strictPull === null) continue;
    const number = Number(strictPull.number);
    add(`reviews of ${tag}`, `pulls/${number}/reviews?per_page=100`, `.[] | ${jqProjection(REVIEW_FIELDS)}`, []);
    for (const head of pullHeads.get(number) ?? []) {
      const bot = { id: BOT_ID, login: BOT_LOGIN };
      const signature = { name: BOT_LOGIN, email: BOT_EMAIL };
      add(`commit identity in ${tag} at ${head}`, `commits/${head}`, jqProjection(STRICT_COMMIT_IDENTITY),
        project({ sha: head, author: bot, committer: bot, commit: { author: signature, committer: signature } }, STRICT_COMMIT_IDENTITY));
    }
    if (tag === "strict-a.pr") add("strict-a auto-merge events", `issues/${number}/events?per_page=100`, FRESH_EVENTS_JQ, []);
  }
  for (const { file, pull, runs, checks } of HEAD_READS) {
    const cmds = commandsOf(files, file);
    const { head, pullNumber, branch } = measurementFor(cmds, pull, runs, checks);
    const requiredCheck = (entry: RecordJson): boolean => REQUIRED_CHECK_NAMES.includes(str(entry.name));
    const recordedChecks = listed(readKeyed(cmds, checks, "check_runs"), []).filter(requiredCheck);
    const experimentRun = (entry: RecordJson): boolean => entry.event === "pull_request" &&
      EXPERIMENT_WORKFLOWS.some((workflow) => entry.name === workflow.name || entry.path === workflow.path);
    const recordedRuns = listed(readKeyed(cmds, runs, "workflow_runs"), []).filter(experimentRun);
    if (recordedRuns.some((run) => !Array.isArray(run.pull_requests) ||
      run.pull_requests.some((entry) => record(entry).number !== pullNumber))) {
      problems.push(`${file} ${runs} records a run for a different pull request than ${pullNumber}`);
    }
    for (const [kind, tag, entries] of [["check run", checks, recordedChecks], ["workflow run", runs, recordedRuns]] as const) {
      for (const entry of entries) {
        const label = `${file} ${tag} records ${kind} ${String(entry.id)} (${str(entry.name)})`;
        if (entry.head_sha !== head) problems.push(`${label} on head ${str(entry.head_sha)}, not the measured head ${head}`);
        else if (entry.status !== "completed") problems.push(`${label} with status ${str(entry.status)}, not completed`);
      }
    }
    const names = REQUIRED_CHECK_NAMES.map((name) => `.name==${JSON.stringify(name)}`).join(" or ");
    add(`check runs of ${checks}`, `commits/${head}/check-runs?per_page=100`, `.check_runs[] | select(${names}) | ${jqProjection(CHECK_FIELDS)}`, recordedChecks.map((entry) => project(entry, CHECK_FIELDS)), "includes", { kind: "check run", head, scope: requiredCheck });
    const archivedRuns = recordedRuns.map((entry) => project(entry, RUN_FIELDS));
    const projection = `(${jqProjection(RUN_FIELDS)}) + {pull_numbers:[.pull_requests[].number]}`;
    const inScope = (entry: RecordJson): boolean => experimentRun(entry) && entry.head_branch === branch &&
      (!Array.isArray(entry.pull_numbers) || entry.pull_numbers.length === 0 || entry.pull_numbers.includes(pullNumber));
    add(`workflow runs of ${runs}`, `actions/runs?event=pull_request&head_sha=${head}&per_page=100`, `.workflow_runs[] | ${projection}`, archivedRuns, "includes", { kind: "workflow run", head, scope: inScope }, (live) => {
      const liveRuns = list(live).map(record).filter((entry) => archivedRuns.some((known) => known.id === entry.id));
      const branchEntries = branchRuns.get(branch) ?? new Map<number, RecordJson[]>();
      branchEntries.set(pullNumber, [...(branchEntries.get(pullNumber) ?? []), ...liveRuns]);
      branchRuns.set(branch, branchEntries);
      return [];
    });
  }
  const strictAMergeRun = obj(arr(files["dispatch.json"]?.observed?.dispatches).map(obj).find((entry) => entry.label === "strict-a-merge")?.run);
  const strictAMergeAt = time(strictAMergeRun.created_at);
  if (!Number.isFinite(strictAMergeAt)) problems.push("dispatch.json does not record strict-a-merge created_at");
  const strictBOpenHead = headOf(commandsOf(files, "strict.json"), "strict-b.clean-rest");
  if (fullSha(strictBOpenHead) && Number.isFinite(strictAMergeAt)) {
    const names = REQUIRED_CHECK_NAMES.map((name) => `.name==${JSON.stringify(name)}`).join(" or ");
    reads.push({
      what: "strict-b opening check runs",
      args: ["api", labResource(`commits/${strictBOpenHead}/check-runs?per_page=100`), "--paginate", "--jq", `.check_runs[] | select(${names}) | ${jqProjection(CHECK_FIELDS)}`],
      expected: [],
      mode: "run-pulls",
      refute: (live) => {
        const failures: string[] = [];
        const checks = list(live).map(record);
        for (const check of checks) {
          const completedAt = time(check.completed_at);
          if (check.head_sha !== strictBOpenHead || check.status !== "completed" || check.conclusion !== "success" ||
            !Number.isFinite(completedAt) || completedAt > strictAMergeAt) {
            failures.push(`live strict-b opening check run ${String(check.id)} (${str(check.name)}) is not green before strict-a-merge`);
          }
        }
        for (const [name, appId] of REQUIRED_CHECKS) {
          const matched = checks.some((check) => check.name === name && check["app.id"] === appId &&
            check.head_sha === strictBOpenHead && check.status === "completed" && check.conclusion === "success" &&
            Number.isFinite(time(check.completed_at)) && time(check.completed_at) <= strictAMergeAt);
          if (!matched) failures.push(`live strict-b opening head lacks passing ${name} check run before strict-a-merge`);
        }
        return failures;
      },
    });
  }
  const branches = new Set(HEAD_READS.map(({ file, pull }) => str(obj(obj(J(commandsOf(files, file), pull)).head).ref)));
  for (const branch of branches) {
    if (!plannedBranches.slice(1).includes(branch)) {
      problems.push("measured pull request has no experiment head branch");
      continue;
    }
    const endpoint = `pulls?state=all&head=${REPO_OWNER}:${encodeURIComponent(branch)}&base=tap-experiment&per_page=100`;
    add(`pull requests of experiment branch ${branch}`, endpoint, BRANCH_PULL_JQ, [], "run-pulls", undefined, (live) => {
      const measured = branchRuns.get(branch);
      if (measured === undefined) return [`live workflow runs of experiment branch ${branch} were not read`];
      return [...measured].flatMap(([number, runs]) => runs
        .filter((run) => !runPullMatches(run, number, branch, live))
        .map((run) => `live workflow run ${String(run.id)} cannot be attributed to measured pull request ${number}`));
    });
  }
  for (const enablement of [HELD_RERUN, STRICT_B]) {
    const { file, pull, graphql } = enablement;
    const cmds = commandsOf(files, file);
    const what = `auto-merge enablement of ${graphql}`;
    const enabled = enabledAt(gqlPull(J(cmds, graphql)));
    const pair = enablementPair(files, enablement);
    add(what, `issues/${String(obj(J(cmds, pull)).number)}/events?per_page=100`, AUTO_MERGE_JQ, [{ created_at: enabled, enabled: true }], "includes", undefined, (live) => disabledBeforeOther(what, live, enabled, pair));
  }
  for (const { file, tag } of COMMIT_READS) {
    const commit = recorded(file, tag);
    if (commit !== null) add(`commit of ${tag}`, `commits/${str(commit.sha)}`, jqProjection(COMMIT_FIELDS), project(commit, COMMIT_FIELDS));
  }
  const fresh = commandsOf(files, "fresh.json");
  const freshPull = obj(J(fresh, "fresh.pr"));
  const freshNumber = String(freshPull.number);
  const freshEnabled = enabledAt(gqlPull(J(fresh, "fresh.graphql")));
  add("fresh dispatch workflow revision", `pulls/${WORKFLOW_FIX_PULL_REQUEST}`, jqProjection(["number", "merged", "merge_commit_sha"]), { number: WORKFLOW_FIX_PULL_REQUEST, merged: true, merge_commit_sha: freshWorkflowHead(files) });
  add("fresh auto-merge event actor", `issues/${freshNumber}/events?per_page=100`, FRESH_EVENTS_JQ,
    [{ event: "auto_squash_enabled", created_at: freshEnabled, "actor.id": BOT_ID, "actor.login": BOT_LOGIN, "actor.type": "Bot" }]);
  add("fresh pull request reviews", `pulls/${freshNumber}/reviews?per_page=100`, `.[] | ${jqProjection(REVIEW_FIELDS)}`, []);
  const owned = commandsOf(files, "owned.json");
  const negativeHead = headOf(owned, "neg.pr");
  const negativePair = selectRequiredPair(measurementFor(owned, "neg.pr", "neg.runs", "neg.check-runs"));
  if (negativePair.kind === "absent") problems.push(`negative control: no required pair: ${negativePair.reason}`);
  else {
    const { run, check: checkRun } = negativePair.formula;
    const runId = num(run.id);
    const attempt = num(run.run_attempt);
    const jobId = num(checkRun.id);
    if (runId === undefined || attempt === undefined || jobId === undefined ||
      ![runId, attempt, jobId].every((id) => Number.isSafeInteger(id) && id > 0)) problems.push("negative control: invalid Formula checks identity");
    else add("negative-control replacement step", `actions/runs/${runId}/attempts/${attempt}/jobs?per_page=100`,
      `.jobs[] | select(.id == ${jobId}) | {id,name,run_id,run_attempt,head_sha,status,conclusion,steps:[.steps[] | select(.name == "${NEGATIVE_STEP}") | {name,status,conclusion}]}`,
      [{ id: jobId, name: "Formula checks", run_id: runId, run_attempt: attempt, head_sha: negativeHead, status: "completed", conclusion: "success", steps: [{ name: NEGATIVE_STEP, status: "completed", conclusion: "success" }] }]);
  }
  for (const { reviews, pull } of [{ reviews: "owned.reviews", pull: "owned-3.pr" }, { reviews: "neg.reviews", pull: "neg.pr" }]) {
    const read = readList(owned, reviews);
    add(`reviews of ${reviews}`, `pulls/${String(obj(J(owned, pull)).number)}/reviews?per_page=100`, `.[] | ${jqProjection(REVIEW_FIELDS)}`, read.ok ? read.value.map((entry) => project(entry, REVIEW_FIELDS)) : null);
  }
  const baseline = obj(files["lab-before.json"]?.observed);
  add("restored lab repository settings", "", jqProjection(REPOSITORY_SETTINGS), project(baseline.settings, REPOSITORY_SETTINGS));
  add("restored lab Actions settings", "actions/permissions", jqProjection(ACTIONS_SETTINGS), project(baseline.actions, ACTIONS_SETTINGS));
  for (const branch of EXPERIMENT_BRANCHES) {
    const scope = branch === "tap-experiment" ? `.ref == "refs/heads/${branch}"` : `.ref | startswith("refs/heads/${branch}/")`;
    add(`remaining experiment refs under ${branch}`, `git/matching-refs/heads/${branch}`, `[.[] | select(${scope}) | .ref]`, []);
  }
  add("open experiment pull requests after cleanup", "pulls?state=open&per_page=100", LIVE_EXPERIMENT_PULLS, []);
  const ownedPull = obj(J(owned, "owned-3.pr"));
  add("closed owned pull request after cleanup", `pulls/${String(ownedPull.number)}`, jqProjection(["number", "head.sha", "state"]), { ...project(ownedPull, ["number", "head.sha"]), state: "closed" });
  const cleanup = files["cleanup.json"]?.observed;
  const createdRuns = list(record(cleanup?.created).runs);
  const cleanupRuns = new Set(createdRuns);
  const archivedRuns = list(cleanup?.runs).map(record);
  const terminalRuns = new Set(archivedRuns.filter((entry) => entry.status === "completed").map((entry) => entry.id));
  const dispatchRuns = list(files["dispatch.json"]?.observed?.dispatches).map((entry) => record(record(entry).run).id);
  if (cleanupRuns.size === 0 || createdRuns.length !== cleanupRuns.size ||
    !createdRuns.every((id) => typeof id === "number" && Number.isSafeInteger(id) && id > 0) ||
    archivedRuns.length !== cleanupRuns.size || terminalRuns.size !== cleanupRuns.size ||
    !createdRuns.every((id) => terminalRuns.has(id)) ||
    !dispatchRuns.every((id) => cleanupRuns.has(id ?? null))) {
    problems.push("cleanup has no complete inventory of experiment runs");
  } else {
    const enumerated = new Set(dispatchRuns);
    const expectedHeads = new Set([...headsByBranch.values()].flatMap((heads) => [...heads]));
    const archivedHeads = list(record(cleanup?.created).heads);
    if (archivedHeads.length !== expectedHeads.size || new Set(archivedHeads).size !== expectedHeads.size ||
      !archivedHeads.every((head) => typeof head === "string" && expectedHeads.has(head))) {
      problems.push("cleanup has no complete inventory of authenticated experiment heads");
    }
    const knownPaths = EXPERIMENT_WORKFLOWS.map(({ path }) => `.path == ${JSON.stringify(path)}`).join(" or ");
    const seen = new Map<number, RecordJson>();
    for (const [branch, heads] of headsByBranch) {
      for (const head of heads) {
        const endpoint = `actions/runs?event=pull_request&head_sha=${head}&per_page=100`;
        const projection = `.workflow_runs[] | select((${knownPaths}) and .head_branch == ${JSON.stringify(branch)}) | {id,status,conclusion,run_started_at,updated_at,event,path,head_sha,head_branch,repository:.repository.full_name,head_repository:.head_repository.full_name}`;
        add(`cleanup run inventory for ${branch} at ${head}`, endpoint, projection, [], "run-pulls", undefined, (live) => {
          const failures: string[] = [];
          const runs = list(live).map(record);
          const strictBOpen = branch === "velnor/formula/strict-b" && head === strictBOpenHead;
          for (const run of runs) {
            const id = num(run.id);
            if (id === undefined || !Number.isSafeInteger(id) || id <= 0 || run.event !== "pull_request" ||
              !EXPERIMENT_WORKFLOWS.some(({ path }) => path === run.path) ||
              run.head_sha !== head || run.head_branch !== branch || run.repository !== REPO || run.head_repository !== REPO) {
              failures.push(`live cleanup inventory for ${head} contains an invalid workflow run`);
              continue;
            }
            const prior = seen.get(id);
            if (prior !== undefined && !equal(prior, run)) failures.push(`live cleanup run ${id} has conflicting responses`);
            seen.set(id, run);
            enumerated.add(id);
            if (!cleanupRuns.has(id) || run.status !== "completed") failures.push(`live cleanup run ${id} is absent from cleanup or not terminal`);
            if (strictBOpen) {
              const startedAt = time(run.run_started_at);
              const updatedAt = time(run.updated_at);
              if (run.conclusion !== "success" || !Number.isFinite(startedAt) || !Number.isFinite(updatedAt) ||
                startedAt > updatedAt || !Number.isFinite(strictAMergeAt) || updatedAt > strictAMergeAt) {
                failures.push(`live strict-b opening workflow run ${id} (${str(run.path)}) is not green before strict-a-merge`);
              }
            }
          }
          if (strictBOpen) {
            for (const { path } of EXPERIMENT_WORKFLOWS) {
              const matched = runs.some((run) => run.path === path && run.status === "completed" &&
                run.conclusion === "success" && Number.isFinite(time(run.updated_at)) &&
                Number.isFinite(strictAMergeAt) && time(run.updated_at) <= strictAMergeAt);
              if (!matched) failures.push(`live strict-b opening head lacks passing ${path} workflow run before strict-a-merge`);
            }
          }
          return failures;
        });
      }
    }
    for (const id of createdRuns) add(`terminal cleanup run ${String(id)}`, `actions/runs/${String(id)}`,
      jqProjection(["id", "status"]), { id, status: "completed" }, "equal", undefined, () =>
        enumerated.has(id) ? [] : [`terminal cleanup run ${String(id)} does not belong to the authenticated experiment inventory`]);
  }
  const rulesetId = obj(files["ruleset.json"]?.observed?.readback).id;
  for (const tag of ["direct.suite-app", "direct.suite-owner"]) {
    const suite = recorded("direct.json", tag);
    if (suite === null) continue;
    add(`rule suite of ${tag}`, `rulesets/rule-suites/${String(suite.id)}`, RULE_SUITE_JQ, ruleSuiteView(suite));
    for (const entry of arr(suite.rule_evaluations).map(obj).filter((evaluation) => obj(evaluation.rule_source).type === "ruleset")) {
      if (obj(entry.rule_source).id !== rulesetId) problems.push(`direct.json ${tag} attributes the ${str(entry.rule_type)} evaluation to ruleset ${String(obj(entry.rule_source).id)}, not the experiment ruleset ${String(rulesetId)}`);
    }
  }
  if (typeof rulesetId === "number") {
    add(`experiment ruleset ${rulesetId} (it must be deleted)`, `rulesets/${rulesetId}`, ".", null, "absent");
    const baselineRules = list(baseline.ruleset_inventory).map((rule) => project(rule, ["id", "name"]));
    add("restored ruleset inventory", "rulesets?per_page=100", ".[] | {id,name}", baselineRules, "includes", undefined,
      (live) => list(live).length === baselineRules.length ? [] : ["live restored ruleset inventory has a different size from the recorded"]);
    const after = record(obj(files["lab-after.json"]?.observed).projection);
    for (const original of list(baseline.ruleset_inventory)) {
      const { id, name } = record(original);
      if (typeof id !== "number" || !Number.isSafeInteger(id) || id <= 0 || typeof name !== "string") {
        problems.push("baseline ruleset has no valid identity");
        continue;
      }
      const restored = list(after.ruleset_inventory).filter((rule) => record(rule).id === id);
      if (restored.length !== 1 || !matchingRulesetPolicy(original, restored[0] ?? null)) problems.push(`archived restored ruleset policy ${name} differs from the baseline`);
      const read = ["api", labResource(`rulesets/${id}`), "--jq", jqProjection(["id", "name", "target", "enforcement", "conditions", "rules", "bypass_actors"])];
      reads.push({ what: `restored ruleset policy ${name}`, args: read, expected: original, mode: "ruleset-policy" });
    }
  } else problems.push("ruleset.json readback does not record the experiment ruleset ID");
  return { reads, problems };
}

export function liveReads(dir: string): Array<{ args: string[]; absent: boolean }> {
  const { files, ids } = loadPass(join(dir, "raw"));
  return corroborations(files, ids).reads.map((read) => ({ args: read.args, absent: read.mode === "absent" }));
}

export function collectExperimentReceipts(dir: string, read: ReadAnswer): string[] {
  const { files, ids } = loadPass(join(dir, "raw"));
  return experimentReceiptProblems(files, ids, read);
}

const RULE_SUITE_JQ = `{"id":.id,"result":.result,"ref":.ref,"before_sha":.before_sha,"after_sha":.after_sha,"evaluations":[.rule_evaluations[] | {"rule_source_type":.rule_source.type,"enforcement":.enforcement,"rule_type":.rule_type,"result":.result,"details":.details}]}`;

function ruleSuiteView(suite: RecordJson): RecordJson {
  return {
    ...project(suite, ["id", "result", "ref", "before_sha", "after_sha"]),
    evaluations: arr(suite.rule_evaluations).map(obj).map((entry) => {
      const sourceType = obj(entry.rule_source).type ?? null;
      return { rule_source_type: sourceType, enforcement: sourceType === "ruleset" ? "deleted ruleset" : entry.enforcement ?? null, rule_type: entry.rule_type ?? null, result: entry.result ?? null, details: entry.details ?? null };
    }),
  };
}

function loadPass(rawPath: string): { files: Files; ids: Record<string, string> } {
  const texts = readEvidence(rawPath);
  const files: Files = {};
  for (const [name, text] of Object.entries(texts)) if (name.endsWith(".json") && name !== "summary.json") files[name] = record(parseArchivedJson(text));
  const ids = Object.fromEntries((texts["ids.env"] ?? "").split(/\r?\n/).filter(Boolean).map((line) => line.split("=", 2) as [string, string]));
  return { files, ids };
}

async function verifyPass(rawPath: string, result: string): Promise<string[]> {
  const outcome = verifyTrial(readEvidence(rawPath), result);
  const { files, ids } = loadPass(rawPath);
  const unfinished = Object.entries(files).filter(([, file]) => file.status !== "pass").map(([name, file]) => `${name} has status ${str(file.status)}`);
  const offline = [...(outcome.ok ? [] : outcome.problems), ...unfinished, ...predicateProblems(files, ids), ...rulesetProblems(files, ids), ...heldRerunProblems(files), ...strictEnablementProblems(files), ...ownedWaitProblems(files)];
  const { reads, problems } = corroborations(files, ids);
  const live = reads.flatMap((read) => {
    if (read.mode === "absent") return ghAbsent(read.args) ? [] : [`live ${read.what} was not found absent`];
    const answer = ghMaybe(read.args);
    if (answer === null) return [`live ${read.what} could not be read`];
    const comparable = read.scope?.kind === "workflow run" ? list(answer).map((run) =>
      Object.fromEntries(RUN_FIELDS.map((field) => [field, record(run)[field] ?? null]))) : answer;
    return [...(matches(comparable, read.expected, read.mode) ? [] : [`live ${read.what} differs from the recorded`]), ...(read.scope === undefined ? [] : omittedFromRecord(answer, read.expected, read.scope, read.what)), ...(read.refute?.(answer) ?? [])];
  });
  return [...offline, ...problems, ...live, ...experimentReceiptProblems(files, ids, ghMaybe)];
}

async function main(dir: string): Promise<void> {
  const rawPath = join(dir, "raw");
  const result = await Bun.file(join(dir, "result.md")).text();
  const treeProblems = rawTreeProblems(rawPath);
  if (treeProblems.length > 0) {
    for (const problem of treeProblems) console.error(`evidence check failed: ${problem}`);
    process.exitCode = 1;
    return;
  }
  const verdicts = result.split(/\r?\n/).filter((line) => line.startsWith("Verdict:"));
  if (verdicts.includes("Verdict: PASS")) {
    const problems = await verifyPass(rawPath, result);
    for (const problem of problems) console.error(`evidence check failed: ${problem}`);
    if (problems.length > 0) process.exitCode = 1;
    else console.log("evidence ok PASS");
    return;
  }
  check("exactly one valid verdict line", verdicts.length === 1 && verdicts[0] === "Verdict: FAIL");

  const paths = [...new Bun.Glob("**/*").scanSync({ cwd: rawPath, dot: true, onlyFiles: true })];
  const frozen = await isFrozenCapture(dir, paths);
  const files: Record<string, RecordJson> = {};
  for (const path of paths) {
    const text = await Bun.file(join(rawPath, path)).text();
    if (path.endsWith(".json")) files[path] = record(parseArchivedJson(text));
  }
  const required = ["lab-before.json", "ruleset.json", "dispatch.json", "fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json", "lab-after.json", "cleanup.json"];
  check("required evidence exists", required.every((name) => Object.hasOwn(files, name)));
  const order: Record<string, number> = { "preflight.json": 1, "lab-before.json": 1, "setup.json": 1, "ruleset.json": 1, "dispatch.json": 2, "fresh.json": 3, "rerun.json": 4, "strict.json": 5, "owned.json": 6, "direct.json": 7, "lab-after.json": 8, "cleanup.json": 8 };
  for (const [name, value] of Object.entries(files)) {
    const status = str(value.status);
    const reason = str(value.reason).trim();
    check("evidence has status, observed and required reason", ["pass", "fail", "not_run"].includes(status) && Object.hasOwn(value, "observed") && (status === "pass" || reason.length > 0));
    if (status === "not_run") {
      const match = /measurement\s+([1-8])\s+failed/i.exec(reason);
      check("not_run names an earlier failed measurement", match !== null && Object.entries(files).some(([other, entry]) => entry.status === "fail" && order[other] === Number(match[1]) && (order[other] ?? Infinity) < (order[name] ?? 0)));
    }
  }
  const allowed = new Set(["PLAN_PR", "SETUP_PR", "SETUP_SHA", "RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"]);
  const ids: RecordJson = {};
  let idsValid = true;
  for (const line of (await Bun.file(join(rawPath, "ids.env")).text()).split(/\r?\n/).filter(Boolean)) {
    const match = /^([A-Z_]+)=([a-z0-9]+)$/.exec(line);
    if (!match || !allowed.has(match[1]!) || Object.hasOwn(ids, match[1]!)) { idsValid = false; continue; }
    const key = match[1]!;
    const value = match[2]!;
    const sha = key === "SETUP_SHA" || key === "NEG_HEAD" || key.endsWith("_HEAD") || key.endsWith("_HEAD_NEW") || key.endsWith("_MERGE");
    if (sha ? !/^[a-f0-9]{40}$/.test(value) : !/^[1-9][0-9]*$/.test(value) || !Number.isSafeInteger(Number(value))) idsValid = false;
    ids[key] = sha ? value : Number(value);
  }
  check("ids.env contains valid plan keys", idsValid);
  const dispatch = files["dispatch.json"] ?? {};
  const observed = record(dispatch.observed);
  check("dispatch captures the failed preregistered invocation", dispatch.status === "fail" && equal(observed.argv ?? null, ["gh", "api", "--include", "--method", "POST", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches", "-f", "ref=main", "-f", "inputs[case]=fresh", "-f", "inputs[payload]=one", "-f", "inputs[automerge]=yes", "-F", "return_run_details=true", "-H", "X-GitHub-Api-Version: 2022-11-28"]) && observed.http_status === 422 && typeof observed.exit_code === "number" && Number.isInteger(observed.exit_code) && observed.exit_code !== 0);
  const ruleset = files["ruleset.json"] ?? {};
  const cleanup = files["cleanup.json"] ?? {};
  const created = record(cleanup.created);
  check("ruleset creation and readback identify the created resource", typeof ids.RULESET_ID === "number" && ids.RULESET_ID > 0 && ruleset.id === ids.RULESET_ID && record(ruleset.created).id === ids.RULESET_ID && record(ruleset.readback).id === ids.RULESET_ID && created.ruleset === ids.RULESET_ID);
  const failures = Object.entries(files).filter(([, value]) => value.status === "fail");
  check("FAIL names a failed predicate", failures.some(([name]) => new RegExp(`Failed predicate: measurement ${order[name]}(?:\\D|$)`, "i").test(result)) || /Failed predicate: cleanup\b/i.test(result) && cleanup.status === "fail");

  const before = files["lab-before.json"] ?? {};
  const after = files["lab-after.json"] ?? {};
  const projection = (value: RecordJson): Json => ({ settings: value.settings ?? null, rulesets: rulesetNames(value.rulesets) });
  check("before and after projections match", Object.hasOwn(before, "settings") && Object.hasOwn(after, "settings") && Array.isArray(before.rulesets) && Array.isArray(after.rulesets) && equal(projection(before), projection(after)));
  const branches = list(created.branches).map(str);
  const prs = list(created.prs);
  const runs = list(created.runs);
  const positiveId = (value: Json | undefined): boolean => typeof value === "number" && Number.isSafeInteger(value) && value > 0;
  check("cleanup resource inventory is valid", Array.isArray(created.branches) && Array.isArray(created.prs) && Array.isArray(created.runs) && branches.every((branch) => plannedBranches.includes(branch)) && new Set(branches).size === branches.length && prs.every(positiveId) && runs.every(positiveId) && ["FRESH_PR", "RERUN_PR", "STRICT_A_PR", "STRICT_B_PR", "OWNED_PR", "NEG_PR"].every((key) => ids[key] === undefined || prs.includes(ids[key]!)) && ["FIRST_RUN", "FRESH_RUN", "RERUN_RUN_C", "STRICT_A_RUN", "STRICT_B_RUN", "OWNED_RUN_STALE", "DIRECT_RUN"].every((key) => ids[key] === undefined || runs.includes(ids[key]!)));
  check("cleanup predicates are recorded", cleanup.ruleset_deleted === true && cleanup.branches_left === 0 && cleanup.runs_terminal === true && cleanup.preexisting_untouched === true && equal(list(cleanup.prs_closed).slice().sort(), prs.slice().sort()));
  const preflight = record((files["preflight.json"] ?? {}).observed);
  const initialRefs = record(preflight.branch_refs);
  const initialBranches = Array.isArray(initialRefs["tap-experiment"]) && Array.isArray(initialRefs["velnor/formula"]) ? branchInventory([...list(initialRefs["tap-experiment"]), ...list(initialRefs["velnor/formula"])]) : undefined;
  const initialPulls = Array.isArray(preflight.open_experiment_pull_requests) ? pullInventory(preflight.open_experiment_pull_requests) : undefined;
  const pages = gh(["api", "--paginate", "--slurp", labResource("rulesets?per_page=100")]);
  const liveRules = rulesetInventory(flattenPages(pages));
  const names = rulesetNames(before.rulesets);
  const beforeInventory = rulesetInventory(before.ruleset_inventory);
  const afterInventory = rulesetInventory(after.ruleset_inventory);
  const identitiesMatch = beforeInventory !== undefined && afterInventory !== undefined && liveRules !== undefined && equal(beforeInventory, afterInventory) && equal(beforeInventory, liveRules) && equal(Object.keys(beforeInventory).sort(), names.slice().sort()) && Object.entries(beforeInventory).every(([name, id]) => {
    const original = list(before.ruleset_inventory).map(record).find((entry) => entry.name === name && entry.id === id);
    const restored = list(after.ruleset_inventory).map(record).find((entry) => entry.name === name && entry.id === id);
    const policy = normalizedPolicy(original);
    const live = record(ghMaybe(["api", labResource(`rulesets/${String(id)}`)]));
    return policy !== undefined && live.id === id && live.name === name && equal(policy, normalizedPolicy(restored) ?? null) && equal(policy, normalizedPolicy(live) ?? null);
  });
  check("live rulesets retain the baseline", Array.isArray(pages) && pages.length > 0 && pages.every(Array.isArray) && liveRules !== undefined && !Object.values(liveRules).includes(ids.RULESET_ID ?? null) && equal(names, rulesetNames(flattenPages(pages))) && (frozen || identitiesMatch));
  const repo = record(gh(["api", labResource()]));
  const actions = record(gh(["api", labResource("actions/permissions")]));
  check("live settings restored", equal({ allow_auto_merge: repo.allow_auto_merge ?? null, default_branch: repo.default_branch ?? null, delete_branch_on_merge: repo.delete_branch_on_merge ?? null, visibility: repo.visibility ?? null, actions }, after.settings ?? null));
  const refs: Json[] = [];
  let refsValid = true;
  for (const branch of plannedBranches) {
    const values = gh(["api", labResource(`git/matching-refs/heads/${branch}`)]);
    refsValid &&= Array.isArray(values) && values.every((value) => str(record(value).ref) !== "");
    refs.push(...list(values).filter((value) => record(value).ref === `refs/heads/${branch}`));
  }
  const liveBranches = branchInventory(refs);
  check("live branches retain the baseline", refsValid && initialBranches !== undefined && liveBranches !== undefined && equal(initialBranches, liveBranches) && branches.every((branch) => !Object.hasOwn(liveBranches, `refs/heads/${branch}`)));
  const pullPages = gh(["api", "--paginate", "--slurp", labResource("pulls?state=open&per_page=100")]);
  const livePulls = Array.isArray(pullPages) && pullPages.length > 0 && pullPages.every(Array.isArray) ? pullInventory(flattenPages(pullPages)) : undefined;
  check("live pull requests retain the baseline", initialPulls !== undefined && livePulls !== undefined && equal(initialPulls, livePulls) && prs.every((id) => { const pull = record(gh(["api", labResource(`pulls/${String(id)}`)])); return pull.number === id && pull.state === "closed"; }));
  check("recorded probe runs are terminal", runs.every((id) => { const run = record(gh(["api", labResource(`actions/runs/${String(id)}`)])); return run.id === id && run.status === "completed"; }));
  const failed = checks.filter((item) => !item.ok);
  if (failed.length) { for (const item of failed) console.error(`evidence check failed: ${item.name}`); process.exitCode = 1; return; }
  console.log("evidence ok FAIL");
}

if (import.meta.main) {
  try {
    await main(resolve(process.argv[2] ?? dirname(fileURLToPath(import.meta.url))));
  } catch {
    console.error("evidence could not be verified");
    process.exitCode = 1;
  }
}
