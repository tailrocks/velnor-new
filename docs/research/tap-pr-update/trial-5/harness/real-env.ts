import * as nodeFs from "node:fs";
import { idRecorder } from "./env.ts";
import type { Env } from "./env.ts";
import * as lib from "./lib.ts";

export function buildRealEnv(primitives: typeof lib = lib, fs: typeof nodeFs = nodeFs): Env {
  primitives.requireEnv();
  const ledger = primitives.loadLedger();
  const save = (): void => primitives.saveLedger(ledger);
  return {
    api: primitives.api,
    list: primitives.list,
    graphql: primitives.graphql,
    run: primitives.run,
    git: async (gitStep) => primitives.run(gitStep.tag, gitStep.argv, { env: { ...primitives.gitAuthEnv(await primitives.ghToken()), ...gitStep.env } }),
    useLog: primitives.useLog,
    readLog: primitives.readLog,
    appendRecord: primitives.appendRecord,
    ledger,
    loadLedger: primitives.loadLedger,
    save,
    step: (name, fn) => primitives.step(ledger, name, fn),
    record: (kind, value) => primitives.record(ledger, kind, value),
    setId: idRecorder(ledger, save),
    clock: { now: () => Date.now(), sleep: primitives.sleep },
    fs: { existsSync: fs.existsSync, mkdirSync: (path, options) => void fs.mkdirSync(path, options), rmSync: fs.rmSync, writeFileSync: fs.writeFileSync, readFileSync: fs.readFileSync },
    paths: { state: primitives.STATE, raw: primitives.RAW },
    writeJson: primitives.writeJson,
    writeAtomic: primitives.writeAtomic,
    startHeartbeat: primitives.startHeartbeat,
    print: (text) => console.log(text),
  };
}
