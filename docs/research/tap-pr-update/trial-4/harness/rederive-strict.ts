import { join } from "node:path";
import { readFileSync } from "node:fs";
import { J, latest, parseRecord, requiredCompleted } from "./evaluate.ts";
import { REPO, api, arr, flattenKey, isSha, now, obj, parse, readLog, requireEnv, str, useLog, writeJson } from "./lib.ts";
import type { CommandRecord, Json, Obj } from "./lib.ts";

requireEnv();
useLog("rederive-strict");
const raw = JSON.parse(readFileSync(join(process.env.T4_RAW ?? "", "strict.json"), "utf8")) as { observed: { commands: CommandRecord[] } };
const cmds = raw.observed.commands;
const out = process.env.T4_DERIVED ?? "";

function refSha(tag: string): string {
  const found = arr(J(cmds, tag)).map(obj).filter((entry) => entry.ref === "refs/heads/tap-experiment");
  return found.length === 1 ? str(obj(found[0]!.object).sha) : "";
}

function recordOf(label: string): Obj {
  const log = latest(cmds, `dispatch.${label}.log`);
  return log === undefined ? {} : (parseRecord(log.stdout) ?? {});
}

const tipA = refSha("strict.tip-a");
const tipB = refSha("strict.tip-b");
const openA = recordOf("strict-a-open");
const mergeA = recordOf("strict-a-merge");
const mergeB = recordOf("strict-b-merge");
const oldBHead = str(obj(obj(J(cmds, "strict-b.clean-rest")).head).sha);
const oldAHead = str(openA.resultingHead);
const aPr = obj(J(cmds, "strict-a.pr"));
const aMergedAt = Date.parse(str(aPr.merged_at));

const readAt = now();
const oldBCommit = obj(parse(await api("rederive.strict-b-old-head-commit", `repos/${REPO}/commits/${oldBHead}`)));
const oldACommit = obj(parse(await api("rederive.strict-a-old-head-commit", `repos/${REPO}/commits/${oldAHead}`)));
const oldBChecks = flattenKey(parse(await api("rederive.strict-b-old-head-check-runs", `repos/${REPO}/commits/${oldBHead}/check-runs?per_page=100`, ["--paginate", "--slurp"])), "check_runs");
const oldAChecks = flattenKey(parse(await api("rederive.strict-a-old-head-check-runs", `repos/${REPO}/commits/${oldAHead}/check-runs?per_page=100`, ["--paginate", "--slurp"])), "check_runs");
const completions = (checks: Obj[]): Json => checks.map((check) => ({ name: check.name as Json, status: check.status as Json, conclusion: check.conclusion as Json, completed_at: check.completed_at as Json }));
const allSettledBefore = (checks: Obj[]): boolean => checks.length > 0 && checks.every((check) => check.status === "completed" && (check.conclusion === "success" || check.conclusion === "skipped") && Date.parse(str(check.completed_at)) < aMergedAt);
const guardStates = arr(mergeA.events)
  .map(obj)
  .filter((event) => event.type === "guard_pr_read")
  .map((event) => str(obj(obj(obj(obj(event.read).data).repository).pullRequest).mergeStateStatus));
const snapshots = cmds.filter((cmd) => cmd.tag === "strict-a.clean" || cmd.tag === "strict-b.clean");

writeJson(join(out, "strict-rederivation.json"), {
  purpose: "Separate re-derivation of the two raw/strict.json predicates the harness recorded false. raw/strict.json is unchanged.",
  derived_at: readAt,
  same_base: {
    harness_value: false,
    harness_defect: "the harness required fetch_ref events in the opening RECORDs; the workflow emits fetch_ref only when the proposal branch already exists, so a fresh proposal never has one",
    rule: "the tap-experiment tip read before the strict-a dispatch equals the tip read before the strict-b dispatch, and the opening commit of each proposal has that tip as its only parent",
    tip_before_strict_a: tipA,
    tip_before_strict_b: tipB,
    strict_a_old_head: oldAHead,
    strict_a_old_head_parents: arr(oldACommit.parents).map((parent) => str(obj(parent).sha)),
    strict_b_old_head: oldBHead,
    strict_b_old_head_parents: arr(oldBCommit.parents).map((parent) => str(obj(parent).sha)),
    sources: ["raw/strict.json strict.tip-a", "raw/strict.json strict.tip-b", "live read rederive.strict-a-old-head-commit", "live read rederive.strict-b-old-head-commit"],
    value: isSha(tipA) && tipA === tipB && arr(oldACommit.parents).length === 1 && str(obj(arr(oldACommit.parents)[0]).sha) === tipA && arr(oldBCommit.parents).length === 1 && str(obj(arr(oldBCommit.parents)[0]).sha) === tipA,
  },
  both_clean: {
    harness_value: false,
    harness_defect: "the harness ended its wait 660 seconds after the required checks completed and snapshotted mergeStateStatus while the lab's non-required CI checks were still running, which GitHub reports as UNSTABLE",
    harness_snapshots_after_wait_ended: snapshots.map((cmd) => ({ tag: cmd.tag, at: cmd.at, mergeStateStatus: str(obj(obj(obj(obj(J([cmd], cmd.tag)).data).repository).pullRequest).mergeStateStatus) })),
    nonrequired_check_completions_on_strict_a_old_head: completions(oldAChecks),
    strict_a: {
      direct_observation: true,
      note: "the strict-a-merge run read the pull request four times before its direct merge; mergeStateStatus of each read is listed",
      guard_read_states: guardStates,
      all_checks_on_old_head: completions(oldAChecks),
    },
    strict_b: {
      direct_observation: false,
      note: "no read of strict-b's mergeStateStatus was made between its last UNSTABLE poll and the strict-a merge. It is derived: every check run on strict-b's old head was completed and successful before strict-a merged, and strict-b was based on the unmoved tip until then. This is not a direct observation of CLEAN.",
      strict_a_merged_at: str(aPr.merged_at),
      required_checks_on_old_head: requiredCompleted(oldBChecks).each,
      all_checks_on_old_head: completions(oldBChecks),
      all_settled_before_strict_a_merged: allSettledBefore(oldBChecks),
    },
    value_for_strict_a: guardStates.length > 0 && guardStates.every((state) => state === "CLEAN") && mergeA.path === "merged_directly",
    value_for_strict_b_derived: allSettledBefore(oldBChecks),
  },
  strict_b_lease: { lease_sha: str(mergeB.leaseSha), old_head: oldBHead, equal: str(mergeB.leaseSha) === oldBHead },
  commands: readLog("rederive-strict") as unknown as Json,
});
console.log("written");
