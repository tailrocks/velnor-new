import { describe, expect, test } from "bun:test";
import type * as nodeFs from "node:fs";
import { buildRealEnv } from "./real-env.ts";
import * as real from "./lib.ts";
import type { Json, Ledger, LedgerStore } from "./lib.ts";

type Call = { name: string; args: unknown[] };

function lowestIo() {
  const calls: Call[] = [];
  const spy = (name: string, result: unknown = undefined) => (...args: unknown[]): unknown => {
    calls.push({ name, args });
    return result;
  };
  const files = new Map<string, string>();
  const store: LedgerStore = { read: () => files.get("/state/ledger.json") ?? null, write: (text) => void files.set("/state/ledger.json", text) };
  const primitives = {
    ...real,
    requireEnv: spy("requireEnv"),
    loadLedger: (s: LedgerStore = store) => real.loadLedger(s),
    saveLedger: (ledger: Ledger, s: LedgerStore = store) => real.saveLedger(ledger, s),
    step: <T extends Json>(ledger: Ledger, name: string, fn: () => Promise<T>, s: LedgerStore = store) => real.step(ledger, name, fn, s),
    record: <T>(ledger: Ledger, kind: "branches" | "prs" | "runs" | "heads", value: T, s: LedgerStore = store) => real.record(ledger, kind, value, s),
    api: spy("api", "api-result"),
    list: spy("list", "list-result"),
    graphql: spy("graphql", "graphql-result"),
    run: spy("run", "run-result"),
    ghToken: async (...args: unknown[]) => (calls.push({ name: "ghToken", args }), "example-token"),
    useLog: spy("useLog"),
    readLog: spy("readLog", []),
    appendRecord: spy("appendRecord"),
    sleep: spy("sleep"),
    writeJson: spy("writeJson"),
    writeAtomic: spy("writeAtomic"),
    startHeartbeat: spy("startHeartbeat", () => undefined),
    STATE: "/state-path",
    RAW: "/raw-path",
  } as unknown as typeof real;
  const fs = {
    existsSync: spy("existsSync", true),
    mkdirSync: spy("mkdirSync", "created"),
    rmSync: spy("rmSync"),
    writeFileSync: spy("writeFileSync"),
    readFileSync: spy("readFileSync", "text"),
  } as unknown as typeof nodeFs;
  const stored = (): Ledger => JSON.parse(files.get("/state/ledger.json") ?? "null") as Ledger;
  return { calls, files, primitives, fs, stored };
}

const header = (token: string): string => `Authorization: basic ${Buffer.from(`x-access-token:${token}`).toString("base64")}`;

describe("the real Env over the real ledger and auth functions, with only the lowest I/O faked", () => {
  test("building it checks the environment once and persists a fresh ledger through the real saveLedger", () => {
    const { calls, primitives, fs, stored } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    expect(calls.map((call) => call.name)).toEqual(["requireEnv"]);
    expect(stored()).toEqual(env.ledger);
    expect(stored().version).toBe(1);
    expect(stored().created).toEqual({ ruleset: null, ruleset_intent: false, auto_merge_intent: false, branches: [], prs: [], runs: [], heads: [] });
  });

  test("the members that bind a primitive are that primitive", () => {
    const { primitives, fs } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    expect(env.api).toBe(primitives.api);
    expect(env.list).toBe(primitives.list);
    expect(env.graphql).toBe(primitives.graphql);
    expect(env.run).toBe(primitives.run);
    expect(env.useLog).toBe(primitives.useLog);
    expect(env.readLog).toBe(primitives.readLog);
    expect(env.appendRecord).toBe(primitives.appendRecord);
    expect(env.loadLedger).toBe(primitives.loadLedger);
    expect(env.writeJson).toBe(primitives.writeJson);
    expect(env.writeAtomic).toBe(primitives.writeAtomic);
    expect(env.startHeartbeat).toBe(primitives.startHeartbeat);
    expect(env.clock.sleep).toBe(primitives.sleep);
    expect(env.fs.existsSync).toBe(fs.existsSync);
    expect(env.fs.rmSync).toBe(fs.rmSync);
    expect(env.fs.writeFileSync).toBe(fs.writeFileSync);
    expect(env.fs.readFileSync).toBe(fs.readFileSync);
    expect(env.paths).toEqual({ state: "/state-path", raw: "/raw-path" });
  });

  test("step persists a completed step through the real ledger and a reload does not run it again", async () => {
    const { primitives, fs, stored } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    let runs = 0;
    const work = async (): Promise<{ n: number }> => ({ n: ++runs });
    expect(await env.step("first", work)).toEqual({ n: 1 });
    expect(stored().steps).toEqual({ first: { n: 1 } });
    expect(await env.step("first", work)).toEqual({ n: 1 });
    expect(runs).toBe(1);
    const reloaded = env.loadLedger();
    expect(reloaded).not.toBe(env.ledger);
    expect(reloaded.steps).toEqual({ first: { n: 1 } });
  });

  test("record persists the resource once, and save persists a direct change of the ledger", () => {
    const { primitives, fs, stored } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    env.record("heads", "abc");
    env.record("heads", "abc");
    env.record("prs", 7);
    expect(stored().created.heads).toEqual(["abc"]);
    expect(stored().created.prs).toEqual([7]);
    env.ledger.created.auto_merge_intent = true;
    expect(stored().created.auto_merge_intent).toBe(false);
    env.save();
    expect(stored().created.auto_merge_intent).toBe(true);
  });

  test("setId writes the id into the persisted ledger", () => {
    const { primitives, fs, stored } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    env.setId("RULESET_ID", 7);
    expect((stored().intents.ids as Record<string, unknown>).RULESET_ID).toBe(7);
  });

  test("git runs its tag and argv unchanged with the exact auth header env and the step's env, and the token is never in the arguments", async () => {
    const { calls, primitives, fs } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    const result = await env.git({ tag: "t", argv: ["git", "push"], env: { A: "1" } });
    expect(result).toBe("run-result" as never);
    expect(calls.filter((call) => call.name === "ghToken").length).toBe(1);
    const run = calls.at(-1)!;
    expect(run.name).toBe("run");
    expect(run.args).toEqual([
      "t",
      ["git", "push"],
      { env: { GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "http.https://github.com/.extraheader", GIT_CONFIG_VALUE_0: header("example-token"), A: "1" } },
    ]);
    const argv = JSON.stringify(run.args[1]);
    expect(argv).not.toContain("example-token");
    expect(argv).not.toContain(Buffer.from("x-access-token:example-token").toString("base64"));
  });

  test("an env entry of the step overrides an auth header variable of the same name, because it is spread after it", async () => {
    const { calls, primitives, fs } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    await env.git({ tag: "t", argv: ["git", "fetch"], env: { GIT_CONFIG_COUNT: "0" } });
    expect((calls.at(-1)!.args[2] as { env: Record<string, string> }).env.GIT_CONFIG_COUNT).toBe("0");
  });

  test("the clock reads the system time, and mkdirSync forwards its path and options unchanged", () => {
    const { calls, primitives, fs } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    const before = Date.now();
    expect(env.clock.now()).toBeGreaterThanOrEqual(before);
    env.fs.mkdirSync("/p", { recursive: true });
    expect(calls.at(-1)).toEqual({ name: "mkdirSync", args: ["/p", { recursive: true }] });
  });

  test("print writes its text unchanged to the console", () => {
    const { primitives, fs } = lowestIo();
    const env = buildRealEnv(primitives, fs);
    const lines: unknown[][] = [];
    const original = console.log;
    console.log = (...args: unknown[]): void => void lines.push(args);
    try {
      env.print("hello");
    } finally {
      console.log = original;
    }
    expect(lines).toEqual([["hello"]]);
  });
});
