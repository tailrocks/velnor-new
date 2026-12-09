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
export const PLANNED_BRANCHES = [
  "tap-experiment",
  "velnor/formula/fresh",
  "velnor/formula/rerun",
  "velnor/formula/strict-a",
  "velnor/formula/strict-b",
  "velnor/formula/owned",
  "velnor/formula/negative-control",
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
export const QUEUE_BOUND_SECONDS = 360 * 60;
export const PROPAGATION_BOUND_SECONDS = 15 * 60;
export const WATCHDOG_STALE_SECONDS = 120 * 60;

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
  bound_seconds: number;
  bound_status: "not preregistered";
  polls: number;
  ended_by: string;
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

export const STATE = process.env.T4_STATE ?? "";
export const RAW = process.env.T4_RAW ?? "";
const REPO_ROOT = process.env.T4_ROOT ?? "";
const SECRET = /(gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|Bearer\s+[A-Za-z0-9._~+/-]{20,}|(?:access[_-]?token|private[_-]?key|client[_-]?secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/-]{16,})/gi;

export function requireEnv(): void {
  if (STATE === "" || RAW === "" || REPO_ROOT === "") throw new Error("T4_STATE, T4_RAW and T4_ROOT are required");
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
  opts: { cwd?: string; stdin?: string; env?: Record<string, string>; timeoutMs?: number; log?: string } = {},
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
  const out = scrub(localize(stdout));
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

export function parse(record: CommandRecord): Json {
  try {
    return JSON.parse(record.stdout) as Json;
  } catch {
    return null;
  }
}

export function flatten(value: Json): Json[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((page) => (Array.isArray(page) ? page : [page]));
}

export function flattenKey(value: Json, key: string): Obj[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap((page) => {
    const items = (page as Obj | null)?.[key];
    return Array.isArray(items) ? (items as Obj[]) : [];
  });
}

export async function api(tag: string, endpoint: string, extra: string[] = [], opts: { retry?: boolean; log?: string } = {}): Promise<CommandRecord> {
  const argv = ["gh", "api", endpoint, ...extra, "-H", API_VERSION];
  const method = extra.includes("--method") ? extra[extra.indexOf("--method") + 1] : "GET";
  const attempts = opts.retry === false || method !== "GET" ? 1 : 4;
  let record = await run(tag, argv, { log: opts.log });
  for (let attempt = 1; attempt < attempts && record.exit_code !== 0 && !/HTTP 4\d\d/.test(record.stderr); attempt++) {
    await sleep(5_000 * attempt);
    record = await run(tag, argv, { log: opts.log });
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
      reviewDecision
      mergeStateStatus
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

export function loadLedger(): Ledger {
  const path = join(STATE, "ledger.json");
  if (existsSync(path)) return JSON.parse(readFileSync(path, "utf8")) as Ledger;
  const ledger: Ledger = {
    version: 1,
    started_at: now(),
    created: { ruleset: null, ruleset_intent: false, auto_merge_intent: false, branches: [], prs: [], runs: [], heads: [] },
    original: { allow_auto_merge: null, projection: null },
    intents: {},
    steps: {},
  };
  saveLedger(ledger);
  return ledger;
}

export function saveLedger(ledger: Ledger): void {
  writeJson(join(STATE, "ledger.json"), ledger as unknown as Json);
}

export function record<T>(ledger: Ledger, kind: "branches" | "prs" | "runs" | "heads", value: T): void {
  const bucket = ledger.created[kind] as unknown as T[];
  if (!bucket.includes(value)) bucket.push(value);
  saveLedger(ledger);
}

export async function step<T extends Json>(ledger: Ledger, name: string, fn: () => Promise<T>): Promise<T> {
  if (Object.hasOwn(ledger.steps, name)) return ledger.steps[name] as T;
  const result = await fn();
  ledger.steps[name] = result;
  saveLedger(ledger);
  return result;
}

export function startHeartbeat(): () => void {
  const beat = (): void => writeFileSync(join(STATE, "heartbeat"), now());
  beat();
  const timer = setInterval(beat, 30_000);
  return () => clearInterval(timer);
}

export async function waitFor<T>(o: {
  name: string;
  measures: string;
  intervalMs: number;
  boundSeconds: number;
  probe: () => Promise<{ done: boolean; value: T; ended_by?: string }>;
}): Promise<{ wait: WaitRecord; value: T }> {
  const start = Date.now();
  const startedAt = now();
  let polls = 0;
  for (;;) {
    polls += 1;
    const result = await o.probe();
    const elapsed = (Date.now() - start) / 1000;
    if (result.done) {
      return {
        wait: {
          name: o.name,
          measures: o.measures,
          started_at: startedAt,
          ended_at: now(),
          waited_seconds: Math.round(elapsed),
          outcome: "satisfied",
          bound_seconds: o.boundSeconds,
          bound_status: "not preregistered",
          polls,
          ended_by: result.ended_by ?? "condition observed",
        },
        value: result.value,
      };
    }
    if (elapsed >= o.boundSeconds) {
      return {
        wait: {
          name: o.name,
          measures: o.measures,
          started_at: startedAt,
          ended_at: now(),
          waited_seconds: Math.round(elapsed),
          outcome: "expired",
          bound_seconds: o.boundSeconds,
          bound_status: "not preregistered",
          polls,
          ended_by: `bound of ${o.boundSeconds} seconds reached`,
        },
        value: result.value,
      };
    }
    await sleep(o.intervalMs);
  }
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
