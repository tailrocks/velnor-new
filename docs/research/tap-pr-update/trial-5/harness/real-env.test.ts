import { describe, expect, test } from "bun:test";
import type * as nodeFs from "node:fs";
import { buildRealEnv } from "./real-env.ts";
import type * as lib from "./lib.ts";
import type { Ledger } from "./lib.ts";

type Call = { name: string; args: unknown[] };

function recorder() {
  const calls: Call[] = [];
  const spy = (name: string, result: unknown = undefined) => (...args: unknown[]): unknown => {
    calls.push({ name, args });
    return result;
  };
  const ledger = { version: 1, intents: {}, steps: {}, created: { branches: [], prs: [], runs: [], heads: [], ruleset: null } } as unknown as Ledger;
  const primitives = {
    requireEnv: spy("requireEnv"),
    loadLedger: spy("loadLedger", ledger),
    saveLedger: spy("saveLedger"),
    api: spy("api", "api-result"),
    list: spy("list", "list-result"),
    graphql: spy("graphql", "graphql-result"),
    run: spy("run", "run-result"),
    ghToken: async (...args: unknown[]) => (calls.push({ name: "ghToken", args }), "example-token"),
    gitAuthEnv: spy("gitAuthEnv", { GIT_CONFIG_COUNT: "1" }),
    useLog: spy("useLog"),
    readLog: spy("readLog", []),
    appendRecord: spy("appendRecord"),
    step: spy("step", "step-result"),
    record: spy("record"),
    sleep: spy("sleep"),
    writeJson: spy("writeJson"),
    writeAtomic: spy("writeAtomic"),
    startHeartbeat: spy("startHeartbeat", () => undefined),
    STATE: "/state-path",
    RAW: "/raw-path",
  } as unknown as typeof lib;
  const fs = {
    existsSync: spy("existsSync", true),
    mkdirSync: spy("mkdirSync", "created"),
    rmSync: spy("rmSync"),
    writeFileSync: spy("writeFileSync"),
    readFileSync: spy("readFileSync", "text"),
  } as unknown as typeof nodeFs;
  return { calls, ledger, primitives, fs };
}

describe("the real Env reaches the lib and fs primitives with its arguments unchanged", () => {
  test("building it checks the environment once and loads the ledger once", () => {
    const { calls, primitives, fs } = recorder();
    buildRealEnv(primitives, fs);
    expect(calls.map((call) => call.name)).toEqual(["requireEnv", "loadLedger"]);
  });

  test("the members that bind a primitive are that primitive", () => {
    const { primitives, fs } = recorder();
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

  test("the ledger is the one that loadLedger returned, and save saves exactly it", () => {
    const { calls, ledger, primitives, fs } = recorder();
    const env = buildRealEnv(primitives, fs);
    expect(env.ledger).toBe(ledger);
    env.save();
    expect(calls.at(-1)).toEqual({ name: "saveLedger", args: [ledger] });
  });

  test("step and record forward the ledger first and then their arguments unchanged", async () => {
    const { calls, ledger, primitives, fs } = recorder();
    const env = buildRealEnv(primitives, fs);
    const work = async (): Promise<string> => "done";
    expect(env.step("name", work)).toBe("step-result" as never);
    expect(calls.at(-1)).toEqual({ name: "step", args: [ledger, "name", work] });
    env.record("heads", "abc");
    expect(calls.at(-1)).toEqual({ name: "record", args: [ledger, "heads", "abc"] });
  });

  test("git runs its tag and argv unchanged with the token header and the step's env, and the token is never in the arguments", async () => {
    const { calls, primitives, fs } = recorder();
    const env = buildRealEnv(primitives, fs);
    const result = await env.git({ tag: "t", argv: ["git", "push"], env: { A: "1" } });
    expect(result).toBe("run-result" as never);
    expect(calls.filter((call) => call.name === "ghToken").length).toBe(1);
    expect(calls.find((call) => call.name === "gitAuthEnv")!.args).toEqual(["example-token"]);
    const run = calls.at(-1)!;
    expect(run.name).toBe("run");
    expect(run.args).toEqual(["t", ["git", "push"], { env: { GIT_CONFIG_COUNT: "1", A: "1" } }]);
    expect(JSON.stringify(run.args[1])).not.toContain("example-token");
  });

  test("setId writes the id into the ledger and saves it", () => {
    const { calls, ledger, primitives, fs } = recorder();
    const env = buildRealEnv(primitives, fs);
    env.setId("RULESET_ID", 7);
    expect((ledger.intents.ids as Record<string, unknown>).RULESET_ID).toBe(7);
    expect(calls.at(-1)).toEqual({ name: "saveLedger", args: [ledger] });
  });

  test("the clock reads the system time, and mkdirSync forwards its path and options unchanged", () => {
    const { calls, primitives, fs } = recorder();
    const env = buildRealEnv(primitives, fs);
    const before = Date.now();
    expect(env.clock.now()).toBeGreaterThanOrEqual(before);
    env.fs.mkdirSync("/p", { recursive: true });
    expect(calls.at(-1)).toEqual({ name: "mkdirSync", args: ["/p", { recursive: true }] });
  });

  test("print writes its text unchanged to the console", () => {
    const { primitives, fs } = recorder();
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
