import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { J, evalBranchRules, evalFresh, evalRerunA, evalRerunB, evalRerunC, expectedReadback, failedNames, normPolicy, parseDispatch, parseRecord, readList, requiredGreen } from "./evaluate.ts";
import { RULESET_PAYLOAD, obj } from "./lib.ts";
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

describe("an unreadable read is never evidence of absence", () => {
  const fresh = commands("fresh.json");
  const unreadable = (tag: string, stdout: string, exit: number): CommandRecord[] => fresh.map((cmd) => (cmd.tag === tag ? { ...cmd, exit_code: exit, stdout } : cmd));

  test("a failed reviews read fails both no-review predicates of the fresh proposal", () => {
    const failed = failedNames(evalFresh(unreadable("fresh.reviews", '{"message":"Forbidden","status":"403"}', 1)));
    expect(failed).toContain("both_workflow_runs_success_no_approval");
    expect(failed).toContain("no_human_review");
  });

  test("an error object read with exit 0, a non-list body and an empty body fail them too", () => {
    for (const body of ['{"message":"Not Found"}', "not json", "", "7"]) {
      const failed = failedNames(evalFresh(unreadable("fresh.reviews", body, 0)));
      expect(failed).toContain("both_workflow_runs_success_no_approval");
      expect(failed).toContain("no_human_review");
    }
  });

  test("a missing reviews read fails them as well, and names the list", () => {
    const predicates = evalFresh(fresh.filter((cmd) => cmd.tag !== "fresh.reviews"));
    expect(failedNames(predicates)).toEqual(["both_workflow_runs_success_no_approval", "no_human_review", "lists_readable"]);
    expect(predicates.lists_readable!.inputs).toEqual(["fresh.reviews was not read"]);
  });

  for (const [name, tag, exit, body, reason] of [
    ["a failed read", "fresh.check-runs", 1, '{"message":"Server Error"}', "fresh.check-runs exited 1"],
    ["an object that is not a list of pages", "fresh.check-runs", 0, '{"message":"Not Found"}', "fresh.check-runs did not return a list of pages"],
    ["a page without check_runs", "fresh.check-runs", 0, '[{"total_count":0}]', "fresh.check-runs returned a page without check_runs"],
    ["a page without workflow_runs", "fresh.runs", 0, '[{"total_count":0}]', "fresh.runs returned a page without workflow_runs"],
  ] as const) {
    test(`${name} of ${tag} fails the fresh proposal with the list named and is never read as empty`, () => {
      const predicates = evalFresh(unreadable(tag, body, exit));
      expect(failedNames(predicates)).toContain("lists_readable");
      expect(predicates.lists_readable!.inputs).toEqual([reason]);
    });
  }

  test("a readable list leaves lists_readable true", () => {
    expect(evalFresh(fresh).lists_readable).toMatchObject({ value: true, inputs: [] });
  });

  test("an unreadable check-runs list fails observation a of the re-proposal with the list named", () => {
    const rerun = commands("rerun.json").map((cmd) => (cmd.tag === "rerun-a.check-runs" ? { ...cmd, exit_code: 1, stdout: "{}" } : cmd));
    const predicates = evalRerunA(rerun);
    expect(failedNames(predicates)).toContain("lists_readable");
    expect(predicates.lists_readable!.inputs).toEqual(["rerun-a.check-runs exited 1"]);
  });

  test("an unreadable workflow-runs list fails observation c of the re-proposal with the list named", () => {
    const rerun = commands("rerun.json").map((cmd) => (cmd.tag === "rerun-c.runs" ? { ...cmd, exit_code: 0, stdout: '[{"total_count":0}]' } : cmd));
    const predicates = evalRerunC(rerun);
    expect(failedNames(predicates)).toContain("lists_readable");
    expect(failedNames(predicates)).toContain("c_both_workflows_new_head");
    expect(predicates.lists_readable!.inputs).toEqual(["rerun-c.runs returned a page without workflow_runs"]);
  });

  test("an unreadable proposal ref list fails observation b of the re-proposal with the list named", () => {
    const rerun = commands("rerun.json").map((cmd) => (cmd.tag === "rerun-b.ref-before" ? { ...cmd, exit_code: 1, stdout: "{}" } : cmd));
    const predicates = evalRerunB(rerun);
    expect(failedNames(predicates)).toContain("lists_readable");
    expect(failedNames(predicates)).toContain("b_same_head");
    expect(predicates.lists_readable!.inputs).toEqual(["rerun-b.ref-before exited 1"]);
  });

  test("a readable empty reviews list still passes", () => {
    expect(failedNames(evalFresh(unreadable("fresh.reviews", "[[]]", 0)))).toEqual([]);
  });

  test("J returns null for a command that failed, whatever its stdout holds", () => {
    expect(J(unreadable("fresh.reviews", '[[{"state":"APPROVED"}]]', 1), "fresh.reviews")).toBeNull();
    expect(J(unreadable("fresh.reviews", "[[]]", 0), "fresh.reviews")).toEqual([[]]);
  });

  test("readList distinguishes an empty list from an unreadable one", () => {
    expect(readList(unreadable("fresh.reviews", "[[]]", 0), "fresh.reviews")).toEqual({ ok: true, value: [] });
    expect(readList(unreadable("fresh.reviews", "[[],[{\"id\":1}]]", 0), "fresh.reviews")).toEqual({ ok: true, value: [{ id: 1 }] });
    expect(readList(unreadable("fresh.reviews", '{"message":"x"}', 1), "fresh.reviews").ok).toBe(false);
    expect(readList(unreadable("fresh.reviews", "[1]", 0), "fresh.reviews").ok).toBe(false);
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

});

const trial4 = new URL("../../trial-4/raw/", import.meta.url);

function readback(base: URL): Json {
  return (JSON.parse(readFileSync(new URL("ruleset.json", base), "utf8")) as { observed: { readback: Json } }).observed.readback;
}

function protectMain(): Json {
  const file = JSON.parse(readFileSync(new URL("lab-before.json", trial4), "utf8")) as { observed: { commands: CommandRecord[] } };
  return JSON.parse(file.observed.commands.find((cmd) => cmd.tag === "before.ruleset.27119695")!.stdout) as Json;
}

describe("ruleset normalization", () => {
  test("the trial-3 and trial-4 readbacks equal the payload completed with the server defaults", () => {
    expect(normPolicy(readback(trial3))).toEqual(normPolicy(expectedReadback(RULESET_PAYLOAD)));
    expect(normPolicy(readback(trial4))).toEqual(normPolicy(expectedReadback(RULESET_PAYLOAD)));
  });

  test("the uncompleted payload no longer equals a readback, so no parameter is dropped", () => {
    expect(normPolicy(readback(trial4))).not.toEqual(normPolicy(RULESET_PAYLOAD));
  });

  test("a changed rule parameter breaks the equality", () => {
    const changed = JSON.parse(JSON.stringify(readback(trial4)).replace('"require_code_owner_review":true', '"require_code_owner_review":false')) as Json;
    expect(normPolicy(changed)).not.toEqual(normPolicy(expectedReadback(RULESET_PAYLOAD)));
  });

  test("each of the three server defaults is compared", () => {
    for (const [from, to] of [
      ['"require_extra_approval_for_unattributed_changes":true', '"require_extra_approval_for_unattributed_changes":false'],
      ['"dismissal_restriction":{"enabled":false', '"dismissal_restriction":{"enabled":true'],
      ['"required_reviewers":[]', '"required_reviewers":[{"id":1}]'],
    ] as const) {
      const text = JSON.stringify(readback(trial4));
      expect(text).toContain(from);
      const changed = JSON.parse(text.replace(from, to)) as Json;
      expect(normPolicy(changed)).not.toEqual(normPolicy(expectedReadback(RULESET_PAYLOAD)));
    }
  });

  test("the full protect-main payload is kept, so a change in a former dropped parameter shows in a before and after comparison", () => {
    const before = protectMain();
    const rule = (value: Json): Obj => ((value as Obj).rules as Obj[]).find((entry) => entry.type === "pull_request")!;
    expect(Object.keys(obj(rule(normPolicy(before)).parameters)).sort()).toEqual(Object.keys(obj(rule(before).parameters)).sort());
    const after = JSON.parse(JSON.stringify(before).replace('"allowed_actors":[]', '"allowed_actors":[{"actor_id":5}]')) as Json;
    expect(normPolicy(after)).not.toEqual(normPolicy(before));
    const extra = JSON.parse(JSON.stringify(before).replace('"require_extra_approval_for_unattributed_changes":true', '"require_extra_approval_for_unattributed_changes":false')) as Json;
    expect(normPolicy(extra)).not.toEqual(normPolicy(before));
  });
});

describe("branch rules measurement", () => {
  const ids = (id: number): Obj[] => [
    { type: "deletion", ruleset_id: id },
    { type: "non_fast_forward", ruleset_id: id },
    { type: "required_linear_history", ruleset_id: id },
    { type: "pull_request", ruleset_id: id, parameters: { require_code_owner_review: true, required_approving_review_count: 0 } },
    { type: "required_status_checks", ruleset_id: id, parameters: {} },
  ];
  const unprotected = 'HTTP/2.0 404 Not Found\r\nContent-Type: application/json\r\n\r\n{"message":"Branch not protected","status":"404"}';
  const cmds = (rules: Obj[], protection = unprotected): CommandRecord[] => [
    { tag: "branch-rules.rules", at: "2026-12-06T00:00:00.000Z", finished_at: "2026-12-06T00:00:01.000Z", argv: [], exit_code: 0, stdout: JSON.stringify(rules), stderr: "" },
    { tag: "branch-rules.protection", at: "2026-12-06T00:00:01.000Z", finished_at: "2026-12-06T00:00:02.000Z", argv: [], exit_code: 1, stdout: protection, stderr: "gh: Branch not protected (HTTP 404)" },
  ];

  test("exactly the five ruleset rules and no classic protection pass", () => {
    expect(failedNames(evalBranchRules(cmds(ids(7)), 7))).toEqual([]);
  });

  test("an extra rule type fails", () => {
    expect(failedNames(evalBranchRules(cmds([...ids(7), { type: "creation", ruleset_id: 7 }]), 7))).toEqual(["rule_types_exact"]);
  });

  test("a rule from another ruleset fails", () => {
    expect(failedNames(evalBranchRules(cmds([...ids(7).slice(0, 4), { type: "required_status_checks", ruleset_id: 8 }]), 7))).toEqual(["rule_ids_match"]);
  });

  test("a code-owner rule that is off fails", () => {
    const rules = ids(7).map((rule) => (rule.type === "pull_request" ? { ...rule, parameters: { require_code_owner_review: false, required_approving_review_count: 0 } } : rule));
    expect(failedNames(evalBranchRules(cmds(rules), 7))).toEqual(["pull_request_parameters"]);
  });

  test("a rules list that cannot be read fails lists_readable and is never an empty rule set", () => {
    for (const [exit, stdout, reason] of [
      [1, '{"message":"Server Error"}', "branch-rules.rules exited 1"],
      [0, '{"message":"Not Found"}', "branch-rules.rules did not return a list"],
    ] as const) {
      const broken = cmds(ids(7)).map((cmd) => (cmd.tag === "branch-rules.rules" ? { ...cmd, exit_code: exit, stdout } : cmd));
      const predicates = evalBranchRules(broken, 7);
      expect(failedNames(predicates)).toContain("lists_readable");
      expect(predicates.lists_readable!.inputs).toEqual([reason]);
    }
    expect(evalBranchRules(cmds(ids(7)), 7).lists_readable).toMatchObject({ value: true, inputs: [] });
  });

  test("a classic protection that exists fails", () => {
    expect(failedNames(evalBranchRules(cmds(ids(7), 'HTTP/2.0 200 OK\r\n\r\n{"url":"x"}'), 7))).toEqual(["no_classic_protection"]);
  });
});

describe("required checks green on a head", () => {
  const head = "a".repeat(40);
  const check = (name: string, app: number, suite: number, completed: string, conclusion = "success", id = 1): Obj => ({ id, name, app: { id: app }, status: "completed", conclusion, completed_at: completed, check_suite: { id: suite } });
  const workflow = (name: string, suite: number, id: number, conclusion = "success"): Obj => ({ id, name, head_sha: head, event: "pull_request", status: "completed", conclusion, check_suite_id: suite });
  const checks = [check("Formula checks", 15368, 11, "2026-12-06T00:00:10Z"), check("Other required", 15368, 22, "2026-12-06T00:00:30Z"), check("DCO", 974774, 33, "2026-12-06T00:00:05Z")];
  const runs = [workflow("Tap experiment check", 11, 1), workflow("Tap experiment other", 22, 2)];

  test("three successful checks matched to their latest workflow runs are green at the latest completion", () => {
    expect(requiredGreen(checks, runs, head)).toEqual({ success: true, at: Date.parse("2026-12-06T00:00:30Z") });
  });

  test("a newer failed run of a required workflow is not green though the check run succeeded", () => {
    expect(requiredGreen(checks, [...runs, workflow("Tap experiment other", 99, 3, "failure")], head).success).toBe(false);
  });

  test("a check run from an older check suite is not matched to the latest workflow run", () => {
    expect(requiredGreen([check("Formula checks", 15368, 55, "2026-12-06T00:00:10Z"), ...checks.slice(1)], runs, head).success).toBe(false);
  });

  test("a missing workflow run listing leaves the time known and the association unproven", () => {
    const green = requiredGreen(checks, [], head);
    expect(green.success).toBe(false);
    expect(green.at).toBe(Date.parse("2026-12-06T00:00:30Z"));
  });

  test("a failed DCO check is not green and has no time", () => {
    const green = requiredGreen([...checks.slice(0, 2), check("DCO", 974774, 33, "2026-12-06T00:00:05Z", "failure")], runs, head);
    expect(green.success).toBe(false);
    expect(Number.isNaN(green.at)).toBe(true);
  });
});
