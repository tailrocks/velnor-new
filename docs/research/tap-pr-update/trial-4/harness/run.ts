import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  allTrue,
  failedNames,
  evalFresh,
  evalRerunA,
  evalRerunB,
  evalRerunC,
  J,
  latest,
  normPolicy,
  parseDispatch,
  parseRecord,
  requiredAllCompleted,
  requiredCompleted,
} from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { evalDirect, evalNegative, evalOwned, evalStrict } from "./evaluate-controls.ts";
import {
  API_VERSION,
  BASE_BRANCH,
  OWNER_EMAIL,
  OWNER_NAME,
  PLANNED_BRANCHES,
  PROPAGATION_BOUND_SECONDS,
  QUEUE_BOUND_SECONDS,
  RAW,
  REPO,
  RULESET_PAYLOAD,
  SETUP_SHA,
  STATE,
  WATCHDOG_STALE_SECONDS,
  api,
  arr,
  flatten,
  flattenKey,
  graphql,
  isSha,
  list,
  loadLedger,
  now,
  obj,
  parse,
  readLog,
  record,
  requireEnv,
  run,
  same,
  saveLedger,
  sleep,
  startHeartbeat,
  step,
  str,
  useLog,
  waitFor,
  writeAtomic,
  writeJson,
} from "./lib.ts";
import type { CommandRecord, Json, Ledger, Obj, WaitRecord } from "./lib.ts";

requireEnv();

const MEASUREMENT_NAMES: Record<number, string> = {
  1: "lab state and ruleset",
  2: "dispatch contract",
  3: "fresh proposal",
  4: "re-proposal",
  5: "strict queue",
  6: "code-owner controls",
  7: "direct-push controls",
  8: "cleanup",
};

const repoPath = (path: string): string => `repos/${REPO}/${path}`;
const refPath = (branch: string): string => repoPath(`git/matching-refs/heads/${branch}`);
const CLONE = join(STATE, "clone");
const GIT_AUTH = ["-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"];

let L: Ledger = loadLedger();

type MResult = { status: "pass" | "fail"; reason?: string; observed: Obj; failed_predicates?: string[] };

function exactRefs(value: Json, branch: string): Obj[] {
  return arr(value).map(obj).filter((entry) => entry.ref === `refs/heads/${branch}`);
}

function setId(key: string, value: string | number): void {
  const ids = obj(L.intents.ids) as Record<string, Json>;
  ids[key] = value;
  L.intents.ids = ids;
  saveLedger(L);
}

function predicatesJson(predicates: Predicates): Json {
  return predicates as unknown as Json;
}

function waitFailed(waits: WaitRecord[]): WaitRecord | undefined {
  return waits.find((wait) => wait.outcome === "expired");
}

function commandsOf(log: string): Json {
  return readLog(log) as unknown as Json;
}

export async function capture(prefix: string): Promise<Obj> {
  const repo = obj(parse(await api(`${prefix}.repo`, `repos/${REPO}`)));
  const actions = obj(parse(await api(`${prefix}.actions-permissions`, repoPath("actions/permissions"))));
  const rulesets = flatten(parse(await list(`${prefix}.rulesets`, repoPath("rulesets?per_page=100")))).map(obj);
  const inventory: Json[] = [];
  for (const entry of rulesets) {
    const detail = parse(await api(`${prefix}.ruleset.${String(entry.id)}`, repoPath(`rulesets/${String(entry.id)}`)));
    inventory.push({ id: entry.id as Json, ...(normPolicy(detail) as Obj) });
  }
  const pulls = flatten(parse(await list(`${prefix}.open-pulls`, repoPath("pulls?state=open&per_page=100")))).map(obj);
  const refs: Obj = {};
  for (const branch of PLANNED_BRANCHES) refs[branch] = exactRefs(parse(await api(`${prefix}.refs.${branch}`, refPath(branch))), branch);
  return {
    settings: {
      allow_auto_merge: repo.allow_auto_merge as Json,
      default_branch: repo.default_branch as Json,
      delete_branch_on_merge: repo.delete_branch_on_merge as Json,
      visibility: repo.visibility as Json,
      allow_squash_merge: repo.allow_squash_merge as Json,
      allow_merge_commit: repo.allow_merge_commit as Json,
      allow_rebase_merge: repo.allow_rebase_merge as Json,
    },
    actions: { enabled: actions.enabled as Json, allowed_actions: actions.allowed_actions as Json, sha_pinning_required: actions.sha_pinning_required as Json },
    rulesets: rulesets.map((entry) => ({ id: entry.id as Json, name: entry.name as Json })).sort((a, b) => Number(a.id) - Number(b.id)),
    ruleset_inventory: inventory.sort((a, b) => Number(obj(a).id) - Number(obj(b).id)),
    open_pull_requests: pulls.map((pull) => ({ number: pull.number as Json, head: obj(pull.head).ref as Json, base: obj(pull.base).ref as Json })).sort((a, b) => Number(a.number) - Number(b.number)),
    experiment_refs: refs,
  };
}

function projectionOf(snapshot: Obj): Json {
  return { settings: snapshot.settings as Json, actions: snapshot.actions as Json, rulesets: snapshot.rulesets as Json, ruleset_inventory: snapshot.ruleset_inventory as Json, open_pull_requests: snapshot.open_pull_requests as Json, experiment_refs: snapshot.experiment_refs as Json };
}

async function preflight(): Promise<{ status: "pass" | "fail"; reasons: string[]; observed: Obj; before: Obj }> {
  useLog("preflight");
  const reasons: string[] = [];
  const main = obj(parse(await api("preflight.main-ref", repoPath("git/ref/heads/main"))));
  const prs: Obj = {};
  for (const number of [414, 426, 428]) prs[String(number)] = obj(parse(await api(`preflight.pull-${number}`, repoPath(`pulls/${number}`))));
  const issues: Obj = {};
  for (const number of [425, 427]) issues[String(number)] = obj(parse(await api(`preflight.issue-${number}`, repoPath(`issues/${number}`))));
  const mergeShas = { fix_425: str(obj(prs["426"]).merge_commit_sha), fix_427: str(obj(prs["428"]).merge_commit_sha) };
  const compare: Obj = {};
  for (const [name, sha] of Object.entries(mergeShas)) compare[name] = obj(parse(await api(`preflight.compare-${name}`, repoPath(`compare/${sha}...main`)))).status as Json;
  const workflow = await api("preflight.workflow-tap-experiment", repoPath("contents/.github/workflows/tap-experiment.yml?ref=main"), ["-H", "Accept: application/vnd.github.raw"]);
  const text = workflow.stdout;
  const blobs: Obj = {};
  for (const name of ["tap-experiment", "tap-experiment-check", "tap-experiment-other"]) {
    blobs[name] = obj(parse(await api(`preflight.blob-main.${name}`, repoPath(`contents/.github/workflows/${name}.yml?ref=main`)))).sha as Json;
  }
  const setupBlobs: Obj = {};
  for (const name of ["tap-experiment-check", "tap-experiment-other"]) {
    setupBlobs[name] = obj(parse(await api(`preflight.blob-setup.${name}`, repoPath(`contents/.github/workflows/${name}.yml?ref=${SETUP_SHA}`)))).sha as Json;
  }
  const markers = {
    settle_pr_read: text.includes("settle_pr_read()"),
    read_pr_settled: text.includes("read_pr_settled"),
    read_rest_settled: text.includes("read_rest_settled"),
    lagging_read_object: text.includes("try fromjson catch"),
    unknown_retry_seven_attempts: /attempt < 7/.test(text),
  };
  const bot = obj(parse(await api("preflight.bot", "users/tailrocks-lab-tap-bot%5Bbot%5D")));
  const secrets = obj(parse(await api("preflight.secrets", repoPath("actions/secrets"))));
  const repo = obj(parse(await api("preflight.repo-permissions", `repos/${REPO}`)));
  const setupSha = obj(parse(await api("preflight.setup-compare", repoPath(`compare/${SETUP_SHA}...main`)))).status;
  const inflight: Obj = {};
  for (const status of ["queued", "in_progress", "waiting", "requested", "pending"]) {
    inflight[status] = obj(parse(await api(`preflight.inflight-${status}`, repoPath(`actions/workflows/tap-experiment.yml/runs?status=${status}&per_page=100`)))).total_count as Json;
  }
  const before = await capture("before");
  const experimentPulls = arr(before.open_pull_requests).map(obj).filter((pull) => pull.base === BASE_BRANCH || pull.head === BASE_BRANCH || str(pull.head).startsWith("velnor/formula/"));
  const refs = obj(before.experiment_refs);
  const rulesetNames = arr(before.rulesets).map((entry) => str(obj(entry).name));
  if (obj(prs["426"]).merged !== true || obj(issues["425"]).state !== "closed") reasons.push("velnor-lab pull request 426 (issue 425) is not merged and closed");
  if (obj(prs["428"]).merged !== true || obj(issues["427"]).state !== "closed") reasons.push("velnor-lab pull request 428 (issue 427) is not merged and closed");
  for (const [name, status] of Object.entries(compare)) if (status !== "identical" && status !== "ahead") reasons.push(`merge commit of ${name} is not an ancestor of lab main (${String(status)})`);
  if (!Object.values(markers).every(Boolean)) reasons.push("lab main tap-experiment.yml lacks a fix marker");
  if (blobs["tap-experiment-check"] !== setupBlobs["tap-experiment-check"] || blobs["tap-experiment-other"] !== setupBlobs["tap-experiment-other"]) reasons.push("check or other workflow blob on main differs from the setup commit");
  if (bot.id !== 362544673 || bot.login !== "tailrocks-lab-tap-bot[bot]") reasons.push("bot identity differs from the plan");
  const secretNames = arr(secrets.secrets).map((entry) => str(obj(entry).name));
  if (!secretNames.includes("TAP_BOT_APP_ID") || !secretNames.includes("TAP_BOT_APP_PRIVATE_KEY")) reasons.push("App secrets are missing");
  if (obj(repo.permissions).admin !== true) reasons.push("the owner credential is not an administrator of the lab");
  if (rulesetNames.includes("tap-experiment")) reasons.push("collision: a ruleset named tap-experiment exists");
  for (const [branch, found] of Object.entries(refs)) if (arr(found).length > 0) reasons.push(`collision: branch ${branch} exists`);
  if (experimentPulls.length > 0) reasons.push("collision: an experiment pull request is open");
  for (const [status, count] of Object.entries(inflight)) if (count !== 0) reasons.push(`collision: ${String(count)} tap-experiment.yml run(s) are ${status}`);
  if (setupSha !== "identical" && setupSha !== "ahead") reasons.push("setup SHA is not reachable from lab main");
  const observed: Obj = {
    checked_at: now(),
    prerequisites: {
      lab_main_head: obj(main.object).sha as Json,
      pull_requests: Object.fromEntries(Object.entries(prs).map(([number, pull]) => [number, { merged: obj(pull).merged as Json, merged_at: obj(pull).merged_at as Json, merge_commit_sha: obj(pull).merge_commit_sha as Json, title: obj(pull).title as Json }])),
      issues: Object.fromEntries(Object.entries(issues).map(([number, issue]) => [number, { state: obj(issue).state as Json, closed_at: obj(issue).closed_at as Json }])),
      merge_commit_vs_main: compare,
      fix_markers_on_main: markers,
      workflow_blobs_on_main: blobs,
      workflow_blobs_at_setup: setupBlobs,
      setup_sha: SETUP_SHA,
      setup_sha_vs_main: setupSha as Json,
      secret_names: secretNames,
      bot: { id: bot.id as Json, login: bot.login as Json, type: bot.type as Json },
      owner_permissions: obj(repo.permissions) as Json,
      in_flight_tap_experiment_runs: inflight,
    },
    collision_check: {
      rulesets: before.rulesets as Json,
      branch_refs: refs,
      experiment_open_pull_requests: experimentPulls as unknown as Json,
    },
    reasons,
    commands: commandsOf("preflight"),
  };
  return { status: reasons.length === 0 ? "pass" : "fail", reasons, observed, before };
}

async function cleanup(logName: string): Promise<Obj> {
  useLog(logName);
  const ledger = loadLedger();
  const startedAt = now();
  const actions: Json[] = [];
  const runIds = new Set<number>(ledger.created.runs);
  for (const head of ledger.created.heads) {
    const listed = await list(`cleanup.runs-for-head.${head.slice(0, 12)}`, repoPath(`actions/runs?head_sha=${head}&per_page=100`));
    for (const entry of flattenKey(parse(listed), "workflow_runs")) runIds.add(Number(entry.id));
  }
  const runStates: Json[] = [];
  for (const id of [...runIds].sort((a, b) => a - b)) {
    let state = obj(parse(await api(`cleanup.run.${id}`, repoPath(`actions/runs/${id}`))));
    if (state.status !== "completed") {
      const cancel = await api(`cleanup.cancel.${id}`, repoPath(`actions/runs/${id}/cancel`), ["--method", "POST"]);
      actions.push({ action: "cancel run", id, exit_code: cancel.exit_code });
      for (let attempt = 0; attempt < 24 && state.status !== "completed"; attempt++) {
        await sleep(5_000);
        state = obj(parse(await api(`cleanup.run-after-cancel.${id}`, repoPath(`actions/runs/${id}`))));
      }
      if (state.status !== "completed") {
        const force = await api(`cleanup.force-cancel.${id}`, repoPath(`actions/runs/${id}/force-cancel`), ["--method", "POST"]);
        actions.push({ action: "force-cancel run", id, exit_code: force.exit_code });
        for (let attempt = 0; attempt < 24 && state.status !== "completed"; attempt++) {
          await sleep(5_000);
          state = obj(parse(await api(`cleanup.run-after-force.${id}`, repoPath(`actions/runs/${id}`))));
        }
      }
    }
    runStates.push({ id, status: state.status as Json, conclusion: state.conclusion as Json });
  }
  const recordedBranches = new Set(ledger.created.branches);
  const prNumbers = new Set<number>(ledger.created.prs);
  const open = flatten(parse(await list("cleanup.open-pulls", repoPath("pulls?state=open&per_page=100")))).map(obj);
  for (const pull of open) if (recordedBranches.has(str(obj(pull.head).ref)) && obj(pull.base).ref === BASE_BRANCH) prNumbers.add(Number(pull.number));
  const prStates: Json[] = [];
  for (const number of [...prNumbers].sort((a, b) => a - b)) {
    const before = obj(parse(await api(`cleanup.pr.${number}`, repoPath(`pulls/${number}`))));
    if (before.state === "open") {
      const closed = await api(`cleanup.close-pr.${number}`, repoPath(`pulls/${number}`), ["--method", "PATCH", "-F", "state=closed"]);
      actions.push({ action: "close pull request", number, exit_code: closed.exit_code });
    }
    const after = obj(parse(await api(`cleanup.pr-after.${number}`, repoPath(`pulls/${number}`))));
    prStates.push({ number, state: after.state as Json, merged: after.merged as Json, merged_at: after.merged_at as Json });
  }
  let rulesetId = ledger.created.ruleset;
  if (rulesetId === null && ledger.created.ruleset_intent) {
    const found = flatten(parse(await list("cleanup.rulesets-by-name", repoPath("rulesets?per_page=100")))).map(obj).filter((entry) => entry.name === "tap-experiment");
    if (found.length === 1) rulesetId = Number(found[0]!.id);
  }
  let rulesetDeleted = false;
  if (rulesetId !== null) {
    const present = await api(`cleanup.ruleset-read.${rulesetId}`, repoPath(`rulesets/${rulesetId}`));
    if (present.exit_code === 0) {
      const removed = await api(`cleanup.delete-ruleset.${rulesetId}`, repoPath(`rulesets/${rulesetId}`), ["--method", "DELETE"]);
      actions.push({ action: "delete ruleset", id: rulesetId, exit_code: removed.exit_code });
    }
    const after = flatten(parse(await list("cleanup.rulesets-after", repoPath("rulesets?per_page=100")))).map(obj);
    rulesetDeleted = !after.some((entry) => entry.id === rulesetId);
  } else {
    rulesetDeleted = true;
  }
  const orderedBranches = [...ledger.created.branches].sort((a, b) => Number(a === BASE_BRANCH) - Number(b === BASE_BRANCH));
  for (const branch of orderedBranches) {
    const found = exactRefs(parse(await api(`cleanup.refs.${branch}`, refPath(branch))), branch);
    if (found.length > 0) {
      const removed = await api(`cleanup.delete-ref.${branch}`, repoPath(`git/refs/heads/${branch}`), ["--method", "DELETE"]);
      actions.push({ action: "delete branch", branch, exit_code: removed.exit_code });
    }
  }
  const remaining: Json[] = [];
  for (const branch of orderedBranches) remaining.push(...exactRefs(parse(await api(`cleanup.refs-after.${branch}`, refPath(branch))), branch));
  let restored: Json = null;
  if (ledger.created.auto_merge_intent && ledger.original.allow_auto_merge !== null) {
    const restore = await api("cleanup.restore-auto-merge", `repos/${REPO}`, ["--method", "PATCH", "-F", `allow_auto_merge=${String(ledger.original.allow_auto_merge)}`]);
    actions.push({ action: "restore allow_auto_merge", value: ledger.original.allow_auto_merge, exit_code: restore.exit_code });
    restored = obj(parse(await api("cleanup.repo-after-restore", `repos/${REPO}`))).allow_auto_merge as Json;
  }
  const after = await capture("cleanup.after");
  const compared = ledger.original.projection !== null;
  const projectionsEqual = compared ? same(ledger.original.projection, projectionOf(after)) : null;
  return {
    started_at: startedAt,
    finished_at: now(),
    cleanup_order: ["cancel outstanding runs", "close recorded pull requests", "delete ruleset", "delete recorded branches", "restore allow_auto_merge", "compare projections"],
    created: { ruleset: ledger.created.ruleset, branches: ledger.created.branches, prs: [...prNumbers].sort((a, b) => a - b), runs: [...runIds].sort((a, b) => a - b), heads: ledger.created.heads },
    actions,
    runs: runStates,
    runs_terminal: runStates.every((entry) => obj(entry).status === "completed"),
    pull_requests: prStates,
    prs_not_open: prStates.every((entry) => obj(entry).state === "closed"),
    ruleset_deleted: rulesetDeleted,
    deleted_ruleset_id: rulesetId,
    remaining_recorded_refs: remaining,
    original_allow_auto_merge: ledger.original.allow_auto_merge,
    restored_allow_auto_merge: restored,
    projection_after: projectionOf(after),
    projection_compared: compared,
    projections_equal: projectionsEqual,
    commands: commandsOf(logName),
  };
}

function cleanupOk(result: Obj): boolean {
  return result.runs_terminal === true && result.prs_not_open === true && result.ruleset_deleted === true && arr(result.remaining_recorded_refs).length === 0 && (result.projection_compared === false || result.projections_equal === true);
}

function dispatchArgv(c: string, p: string, a: string): string[] {
  return ["gh", "api", "--include", "--method", "POST", repoPath("actions/workflows/tap-experiment.yml/dispatches"), "-f", "ref=main", "-f", `inputs[case]=${c}`, "-f", `inputs[payload]=${p}`, "-f", `inputs[automerge]=${a}`, "-F", "return_run_details=true", "-H", API_VERSION];
}

async function dispatchPost(log: string, label: string, c: string, p: string, a: string): Promise<Obj> {
  return step(L, `post:${label}`, async () => {
    useLog(log);
    let rec = latest(readLog(log), `dispatch.${label}`);
    if (rec === undefined) {
      if (L.intents[`post:${label}`] !== undefined) throw new Error(`dispatch ${label} was attempted but left no receipt; inspect lab runs before resuming`);
      L.intents[`post:${label}`] = { at: now() };
      saveLedger(L);
      rec = await run(`dispatch.${label}`, dispatchArgv(c, p, a));
    }
    const parsed = parseDispatch(rec.stdout);
    const body = parsed.body ?? {};
    const runId = typeof body.workflow_run_id === "number" ? body.workflow_run_id : null;
    if (runId !== null) record(L, "runs", runId);
    return {
      label,
      case: c,
      payload: p,
      automerge: a,
      at: rec.at,
      exit_code: rec.exit_code,
      http_status: parsed.http_status,
      run_id: runId,
      run_url: (body.run_url ?? null) as Json,
      html_url: (body.html_url ?? null) as Json,
      accepted: parsed.http_status === 200 && runId !== null && typeof body.run_url === "string" && typeof body.html_url === "string",
    };
  });
}

export async function dispatchDone(log: string, label: string, post: Obj): Promise<Obj> {
  return step(L, `done:${label}`, async () => {
    useLog(log);
    const runId = post.run_id as number;
    const waited = await waitFor({
      name: `dispatch-run:${label}`,
      measures: "seconds from the start of polling, right after the accepted dispatch response was parsed, until the dispatched run reports status completed; includes hosted-runner queueing and is not a measurement of the experiment",
      intervalMs: 30_000,
      boundSeconds: QUEUE_BOUND_SECONDS,
      probe: async () => {
        const state = obj(parse(await api(`poll.${label}.run`, repoPath(`actions/runs/${runId}`), [], { log: "polls" })));
        return { done: state.status === "completed", value: state };
      },
    });
    const runState = obj(parse(await api(`dispatch.${label}.run`, repoPath(`actions/runs/${runId}`))));
    await list(`dispatch.${label}.jobs`, repoPath(`actions/runs/${runId}/jobs?per_page=100`));
    let logRec = await run(`dispatch.${label}.log`, ["gh", "run", "view", String(runId), "--repo", REPO, "--log"]);
    for (let attempt = 0; attempt < 5 && parseRecord(logRec.stdout) === null && runState.status === "completed"; attempt++) {
      await sleep(15_000);
      logRec = await run(`dispatch.${label}.log`, ["gh", "run", "view", String(runId), "--repo", REPO, "--log"]);
    }
    const rec = parseRecord(logRec.stdout);
    const head = rec === null ? "" : str(rec.resultingHead);
    if (isSha(head)) record(L, "heads", head);
    if (rec !== null && typeof rec.pullRequestNumber === "number") record(L, "prs", rec.pullRequestNumber);
    return {
      label,
      run_id: runId,
      event: runState.event as Json,
      head_sha: runState.head_sha as Json,
      status: runState.status as Json,
      conclusion: runState.conclusion as Json,
      created_at: runState.created_at as Json,
      wait: waited.wait as unknown as Json,
      record: rec as Json,
      record_present: rec !== null,
      pull_request: rec !== null && typeof rec.pullRequestNumber === "number" ? rec.pullRequestNumber : null,
      resulting_head: isSha(head) ? head : null,
    };
  });
}

async function proposal(log: string, label: string, c: string, p: string, a: string): Promise<{ post: Obj; done: Obj | null; rec: Obj | null }> {
  const post = await dispatchPost(log, label, c, p, a);
  if (post.accepted !== true) return { post, done: null, rec: null };
  const done = await dispatchDone(log, label, post);
  return { post, done, rec: done.record === null ? null : obj(done.record) };
}

export async function collect(prefix: string, pr: number): Promise<{ head: string; merged: boolean }> {
  const rest = obj(parse(await api(`${prefix}.pr`, repoPath(`pulls/${pr}`))));
  const head = str(obj(rest.head).sha);
  if (isSha(head)) record(L, "heads", head);
  await graphql(`${prefix}.graphql`, pr);
  await list(`${prefix}.runs`, repoPath(`actions/runs?event=pull_request&head_sha=${head}&per_page=100`));
  await list(`${prefix}.check-runs`, repoPath(`commits/${head}/check-runs?per_page=100`));
  await list(`${prefix}.reviews`, repoPath(`pulls/${pr}/reviews?per_page=100`));
  await list(`${prefix}.commits`, repoPath(`pulls/${pr}/commits?per_page=100`));
  if (rest.merged === true && isSha(rest.merge_commit_sha)) await api(`${prefix}.squash-commit`, repoPath(`commits/${str(rest.merge_commit_sha)}`));
  await api(`${prefix}.proposal-commit`, repoPath(`commits/${head}`));
  return { head, merged: rest.merged === true };
}

export async function waitMerged(prefix: string, pr: number): Promise<{ wait: WaitRecord; merged: boolean }> {
  const result = await waitFor({
    name: `${prefix}:merge`,
    measures: "seconds from the start of polling until the pull request reports merged; ends without a merge when the pull request closes unmerged, or 660 seconds after the last of the three required check runs completed (the plan's 600 second window plus 60 seconds of observation margin); includes hosted-runner queueing of the check runs",
    intervalMs: 30_000,
    boundSeconds: QUEUE_BOUND_SECONDS,
    probe: async () => {
      const rest = obj(parse(await api(`poll.${prefix}.pr`, repoPath(`pulls/${pr}`), [], { log: "polls" })));
      if (rest.merged === true) return { done: true, value: true, ended_by: "pull request merged" };
      if (rest.state === "closed") return { done: true, value: false, ended_by: "pull request closed without a merge" };
      const head = str(obj(rest.head).sha);
      const checks = flattenKey(parse(await list(`poll.${prefix}.checks`, repoPath(`commits/${head}/check-runs?per_page=100`), { log: "polls" })), "check_runs");
      const settled = requiredAllCompleted(checks);
      if (settled.all_completed && Date.now() - settled.max_completed > 660_000) return { done: true, value: false, ended_by: "660 seconds passed after the last required check completed with no merge" };
      return { done: false, value: false };
    },
  });
  return { wait: result.wait, merged: result.value };
}

async function waitChecks(prefix: string, head: string, only: string | null): Promise<{ wait: WaitRecord }> {
  const result = await waitFor({
    name: `${prefix}:checks`,
    measures: `seconds from the start of polling until ${only === null ? "the three required check runs (Formula checks, Other required, DCO)" : `the ${only} check run`} on the proposal head report completed; includes hosted-runner queueing`,
    intervalMs: 15_000,
    boundSeconds: QUEUE_BOUND_SECONDS,
    probe: async () => {
      const checks = flattenKey(parse(await list(`poll.${prefix}.checks`, repoPath(`commits/${head}/check-runs?per_page=100`), { log: "polls" })), "check_runs");
      if (only === null) return { done: requiredAllCompleted(checks).all_completed, value: null };
      const found = checks.filter((entry) => entry.name === only && obj(entry.app).id === 15368);
      return { done: found.length > 0 && found.every((entry) => entry.status === "completed"), value: null };
    },
  });
  return { wait: result.wait };
}

async function waitPropagation(name: string, measures: string, probe: () => Promise<boolean>): Promise<WaitRecord> {
  const result = await waitFor({ name, measures, intervalMs: 10_000, boundSeconds: PROPAGATION_BOUND_SECONDS, probe: async () => ({ done: await probe(), value: null }) });
  return result.wait;
}

function writeMeasurement(name: string, result: MResult | { status: "not_run"; reason: string; observed: null }): void {
  const body: Obj = { status: result.status, ...(result.status === "pass" ? {} : { reason: str((result as MResult).reason) }), observed: result.observed };
  writeJson(join(RAW, name), body);
}

function fail(reason: string, observed: Obj, failed?: string[]): MResult {
  return { status: "fail", reason, observed, failed_predicates: failed };
}

function finish(reason: string, predicates: Predicates, waits: WaitRecord[], extra: Obj, log: string): MResult {
  const expired = waitFailed(waits);
  const observed: Obj = { ...extra, predicates: predicatesJson(predicates), waits: waits as unknown as Json, evaluated_at: now(), commands: commandsOf(log) };
  if (expired !== undefined) return fail(`wait ${expired.name} expired its not-preregistered bound of ${expired.bound_seconds} seconds`, observed, ["expired wait"]);
  if (!allTrue(predicates)) return fail(`${reason}: ${failedNames(predicates).join(", ")}`, observed, failedNames(predicates));
  return { status: "pass", observed };
}

async function setup(before: Obj): Promise<MResult> {
  useLog("setup");
  const startedAt = now();
  L.original.allow_auto_merge = obj(before.settings).allow_auto_merge as boolean;
  L.original.projection = projectionOf(before);
  saveLedger(L);
  await step(L, "setup:auto-merge", async () => {
    L.created.auto_merge_intent = true;
    saveLedger(L);
    const patched = await api("setup.allow-auto-merge", `repos/${REPO}`, ["--method", "PATCH", "-F", "allow_auto_merge=true"]);
    return { exit_code: patched.exit_code };
  });
  await step(L, "setup:ref", async () => {
    record(L, "branches", BASE_BRANCH);
    const created = await api("setup.create-ref", repoPath("git/refs"), ["--method", "POST", "-f", `ref=refs/heads/${BASE_BRANCH}`, "-f", `sha=${SETUP_SHA}`]);
    return { exit_code: created.exit_code };
  });
  await step(L, "setup:codeowners", async () => {
    const content = Buffer.from("/.github/ @donbeave\n/CODEOWNERS @donbeave\n").toString("base64");
    const put = await api("setup.codeowners", repoPath("contents/CODEOWNERS"), [
      "--method",
      "PUT",
      "-f",
      `message=chore: add experiment code owners\n\nSigned-off-by: ${OWNER_NAME} <${OWNER_EMAIL}>`,
      "-f",
      `content=${content}`,
      "-f",
      `branch=${BASE_BRANCH}`,
      "-f",
      `author[name]=${OWNER_NAME}`,
      "-f",
      `author[email]=${OWNER_EMAIL}`,
      "-f",
      `committer[name]=${OWNER_NAME}`,
      "-f",
      `committer[email]=${OWNER_EMAIL}`,
    ]);
    return { exit_code: put.exit_code };
  });
  const created = await step(L, "setup:ruleset", async () => {
    L.created.ruleset_intent = true;
    saveLedger(L);
    const payloadPath = join(STATE, "ruleset-payload.json");
    writeJson(payloadPath, RULESET_PAYLOAD);
    const post = await api("setup.create-ruleset", repoPath("rulesets"), ["--method", "POST", "--input", payloadPath]);
    const body = obj(parse(post));
    if (typeof body.id === "number") {
      L.created.ruleset = body.id;
      saveLedger(L);
      setId("RULESET_ID", body.id);
    }
    return { exit_code: post.exit_code, id: (body.id ?? null) as Json };
  });
  const refRead = obj(parse(await api("setup.read-ref", repoPath(`git/ref/heads/${BASE_BRANCH}`))));
  const codeowners = obj(parse(await api("setup.read-codeowners", repoPath(`contents/CODEOWNERS?ref=${BASE_BRANCH}`))));
  const id = created.id as number | null;
  const readback = id === null ? {} : obj(parse(await api("setup.readback-ruleset", repoPath(`rulesets/${id}`))));
  const rules = arr(readback.rules).map(obj);
  const pullRule = obj(rules.find((rule) => rule.type === "pull_request")?.parameters);
  const tuple: Json = [pullRule.require_code_owner_review as Json, pullRule.dismiss_stale_reviews_on_push as Json, pullRule.required_approving_review_count as Json, pullRule.allowed_merge_methods as Json];
  const refName = obj(obj(readback.conditions).ref_name);
  const dropped: Obj = {};
  for (const rule of rules) {
    const params = obj(rule.parameters);
    for (const key of ["required_reviewers", "dismissal_restriction", "require_extra_approval_for_unattributed_changes"]) if (Object.hasOwn(params, key)) dropped[`${str(rule.type)}.${key}`] = params[key] as Json;
  }
  const assertions = {
    active: readback.enforcement === "active",
    ref_exact: same(refName.include as Json, ["refs/heads/tap-experiment"]) && same(refName.exclude as Json, []),
    tuple_ok: same(tuple, [true, true, 0, ["squash"]]),
    norm_equal: id !== null && same(normPolicy(readback), normPolicy(RULESET_PAYLOAD)),
  };
  const observed: Obj = {
    setup_sha: SETUP_SHA,
    setup_started_at: startedAt,
    tap_experiment_ref: obj(refRead.object).sha as Json,
    codeowners_blob: codeowners.sha as Json,
    codeowners_path: codeowners.path as Json,
    ruleset_id: id,
    assertions,
    pull_request_tuple: tuple,
    comparison: "NORM: name, target, enforcement, conditions, rules and bypass_actors with keys and arrays sorted, after dropping the three server-added parameter defaults listed in server_added_defaults",
    server_added_defaults: dropped,
    payload: RULESET_PAYLOAD,
    readback,
    commands: commandsOf("setup"),
  };
  if (!Object.values(assertions).every(Boolean)) return fail(`ruleset readback does not match the payload: ${Object.entries(assertions).filter(([, v]) => !v).map(([k]) => k).join(", ")}`, observed);
  return { status: "pass", observed };
}

async function mFresh(): Promise<MResult | "dispatch-failed"> {
  const log = "fresh";
  useLog(log);
  record(L, "branches", "velnor/formula/fresh");
  const { post, done, rec } = await proposal(log, "fresh", "fresh", "one", "yes");
  if (done === null) return "dispatch-failed";
  const waits = [done.wait as unknown as WaitRecord];
  let predicates: Predicates = {};
  const extra: Obj = { dispatch: done as Json, post: post as Json };
  if (rec !== null && typeof rec.pullRequestNumber === "number") {
    const pr = rec.pullRequestNumber;
    setId("FRESH_PR", pr);
    if (isSha(rec.resultingHead)) setId("FRESH_HEAD", str(rec.resultingHead));
    const merged = await waitMerged("fresh", pr);
    waits.push(merged.wait);
    const collected = await collect("fresh", pr);
    const mergeSha = str(obj(J(readLog(log), "fresh.pr")).merge_commit_sha);
    if (isSha(mergeSha)) setId("FRESH_MERGE", mergeSha);
    extra.merged_observed = collected.merged;
    predicates = evalFresh(readLog(log));
  } else {
    predicates = { dispatch_record_present: { value: false, evaluated_at: now(), rule: "the run printed a RECORD with a pull request number", inputs: ["dispatch.fresh.log"] } };
  }
  setId("FRESH_RUN", post.run_id as number);
  setId("FIRST_RUN", post.run_id as number);
  return finish("fresh proposal predicate failed", predicates, waits, extra, log);
}

async function mRerun(): Promise<MResult> {
  const log = "rerun";
  useLog(log);
  record(L, "branches", "velnor/formula/rerun");
  const waits: WaitRecord[] = [];
  const extra: Obj = {};
  const a = await proposal(log, "rerun-a", "rerun", "hold", "yes");
  if (a.done === null || a.rec === null || typeof a.rec.pullRequestNumber !== "number") return fail("observation a did not produce a pull request record", { a: (a.done ?? a.post) as Json, commands: commandsOf(log) });
  waits.push(a.done.wait as unknown as WaitRecord);
  const pr = a.rec.pullRequestNumber;
  setId("RERUN_PR", pr);
  const aHead = str(a.rec.resultingHead);
  waits.push((await waitChecks("rerun-a", aHead, "Other required")).wait);
  await list("rerun-a.runs", repoPath(`actions/runs?event=pull_request&head_sha=${aHead}&per_page=100`));
  await list("rerun-a.check-runs", repoPath(`commits/${aHead}/check-runs?per_page=100`));
  await api("rerun-a.after.rest", repoPath(`pulls/${pr}`));
  await graphql("rerun-a.after.graphql", pr);
  const predicates: Predicates = { ...evalRerunA(readLog(log)) };
  await api("rerun-b.ref-before", refPath("velnor/formula/rerun"));
  const b = await proposal(log, "rerun-b", "rerun", "hold", "yes");
  if (b.done === null) return finish("observation b dispatch was not accepted", predicates, waits, { a: a.done as Json, b: b.post as Json }, log);
  waits.push(b.done.wait as unknown as WaitRecord);
  await api("rerun-b.after.rest", repoPath(`pulls/${pr}`));
  await graphql("rerun-b.after.graphql", pr);
  await api("rerun-b.ref-after", refPath("velnor/formula/rerun"));
  Object.assign(predicates, evalRerunB(readLog(log)));
  const c = await proposal(log, "rerun-c", "rerun", "three", "yes");
  if (c.done === null) return finish("observation c dispatch was not accepted", predicates, waits, { a: a.done as Json, b: b.done as Json, c: c.post as Json }, log);
  waits.push(c.done.wait as unknown as WaitRecord);
  setId("RERUN_RUN_C", c.post.run_id as number);
  const merged = await waitMerged("rerun-c", pr);
  waits.push(merged.wait);
  const cRest = obj(parse(await api("rerun-c.after.rest", repoPath(`pulls/${pr}`))));
  const cHead = str(obj(cRest.head).sha);
  await graphql("rerun-c.after.graphql", pr);
  await list("rerun-c.runs", repoPath(`actions/runs?event=pull_request&head_sha=${cHead}&per_page=100`));
  await list("rerun-c.check-runs", repoPath(`commits/${cHead}/check-runs?per_page=100`));
  const mergeSha = str(obj(J(readLog(log), "rerun-c.after.rest")).merge_commit_sha);
  if (isSha(mergeSha)) await api("rerun-c.squash-commit", repoPath(`commits/${mergeSha}`));
  if (isSha(cHead)) record(L, "heads", cHead);
  Object.assign(predicates, evalRerunC(readLog(log)));
  Object.assign(extra, { a: a.done as Json, b: b.done as Json, c: c.done as Json });
  return finish("re-proposal predicate failed", predicates, waits, extra, log);
}

async function mStrict(): Promise<MResult> {
  const log = "strict";
  useLog(log);
  record(L, "branches", "velnor/formula/strict-a");
  record(L, "branches", "velnor/formula/strict-b");
  const waits: WaitRecord[] = [];
  await api("strict.tip-a", refPath(BASE_BRANCH));
  const openA = await proposal(log, "strict-a-open", "strict-a", "one", "no");
  await api("strict.tip-b", refPath(BASE_BRANCH));
  const openB = await proposal(log, "strict-b-open", "strict-b", "one", "no");
  if (openA.done === null || openB.done === null || openA.rec === null || openB.rec === null || typeof openA.rec.pullRequestNumber !== "number" || typeof openB.rec.pullRequestNumber !== "number") {
    return fail("an opening dispatch produced no pull request record", { commands: commandsOf(log) });
  }
  waits.push(openA.done.wait as unknown as WaitRecord, openB.done.wait as unknown as WaitRecord);
  const prA = openA.rec.pullRequestNumber;
  const prB = openB.rec.pullRequestNumber;
  setId("STRICT_A_PR", prA);
  setId("STRICT_B_PR", prB);
  setId("STRICT_A_RUN", openA.post.run_id as number);
  setId("STRICT_B_RUN", openB.post.run_id as number);
  const cleanWait = await waitFor({
    name: "strict:both-clean",
    measures: "seconds from the start of polling until both pull requests report mergeStateStatus CLEAN, or until 660 seconds after the required checks of both heads completed without both being CLEAN; includes hosted-runner queueing",
    intervalMs: 30_000,
    boundSeconds: QUEUE_BOUND_SECONDS,
    probe: async () => {
      const states: string[] = [];
      let settledAt = 0;
      let settled = true;
      for (const [pr, head] of [[prA, str(openA.rec!.resultingHead)], [prB, str(openB.rec!.resultingHead)]] as const) {
        states.push(str(gqlStatus(await graphql(`poll.strict.${pr}`, pr, { retry: false, log: "polls" }))));
        const checks = flattenKey(parse(await list(`poll.strict.checks.${pr}`, repoPath(`commits/${head}/check-runs?per_page=100`), { log: "polls" })), "check_runs");
        const all = requiredAllCompleted(checks);
        settled &&= all.all_completed;
        settledAt = Math.max(settledAt, all.max_completed);
      }
      if (states.every((state) => state === "CLEAN")) return { done: true, value: null, ended_by: "both pull requests CLEAN" };
      if (settled && Date.now() - settledAt > 660_000) return { done: true, value: null, ended_by: "660 seconds passed after the required checks of both heads completed without both CLEAN" };
      return { done: false, value: null };
    },
  });
  waits.push(cleanWait.wait);
  for (const [label, pr] of [["strict-a", prA], ["strict-b", prB]] as const) {
    await api(`${label}.clean-rest`, repoPath(`pulls/${pr}`));
    await graphql(`${label}.clean`, pr);
  }
  const mergeA = await proposal(log, "strict-a-merge", "strict-a", "one", "yes");
  if (mergeA.done === null || mergeA.rec === null) return fail("the strict-a merge dispatch produced no record", { commands: commandsOf(log) });
  waits.push(mergeA.done.wait as unknown as WaitRecord);
  waits.push(await waitPropagation("strict-a:merged-visible", "seconds until the pull request API reports strict-a merged after its directly merging run completed; GitHub propagation, not queueing", async () => obj(parse(await api("poll.strict-a.merged", repoPath(`pulls/${prA}`), [], { log: "polls" }))).merged === true));
  await collect("strict-a", prA);
  const mergeShaA = str(obj(J(readLog(log), "strict-a.pr")).merge_commit_sha);
  if (isSha(mergeShaA)) setId("STRICT_A_MERGE", mergeShaA);
  await api("strict.tip-after-a", refPath(BASE_BRANCH));
  const mergeB = await proposal(log, "strict-b-merge", "strict-b", "one", "yes");
  if (mergeB.done === null || mergeB.rec === null) return fail("the strict-b merge dispatch produced no record", { commands: commandsOf(log) });
  waits.push(mergeB.done.wait as unknown as WaitRecord);
  const merged = await waitMerged("strict-b", prB);
  waits.push(merged.wait);
  const collected = await collect("strict-b", prB);
  if (isSha(collected.head)) {
    setId("STRICT_B_HEAD_NEW", collected.head);
    await api("strict-b.new-head-commit", repoPath(`commits/${collected.head}`));
    const parent = str(obj(arr(obj(J(readLog(log), "strict-b.new-head-commit")).parents)[0]).sha);
    if (isSha(parent)) await api("strict-b.a-file-in-parent", repoPath(`contents/Formula/strict-a.txt?ref=${parent}`));
  }
  return finish("strict queue predicate failed", evalStrict(readLog(log)), waits, { strict_a_open: openA.done as Json, strict_b_open: openB.done as Json, strict_a_merge: mergeA.done as Json, strict_b_merge: mergeB.done as Json }, log);
}

function gqlStatus(rec: CommandRecord): Json {
  return obj(obj(obj(obj(parse(rec)).data).repository).pullRequest).mergeStateStatus as Json;
}

async function gitIn(tag: string, args: string[], env: Record<string, string> = {}): Promise<CommandRecord> {
  return run(tag, ["git", "-C", CLONE, ...GIT_AUTH, ...args], { env });
}

async function ensureClone(): Promise<void> {
  if (existsSync(join(CLONE, ".git"))) return;
  rmSync(CLONE, { recursive: true, force: true });
  mkdirSync(STATE, { recursive: true });
  await run("clone", ["git", ...GIT_AUTH, "clone", "--quiet", "--no-tags", "--branch", BASE_BRANCH, "--single-branch", `https://github.com/${REPO}.git`, CLONE]);
}

const OWNER_ENV = { GIT_AUTHOR_NAME: OWNER_NAME, GIT_AUTHOR_EMAIL: OWNER_EMAIL, GIT_COMMITTER_NAME: OWNER_NAME, GIT_COMMITTER_EMAIL: OWNER_EMAIL };

const NEGATIVE_WORKFLOW = `name: Tap experiment check
on:
  pull_request:
    branches:
      - tap-experiment
permissions: {}
jobs:
  formula-checks:
    name: Formula checks
    runs-on: ubuntu-26.04
    timeout-minutes: 10
    permissions:
      contents: read
    steps:
      - name: Negative control verifier ran
        run: printf '%s\\n' negative-control-verifier-ran
`;

async function mOwned(): Promise<MResult> {
  const log = "owned";
  useLog(log);
  record(L, "branches", "velnor/formula/owned");
  const waits: WaitRecord[] = [];
  const o1 = await proposal(log, "owned-1", "owned", "one", "yes");
  if (o1.done === null || o1.rec === null || typeof o1.rec.pullRequestNumber !== "number") return fail("the first owned dispatch produced no pull request record", { commands: commandsOf(log) });
  waits.push(o1.done.wait as unknown as WaitRecord);
  const pr = o1.rec.pullRequestNumber;
  setId("OWNED_PR", pr);
  const head1 = str(o1.rec.resultingHead);
  waits.push((await waitChecks("owned-1", head1, null)).wait);
  await api("owned-1.pr", repoPath(`pulls/${pr}`));
  await list("owned-1.check-runs", repoPath(`commits/${head1}/check-runs?per_page=100`));
  await graphql("owned-1.graphql", pr);
  const required = requiredCompleted(flattenKey(J(readLog(log), "owned-1.check-runs"), "check_runs"));
  if (required.all_success) {
    const windowEnd = required.max_completed + 600_000;
    const sampled = await waitFor({
      name: "owned:window",
      measures: "wall-clock seconds from the start of sampling until 600 seconds after the last required check completed, the window the plan requires the pull request to stay BLOCKED; a plan-defined duration, not a queue wait",
      intervalMs: 20_000,
      boundSeconds: 1500,
      probe: async () => {
        const startedAt = Date.now();
        await graphql("owned.sample", pr);
        return { done: startedAt >= windowEnd, value: null, ended_by: "a sample started at or after the end of the 600 second window" };
      },
    });
    waits.push(sampled.wait);
    await api("owned.window-end.pr", repoPath(`pulls/${pr}`));
  }
  const o2 = await proposal(log, "owned-2", "owned", "one", "no");
  if (o2.done === null) return finish("the second owned dispatch was not accepted", evalOwned(readLog(log)), waits, {}, log);
  waits.push(o2.done.wait as unknown as WaitRecord);
  await api("owned-2.pr", repoPath(`pulls/${pr}`));
  await graphql("owned-2.graphql", pr);
  await api("owned.approve", repoPath(`pulls/${pr}/reviews`), ["--method", "POST", "-f", "event=APPROVE", "-f", `commit_id=${head1}`]);
  waits.push(await waitPropagation("owned:approval-visible", "seconds until GraphQL reports reviewDecision APPROVED after the owner's approval; GitHub propagation, not queueing", async () => obj(gqlPullOf(await graphql("poll.owned.approve", pr, { retry: false, log: "polls" }))).reviewDecision === "APPROVED"));
  await graphql("owned.after-approve.graphql", pr);
  await api("owned.after-approve.pr", repoPath(`pulls/${pr}`));
  await list("owned.after-approve.reviews", repoPath(`pulls/${pr}/reviews?per_page=100`));
  const o3 = await proposal(log, "owned-3", "owned", "three", "no");
  if (o3.done === null || o3.rec === null) return finish("the third owned dispatch was not accepted", evalOwned(readLog(log)), waits, {}, log);
  waits.push(o3.done.wait as unknown as WaitRecord);
  setId("OWNED_RUN_STALE", o3.post.run_id as number);
  const head3 = str(o3.rec.resultingHead);
  if (isSha(head3)) record(L, "heads", head3);
  waits.push(await waitPropagation("owned:dismissal-visible", "seconds until GraphQL reports the new head with reviewDecision REVIEW_REQUIRED after the later push; GitHub propagation, not queueing", async () => {
    const pull = gqlPullOf(await graphql("poll.owned.dismiss", pr, { retry: false, log: "polls" }));
    return pull.headRefOid === head3 && pull.reviewDecision === "REVIEW_REQUIRED";
  }));
  await api("owned-3.pr", repoPath(`pulls/${pr}`));
  await graphql("owned-3.graphql", pr);
  await list("owned-3.reviews", repoPath(`pulls/${pr}/reviews?per_page=100`));
  const predicates: Predicates = { ...evalOwned(readLog(log)) };
  const negative = await negativeControl(log, waits);
  Object.assign(predicates, negative);
  return finish("code-owner predicate failed", predicates, waits, {}, log);
}

function gqlPullOf(rec: CommandRecord): Obj {
  return obj(obj(obj(obj(parse(rec)).data).repository).pullRequest);
}

async function negativeControl(log: string, waits: WaitRecord[]): Promise<Predicates> {
  useLog(log);
  const branch = "velnor/formula/negative-control";
  record(L, "branches", branch);
  const tipRead = await api("neg.tip", refPath(BASE_BRANCH));
  const tip = str(obj(obj(exactRefs(parse(tipRead), BASE_BRANCH)[0]).object).sha);
  await ensureClone();
  await gitIn("neg.fetch", ["fetch", "--quiet", "--no-tags", "origin", `refs/heads/${BASE_BRANCH}`]);
  await gitIn("neg.checkout", ["checkout", "--quiet", "-B", "negative-control", "FETCH_HEAD"]);
  mkdirSync(join(CLONE, "Formula"), { recursive: true });
  writeFileSync(join(CLONE, "Formula", "negative.txt"), "negative\n");
  writeFileSync(join(CLONE, ".github", "workflows", "tap-experiment-check.yml"), NEGATIVE_WORKFLOW);
  await gitIn("neg.add", ["add", "Formula/negative.txt", ".github/workflows/tap-experiment-check.yml"]);
  await gitIn("neg.commit", ["commit", "--quiet", "-s", "-m", "experiment negative control"], OWNER_ENV);
  await gitIn("neg.push", ["push", "--quiet", "origin", `HEAD:refs/heads/${branch}`]);
  const created = obj(parse(await api("neg.create-pr", repoPath("pulls"), ["--method", "POST", "-f", "title=experiment negative control", "-f", `head=${branch}`, "-f", `base=${BASE_BRANCH}`, "-f", "body=Negative control: replaces its own verifier with a green job of the same name."])));
  const pr = Number(created.number);
  if (!Number.isInteger(pr)) return { neg_pull_request_created: { value: false, evaluated_at: now(), rule: "the negative-control pull request was created", inputs: ["neg.create-pr"] } };
  record(L, "prs", pr);
  setId("NEG_PR", pr);
  const head = str(obj(created.head).sha);
  setId("NEG_HEAD", head);
  record(L, "heads", head);
  waits.push((await waitChecks("neg", head, null)).wait);
  await api("neg.pr", repoPath(`pulls/${pr}`));
  await graphql("neg.graphql", pr);
  await run("neg.gh-pr-checks", ["gh", "pr", "checks", String(pr), "--repo", REPO]);
  await list("neg.runs", repoPath(`actions/runs?event=pull_request&head_sha=${head}&per_page=100`));
  await list("neg.check-runs", repoPath(`commits/${head}/check-runs?per_page=100`));
  await api("neg.head-commit", repoPath(`commits/${head}`));
  const checkRuns = flattenKey(J(readLog(log), "neg.runs"), "workflow_runs").filter((entry) => entry.name === "Tap experiment check" && entry.head_sha === head).sort((a, b) => Number(a.id) - Number(b.id));
  const latestRun = checkRuns.at(-1);
  if (latestRun !== undefined) await list("neg.jobs-check", repoPath(`actions/runs/${String(latestRun.id)}/jobs?per_page=100`));
  const gate = evalNegative(readLog(log), tip);
  const gating = ["neg_replaced_verifier_ran", "neg_other_latest_success", "neg_required_checks_success", "neg_no_newer_pending_or_failed", "neg_blocked_review_required", "neg_based_on_tip"];
  if (gating.every((name) => gate[name]?.value === true)) {
    await run("neg.admin-merge", ["gh", "pr", "merge", String(pr), "--repo", REPO, "--squash", "--admin", "--match-head-commit", head]);
    await waitPropagation("neg:merged-visible", "seconds until the pull request API reports the negative-control pull request merged after the owner's admin merge; GitHub propagation, not queueing", async () => obj(parse(await api("poll.neg.merged", repoPath(`pulls/${pr}`), [], { log: "polls" }))).merged === true);
    await api("neg.after-merge.pr", repoPath(`pulls/${pr}`));
    return evalNegative(readLog(log), tip);
  }
  return gate;
}

async function mDirect(): Promise<MResult> {
  const log = "direct";
  useLog(log);
  const waits: WaitRecord[] = [];
  const rulesetId = L.created.ruleset;
  if (rulesetId === null) return fail("no ruleset ID was recorded", { commands: commandsOf(log) });
  await api("direct.tip-before", refPath(BASE_BRANCH));
  const dispatched = await proposal(log, "direct-control", "direct-control", "one", "no");
  if (dispatched.done === null) return fail("the direct-control dispatch was not accepted", { post: dispatched.post as Json, commands: commandsOf(log) });
  waits.push(dispatched.done.wait as unknown as WaitRecord);
  setId("DIRECT_RUN", dispatched.post.run_id as number);
  await api("direct.tip-after", refPath(BASE_BRANCH));
  const app = dispatched.rec ?? {};
  waits.push(await suiteWait("direct-app", "direct.suites-app", "direct.suite-app", str(app.beforeSha), str(app.attemptedSha)));
  await ensureClone();
  await gitIn("direct.fetch", ["fetch", "--quiet", "--no-tags", "origin", `refs/heads/${BASE_BRANCH}`]);
  await gitIn("direct.checkout", ["checkout", "--quiet", "-B", "owner-direct", "FETCH_HEAD"]);
  mkdirSync(join(CLONE, "Formula"), { recursive: true });
  writeFileSync(join(CLONE, "Formula", "owner-direct.txt"), "owner direct\n");
  await gitIn("direct.add", ["add", "Formula/owner-direct.txt"]);
  await gitIn("direct.commit", ["commit", "--quiet", "-s", "-m", "experiment owner direct push"], OWNER_ENV);
  await gitIn("direct.owner-commit", ["rev-parse", "HEAD"]);
  await api("direct.owner-before", refPath(BASE_BRANCH));
  await gitIn("direct.owner-push", ["push", "origin", `HEAD:refs/heads/${BASE_BRANCH}`]);
  await api("direct.owner-after", refPath(BASE_BRANCH));
  const ownerBefore = str(obj(exactRefs(J(readLog(log), "direct.owner-before"), BASE_BRANCH)[0]?.object).sha);
  const ownerCommit = str(latest(readLog(log), "direct.owner-commit")?.stdout).trim();
  waits.push(await suiteWait("direct-owner", "direct.suites-owner", "direct.suite-owner", ownerBefore, ownerCommit));
  return finish("direct-push predicate failed", evalDirect(readLog(log), rulesetId), waits, { app: dispatched.done as Json }, log);
}

async function suiteWait(name: string, listingTag: string, detailTag: string, before: string, after: string): Promise<WaitRecord> {
  let foundId: number | null = null;
  const wait = await waitPropagation(`${name}:rule-suite-visible`, "seconds until the rule-suite listing for refs/heads/tap-experiment shows a suite with the exact before and attempted SHA; GitHub propagation, not queueing", async () => {
    const listed = await list(`poll.${name}.suites`, repoPath(`rulesets/rule-suites?ref=refs/heads/${BASE_BRANCH}&per_page=100`), { log: "polls" });
    const suite = flatten(parse(listed)).map(obj).find((entry) => entry.ref === `refs/heads/${BASE_BRANCH}` && entry.before_sha === before && entry.after_sha === after);
    if (suite !== undefined) foundId = Number(suite.id);
    return suite !== undefined;
  });
  await list(listingTag, repoPath(`rulesets/rule-suites?ref=refs/heads/${BASE_BRANCH}&per_page=100`));
  if (foundId !== null) await api(detailTag, repoPath(`rulesets/rule-suites/${foundId}`));
  return wait;
}

function dispatchFile(failedAt: number | null): Json {
  const entries: Json[] = [];
  const logs = ["fresh", "rerun", "strict", "owned", "direct"];
  const all = logs.flatMap((name) => readLog(name));
  for (const key of Object.keys(L.steps)) {
    if (!key.startsWith("post:")) continue;
    const label = key.slice(5);
    const post = obj(L.steps[key]);
    const done = L.steps[`done:${label}`] === undefined ? null : obj(L.steps[`done:${label}`]);
    const rec = latest(all, `dispatch.${label}`);
    entries.push({
      label,
      argv: rec?.argv ?? null,
      exit_code: rec?.exit_code ?? null,
      http_status: post.http_status ?? null,
      body: rec === undefined ? null : (parseDispatch(rec.stdout).body as Json),
      raw: rec?.stdout ?? null,
      stderr: rec?.stderr ?? null,
      accepted: post.accepted ?? false,
      run: done === null ? null : { id: done.run_id as Json, event: done.event as Json, head_sha: done.head_sha as Json, status: done.status as Json, conclusion: done.conclusion as Json, created_at: done.created_at as Json },
      wait: done === null ? null : (done.wait as Json),
      record: done === null ? null : (done.record as Json),
    });
  }
  return { first_dispatch: entries[0] ?? null, dispatches: entries, failed_at_measurement: failedAt };
}

function dispatchStatus(): { status: "pass" | "fail" | "not_run"; reason?: string } {
  const entries = Object.keys(L.steps).filter((key) => key.startsWith("post:"));
  if (entries.length === 0) return { status: "not_run", reason: "Measurement 1 failed or a prerequisite failed before any dispatch." };
  const first = obj(L.steps[entries[0]!]);
  if (first.accepted !== true) return { status: "fail", reason: `the first dispatch was not accepted (HTTP ${String(first.http_status)})` };
  for (const key of entries) {
    const post = obj(L.steps[key]);
    if (post.accepted !== true) return { status: "fail", reason: `dispatch ${key.slice(5)} was not accepted (HTTP ${String(post.http_status)})` };
    const done = L.steps[`done:${key.slice(5)}`];
    if (done === undefined) return { status: "fail", reason: `dispatch ${key.slice(5)} has no terminal result` };
    const wait = obj(obj(done).wait);
    if (wait.outcome === "expired" || obj(done).status !== "completed") return { status: "fail", reason: `dispatch ${key.slice(5)} did not reach a terminal result within its wait` };
  }
  return { status: "pass" };
}

async function queueTimes(): Promise<Json> {
  useLog("queue");
  const ids = new Set<number>(L.created.runs);
  for (const log of ["fresh", "rerun", "strict", "owned", "direct"]) {
    for (const cmd of readLog(log)) {
      if (!/\.runs$/.test(cmd.tag)) continue;
      try {
        for (const entry of flattenKey(JSON.parse(cmd.stdout) as Json, "workflow_runs")) if (str(entry.name).startsWith("Tap experiment")) ids.add(Number(entry.id));
      } catch {
        continue;
      }
    }
  }
  const rows: Json[] = [];
  for (const id of [...ids].sort((a, b) => a - b)) {
    const runState = obj(parse(await api(`queue.run.${id}`, repoPath(`actions/runs/${id}`))));
    const jobs = flattenKey(parse(await list(`queue.jobs.${id}`, repoPath(`actions/runs/${id}/jobs?per_page=100`))), "jobs");
    for (const job of jobs) {
      const created = Date.parse(str(job.created_at));
      const started = Date.parse(str(job.started_at));
      rows.push({ run_id: id, workflow: runState.name as Json, event: runState.event as Json, job: job.name as Json, created_at: job.created_at as Json, started_at: job.started_at as Json, queued_minutes: Number.isFinite(created) && Number.isFinite(started) ? Math.round(((started - created) / 60000) * 10) / 10 : null });
    }
  }
  const values = rows.map((row) => Number(obj(row).queued_minutes)).filter((value) => Number.isFinite(value));
  return {
    note: "Deviation record, not a measurement. queued_minutes is a job's started_at minus its created_at as the jobs API reports them. No wait field is derived from it.",
    max_queued_minutes: values.length === 0 ? null : Math.max(...values),
    rows,
    commands: commandsOf("queue"),
  };
}

function idsEnv(): string {
  const order = ["SETUP_SHA", "RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"];
  const ids = { SETUP_SHA, ...obj(L.intents.ids) } as Record<string, Json>;
  return `${order.filter((key) => Object.hasOwn(ids, key)).map((key) => `${key}=${String(ids[key])}`).join("\n")}\n`;
}

async function trial(): Promise<void> {
  const stop = startHeartbeat();
  try {
    const pre = await step(L, "preflight", async () => {
      const result = await preflight();
      writeJson(join(RAW, "preflight.json"), { status: result.status, ...(result.status === "pass" ? {} : { reason: result.reasons.join("; ") }), observed: result.observed });
      writeJson(join(RAW, "lab-before.json"), { status: "pass", observed: { ...result.before, captured_at: now(), commands: readLog("preflight").filter((cmd) => cmd.tag.startsWith("before.")) as unknown as Json } } as Json);
      L.original.allow_auto_merge = obj(result.before.settings).allow_auto_merge as boolean;
      L.original.projection = projectionOf(result.before);
      saveLedger(L);
      return { status: result.status, reasons: result.reasons, before: result.before as Json };
    });
    const results: Record<number, MResult | { status: "not_run"; reason: string; observed: null }> = {};
    let failedAt: number | null = null;
    const failures: number[] = [];
    const continuedPast = arr(L.intents.continue_past) as number[];
    if (pre.status !== "pass") {
      failedAt = 1;
      writeMeasurement("ruleset.json", { status: "not_run", reason: `A prerequisite failed (${(pre.reasons as string[]).join("; ")}); nothing was written.`, observed: null });
    } else {
      await step(L, "arm", async () => {
        const heartbeat = join(STATE, "watchdog.hb");
        if (!existsSync(heartbeat) || Date.now() - Date.parse(readFileSync(heartbeat, "utf8")) > 120_000) throw new Error("the watchdog is not running; start it before the first write");
        const exercised = await cleanup("armed");
        writeJson(join(RAW, "cleanup-armed.json"), { status: cleanupOk(exercised) ? "pass" : "fail", observed: exercised as Json });
        return { armed_at: now(), cleanup_exercised_against_empty_ledger: cleanupOk(exercised), watchdog_heartbeat_at: readFileSync(heartbeat, "utf8") };
      });
      const m1 = await step(L, "m1", async () => {
        const result = await setup(pre.before as Obj);
        return result as unknown as Json;
      }) as unknown as MResult;
      results[1] = m1;
      writeMeasurement("ruleset.json", m1);
      if (m1.status === "fail") failedAt = 1;
    }
    const chain: Array<{ n: number; file: string; fn: () => Promise<MResult | "dispatch-failed"> }> = [
      { n: 3, file: "fresh.json", fn: mFresh },
      { n: 4, file: "rerun.json", fn: mRerun },
      { n: 5, file: "strict.json", fn: mStrict },
      { n: 6, file: "owned.json", fn: mOwned },
      { n: 7, file: "direct.json", fn: mDirect },
    ];
    let dispatchFailed = false;
    for (const entry of chain) {
      if (failedAt !== null) {
        writeMeasurement(entry.file, { status: "not_run", reason: `Measurement ${failedAt} failed (${MEASUREMENT_NAMES[failedAt]}); this measurement was not run.`, observed: null });
        continue;
      }
      const result = await step(L, `m${entry.n}`, async () => (await entry.fn()) as unknown as Json) as unknown as MResult | "dispatch-failed";
      if (result === "dispatch-failed") {
        dispatchFailed = true;
        failedAt = 2;
        writeMeasurement(entry.file, { status: "not_run", reason: "Measurement 2 failed (dispatch contract); this measurement was not run.", observed: null });
        continue;
      }
      results[entry.n] = result;
      writeMeasurement(entry.file, result);
      if (result.status === "fail") {
        failures.push(entry.n);
        if (!continuedPast.includes(entry.n)) failedAt = entry.n;
      }
    }
    const wrote = L.created.branches.length > 0 || L.created.auto_merge_intent;
    const ds = dispatchStatus();
    const dispatchBody: Obj = ds.status === "not_run" ? { status: "not_run", reason: ds.reason ?? "", observed: null } : { status: ds.status, ...(ds.status === "pass" ? {} : { reason: ds.reason ?? "" }), observed: dispatchFile(failedAt) as Json };
    if (ds.status === "fail" && !dispatchFailed) failedAt = failedAt ?? 2;
    writeJson(join(RAW, "dispatch.json"), dispatchBody);
    if (wrote) {
      writeJson(join(RAW, "queue-times.json"), { status: "pass", observed: await step(L, "queue-times", queueTimes) });
      const cleaned = await step(L, "cleanup", async () => cleanup("cleanup") as unknown as Promise<Json>) as unknown as Obj;
      const ok = cleanupOk(cleaned);
      writeJson(join(RAW, "cleanup.json"), { status: ok ? "pass" : "fail", ...(ok ? {} : { reason: "cleanup did not restore the lab" }), observed: cleaned as Json });
      writeJson(join(RAW, "lab-after.json"), { status: ok ? "pass" : "fail", ...(ok ? {} : { reason: "after projection differs or recorded resources remain" }), observed: { captured_at: cleaned.finished_at as Json, projection: cleaned.projection_after as Json, projection_before: L.original.projection, projections_equal: cleaned.projections_equal as Json, commands: readLog("cleanup").filter((cmd) => cmd.tag.startsWith("cleanup.after.")) as unknown as Json } });
      if (!ok) failedAt = failedAt ?? 8;
    } else {
      const reason = "A prerequisite failed before any write; nothing was created, so there is nothing to clean up.";
      writeJson(join(RAW, "cleanup.json"), { status: "not_run", reason, observed: null });
      writeJson(join(RAW, "lab-after.json"), { status: "not_run", reason, observed: null });
    }
    writeAtomic(join(RAW, "ids.env"), idsEnv());
    const verdict = failedAt === null && failures.length === 0 ? "PASS" : "FAIL";
    writeJson(join(RAW, "summary.json"), {
      verdict,
      measurement_failures: failures,
      continued_past: continuedPast,
      deviations: arr(L.intents.deviations),
      failed_measurement: failedAt,
      failed_measurement_name: failedAt === null ? null : MEASUREMENT_NAMES[failedAt],
      measurements: Object.fromEntries(Object.entries(results).map(([n, value]) => [n, { status: value.status, reason: (value as MResult).reason ?? null, failed_predicates: (value as MResult).failed_predicates ?? null }])),
      summarized_at: now(),
      bounds: { queue_seconds: QUEUE_BOUND_SECONDS, propagation_seconds: PROPAGATION_BOUND_SECONDS, watchdog_stale_seconds: WATCHDOG_STALE_SECONDS, status: "not preregistered" },
    } as unknown as Json);
    writeFileSync(join(STATE, "finished"), now());
    console.log(JSON.stringify({ verdict, failedAt }));
  } finally {
    stop();
  }
}

async function watchdog(): Promise<void> {
  for (;;) {
    writeFileSync(join(STATE, "watchdog.hb"), now());
    if (existsSync(join(STATE, "finished"))) return;
    const beat = join(STATE, "heartbeat");
    const isStale = (): boolean => existsSync(beat) && (Date.now() - Date.parse(readFileSync(beat, "utf8"))) / 1000 > WATCHDOG_STALE_SECONDS;
    let stale = isStale();
    if (stale) {
      await sleep(120_000);
      stale = isStale() && !existsSync(join(STATE, "finished"));
    }
    if (stale) {
      const result = await cleanup("cleanup-watchdog");
      writeJson(join(STATE, "watchdog-fired.json"), { fired_at: now(), ok: cleanupOk(result), result: result as Json });
      writeFileSync(join(STATE, "finished"), now());
      return;
    }
    await sleep(30_000);
  }
}

async function main(): Promise<void> {
  const command = process.argv[2];
  if (command === "trial") await trial();
  else if (command === "watchdog") await watchdog();
  else if (command === "cleanup") {
    const result = await cleanup("cleanup-manual");
    console.log(JSON.stringify({ ok: cleanupOk(result) }));
  } else if (command === "preflight") {
    const result = await preflight();
    console.log(JSON.stringify({ status: result.status, reasons: result.reasons }));
  } else throw new Error(`unknown command ${String(command)}`);
}

if (import.meta.main) await main();
