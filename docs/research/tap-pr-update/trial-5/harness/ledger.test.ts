import { describe, expect, test } from "bun:test";
import { fakeEnv, route } from "./fake-env.ts";
import { loadLedger, step } from "./lib.ts";
import type { Ledger, LedgerStore } from "./lib.ts";

const stored = (lab: ReturnType<typeof fakeEnv>): Ledger => JSON.parse(String(lab.files.get("/state/ledger.json"))) as Ledger;

describe("the ledger is the real one over a fake file system", () => {
  test("a completed step is written to the stored ledger and is not run again after a reload", async () => {
    const lab = fakeEnv(route());
    let runs = 0;
    const work = async (): Promise<{ n: number }> => ({ n: ++runs });
    expect(await lab.env.step("first", work)).toEqual({ n: 1 });
    expect(stored(lab).steps.first).toEqual({ n: 1 });
    const reloaded = lab.env.loadLedger();
    expect(reloaded).not.toBe(lab.env.ledger);
    expect(reloaded.steps.first).toEqual({ n: 1 });
    const store: LedgerStore = { read: () => String(lab.files.get("/state/ledger.json")), write: () => undefined };
    expect(await step(loadLedger(store), "first", work)).toEqual({ n: 1 });
    expect(runs).toBe(1);
  });

  test("a recorded resource is persisted at once, so a crash right after cannot lose cleanup ownership", () => {
    const lab = fakeEnv(route());
    lab.env.record("branches", "velnor/formula/owned");
    lab.env.record("prs", 7);
    lab.env.record("branches", "velnor/formula/owned");
    expect(stored(lab).created.branches).toEqual(["velnor/formula/owned"]);
    expect(stored(lab).created.prs).toEqual([7]);
  });

  test("save writes a direct change of the live ledger and setId writes its id", () => {
    const lab = fakeEnv(route());
    lab.env.ledger.created.auto_merge_intent = true;
    expect(stored(lab).created.auto_merge_intent).toBe(false);
    lab.env.save();
    expect(stored(lab).created.auto_merge_intent).toBe(true);
    lab.env.setId("RULESET_ID", 9);
    expect((stored(lab).intents.ids as Record<string, number>).RULESET_ID).toBe(9);
  });

  test("a step that throws leaves no result in the stored ledger and runs again after a reload", async () => {
    const lab = fakeEnv(route());
    await expect(lab.env.step("boom", async () => Promise.reject(new Error("x")))).rejects.toThrow("x");
    expect(Object.keys(stored(lab).steps)).toEqual([]);
    expect(await lab.env.step("boom", async () => "ok")).toBe("ok");
    expect(stored(lab).steps.boom).toBe("ok");
  });
});
