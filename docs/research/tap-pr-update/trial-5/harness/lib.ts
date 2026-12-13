import { appendFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
export type Obj = { [key: string]: Json };

export const REPO = "tailrocks/velnor-lab";
export const API_VERSION = "X-GitHub-Api-Version: 2022-11-28";
export const BOT_LOGIN = "tailrocks-lab-tap-bot[bot]";
export const BOT_ID = 362544673;
export const BOT_EMAIL = `${BOT_ID}+${BOT_LOGIN}@users.noreply.github.com`;
export const SIGNOFF = `Signed-off-by: ${BOT_LOGIN} <${BOT_EMAIL}>`;
export const OWNER_NAME = "Alexey Zhokhov";
export const OWNER_EMAIL = "alexey@zhokhov.com";
export const SETUP_SHA = "5225112d5038a4b896c9d3d20deca59fd3c4fa20";
export const BASE_BRANCH = "tap-experiment";
export const EXPERIMENT_WORKFLOW_PREFIX = "Tap experiment";
export const NEG_BRANCH = "velnor/formula/negative-control";
export const PLANNED_BRANCHES = [
  "tap-experiment",
  "velnor/formula/fresh",
  "velnor/formula/rerun",
  "velnor/formula/strict-a",
  "velnor/formula/strict-b",
  "velnor/formula/owned",
  NEG_BRANCH,
];
export const RULESET_PAYLOAD: Obj = {
  name: "tap-experiment",
  target: "branch",
  enforcement: "active",
  bypass_actors: [{ actor_id: 5, actor_type: "RepositoryRole", bypass_mode: "pull_request" }],
  conditions: { ref_name: { include: ["refs/heads/tap-experiment"], exclude: [] } },
  rules: [
    { type: "deletion" },
    { type: "non_fast_forward" },
    { type: "required_linear_history" },
    {
      type: "pull_request",
      parameters: {
        required_approving_review_count: 0,
        dismiss_stale_reviews_on_push: true,
        require_code_owner_review: true,
        require_last_push_approval: false,
        required_review_thread_resolution: false,
        allowed_merge_methods: ["squash"],
      },
    },
    {
      type: "required_status_checks",
      parameters: {
        strict_required_status_checks_policy: true,
        do_not_enforce_on_create: false,
        required_status_checks: [
          { context: "Formula checks", integration_id: 15368 },
          { context: "Other required", integration_id: 15368 },
          { context: "DCO", integration_id: 974774 },
        ],
      },
    },
  ],
};
export const OWNER_LOGIN = "donbeave";
export const PRODUCTION_APP_SLUG = "tailrocks-tap-bot";
export const WORKFLOW_SCOPE = "workflow";
export const USER_FIELDS = ["login", "id"] as const;
export const WORKFLOW_FIX_PULL_REQUEST = 446;
export const APP_PERMISSIONS: Record<string, string> = { contents: "write", metadata: "read", pull_requests: "write" };

export const WAIT_BOUNDS = {
  queue: { seconds: 21600, applies_to: "a dispatched run completing, required checks completing on a head, a pull request merging after its checks, both strict pull requests reading CLEAN" },
  reporting: { seconds: 900, applies_to: "GitHub reporting a state it already holds: a review or its dismissal visible in the reviews API, mergeStateStatus recomputed after either, a disabled auto-merge request, a merge or a rule suite becoming visible" },
  window: { seconds: 1500, applies_to: "a 600 second phase window plus the 900 second reporting bound for reads that report UNKNOWN" },
  merge_observation: { seconds: 660, applies_to: "the 600 second merge window of measurement 3 plus 60 seconds of observation margin after the last required check completed" },
  cancel_confirm: { seconds: 120, applies_to: "a cancelled or force-cancelled run reaching a terminal status during cleanup" },
  log_retrieval: { seconds: 75, applies_to: "the job log of a completed dispatched run showing its RECORD line" },
  watchdog_stale: { seconds: 7200, applies_to: "the harness heartbeat going stale before the watchdog starts cleanup" },
  watchdog_recheck: { seconds: 120, applies_to: "the outer watchdog poll, which is renewed after each bound while the heartbeat is fresh and the trial has not finished, and the second heartbeat check before the watchdog starts cleanup" },
} as const;
export type WaitBound = keyof typeof WAIT_BOUNDS;
export const SAMPLE_INTERVAL_SECONDS = 30;
export const PHASE_SECONDS = 600;
export const READ_SLACK_SECONDS = 90;

export type CommandRecord = {
  tag: string;
  at: string;
  finished_at: string;
  argv: string[];
  exit_code: number;
  stdout: string;
  stderr: string;
  redactions?: number;
};

export type WaitRecord = {
  name: string;
  measures: string;
  started_at: string;
  ended_at: string;
  waited_seconds: number;
  outcome: "satisfied" | "expired";
  bound: WaitBound;
  bound_seconds: number;
  polls: number;
  ended_by: string;
  unreadable_polls?: number;
  last_unreadable?: string;
};

export type Ledger = {
  version: 1;
  started_at: string;
  created: {
    ruleset: number | null;
    ruleset_intent: boolean;
    auto_merge_intent: boolean;
    branches: string[];
    prs: number[];
    runs: number[];
    heads: string[];
  };
  original: { allow_auto_merge: boolean | null; projection: Json };
  intents: Record<string, Json>;
  steps: Record<string, Json>;
};

export const STATE = process.env.T5_STATE ?? "";
export const RAW = process.env.T5_RAW ?? "";
const REPO_ROOT = process.env.T5_ROOT ?? "";
const SECRET = /(gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|Bearer\s+[A-Za-z0-9._~+/-]{20,}|(?:access[_-]?token|private[_-]?key|client[_-]?secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/-]{16,})/gi;

export function containsSecret(text: string): boolean {
  return new RegExp(SECRET.source, "i").test(text);
}

export function requireEnv(): void {
  if (STATE === "" || RAW === "" || REPO_ROOT === "") throw new Error("T5_STATE, T5_RAW and T5_ROOT are required");
  mkdirSync(join(STATE, "cmds"), { recursive: true });
  mkdirSync(RAW, { recursive: true });
}

export function now(): string {
  return new Date().toISOString();
}

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export function writeAtomic(path: string, text: string): void {
  mkdirSync(dirname(path), { recursive: true });
  const tmp = `${path}.tmp-${process.pid}`;
  writeFileSync(tmp, text);
  renameSync(tmp, path);
}

export function writeJson(path: string, value: Json): void {
  writeAtomic(path, `${JSON.stringify(value, null, 2)}\n`);
}

export function localize(text: string): string {
  let out = text;
  const roots = [STATE, REPO_ROOT, process.env.TMPDIR ?? "", homedir()].filter((root) => root.length > 3).sort((a, b) => b.length - a.length);
  for (const root of roots) out = out.split(root.replace(/\/$/, "")).join("<tmp>");
  return out;
}

function scrub(text: string): { text: string; count: number } {
  let count = 0;
  const replaced = text.replace(SECRET, () => {
    count += 1;
    return "<redacted>";
  });
  return { text: replaced, count };
}

let currentLog = "main";

export function useLog(name: string): void {
  currentLog = name;
}

export function logPath(name: string): string {
  return join(STATE, "cmds", `${name}.jsonl`);
}

export function readLog(name: string): CommandRecord[] {
  const path = logPath(name);
  if (!existsSync(path)) return [];
  return readFileSync(path, "utf8")
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => JSON.parse(line) as CommandRecord);
}

export async function run(
  tag: string,
  argv: string[],
  opts: { cwd?: string; stdin?: string; env?: Record<string, string>; timeoutMs?: number; log?: string; receipt?: (stdout: string) => string } = {},
): Promise<CommandRecord> {
  const at = now();
  const proc = Bun.spawn(argv, {
    cwd: opts.cwd,
    env: { ...process.env, GH_HOST: "github.com", GIT_TERMINAL_PROMPT: "0", GH_PROMPT_DISABLED: "1", NO_COLOR: "1", ...opts.env },
    stdin: opts.stdin === undefined ? "ignore" : new TextEncoder().encode(opts.stdin),
    stdout: "pipe",
    stderr: "pipe",
    timeout: opts.timeoutMs ?? 300_000,
    killSignal: "SIGKILL",
  });
  const [stdout, stderr, exit] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  const out = scrub(localize(opts.receipt === undefined ? stdout : opts.receipt(stdout)));
  const err = scrub(localize(stderr));
  const record: CommandRecord = {
    tag,
    at,
    finished_at: now(),
    argv: argv.map((arg) => scrub(localize(arg)).text),
    exit_code: exit,
    stdout: out.text,
    stderr: err.text,
  };
  if (out.count + err.count > 0) record.redactions = out.count + err.count;
  appendFileSync(logPath(opts.log ?? currentLog), `${JSON.stringify(record)}\n`);
  return record;
}

export function oauthScopes(stdout: string): string[] | null {
  const header = /^x-oauth-scopes:[ \t]*(.*?)\r?$/im.exec(stdout.split(/\r?\n\r?\n/)[0] ?? "");
  return header === null ? null : header[1]!.split(",").map((scope) => scope.trim()).filter((scope) => scope !== "");
}

export function scopesReceipt(stdout: string): string {
  const header = stdout.split(/\r?\n\r?\n/)[0] ?? "";
  const lines = header.split(/\r?\n/);
  const kept = [lines[0] ?? "", ...lines.slice(1).filter((line) => /^x-oauth-scopes:/i.test(line))];
  return `${kept.join("\r\n")}\r\n\r\n`;
}

export function userReceipt(stdout: string): string {
  let body: unknown;
  try {
    body = JSON.parse(stdout);
  } catch {
    return "";
  }
  if (typeof body !== "object" || body === null) return "";
  const record = body as Record<string, unknown>;
  return JSON.stringify(Object.fromEntries(USER_FIELDS.filter((key) => key in record).map((key) => [key, record[key]])));
}

export function parse(record: CommandRecord): Json {
  try {
    return JSON.parse(record.stdout) as Json;
  } catch {
    return null;
  }
}

export async function api(tag: string, endpoint: string, extra: string[] = [], opts: { retry?: boolean; log?: string; receipt?: (stdout: string) => string } = {}): Promise<CommandRecord> {
  const argv = ["gh", "api", endpoint, ...extra, "-H", API_VERSION];
  const method = extra.includes("--method") ? extra[extra.indexOf("--method") + 1] : "GET";
  const attempts = opts.retry === false || method !== "GET" ? 1 : 4;
  let record = await run(tag, argv, { log: opts.log, receipt: opts.receipt });
  for (let attempt = 1; attempt < attempts && record.exit_code !== 0 && !/HTTP 4\d\d/.test(record.stderr); attempt++) {
    await sleep(5_000 * attempt);
    record = await run(tag, argv, { log: opts.log, receipt: opts.receipt });
  }
  return record;
}

export async function list(tag: string, endpoint: string, opts: { log?: string } = {}): Promise<CommandRecord> {
  return api(tag, endpoint, ["--paginate", "--slurp"], opts);
}

export const PR_QUERY = `
query($number:Int!) {
  repository(owner:"tailrocks", name:"velnor-lab") {
    pullRequest(number:$number) {
      author { login }
      mergedBy { __typename login }
      headRefOid
      title
      body
      state
      mergedAt
      mergeCommit { oid }
      mergeStateStatus
      reviewRequests(first:20) {
        nodes { asCodeOwner requestedReviewer { __typename ... on User { login } } }
      }
      autoMergeRequest {
        enabledAt
        enabledBy { __typename }
        mergeMethod
        commitHeadline
        commitBody
      }
      timelineItems(first:100) {
        nodes {
          __typename
          ... on AutoMergeEnabledEvent { createdAt enabler { __typename login } }
          ... on AutoSquashEnabledEvent { createdAt actor { __typename login } }
          ... on PullRequestReview { author { login } state submittedAt }
        }
      }
    }
  }
}`;

export async function graphql(tag: string, pr: number, opts: { retry?: boolean; log?: string } = {}): Promise<CommandRecord> {
  const argv = ["gh", "api", "graphql", "-F", `number=${pr}`, "-f", `query=${PR_QUERY}`];
  let record = await run(tag, argv, { log: opts.log });
  for (let attempt = 1; attempt < 4 && opts.retry !== false && record.exit_code !== 0; attempt++) {
    await sleep(5_000 * attempt);
    record = await run(tag, argv, { log: opts.log });
  }
  return record;
}

export type LedgerStore = { read: () => string | null; write: (text: string) => void };

export const fileStore: LedgerStore = {
  read: () => (existsSync(join(STATE, "ledger.json")) ? readFileSync(join(STATE, "ledger.json"), "utf8") : null),
  write: (text) => writeAtomic(join(STATE, "ledger.json"), text),
};

export function loadLedger(store: LedgerStore = fileStore): Ledger {
  const stored = store.read();
  if (stored !== null) return JSON.parse(stored) as Ledger;
  const ledger: Ledger = {
    version: 1,
    started_at: now(),
    created: { ruleset: null, ruleset_intent: false, auto_merge_intent: false, branches: [], prs: [], runs: [], heads: [] },
    original: { allow_auto_merge: null, projection: null },
    intents: {},
    steps: {},
  };
  saveLedger(ledger, store);
  return ledger;
}

export function saveLedger(ledger: Ledger, store: LedgerStore = fileStore): void {
  store.write(`${JSON.stringify(ledger, null, 2)}\n`);
}

export function record<T>(ledger: Ledger, kind: "branches" | "prs" | "runs" | "heads", value: T, store: LedgerStore = fileStore): void {
  const bucket = ledger.created[kind] as unknown as T[];
  if (!bucket.includes(value)) bucket.push(value);
  saveLedger(ledger, store);
}

export async function step<T extends Json>(ledger: Ledger, name: string, fn: () => Promise<T>, store: LedgerStore = fileStore): Promise<T> {
  if (Object.hasOwn(ledger.steps, name)) return ledger.steps[name] as T;
  const result = await fn();
  ledger.steps[name] = result;
  saveLedger(ledger, store);
  return result;
}

export function startHeartbeat(): () => void {
  const beat = (): void => writeFileSync(join(STATE, "heartbeat"), now());
  beat();
  const timer = setInterval(beat, 30_000);
  return () => clearInterval(timer);
}

export function appendRecord(log: string, entry: CommandRecord): void {
  appendFileSync(logPath(log), `${JSON.stringify(entry)}\n`);
}

export type Clock = { now: () => number; sleep: (ms: number) => Promise<void> };
const REAL_CLOCK: Clock = { now: () => Date.now(), sleep };

export type WaitOptions<T> = {
  name: string;
  measures: string;
  intervalMs: number;
  bound: WaitBound;
  probe: () => Promise<{ done: boolean; value: T; ended_by?: string; expired?: WaitBound; unreadable?: string }>;
  clock?: Clock;
};

export async function waitFor<T>(o: WaitOptions<T>): Promise<{ wait: WaitRecord; value: T }> {
  const clock = o.clock ?? REAL_CLOCK;
  const boundSeconds = WAIT_BOUNDS[o.bound].seconds;
  const start = clock.now();
  const startedAt = now();
  let polls = 0;
  let unreadablePolls = 0;
  let lastUnreadable: string | undefined;
  const closed = (outcome: WaitRecord["outcome"], endedBy: string, elapsed: number, bound: WaitBound = o.bound): WaitRecord => ({
    name: o.name,
    measures: o.measures,
    started_at: startedAt,
    ended_at: now(),
    waited_seconds: Math.round(elapsed),
    outcome,
    bound,
    bound_seconds: WAIT_BOUNDS[bound].seconds,
    polls,
    ended_by: endedBy,
    ...(unreadablePolls === 0 ? {} : { unreadable_polls: unreadablePolls, last_unreadable: lastUnreadable }),
  });
  const expired = (value: T): { wait: WaitRecord; value: T } => ({ wait: closed("expired", `bound of ${boundSeconds} seconds reached`, (clock.now() - start) / 1000), value });
  let last: T | undefined;
  for (;;) {
    if (polls > 0 && (clock.now() - start) / 1000 >= boundSeconds) return expired(last as T);
    const cycle = clock.now();
    polls += 1;
    const result = await o.probe();
    last = result.value;
    if (result.unreadable !== undefined) {
      unreadablePolls += 1;
      lastUnreadable = result.unreadable;
    }
    const elapsed = (clock.now() - start) / 1000;
    if (elapsed >= boundSeconds) return expired(result.value);
    if (result.expired !== undefined) return { wait: closed("expired", result.ended_by ?? `bound of ${WAIT_BOUNDS[result.expired].seconds} seconds reached`, elapsed, result.expired), value: result.value };
    if (result.done) return { wait: closed("satisfied", result.ended_by ?? "condition observed", elapsed), value: result.value };
    await clock.sleep(Math.max(0, o.intervalMs - (clock.now() - cycle)));
  }
}

let cachedToken: string | null = null;

export async function ghToken(): Promise<string> {
  if (cachedToken !== null) return cachedToken;
  const proc = Bun.spawn(["gh", "auth", "token"], { cwd: STATE, stdout: "pipe", stderr: "pipe", env: { ...process.env, GH_HOST: "github.com", GH_PROMPT_DISABLED: "1" } });
  const [out, , exit] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  const token = out.trim();
  if (exit !== 0 || token === "") throw new Error("gh auth token returned no token");
  cachedToken = token;
  return token;
}

export const GIT_FLAGS = ["-c", "credential.helper=", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"];

export function gitAuthEnv(token: string): Record<string, string> {
  const header = `Authorization: basic ${Buffer.from(`x-access-token:${token}`).toString("base64")}`;
  return { GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "http.https://github.com/.extraheader", GIT_CONFIG_VALUE_0: header };
}

export type GitStep = { tag: string; argv: string[]; env?: Record<string, string> };

export async function runUntilFailure(steps: GitStep[], exec: (step: GitStep) => Promise<CommandRecord>): Promise<{ records: CommandRecord[]; failed: CommandRecord | null }> {
  const records: CommandRecord[] = [];
  for (const step of steps) {
    const result = await exec(step);
    records.push(result);
    if (result.exit_code !== 0) return { records, failed: result };
  }
  return { records, failed: null };
}

export function obj(value: Json | undefined): Obj {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : {};
}

export function arr(value: Json | undefined): Json[] {
  return Array.isArray(value) ? value : [];
}

export function str(value: Json | undefined): string {
  return typeof value === "string" ? value : "";
}

export function isSha(value: Json | undefined): boolean {
  return typeof value === "string" && /^[0-9a-f]{40}$/.test(value);
}

export function stable(value: Json): Json {
  if (Array.isArray(value)) return value.map(stable);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(
    Object.entries(value)
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([key, item]) => [key, stable(item)]),
  );
}

export function same(left: Json, right: Json): boolean {
  return JSON.stringify(stable(left)) === JSON.stringify(stable(right));
}

export function sh256(text: string): string {
  return new Bun.CryptoHasher("sha256").update(text).digest("hex");
}
