import { BOT_EMAIL, BOT_LOGIN, SIGNOFF, isSha, now, obj, arr, parse, str, same, stable } from "./lib.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

export type Predicate = { value: boolean; evaluated_at: string; rule: string; inputs: string[] };
export type Predicates = Record<string, Predicate>;

export const REQUIRED_CHECKS: ReadonlyArray<readonly [string, number]> = [
  ["Formula checks", 15368],
  ["Other required", 15368],
  ["DCO", 974774],
];
export const APP_LOGIN = "tailrocks-lab-tap-bot";

export function latest(cmds: CommandRecord[], tag: string): CommandRecord | undefined {
  const found = cmds.filter((cmd) => cmd.tag === tag);
  return found[found.length - 1];
}

export function J(cmds: CommandRecord[], tag: string): Json {
  const cmd = latest(cmds, tag);
  if (cmd === undefined || cmd.exit_code !== 0) return null;
  try {
    return JSON.parse(cmd.stdout) as Json;
  } catch {
    return null;
  }
}

export type Read<T> = { ok: true; value: T } | { ok: false; reason: string };

export function readList(cmds: CommandRecord[], tag: string): Read<Obj[]> {
  const cmd = latest(cmds, tag);
  return cmd === undefined ? { ok: false, reason: `${tag} was not read` } : listOf(cmd);
}

export function listOf(cmd: CommandRecord): Read<Obj[]> {
  const tag = cmd.tag;
  if (cmd.exit_code !== 0) return { ok: false, reason: `${tag} exited ${cmd.exit_code}` };
  let value: Json;
  try {
    value = JSON.parse(cmd.stdout) as Json;
  } catch {
    return { ok: false, reason: `${tag} did not return JSON` };
  }
  if (!Array.isArray(value)) return { ok: false, reason: `${tag} did not return a list` };
  const items: Obj[] = [];
  for (const entry of value) {
    for (const item of Array.isArray(entry) ? entry : [entry]) {
      if (typeof item !== "object" || item === null || Array.isArray(item)) return { ok: false, reason: `${tag} returned an entry that is not an object` };
      items.push(item);
    }
  }
  return { ok: true, value: items };
}

export function readKeyed(cmds: CommandRecord[], tag: string, key: string): Read<Obj[]> {
  const cmd = latest(cmds, tag);
  return cmd === undefined ? { ok: false, reason: `${tag} was not read` } : keyedPagesOf(cmd, key);
}

export function listed(read: Read<Obj[]>, unreadable: string[]): Obj[] {
  if (read.ok) return read.value;
  unreadable.push(read.reason);
  return [];
}

export function listsReadable(unreadable: string[], at: string): Predicate {
  return pred("every list the evaluation reads was readable; an unreadable list fails the measurement and is never read as an empty list", unreadable, unreadable.length === 0, at);
}

export function keyedPagesOf(cmd: CommandRecord, key: string): Read<Obj[]> {
  if (cmd.exit_code !== 0) return { ok: false, reason: `${cmd.tag} exited ${cmd.exit_code}` };
  const pages = parse(cmd);
  if (!Array.isArray(pages)) return { ok: false, reason: `${cmd.tag} did not return a list of pages` };
  const items: Obj[] = [];
  for (const page of pages) {
    const entries = (page as Obj | null)?.[key];
    if (!Array.isArray(entries)) return { ok: false, reason: `${cmd.tag} returned a page without ${key}` };
    items.push(...(entries as Obj[]));
  }
  return { ok: true, value: items };
}

export function src(cmds: CommandRecord[], ...tags: string[]): string[] {
  return tags.map((tag) => {
    const cmd = latest(cmds, tag);
    return cmd === undefined ? `${tag}@missing` : `${tag}@${cmd.at}`;
  });
}

export function pred(rule: string, inputs: string[], value: boolean, at: string = now()): Predicate {
  return { value, evaluated_at: at, rule, inputs };
}

export function time(value: Json | undefined): number {
  return typeof value === "string" ? Date.parse(value) : Number.NaN;
}

export function parseDispatch(stdout: string): { http_status: number | null; body: Obj | null } {
  const status = /^HTTP\/[0-9.]+\s+(\d{3})/.exec(stdout);
  const split = /\r?\n\r?\n/.exec(stdout);
  let body: Obj | null = null;
  if (split !== null) {
    try {
      body = obj(JSON.parse(stdout.slice(split.index + split[0].length)) as Json);
    } catch {
      body = null;
    }
  }
  return { http_status: status === null ? null : Number(status[1]), body };
}

export function parseRecord(log: string): Obj | null {
  let found: Obj | null = null;
  for (const line of log.split("\n")) {
    const match = /Z RECORD (\{.*\})\s*$/.exec(line.replace(/\r$/, ""));
    if (match === null) continue;
    try {
      found = obj(JSON.parse(match[1]!) as Json);
    } catch {
      continue;
    }
  }
  return found;
}

export function recordOf(cmds: CommandRecord[], label: string): Obj | null {
  const log = latest(cmds, `dispatch.${label}.log`);
  return log === undefined ? null : parseRecord(log.stdout);
}

export function checkRun(runs: Obj[], name: string, app: number): Obj | undefined {
  return runs
    .filter((run) => run.name === name && obj(run.app).id === app)
    .sort((a, b) => Number(a.id) - Number(b.id))
    .at(-1);
}

export function requiredCompleted(runs: Obj[]): { all_success: boolean; max_completed: number; each: Record<string, Json> } {
  const each: Record<string, Json> = {};
  let ok = true;
  let max = Number.NEGATIVE_INFINITY;
  for (const [name, app] of REQUIRED_CHECKS) {
    const run = checkRun(runs, name, app);
    each[name] = run === undefined ? null : { id: run.id as Json, status: run.status as Json, conclusion: run.conclusion as Json, completed_at: run.completed_at as Json };
    if (run === undefined || run.status !== "completed" || run.conclusion !== "success") ok = false;
    else max = Math.max(max, time(run.completed_at));
  }
  return { all_success: ok, max_completed: max, each };
}

export function requiredAllCompleted(runs: Obj[]): { all_completed: boolean; max_completed: number } {
  let all = true;
  let max = Number.NEGATIVE_INFINITY;
  for (const [name, app] of REQUIRED_CHECKS) {
    const run = checkRun(runs, name, app);
    if (run === undefined || run.status !== "completed") all = false;
    else max = Math.max(max, time(run.completed_at));
  }
  return { all_completed: all, max_completed: max };
}

const ACTIONS_WORKFLOW_OF_CHECK: Record<string, string> = { "Formula checks": "Tap experiment check", "Other required": "Tap experiment other" };

export function requiredGreen(checks: Obj[], workflowRuns: Obj[], head: string): { success: boolean; at: number } {
  let at = Number.NEGATIVE_INFINITY;
  let complete = true;
  let associated = true;
  for (const [name, app] of REQUIRED_CHECKS) {
    const check = checkRun(checks, name, app);
    if (check === undefined || check.status !== "completed" || check.conclusion !== "success") {
      complete = false;
      continue;
    }
    at = Math.max(at, time(check.completed_at));
    const workflow = ACTIONS_WORKFLOW_OF_CHECK[name];
    if (workflow === undefined) continue;
    const latestRun = workflowRuns
      .filter((run) => run.name === workflow && run.head_sha === head && run.event === "pull_request")
      .sort((a, b) => Number(a.id) - Number(b.id))
      .at(-1);
    if (latestRun === undefined || latestRun.status !== "completed" || latestRun.conclusion !== "success" || latestRun.check_suite_id !== obj(check.check_suite).id) associated = false;
  }
  return { success: complete && associated, at: complete ? at : Number.NaN };
}

export function gqlPull(value: Json): Obj {
  return obj(obj(obj(obj(value).data).repository).pullRequest);
}

function botIdentity(typename: Json | undefined, login: Json | undefined): boolean {
  return (typename === "Bot" && login === APP_LOGIN) || (typename === "User" && login === BOT_LOGIN);
}

export function timelineActorIdentity(pull: Obj): boolean {
  const nodes = arr(obj(pull.timelineItems).nodes).map(obj);
  const squash = nodes.filter((node) => node.__typename === "AutoSquashEnabledEvent");
  const merge = nodes.filter((node) => node.__typename === "AutoMergeEnabledEvent");
  if (squash.length > 0) return squash.every((node) => botIdentity(obj(node.actor).__typename, obj(node.actor).login));
  if (merge.length > 0) return merge.every((node) => botIdentity(obj(node.enabler).__typename, obj(node.enabler).login));
  return false;
}

export function commitSubject(commit: Obj): string {
  return str(obj(commit.commit).message).split("\n")[0] ?? "";
}

export function hasTrailer(commit: Obj): boolean {
  return str(obj(commit.commit).message).split("\n").some((line) => line === SIGNOFF);
}

export function commitIdentity(commit: Obj): boolean {
  const inner = obj(commit.commit);
  const author = obj(inner.author);
  const committer = obj(inner.committer);
  return author.name === BOT_LOGIN && author.email === BOT_EMAIL && committer.name === BOT_LOGIN && committer.email === BOT_EMAIL;
}

export function squashShape(commit: Obj, subject: string): boolean {
  return arr(commit.parents).length === 1 && commitSubject(commit) === subject && hasTrailer(commit);
}

export function runsFor(cmds: CommandRecord[], tag: string, head: string, unreadable: string[]): Obj[] {
  return listed(readKeyed(cmds, tag, "workflow_runs"), unreadable).filter((run) => run.head_sha === head && run.event === "pull_request");
}

export function bothWorkflows(runs: Obj[]): boolean {
  return ["Tap experiment check", "Tap experiment other"].every((name) => runs.some((run) => run.name === name));
}

export function workflowsGreen(runs: Obj[]): boolean {
  if (runs.some((run) => run.conclusion === "action_required")) return false;
  return ["Tap experiment check", "Tap experiment other"].every((name) => {
    const group = runs.filter((run) => run.name === name).sort((a, b) => Number(a.id) - Number(b.id));
    const last = group.at(-1);
    return last !== undefined && last.conclusion === "success";
  });
}

export function evalFresh(cmds: CommandRecord[], label = "fresh", subject = "experiment fresh one"): Predicates {
  const at = now();
  const rec = recordOf(cmds, label) ?? {};
  const pr = obj(J(cmds, `${label}.pr`));
  const pull = gqlPull(J(cmds, `${label}.graphql`));
  const head = str(obj(pr.head).sha);
  const unreadable: string[] = [];
  const checks = listed(readKeyed(cmds, `${label}.check-runs`, "check_runs"), unreadable);
  const required = requiredCompleted(checks);
  const runs = runsFor(cmds, `${label}.runs`, head, unreadable);
  const squash = obj(J(cmds, `${label}.squash-commit`));
  const proposal = obj(J(cmds, `${label}.proposal-commit`));
  const reviewsRead = readList(cmds, `${label}.reviews`);
  if (!reviewsRead.ok) unreadable.push(reviewsRead.reason);
  const noReview = reviewsRead.ok && reviewsRead.value.length === 0;
  const nodes = arr(obj(pull.timelineItems).nodes).map(obj);
  const merged = time(pr.merged_at);
  const window = merged - required.max_completed;
  const out: Predicates = {};
  out.author = pred("pull request author is tailrocks-lab-tap-bot[bot] (REST user.login) and tailrocks-lab-tap-bot (GraphQL author.login)", src(cmds, `${label}.pr`, `${label}.graphql`), obj(pr.user).login === BOT_LOGIN && obj(pull.author).login === APP_LOGIN, at);
  out.both_workflow_runs_success_no_approval = pred("both check workflows have event=pull_request runs on the head, none action_required, the latest of each concluded success, and no review exists", src(cmds, `${label}.runs`, `${label}.reviews`), workflowsGreen(runs) && bothWorkflows(runs) && noReview, at);
  out.required_checks_attached_success = pred("Formula checks and Other required (app 15368) and DCO (app 974774) are attached to the head, completed, and success", src(cmds, `${label}.check-runs`), required.all_success, at);
  out.enabled_path_exact_head = pred("RECORD path is enabled, expectedHeadOid and resultingHead equal the pull request head, and the enable response names Bot / tailrocks-lab-tap-bot", src(cmds, `dispatch.${label}.log`, `${label}.pr`), rec.path === "enabled" && rec.expectedHeadOid === head && rec.resultingHead === head && isSha(head) && obj(rec.enabledBy).__typename === "Bot" && obj(rec.enabledBy).login === APP_LOGIN, at);
  out.merged_by_bot = pred("GraphQL mergedBy is Bot / tailrocks-lab-tap-bot and the pull request is merged", src(cmds, `${label}.graphql`, `${label}.pr`), obj(pull.mergedBy).__typename === "Bot" && obj(pull.mergedBy).login === APP_LOGIN && pr.merged === true, at);
  out.timeline_actor_identity = pred("the auto-squash event actor (or the auto-merge event enabler when no squash event exists) is Bot / tailrocks-lab-tap-bot or User / tailrocks-lab-tap-bot[bot]", src(cmds, `${label}.graphql`), timelineActorIdentity(pull), at);
  out.no_human_review = pred("the timeline has no PullRequestReview and the reviews list is empty", src(cmds, `${label}.graphql`, `${label}.reviews`), !nodes.some((node) => node.__typename === "PullRequestReview") && noReview, at);
  out.merged_within_window = pred("0 <= merged_at - max(completed_at of the three required check runs) <= 600 seconds", src(cmds, `${label}.pr`, `${label}.check-runs`), required.all_success && Number.isFinite(window) && window >= 0 && window <= 600_000, at);
  out.merge_commit_recorded = pred("merge_commit_sha is a full SHA and equals GraphQL mergeCommit.oid and the squash commit sha", src(cmds, `${label}.pr`, `${label}.graphql`, `${label}.squash-commit`), isSha(pr.merge_commit_sha) && pr.merge_commit_sha === obj(pull.mergeCommit).oid && pr.merge_commit_sha === squash.sha, at);
  out.squash_commit_shape = pred(`the squash commit has one parent, subject '${subject}', and the exact trailer`, src(cmds, `${label}.squash-commit`), squashShape(squash, subject), at);
  out.proposal_commit_identity = pred("the proposal commit equals the pull request head and has the bot as author and committer and the exact trailer", src(cmds, `${label}.proposal-commit`), proposal.sha === head && commitIdentity(proposal) && hasTrailer(proposal), at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

export function eventIndex(events: Obj[], type: string, from = 0): number {
  for (let i = from; i < events.length; i++) if (events[i]!.type === type) return i;
  return -1;
}

function readOf(event: Obj | undefined): Obj {
  const read = event?.read;
  if (typeof read === "string") {
    try {
      return gqlPull(JSON.parse(read) as Json);
    } catch {
      return {};
    }
  }
  return gqlPull(read ?? null);
}

export function evalRerunA(cmds: CommandRecord[]): Predicates {
  const at = now();
  const rec = recordOf(cmds, "rerun-a") ?? {};
  const rest = obj(J(cmds, "rerun-a.after.rest"));
  const gql = gqlPull(J(cmds, "rerun-a.after.graphql"));
  const head = str(obj(rest.head).sha);
  const unreadable: string[] = [];
  const checks = listed(readKeyed(cmds, "rerun-a.check-runs", "check_runs"), unreadable);
  const other = checkRun(checks, "Other required", 15368);
  const request = obj(gql.autoMergeRequest);
  const enabledAt = time(request.enabledAt);
  const completed = time(other?.completed_at);
  const out: Predicates = {};
  out.a_opened_enabled = pred("RECORD path is enabled and the pull request is open on the proposal head", src(cmds, "dispatch.rerun-a.log", "rerun-a.after.rest"), rec.path === "enabled" && rest.state === "open" && isSha(head) && rec.resultingHead === head && rec.expectedHeadOid === head, at);
  out.a_enabled_while_pending = pred("the auto-merge request enabledAt is earlier than the completed_at of Other required", src(cmds, "rerun-a.after.graphql", "rerun-a.check-runs"), Number.isFinite(enabledAt) && Number.isFinite(completed) && enabledAt < completed, at);
  out.a_other_required_failed = pred("Other required (app 15368) is completed with conclusion failure", src(cmds, "rerun-a.check-runs"), other?.status === "completed" && other.conclusion === "failure", at);
  out.a_open_blocked = pred("the pull request is open, unmerged, and mergeStateStatus is BLOCKED", src(cmds, "rerun-a.after.rest", "rerun-a.after.graphql"), rest.state === "open" && rest.merged === false && gql.mergeStateStatus === "BLOCKED", at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

export function evalRerunB(cmds: CommandRecord[]): Predicates {
  const at = now();
  const a = recordOf(cmds, "rerun-a") ?? {};
  const rec = recordOf(cmds, "rerun-b");
  const aRest = obj(J(cmds, "rerun-a.after.rest"));
  const bRest = obj(J(cmds, "rerun-b.after.rest"));
  const aGql = gqlPull(J(cmds, "rerun-a.after.graphql"));
  const bGql = gqlPull(J(cmds, "rerun-b.after.graphql"));
  const aHead = str(obj(aRest.head).sha);
  const unreadable: string[] = [];
  const refs = (tag: string): string[] =>
    listed(readList(cmds, tag), unreadable).filter((ref) => ref.ref === "refs/heads/velnor/formula/rerun").map((ref) => str(obj(ref.object).sha));
  const before = refs("rerun-b.ref-before");
  const after = refs("rerun-b.ref-after");
  const out: Predicates = {};
  out.b_terminal_record = pred("the dispatch run completed and printed a RECORD", src(cmds, "dispatch.rerun-b.run", "dispatch.rerun-b.log"), rec !== null && obj(J(cmds, "dispatch.rerun-b.run")).status === "completed", at);
  out.b_same_pr = pred("RECORD pullRequestNumber equals observation a's pull request", src(cmds, "dispatch.rerun-b.log", "rerun-a.after.rest"), rec !== null && rec.pullRequestNumber === a.pullRequestNumber && bRest.number === aRest.number, at);
  out.b_same_head = pred("the pull request head and the proposal ref are unchanged from observation a and RECORD resultingHead equals it", src(cmds, "rerun-b.after.rest", "rerun-b.ref-before", "rerun-b.ref-after"), isSha(aHead) && obj(bRest.head).sha === aHead && rec?.resultingHead === aHead && before.length === 1 && after.length === 1 && before[0] === aHead && after[0] === aHead, at);
  out.b_same_title = pred("the title is unchanged", src(cmds, "rerun-a.after.rest", "rerun-b.after.rest"), typeof aRest.title === "string" && aRest.title === bRest.title, at);
  out.b_same_request = pred("the auto-merge request (enabledAt, method, headline, body) is present and deep-equal before and after", src(cmds, "rerun-a.after.graphql", "rerun-b.after.graphql"), aGql.autoMergeRequest !== null && aGql.autoMergeRequest !== undefined && same(aGql.autoMergeRequest, bGql.autoMergeRequest ?? null), at);
  out.b_path_none = pred("RECORD path is none and attemptedSha is null (no new commit)", src(cmds, "dispatch.rerun-b.log"), rec !== null && rec.path === "none" && rec.attemptedSha === null, at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

export function evalRerunC(cmds: CommandRecord[]): Predicates {
  const at = now();
  const a = recordOf(cmds, "rerun-a") ?? {};
  const rec = recordOf(cmds, "rerun-c");
  const events = arr(rec?.events).map(obj);
  const aRest = obj(J(cmds, "rerun-a.after.rest"));
  const rest = obj(J(cmds, "rerun-c.after.rest"));
  const aHead = str(obj(aRest.head).sha);
  const head = str(obj(rest.head).sha);
  const disable = events.findIndex((event) => event.type === "disable_auto_merge" && gqlPullDisabled(event));
  const readIdx = disable < 0 ? -1 : eventIndex(events, "read_after_disable", disable + 1);
  const pushIdx = eventIndex(events, "push");
  const push = pushIdx < 0 ? {} : events[pushIdx]!;
  const readOk = readIdx >= 0 && readOf(events[readIdx]).autoMergeRequest === null && readOf(events[readIdx]).headRefOid === aHead;
  const unreadable: string[] = [];
  const runs = runsFor(cmds, "rerun-c.runs", head, unreadable);
  const squash = obj(J(cmds, "rerun-c.squash-commit"));
  const out: Predicates = {};
  out.c_disable_before_push = pred("RECORD.events has an auto-merge-disable response with a null request, then a read showing it disabled on the old head, then the push", src(cmds, "dispatch.rerun-c.log"), disable >= 0 && readOk && pushIdx > readIdx, at);
  out.c_lease_equals_a_head = pred("RECORD leaseSha equals observation a's head", src(cmds, "dispatch.rerun-c.log", "rerun-a.after.rest"), isSha(aHead) && rec?.leaseSha === aHead, at);
  out.c_push_success = pred("the push event has exitCode 0", src(cmds, "dispatch.rerun-c.log"), push.exitCode === 0, at);
  out.c_new_head = pred("RECORD resultingHead is a full SHA different from a's head and equals the pull request head", src(cmds, "dispatch.rerun-c.log", "rerun-c.after.rest"), isSha(rec?.resultingHead) && rec?.resultingHead !== aHead && rec?.resultingHead === head, at);
  out.c_same_pr = pred("RECORD pullRequestNumber equals a's pull request", src(cmds, "dispatch.rerun-c.log", "rerun-a.after.rest"), rec !== null && rec.pullRequestNumber === a.pullRequestNumber && rest.number === aRest.number, at);
  out.c_record_headline = pred("RECORD commitHeadline from the enable mutation response is 'experiment rerun three', and path is enabled with expectedHeadOid equal to the new head", src(cmds, "dispatch.rerun-c.log"), rec?.commitHeadline === "experiment rerun three" && rec.path === "enabled" && rec.expectedHeadOid === head && rec.mergeMethod === "SQUASH", at);
  out.c_both_workflows_new_head = pred("both check workflows have an event=pull_request run whose head_sha is the new head (no conclusion is required)", src(cmds, "rerun-c.runs"), bothWorkflows(runs), at);
  out.c_title = pred("the final pull request title is 'experiment rerun three'", src(cmds, "rerun-c.after.rest"), rest.title === "experiment rerun three", at);
  out.c_merged = pred("the pull request is merged", src(cmds, "rerun-c.after.rest"), rest.merged === true, at);
  out.c_squash_subject = pred("the squash commit read independently has one parent and subject 'experiment rerun three'", src(cmds, "rerun-c.squash-commit", "rerun-c.after.rest"), squash.sha === rest.merge_commit_sha && squashShape(squash, "experiment rerun three"), at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

function gqlPullDisabled(event: Obj): boolean {
  const response = obj(obj(obj(event.response).data).disablePullRequestAutoMerge);
  return obj(response.pullRequest).autoMergeRequest === null && Object.hasOwn(obj(response.pullRequest), "autoMergeRequest");
}

export function allTrue(predicates: Predicates): boolean {
  return Object.values(predicates).every((predicate) => predicate.value);
}

export function failedNames(predicates: Predicates): string[] {
  return Object.entries(predicates)
    .filter(([, predicate]) => !predicate.value)
    .map(([name]) => name);
}

export const PULL_REQUEST_SERVER_DEFAULTS: Obj = {
  required_reviewers: [],
  dismissal_restriction: { enabled: false, allowed_actors: [] },
  require_extra_approval_for_unattributed_changes: true,
};

export function expectedReadback(payload: Json): Json {
  const p = obj(payload);
  const rules = arr(p.rules).map((rule) => {
    const r = obj(rule);
    if (r.type !== "pull_request") return r;
    return { ...r, parameters: { ...PULL_REQUEST_SERVER_DEFAULTS, ...obj(r.parameters) } };
  });
  return { ...p, rules };
}

export function normPolicy(policy: Json): Json {
  const p = obj(policy);
  const sorter = (item: Json): Json => {
    if (Array.isArray(item)) return item.map(sorter).sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    if (item !== null && typeof item === "object") return Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b)).map(([k, v]) => [k, sorter(v)]));
    return item;
  };
  return sorter({ name: p.name as Json, target: p.target as Json, enforcement: p.enforcement as Json, conditions: p.conditions as Json, rules: p.rules as Json, bypass_actors: p.bypass_actors as Json });
}

export const BRANCH_RULE_TYPES = ["deletion", "non_fast_forward", "pull_request", "required_linear_history", "required_status_checks"];

export function evalBranchRules(cmds: CommandRecord[], rulesetId: number | null): Predicates {
  const at = now();
  const unreadable: string[] = [];
  const rules = listed(readList(cmds, "branch-rules.rules"), unreadable);
  const types = rules.map((rule) => str(rule.type)).sort();
  const pullRequest = obj(obj(rules.find((rule) => rule.type === "pull_request")).parameters);
  const protection = latest(cmds, "branch-rules.protection");
  const response = protection === undefined ? { http_status: null, body: null } : parseDispatch(protection.stdout);
  const out: Predicates = {};
  out.rule_types_exact = pred("the rule types returned for tap-experiment are exactly deletion, non_fast_forward, required_linear_history, pull_request and required_status_checks, each once", src(cmds, "branch-rules.rules"), same(types, BRANCH_RULE_TYPES), at);
  out.rule_ids_match = pred("every returned rule has a ruleset_id equal to RULESET_ID", src(cmds, "branch-rules.rules"), rulesetId !== null && rules.length > 0 && rules.every((rule) => rule.ruleset_id === rulesetId), at);
  out.pull_request_parameters = pred("the pull_request rule has require_code_owner_review true and required_approving_review_count 0", src(cmds, "branch-rules.rules"), pullRequest.require_code_owner_review === true && pullRequest.required_approving_review_count === 0, at);
  out.no_classic_protection = pred("the classic branch protection read returned HTTP 404 with the message Branch not protected", src(cmds, "branch-rules.protection"), response.http_status === 404 && obj(response.body).message === "Branch not protected", at);
  out.lists_readable = listsReadable(unreadable, at);
  return out;
}

export function describeShape(predicates: Predicates): Json {
  return stable(Object.fromEntries(Object.entries(predicates).map(([name, predicate]) => [name, predicate.value])));
}
