import { describe, expect, test } from "bun:test";
import { makeControls } from "./controls.ts";
import { makeDispatch } from "./dispatch.ts";
import { fakeEnv, route } from "./fake-env.ts";
import { LOCAL, OTHER, NEG_BRANCH as BRANCH, negativeRoutes } from "./negative-lab.ts";
import type { NegativeScenario as Scenario } from "./negative-lab.ts";
import type { WaitRecord } from "./lib.ts";

function negativeLab(scenario: Scenario = {}) {
  return fakeEnv(route(...negativeRoutes(scenario), [(call) => call.kind === "run", { stdout: "" }]));
}

async function runNegative(scenario: Scenario = {}) {
  const lab = negativeLab(scenario);
  const waits: WaitRecord[] = [];
  const controls = makeControls(lab.env, makeDispatch(lab.env));
  const result = await controls.negativeControl("owned", waits);
  const merges = lab.calls.filter((call) => call.kind === "run" && call.argv.includes("merge"));
  return { lab, result, merges };
}

describe("negative control admin merge", () => {
  test("merges with --match-head-commit set to the local commit when the pull request head is that commit", async () => {
    const { result, merges, lab } = await runNegative();
    expect(merges.length).toBe(1);
    const argv = merges[0]!.argv;
    expect(argv[argv.indexOf("--match-head-commit") + 1]).toBe(LOCAL);
    expect(argv).toContain("--admin");
    expect(result.complete).toBe(true);
    expect(Object.values(result.predicates).every((entry) => entry.value)).toBe(true);
    expect(lab.env.ledger.created.branches).toEqual([BRANCH]);
  });

  test("refuses to merge when the pull request head differs from the local commit", async () => {
    const { result, merges } = await runNegative({ prHead: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_head_is_local_commit!.value).toBe(false);
  });

  test("refuses to merge when the head changes between the creation and the read just before the merge", async () => {
    const { result, merges } = await runNegative({ secondPrHead: OTHER });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_head_is_local_commit!.value).toBe(false);
  });

  test("a pull request retargeted to main after its checks is never admin-merged", async () => {
    const { result, merges, lab } = await runNegative({ prBase: "main" });
    expect(merges).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_base_is_tap_experiment!.value).toBe(false);
    expect(lab.calls.filter((call) => call.kind === "run" && call.argv.includes("--admin"))).toEqual([]);
  });

  test("a pull request whose base is tap-experiment and whose head is the local commit is merged with both bound", async () => {
    const { result, merges } = await runNegative();
    expect(merges.length).toBe(1);
    expect(result.predicates.neg_base_is_tap_experiment!.value).toBe(true);
    expect(result.predicates.neg_head_is_local_commit!.value).toBe(true);
  });

  test("a failed git push creates no pull request, reads no check and never merges", async () => {
    const { result, merges, lab } = await runNegative({ pushExit: 128 });
    expect(merges).toEqual([]);
    expect(lab.calls.filter((call) => call.kind === "api" && call.method === "POST" && /\/pulls$/.test(call.endpoint))).toEqual([]);
    expect(lab.calls.filter((call) => /check-runs|actions\/runs/.test(call.endpoint))).toEqual([]);
    expect(lab.env.ledger.created.prs).toEqual([]);
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_git_steps_succeeded!.value).toBe(false);
    expect(result.predicates.neg_pull_request_created!.value).toBe(false);
  });

  test("a pull request head from the API that differs from the local commit is refused before any check is read, and no merge carries the API head", async () => {
    const { result, merges, lab } = await runNegative({ createdHead: OTHER });
    expect(merges).toEqual([]);
    expect(lab.calls.some((call) => call.argv.includes(OTHER))).toBe(false);
    expect(lab.calls.filter((call) => /check-runs|actions\/runs/.test(call.endpoint))).toEqual([]);
    expect(lab.env.ledger.created.prs).toEqual([9]);
    expect(result.complete).toBe(false);
    expect(result.predicates.neg_head_is_local_commit!.value).toBe(false);
  });

  test("when the head matches, the merge argv carries --match-head-commit with the local commit and nothing else", async () => {
    const { merges } = await runNegative();
    const argv = merges[0]!.argv;
    expect(argv.filter((arg) => arg === "--match-head-commit").length).toBe(1);
    expect(argv.slice(argv.indexOf("--match-head-commit"))).toEqual(["--match-head-commit", LOCAL]);
  });

  test("an unreadable read of the pushed branch records an unconfirmed entry with the local commit instead of dropping it", async () => {
    const { lab } = await runNegative({ branchReadExit: 1 });
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(lab.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: BRANCH, head: LOCAL }]);
  });

  test("the branch is not recorded for cleanup when the read after the push shows another commit", async () => {
    const { lab } = await runNegative({ branchSha: OTHER });
    expect(lab.env.ledger.created.branches).toEqual([]);
  });
});
