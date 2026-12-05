import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { idRecorder } from "./env.ts";
import type { Env } from "./env.ts";
import { RAW, STATE, api, appendRecord, ghToken, gitAuthEnv, graphql, list, loadLedger, readLog, record, requireEnv, run, saveLedger, sleep, startHeartbeat, step, useLog, writeAtomic, writeJson } from "./lib.ts";
import { makeTrial } from "./trial.ts";

requireEnv();

const ledger = loadLedger();
const save = (): void => saveLedger(ledger);

const env: Env = {
  api,
  list,
  graphql,
  run,
  git: async (gitStep) => run(gitStep.tag, gitStep.argv, { env: { ...gitAuthEnv(await ghToken()), ...gitStep.env } }),
  useLog,
  readLog,
  appendRecord,
  ledger,
  loadLedger,
  save,
  step: (name, fn) => step(ledger, name, fn),
  record: (kind, value) => record(ledger, kind, value),
  setId: idRecorder(ledger, save),
  clock: { now: () => Date.now(), sleep },
  fs: { existsSync, mkdirSync: (path, options) => void mkdirSync(path, options), rmSync, writeFileSync, readFileSync },
  paths: { state: STATE, raw: RAW },
  writeJson,
  writeAtomic,
  startHeartbeat,
  print: (text) => console.log(text),
};

await makeTrial(env).main(process.argv.slice(2));
