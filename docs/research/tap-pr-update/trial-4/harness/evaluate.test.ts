import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { evalFresh, evalRerunA, evalRerunB, evalRerunC, failedNames, normPolicy, parseDispatch, parseRecord } from "./evaluate.ts";
import { RULESET_PAYLOAD } from "./lib.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

const trial3 = new URL("../../trial-3/raw/", import.meta.url);

function commands(name: string): CommandRecord[] {
  const file = JSON.parse(readFileSync(new URL(name, trial3), "utf8")) as { observed: { commands: CommandRecord[] } };
  return file.observed.commands;
}

function mutate(cmds: CommandRecord[], tag: string, change: (value: Json) => Json): CommandRecord[] {
  return cmds.map((cmd) => (cmd.tag === tag ? { ...cmd, stdout: JSON.stringify(change(JSON.parse(cmd.stdout) as Json)) } : cmd));
}

describe("evaluators over the trial-3 receipts", () => {
  test("the fresh proposal passes every predicate", () => {
    expect(failedNames(evalFresh(commands("fresh.json")))).toEqual([]);
  });

  test("re-proposal observations a and b pass", () => {
    const cmds = commands("rerun.json");
    expect(failedNames(evalRerunA(cmds))).toEqual([]);
    expect(failedNames(evalRerunB(cmds))).toEqual([]);
  });

  test("observation c fails exactly where trial 3 failed", () => {
    expect(failedNames(evalRerunC(commands("rerun.json"))).sort()).toEqual(["c_merged", "c_record_headline", "c_squash_subject", "c_title"]);
  });
});

describe("evaluators reject a broken receipt", () => {
  const fresh = commands("fresh.json");

  test("a neutral DCO check is not success", () => {
    const broken = mutate(fresh, "fresh.check-runs", (value) =>
      (value as Obj[]).map((page) => ({ ...page, check_runs: (page.check_runs as Obj[]).map((run) => (run.name === "DCO" ? { ...run, conclusion: "neutral" } : run)) })) as Json,
    );
    expect(failedNames(evalFresh(broken))).toContain("required_checks_attached_success");
  });

  test("a merge later than ten minutes after the last check fails the window", () => {
    const broken = mutate(fresh, "fresh.pr", (value) => ({ ...(value as Obj), merged_at: "2099-01-01T00:00:00Z" }));
    expect(failedNames(evalFresh(broken))).toEqual(["merged_within_window"]);
  });

  test("another login on the timeline actor fails the identity check", () => {
    const broken = mutate(fresh, "fresh.graphql", (value) => JSON.parse(JSON.stringify(value).replaceAll("tailrocks-lab-tap-bot", "someone-else")) as Json);
    expect(failedNames(evalFresh(broken))).toContain("timeline_actor_identity");
  });

  test("a squash commit with two parents fails the shape check", () => {
    const broken = mutate(fresh, "fresh.squash-commit", (value) => ({ ...(value as Obj), parents: [{ sha: "a" }, { sha: "b" }] }));
    expect(failedNames(evalFresh(broken))).toEqual(["squash_commit_shape"]);
  });

  test("a changed auto-merge request fails the unchanged-request predicate", () => {
    const broken = mutate(commands("rerun.json"), "rerun-b.after.graphql", (value) => {
      const copy = JSON.parse(JSON.stringify(value)) as { data: { repository: { pullRequest: { autoMergeRequest: Obj } } } };
      copy.data.repository.pullRequest.autoMergeRequest.commitHeadline = "other";
      return copy as unknown as Json;
    });
    expect(failedNames(evalRerunB(broken))).toContain("b_same_request");
  });
});

describe("parsers and normalization", () => {
  test("the dispatch response is split into status and body", () => {
    const parsed = parseDispatch('HTTP/2.0 200 OK\r\nContent-Type: application/json\r\n\r\n{"workflow_run_id":7,"run_url":"u","html_url":"h"}');
    expect(parsed.http_status).toBe(200);
    expect(parsed.body?.workflow_run_id).toBe(7);
    expect(parseDispatch('HTTP/2.0 422 Unprocessable Entity\r\n\r\n{"message":"x"}').http_status).toBe(422);
  });

  test("the last RECORD line of a job log is parsed", () => {
    const log = 'probe\tRun\t2026-12-05T03:47:00.0000000Z RECORD {"path":"none"}\nprobe\tRun\t2026-12-05T03:47:01.0000000Z RECORD {"path":"enabled"}\n';
    expect(parseRecord(log)?.path).toBe("enabled");
    expect(parseRecord("no record here")).toBeNull();
  });

  test("the trial-3 ruleset readback normalizes to the payload", () => {
    const file = JSON.parse(readFileSync(new URL("ruleset.json", trial3), "utf8")) as { observed: { readback: Json } };
    expect(normPolicy(file.observed.readback)).toEqual(normPolicy(RULESET_PAYLOAD));
  });

  test("a changed rule parameter breaks the normalized equality", () => {
    const file = JSON.parse(readFileSync(new URL("ruleset.json", trial3), "utf8")) as { observed: { readback: Json } };
    const changed = JSON.parse(JSON.stringify(file.observed.readback).replace('"require_code_owner_review":true', '"require_code_owner_review":false')) as Json;
    expect(normPolicy(changed)).not.toEqual(normPolicy(RULESET_PAYLOAD));
  });
});
