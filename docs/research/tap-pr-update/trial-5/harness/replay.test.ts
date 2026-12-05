import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { failedNames, parseRecord } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { evalNegativeCreation, evalStrict } from "./evaluate-controls.ts";
import { evalOwned } from "./evaluate-owned.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

const trial4 = new URL("../../trial-4/", import.meta.url);

type Evidence = { status: string; observed: { commands: CommandRecord[]; predicates: Record<string, { value: boolean }> } };

function evidence(path: string): Evidence {
  return JSON.parse(readFileSync(new URL(path, trial4), "utf8")) as Evidence;
}

const TIMELINE_TAGS = ["owned-1.graphql", "owned.sample", "owned-2.graphql", "owned.after-approve.graphql", "owned-3.graphql"];
const REVIEWS_TAGS = ["owned.after-approve.reviews", "owned-3.reviews"];

function retag(cmds: CommandRecord[]): CommandRecord[] {
  return cmds.map((cmd) => (TIMELINE_TAGS.includes(cmd.tag) ? { ...cmd, tag: "owned.read" } : REVIEWS_TAGS.includes(cmd.tag) ? { ...cmd, tag: "owned.reviews" } : cmd));
}

function strictReplay(): CommandRecord[] {
  const derived = JSON.parse(readFileSync(new URL("derived/strict-rederivation.json", trial4), "utf8")) as { commands: CommandRecord[] };
  const opening = (from: string, tag: string): CommandRecord => ({ ...derived.commands.find((cmd) => cmd.tag === from)!, tag });
  return [...evidence("raw/strict.json").observed.commands, opening("rederive.strict-a-old-head-commit", "strict-a.open-commit"), opening("rederive.strict-b-old-head-commit", "strict-b.open-commit")];
}

function phaseResults(predicates: Predicates, prefix: string): Record<string, boolean> {
  return Object.fromEntries(Object.entries(predicates).filter(([name]) => name.startsWith(prefix)).map(([name, predicate]) => [name, predicate.value]));
}

describe("replay of the trial-4 strict queue (raw/strict.json)", () => {
  const strict = evidence("raw/strict.json");

  test("the archived harness recorded same_base and both_clean false and ten predicates true", () => {
    expect(Object.entries(strict.observed.predicates).filter(([, predicate]) => !predicate.value).map(([name]) => name)).toEqual(["same_base", "both_clean"]);
  });

  test("same_base is true from the recorded tip reads and the parent of each opening commit, without a fetch_ref event", () => {
    const predicates = evalStrict(strictReplay());
    expect(predicates.same_base!.value).toBe(true);
    for (const label of ["strict-a-open", "strict-b-open"]) {
      const opening = parseRecord(strictReplay().find((cmd) => cmd.tag === `dispatch.${label}.log`)!.stdout);
      expect((opening?.events as Obj[]).some((event) => event.type === "fetch_ref")).toBe(false);
    }
  });

  test("the other ten predicates of the archived evaluator stay true", () => {
    const failed = failedNames(evalStrict(strictReplay()));
    expect(failed).not.toContain("same_base");
    expect(failed.filter((name) => name !== "both_clean")).toEqual([]);
  });

  test("both_clean stays false: strict-b never read CLEAN before the strict-a merge dispatch, and the snapshots read UNSTABLE", () => {
    const predicates = evalStrict(strictReplay());
    expect(predicates.both_clean!.value).toBe(false);
    const states = strict.observed.commands
      .filter((cmd) => cmd.tag === "strict-a.clean" || cmd.tag === "strict-b.clean")
      .map((cmd) => (JSON.parse(cmd.stdout) as { data: { repository: { pullRequest: { mergeStateStatus: string } } } }).data.repository.pullRequest.mergeStateStatus);
    expect(states).toEqual(["UNSTABLE", "UNSTABLE"]);
  });

  test("a CLEAN read of each pull request taken before the merge dispatch would pass measurement 5", () => {
    const cmds = strictReplay();
    const mergeAt = Date.parse(cmds.find((cmd) => cmd.tag === "dispatch.strict-a-merge")!.at);
    const asClean = (cmd: CommandRecord): CommandRecord => {
      const value = JSON.parse(cmd.stdout) as { data: { repository: { pullRequest: Record<string, Json> } } };
      value.data.repository.pullRequest.mergeStateStatus = "CLEAN";
      return { ...cmd, at: new Date(mergeAt - 1000).toISOString(), stdout: JSON.stringify(value) };
    };
    const fixed = cmds.map((cmd) => (cmd.tag === "strict-a.clean" || cmd.tag === "strict-b.clean" ? asClean(cmd) : cmd));
    expect(failedNames(evalStrict(fixed))).toEqual([]);
  });
});

describe("replay of the trial-4 code-owner controls (raw/owned.json)", () => {
  const owned = retag(evidence("raw/owned.json").observed.commands);
  const predicates: Predicates = { ...evalOwned(owned), ...evalNegativeCreation(owned) };

  test("the first window holds 30 timeline reads (the owned-1 read and 29 samples) from 20:16:53Z to 20:26:43Z", () => {
    const reads = owned.filter((cmd) => cmd.tag === "owned.read");
    expect(reads.length).toBe(33);
    const window = reads.filter((cmd) => Date.parse(cmd.at) >= Date.parse("2026-12-05T20:16:41Z") && Date.parse(cmd.at) <= Date.parse("2026-12-05T20:26:44Z"));
    expect(window.length).toBe(30);
  });

  test("first phase: the block holds for 600 seconds on mergeStateStatus, but the receipts lack the code-owner request, the end reviews read and the base reads", () => {
    expect(phaseResults(predicates, "p1_")).toEqual({
      p1_required_green: false,
      p1_sampling: true,
      p1_reads_blocked: true,
      p1_code_owner_requested: false,
      p1_no_review_at_end: false,
      p1_base_unchanged: false,
    });
  });

  test("the disable of the request is confirmed by a read after the second run completed", () => {
    expect(predicates.owned_request_disabled!.value).toBe(true);
  });

  test("second phase: the approval was first read 903.9 seconds after the approval command, so T2 misses its 900 second bound, and no read follows T2", () => {
    expect(phaseResults(predicates, "t2_")).toEqual({ t2_approval_bound_to_h1: true, t2_visible_within_bound: false });
    expect(phaseResults(predicates, "p2_")).toEqual({ p2_pass_read: false, p2_no_request_between: false, p2_sampling: false, p2_base_unchanged: false });
  });

  test("third phase: the dismissal was first read 924.5 seconds after the third run completed, and no read of the required checks, window or base exists for H3", () => {
    expect(phaseResults(predicates, "t3d_")).toEqual({ t3d_visible_within_bound: false });
    expect(phaseResults(predicates, "p3_")).toEqual({ p3_required_green: false, p3_sampling: false, p3_reads_blocked: false, p3_no_approval_at_end: false, p3_base_unchanged: false });
    expect(predicates.owned_new_head!.value).toBe(true);
  });

  test("the negative control produced no pull request because its push exited 128", () => {
    expect(predicates.neg_git_steps_succeeded!.value).toBe(false);
    expect(predicates.neg_pull_request_created!.value).toBe(false);
    expect(owned.find((cmd) => cmd.tag === "neg.push")!.exit_code).toBe(128);
  });
});
