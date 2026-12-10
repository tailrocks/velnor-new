import { endpointIs, tagIs } from "./fake-env.ts";
import type { Call, Reply } from "./fake-env.ts";
import { NEG_BRANCH } from "./lib.ts";
import type { Json, Obj } from "./lib.ts";

export const LOCAL = "1".repeat(40);
export const OTHER = "2".repeat(40);
export const TIP = "3".repeat(40);
export const MERGED = "4".repeat(40);
const suites: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };

export type NegativeScenario = { branchReadExit?: number; prBase?: string; prHead?: string; secondPrHead?: string; branchSha?: string; runConclusion?: string; failedRunKeepsRecord?: boolean; prAuthor?: string; tipNow?: string; prBaseSha?: string; mergedBy?: string; baseMovesAfterFinalRead?: boolean; mergeDetailsLag?: boolean; pushExit?: number; noCodeOwnerRequest?: boolean; ownerCommit?: string; recordHead?: string; branchAfterDispatch?: string; noBranch?: boolean; mergeState?: string; approvedReview?: boolean };
export type Routes = Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]>;

export function negativeRoutes(scenario: NegativeScenario = {}): Routes {
  let merged = false;
  let mergedVisibilityRead = false;
  let baseTip = TIP;
  let prReads = 0;
  let branchReads = 0;
  const branchReadBody = (): Json => {
    if (scenario.branchReadExit !== undefined) return { message: "Server Error" };
    if (scenario.noBranch === true) return [];
    const sha = branchReads > 1 ? (scenario.branchAfterDispatch ?? scenario.branchSha ?? LOCAL) : (scenario.branchSha ?? LOCAL);
    return [{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha } }];
  };
  const prHead = scenario.prHead ?? LOCAL;
  const check = (name: string, app: number, id: number): Obj => ({ id, name, app: { id: app }, status: "completed", conclusion: "success", completed_at: "2026-12-06T00:00:00Z", check_suite: { id: suites[name] ?? 0 } });
  const workflow = (name: string, id: number, suite: number): Obj => ({ id, name, event: "pull_request", head_sha: prHead, status: "completed", conclusion: "success", check_suite_id: suite });
  return [
    [tagIs(/^neg\.commit-sha$/), () => ({ stdout: `${scenario.ownerCommit ?? LOCAL}\n` })],
    [tagIs(/^neg\.push$/), () => ({ exit_code: scenario.pushExit, stdout: "" })],
    [(call) => call.kind === "git", { stdout: "" }],
    [(call) => call.kind === "run" && call.argv.includes("merge"), () => ((baseTip = scenario.baseMovesAfterFinalRead === true ? OTHER : baseTip), (merged = true), { stdout: "" })],
    [tagIs(/^dispatch\.owned-neg$/), { stdout: `HTTP/2.0 200 OK\r\n\r\n${JSON.stringify({ workflow_run_id: 200, run_url: "u", html_url: "h" })}` }],
    [endpointIs(/actions\/runs\/200$/), () => ({ stdout: { status: "completed", conclusion: scenario.runConclusion ?? "success", event: "workflow_dispatch", head_sha: "m".repeat(40), created_at: "2026-12-06T00:00:00Z", updated_at: "2026-12-06T00:00:00Z" } })],
    [endpointIs(/actions\/runs\/200\/jobs/), { stdout: [[]] }],
    [(call) => call.kind === "run" && call.tag === "dispatch.owned-neg.log", () => ({ stdout: scenario.failedRunKeepsRecord === true || scenario.runConclusion === undefined || scenario.runConclusion === "success" ? `probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD ${JSON.stringify({ pullRequestNumber: 9, previousHead: "", resultingHead: scenario.recordHead ?? LOCAL, attemptedSha: scenario.recordHead ?? LOCAL, path: "none" })}\n` : "" })],
    [endpointIs(/matching-refs\/heads\/tap-experiment$/), (call) => ({ stdout: [{ ref: "refs/heads/tap-experiment", object: { sha: call.tag === "neg.tip-now" ? (scenario.tipNow ?? TIP) : call.tag === "neg.tip-after-merge" && merged ? MERGED : baseTip } }] })],
    [endpointIs(/matching-refs\/heads\/velnor\/formula\/negative-control$/), () => ((branchReads += 1), { exit_code: scenario.branchReadExit, stdout: branchReadBody() })],
    [endpointIs(/pulls\/9\/reviews/), () => ({ stdout: [scenario.approvedReview === true ? [{ state: "APPROVED" }] : []] })],
    [(call) => call.kind === "api" && /pulls\/9$/.test(call.endpoint), (call) => {
      prReads += call.tag === "neg.pr" ? 1 : 0;
      const visible = merged && !(scenario.mergeDetailsLag === true && call.tag === "neg.merge-result.pr" && !mergedVisibilityRead);
      if (call.tag === "poll.neg:merged-visible" && visible) mergedVisibilityRead = true;
      return { stdout: { merged: visible, merged_by: visible ? { login: scenario.mergedBy ?? "donbeave" } : null, merge_commit_sha: visible ? MERGED : null, user: { login: scenario.prAuthor ?? "tailrocks-lab-tap-bot[bot]" }, base: { ref: call.tag === "neg.pr" && prReads > 1 ? (scenario.prBase ?? "tap-experiment") : "tap-experiment", sha: scenario.prBaseSha ?? TIP }, head: { sha: call.tag === "neg.pr" && prReads > 1 ? (scenario.secondPrHead ?? prHead) : prHead } } };
    }],
    [endpointIs(new RegExp(`commits/${MERGED}$`)), () => ({ stdout: { sha: MERGED, parents: [{ sha: scenario.baseMovesAfterFinalRead === true ? OTHER : TIP }] } })],
    [(call) => call.kind === "graphql" && call.endpoint === "9", () => ({ stdout: { data: { repository: { pullRequest: { mergeStateStatus: scenario.mergeState ?? "BLOCKED", state: "OPEN", headRefOid: scenario.secondPrHead ?? prHead, reviewRequests: { nodes: scenario.noCodeOwnerRequest === true ? [] : [{ asCodeOwner: true, requestedReviewer: { __typename: "User", login: "donbeave" } }] } } } } } })],
    [endpointIs(new RegExp(`commits/${prHead}/check-runs`)), { stdout: [{ check_runs: [check("Formula checks", 15368, 1), check("Other required", 15368, 2), check("DCO", 974774, 3)] }] }],
    [endpointIs(new RegExp(`actions/runs\\?event=pull_request&head_sha=${prHead}`)), { stdout: [{ workflow_runs: [workflow("Tap experiment check", 7, 101), workflow("Tap experiment other", 8, 102)] }] }],
    [endpointIs(/actions\/runs\/7\/jobs/), { stdout: [{ jobs: [{ run_id: 7, name: "Formula checks", conclusion: "success", steps: [{ name: "Negative control verifier ran", conclusion: "success" }] }] }] }],
    [endpointIs(/actions\/runs\/8\/jobs/), { stdout: [{ jobs: [{ run_id: 8, name: "Other required", conclusion: "success", steps: [] }] }] }],
    [endpointIs(new RegExp(`commits/${prHead}$`)), { stdout: { sha: prHead, parents: [{ sha: TIP }] } }],
  ];
}
