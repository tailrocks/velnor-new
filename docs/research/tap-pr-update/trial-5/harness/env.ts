import { REPO, waitFor } from "./lib.ts";
import type { Clock, CommandRecord, GitStep, Json, Ledger, WaitOptions, WaitRecord } from "./lib.ts";

export type Fs = {
  existsSync: (path: string) => boolean;
  mkdirSync: (path: string, options?: { recursive?: boolean }) => void;
  rmSync: (path: string, options?: { recursive?: boolean; force?: boolean }) => void;
  writeFileSync: (path: string, text: string) => void;
  readFileSync: (path: string, encoding: "utf8") => string;
};

export type Env = {
  api: (tag: string, endpoint: string, extra?: string[], opts?: { retry?: boolean; log?: string; receipt?: (stdout: string) => string }) => Promise<CommandRecord>;
  list: (tag: string, endpoint: string, opts?: { log?: string }) => Promise<CommandRecord>;
  graphql: (tag: string, pr: number, opts?: { retry?: boolean; log?: string }) => Promise<CommandRecord>;
  run: (tag: string, argv: string[], opts?: { cwd?: string; stdin?: string; env?: Record<string, string>; timeoutMs?: number; log?: string }) => Promise<CommandRecord>;
  git: (step: GitStep) => Promise<CommandRecord>;
  useLog: (name: string) => void;
  readLog: (name: string) => CommandRecord[];
  appendRecord: (log: string, entry: CommandRecord) => void;
  ledger: Ledger;
  loadLedger: () => Ledger;
  save: () => void;
  step: <T extends Json>(name: string, fn: () => Promise<T>) => Promise<T>;
  record: <T extends string | number>(kind: "branches" | "prs" | "runs" | "heads", value: T) => void;
  setId: (key: string, value: string | number) => void;
  clock: Clock;
  fs: Fs;
  paths: { state: string; raw: string };
  writeJson: (path: string, value: Json) => void;
  writeAtomic: (path: string, text: string) => void;
  startHeartbeat: () => () => void;
  print: (text: string) => void;
};

export function idRecorder(ledger: Ledger, save: () => void): (key: string, value: string | number) => void {
  return (key, value) => {
    const ids = (typeof ledger.intents.ids === "object" && ledger.intents.ids !== null && !Array.isArray(ledger.intents.ids) ? ledger.intents.ids : {}) as Record<string, Json>;
    ids[key] = value;
    ledger.intents.ids = ids;
    save();
  };
}

export const repoPath =(path: string): string => `repos/${REPO}/${path}`;
export const refPath = (branch: string): string => repoPath(`git/matching-refs/heads/${branch}`);

export function waitOn(env: Env): <T>(o: Omit<WaitOptions<T>, "clock">) => Promise<{ wait: WaitRecord; value: T }> {
  return <T>(o: Omit<WaitOptions<T>, "clock">) => waitFor<T>({ ...o, clock: env.clock });
}

export const commandsIn = (env: Env, log: string): Json => env.readLog(log) as unknown as Json;
