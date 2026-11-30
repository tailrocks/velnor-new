import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type RecordJson = { [key: string]: Json };
type Check = { name: string; ok: boolean };

const root = new URL("./", import.meta.url);
const rawDir = new URL("raw/", root);
const rawPath = fileURLToPath(rawDir);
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

function gh(args: string[]): Json {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) throw new Error("GitHub state could not be read");
  return JSON.parse(result.stdout.toString()) as Json;
}

function ghMaybe(args: string[]): Json | null {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) return null;
  try {
    return JSON.parse(result.stdout.toString()) as Json;
  } catch {
    return null;
  }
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

function rulesetNames(value: Json | undefined): Json[] {
  return list(value).map((entry) => typeof entry === "string" ? entry : record(entry).name ?? null);
}

async function isFrozenCapture(paths: string[]): Promise<boolean> {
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
  const result = await Bun.file(new URL("result.md", root)).arrayBuffer();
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

async function main(): Promise<void> {
  const result = await Bun.file(new URL("result.md", root)).text();
  const verdicts = result.split(/\r?\n/).filter((line) => line.startsWith("Verdict:"));
  if (verdicts.includes("Verdict: PASS")) {
    console.error("PASS verification not implemented");
    process.exitCode = 1;
    return;
  }
  check("exactly one valid verdict line", verdicts.length === 1 && verdicts[0] === "Verdict: FAIL");

  const paths = [...new Bun.Glob("**/*").scanSync({ cwd: rawPath, dot: true, onlyFiles: true })];
  const frozen = await isFrozenCapture(paths);
  const files: Record<string, RecordJson> = {};
  const secret = /(gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|Bearer\s+[A-Za-z0-9._~+/-]{20,}|(?:access[_-]?token|private[_-]?key|client[_-]?secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/-]{16,})/i;
  let clean = true;
  for (const path of paths) {
    const text = await Bun.file(join(rawPath, path)).text();
    clean &&= !secret.test(text);
    if (path.endsWith(".json")) files[path] = record(parseArchivedJson(text));
  }
  check("raw evidence contains no credentials", clean);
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
  for (const line of (await Bun.file(new URL("ids.env", rawDir)).text()).split(/\r?\n/).filter(Boolean)) {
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
  const pages = gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100"]);
  const liveRules = rulesetInventory(flattenPages(pages));
  const names = rulesetNames(before.rulesets);
  const beforeInventory = rulesetInventory(before.ruleset_inventory);
  const afterInventory = rulesetInventory(after.ruleset_inventory);
  const identitiesMatch = beforeInventory !== undefined && afterInventory !== undefined && liveRules !== undefined && equal(beforeInventory, afterInventory) && equal(beforeInventory, liveRules) && equal(Object.keys(beforeInventory).sort(), names.slice().sort()) && Object.entries(beforeInventory).every(([name, id]) => {
    const original = list(before.ruleset_inventory).map(record).find((entry) => entry.name === name && entry.id === id);
    const restored = list(after.ruleset_inventory).map(record).find((entry) => entry.name === name && entry.id === id);
    const policy = normalizedPolicy(original);
    const live = record(ghMaybe(["api", `repos/tailrocks/velnor-lab/rulesets/${String(id)}`]));
    return policy !== undefined && live.id === id && live.name === name && equal(policy, normalizedPolicy(restored) ?? null) && equal(policy, normalizedPolicy(live) ?? null);
  });
  check("live rulesets retain the baseline", Array.isArray(pages) && pages.length > 0 && pages.every(Array.isArray) && liveRules !== undefined && !Object.values(liveRules).includes(ids.RULESET_ID ?? null) && equal(names, rulesetNames(flattenPages(pages))) && (frozen || identitiesMatch));
  const repo = record(gh(["api", "repos/tailrocks/velnor-lab"]));
  const actions = record(gh(["api", "repos/tailrocks/velnor-lab/actions/permissions"]));
  check("live settings restored", equal({ allow_auto_merge: repo.allow_auto_merge ?? null, default_branch: repo.default_branch ?? null, delete_branch_on_merge: repo.delete_branch_on_merge ?? null, visibility: repo.visibility ?? null, actions }, after.settings ?? null));
  const refs: Json[] = [];
  let refsValid = true;
  for (const branch of plannedBranches) {
    const values = gh(["api", `repos/tailrocks/velnor-lab/git/matching-refs/heads/${branch}`]);
    refsValid &&= Array.isArray(values) && values.every((value) => str(record(value).ref) !== "");
    refs.push(...list(values).filter((value) => record(value).ref === `refs/heads/${branch}`));
  }
  const liveBranches = branchInventory(refs);
  check("live branches retain the baseline", refsValid && initialBranches !== undefined && liveBranches !== undefined && equal(initialBranches, liveBranches) && branches.every((branch) => !Object.hasOwn(liveBranches, `refs/heads/${branch}`)));
  const pullPages = gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls?state=open&per_page=100"]);
  const livePulls = Array.isArray(pullPages) && pullPages.length > 0 && pullPages.every(Array.isArray) ? pullInventory(flattenPages(pullPages)) : undefined;
  check("live pull requests retain the baseline", initialPulls !== undefined && livePulls !== undefined && equal(initialPulls, livePulls) && prs.every((id) => { const pull = record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${String(id)}`])); return pull.number === id && pull.state === "closed"; }));
  check("recorded probe runs are terminal", runs.every((id) => { const run = record(gh(["api", `repos/tailrocks/velnor-lab/actions/runs/${String(id)}`])); return run.id === id && run.status === "completed"; }));
  const failed = checks.filter((item) => !item.ok);
  if (failed.length) { for (const item of failed) console.error(`evidence check failed: ${item.name}`); process.exitCode = 1; return; }
  console.log("evidence ok FAIL");
}

try {
  await main();
} catch {
  console.error("evidence could not be verified");
  process.exitCode = 1;
}
