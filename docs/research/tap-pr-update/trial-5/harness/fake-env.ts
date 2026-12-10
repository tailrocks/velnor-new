import { idRecorder } from "./env.ts";
import type { Env } from "./env.ts";
import { loadLedger, record, saveLedger, step } from "./lib.ts";
import type { CommandRecord, Json, Ledger, LedgerStore } from "./lib.ts";

export type Call = { kind: "api" | "list" | "graphql" | "run" | "git"; tag: string; endpoint: string; argv: string[]; method: string; log: string; env?: Record<string, string> };
export type Reply = { stdout?: Json | string; exit_code?: number; elapsed_ms?: number };
export type Responder = (call: Call) => Reply | undefined;

const T0 = Date.parse("2026-12-06T00:00:00Z");

export function emptyLedger(): Ledger {
  return { version: 1, started_at: "2026-12-06T00:00:00.000Z", created: { ruleset: null, ruleset_intent: false, auto_merge_intent: false, branches: [], prs: [], runs: [], heads: [] }, original: { allow_auto_merge: null, projection: null }, intents: {}, steps: {} };
}

export function isWrite(call: Call): boolean {
  if (call.kind === "api" || call.kind === "list") return call.method !== "GET";
  if (call.kind === "graphql") return false;
  if (call.kind === "git") return call.argv.some((arg) => arg === "push" || arg === "commit" || arg === "clone");
  return call.argv.some((arg, index) => arg === "--method" && call.argv[index + 1] !== "GET") || (call.argv[0] === "gh" && call.argv[1] === "pr" && ["merge", "review"].includes(call.argv[2] ?? ""));
}

export type Hooks = { onSleep?: (context: { now: number; write: (path: string, text: string) => void }) => void };

export function fakeEnv(responder: Responder, ledger: Ledger = emptyLedger(), hooks: Hooks = {}) {
  let t = T0;
  let currentLog = "main";
  const calls: Call[] = [];
  const logs = new Map<string, CommandRecord[]>();
  const files = new Map<string, Json | string>();
  const existing = new Set<string>();
  const printed: string[] = [];
  const iso = (): string => new Date(t).toISOString();

  const reply = (call: Call, receipt?: (stdout: string) => string): CommandRecord => {
    calls.push(call);
    const answer: Reply = responder(call) ?? { exit_code: 1, stdout: { message: "Not Found" } };
    const raw = typeof answer.stdout === "string" ? answer.stdout : JSON.stringify(answer.stdout ?? {});
    const stdout = receipt === undefined ? raw : receipt(raw);
    const at = iso();
    t += answer.elapsed_ms ?? 200;
    const entry: CommandRecord = { tag: call.tag, at, finished_at: iso(), argv: call.argv, exit_code: answer.exit_code ?? 0, stdout, stderr: "" };
    logs.set(call.log, [...(logs.get(call.log) ?? []), entry]);
    return entry;
  };
  const methodOf = (extra: string[]): string => (extra.includes("--method") ? extra[extra.indexOf("--method") + 1]! : "GET");
  const logOf = (opts?: { log?: string }): string => opts?.log ?? currentLog;

  const ledgerPath = "/state/ledger.json";
  const store: LedgerStore = {
    read: () => (existing.has(ledgerPath) ? String(files.get(ledgerPath)) : null),
    write: (text) => void (existing.add(ledgerPath), files.set(ledgerPath, text)),
  };
  saveLedger(ledger, store);
  const save = (): void => saveLedger(ledger, store);
  const env: Env = {
    api: async (tag, endpoint, extra = [], opts) => reply({ kind: "api", tag, endpoint, argv: extra, method: methodOf(extra), log: logOf(opts) }, opts?.receipt),
    list: async (tag, endpoint, opts) => reply({ kind: "list", tag, endpoint, argv: [], method: "GET", log: logOf(opts) }),
    graphql: async (tag, pr, opts) => reply({ kind: "graphql", tag, endpoint: String(pr), argv: [], method: "POST", log: logOf(opts) }),
    run: async (tag, argv, opts) => reply({ kind: "run", tag, endpoint: argv.join(" "), argv, method: "RUN", log: logOf(opts) }),
    git: async (gitStep) => reply({ kind: "git", tag: gitStep.tag, endpoint: gitStep.argv.join(" "), argv: gitStep.argv, method: "GIT", log: currentLog, env: gitStep.env }),
    useLog: (name) => void (currentLog = name),
    readLog: (name) => logs.get(name) ?? [],
    appendRecord: (log, entry) => void logs.set(log, [...(logs.get(log) ?? []), entry]),
    ledger,
    loadLedger: () => loadLedger(store),
    save,
    step: (name, fn) => step(ledger, name, fn, store),
    record: (kind, value) => record(ledger, kind, value, store),
    setId: idRecorder(ledger, save),
    clock: { now: () => t, sleep: async (ms) => void ((t += ms), hooks.onSleep?.({ now: t, write: (path, text) => void (existing.add(path), files.set(path, text)) })) },
    fs: {
      existsSync: (path) => existing.has(path),
      mkdirSync: (path) => void existing.add(path),
      rmSync: (path) => void existing.delete(path),
      writeFileSync: (path, text) => void (existing.add(path), files.set(path, text)),
      readFileSync: (path) => String(files.get(path) ?? ""),
    },
    paths: { state: "/state", raw: "/raw" },
    writeJson: (path, value) => void (existing.add(path), files.set(path, JSON.stringify(value))),
    writeAtomic: (path, text) => void (existing.add(path), files.set(path, text)),
    startHeartbeat: () => () => undefined,
    print: (text) => void printed.push(text),
  };
  return { env, calls, logs, files, existing, printed, writes: (): Call[] => calls.filter(isWrite) };
}

export function route(...routes: Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]>): Responder {
  return (call) => {
    for (const [match, answer] of routes) if (match(call)) return typeof answer === "function" ? answer(call) : answer;
    return undefined;
  };
}

export const endpointIs = (pattern: RegExp) => (call: Call): boolean => pattern.test(call.endpoint);
export const tagIs = (pattern: RegExp) => (call: Call): boolean => pattern.test(call.tag);
