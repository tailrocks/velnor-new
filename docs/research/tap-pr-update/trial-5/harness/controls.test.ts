import { describe, expect, test } from "bun:test";
import { makeControls } from "./controls.ts";
import { makeDispatch } from "./dispatch.ts";
import { endpointIs, fakeEnv, route, tagIs } from "./fake-env.ts";
import type { Call, Reply } from "./fake-env.ts";
import type { Obj, WaitRecord } from "./lib.ts";

const LOCAL = "1".repeat(40);
const OTHER = "2".repeat(40);
const TIP = "3".repeat(40);
const BRANCH = "velnor/formula/negative-control";
const suites: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };

type Scenario = { prHead?: string; secondPrHead?: string; branchSha?: string; pushExit?: number; createdHead?: string };

function negativeLab(scenario: Scenario = {}) {
  let merged = false;
  let prReads = 0;
  const prHead = scenario.prHead ?? LOCAL;
  const check = (name: string, app: number, id: number): Obj => ({ id, name, app: { id: app }, status: "completed", conclusion: "success", completed_at: "2026-12-06T00:00:00Z", check_suite: { id: suites[name] ?? 0 } });
  const workflow = (name: string, id: number, suite: number): Obj => ({ id, name, event: "pull_request", head_sha: prHead, status: "completed", conclusion: "success", check_suite_id: suite });
  const routes: Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]> = [
    [(call) => call.kind === "run" && call.argv.includes("merge"), () => ((merged = true), { stdout: "" })],
    [tagIs(/^neg\.commit-sha$/), { stdout: `${LOCAL}\n` }],
    [tagIs(/^neg\.push$/), () => ({ exit_code: scenario.pushExit ?? 0, stdout: "" })],
    [(call) => call.kind === "git", { stdout: "" }],
    [endpointIs(/matching-refs\/heads\/tap-experiment$/), { stdout: [{ ref: "refs/heads/tap-experiment", object: { sha: TIP } }] }],
    [endpointIs(/matching-refs\/heads\/velnor\/formula\/negative-control$/), () => ({ stdout: [{ ref: `refs/heads/${BRANCH}`, object: { sha: scenario.branchSha ?? LOCAL } }] })],
    [endpointIs(/\/pulls$/), () => ({ stdout: { number: 9, head: { sha: scenario.createdHead ?? prHead } } })],
    [endpointIs(/pulls\/9\/reviews/), { stdout: [[]] }],
    [(call) => call.kind === "api" && /pulls\/9$/.test(call.endpoint), (call) => ((prReads += call.tag === "neg.pr" ? 1 : 0), { stdout: { merged, head: { sha: call.tag === "neg.pr" && prReads > 1 ? (scenario.secondPrHead ?? prHead) : prHead } } })],
    [(call) => call.kind === "graphql", () => ({ stdout: { data: { repository: { pullRequest: { mergeStateStatus: "BLOCKED", state: "OPEN", headRefOid: scenario.secondPrHead ?? prHead } } } } })],
    [endpointIs(/commits\/.*\/check-runs/), { stdout: [{ check_runs: [check("Formula checks", 15368, 1), check("Other required", 15368, 2), check("DCO", 974774, 3)] }] }],
    [endpointIs(/actions\/runs\?event=pull_request/), { stdout: [{ workflow_runs: [workflow("Tap experiment check", 7, 101), workflow("Tap experiment other", 8, 102)] }] }],
    [endpointIs(/actions\/runs\/7\/jobs/), { stdout: [{ jobs: [{ run_id: 7, name: "Formula checks", conclusion: "success", steps: [{ name: "Negative control verifier ran", conclusion: "success" }] }] }] }],
    [endpointIs(/actions\/runs\/8\/jobs/), { stdout: [{ jobs: [{ run_id: 8, name: "Other required", conclusion: "success", steps: [] }] }] }],
    [endpointIs(/commits\/[0-9a-f]{40}$/), { stdout: { sha: prHead, parents: [{ sha: TIP }] } }],
    [(call) => call.kind === "run", { stdout: "" }],
  ];
  return fakeEnv(route(...routes));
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

  test("the branch is not recorded for cleanup when the read after the push shows another commit", async () => {
    const { lab } = await runNegative({ branchSha: OTHER });
    expect(lab.env.ledger.created.branches).toEqual([]);
  });
});
