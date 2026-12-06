import { endpointIs, tagIs } from "./fake-env.ts";
import type { Call, Reply } from "./fake-env.ts";
import type { Obj } from "./lib.ts";

export const LOCAL = "1".repeat(40);
export const OTHER = "2".repeat(40);
export const TIP = "3".repeat(40);
export const NEG_BRANCH = "velnor/formula/negative-control";
const suites: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };

export type NegativeScenario = { branchReadExit?: number; prBase?: string; prHead?: string; secondPrHead?: string; branchSha?: string; pushExit?: number; createdHead?: string };
export type Routes = Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]>;

export function negativeRoutes(scenario: NegativeScenario = {}): Routes {
  let merged = false;
  let prReads = 0;
  const prHead = scenario.prHead ?? LOCAL;
  const check = (name: string, app: number, id: number): Obj => ({ id, name, app: { id: app }, status: "completed", conclusion: "success", completed_at: "2026-12-06T00:00:00Z", check_suite: { id: suites[name] ?? 0 } });
  const workflow = (name: string, id: number, suite: number): Obj => ({ id, name, event: "pull_request", head_sha: prHead, status: "completed", conclusion: "success", check_suite_id: suite });
  return [
    [(call) => call.kind === "run" && call.argv.includes("merge"), () => ((merged = true), { stdout: "" })],
    [tagIs(/^neg\.commit-sha$/), { stdout: `${LOCAL}\n` }],
    [tagIs(/^neg\.push$/), () => ({ exit_code: scenario.pushExit ?? 0, stdout: "" })],
    [(call) => call.kind === "git", { stdout: "" }],
    [endpointIs(/matching-refs\/heads\/tap-experiment$/), { stdout: [{ ref: "refs/heads/tap-experiment", object: { sha: TIP } }] }],
    [endpointIs(/matching-refs\/heads\/velnor\/formula\/negative-control$/), () => ({ exit_code: scenario.branchReadExit, stdout: scenario.branchReadExit === undefined ? [{ ref: `refs/heads/${NEG_BRANCH}`, object: { sha: scenario.branchSha ?? LOCAL } }] : { message: "Server Error" } })],
    [endpointIs(/\/pulls$/), () => ({ stdout: { number: 9, head: { sha: scenario.createdHead ?? prHead } } })],
    [endpointIs(/pulls\/9\/reviews/), { stdout: [[]] }],
    [(call) => call.kind === "api" && /pulls\/9$/.test(call.endpoint), (call) => ((prReads += call.tag === "neg.pr" ? 1 : 0), { stdout: { merged, base: { ref: call.tag === "neg.pr" && prReads > 1 ? (scenario.prBase ?? "tap-experiment") : "tap-experiment" }, head: { sha: call.tag === "neg.pr" && prReads > 1 ? (scenario.secondPrHead ?? prHead) : prHead } } })],
    [(call) => call.kind === "graphql" && call.endpoint === "9", () => ({ stdout: { data: { repository: { pullRequest: { mergeStateStatus: "BLOCKED", state: "OPEN", headRefOid: scenario.secondPrHead ?? prHead } } } } })],
    [endpointIs(new RegExp(`commits/${prHead}/check-runs`)), { stdout: [{ check_runs: [check("Formula checks", 15368, 1), check("Other required", 15368, 2), check("DCO", 974774, 3)] }] }],
    [endpointIs(new RegExp(`actions/runs\\?event=pull_request&head_sha=${prHead}`)), { stdout: [{ workflow_runs: [workflow("Tap experiment check", 7, 101), workflow("Tap experiment other", 8, 102)] }] }],
    [endpointIs(/actions\/runs\/7\/jobs/), { stdout: [{ jobs: [{ run_id: 7, name: "Formula checks", conclusion: "success", steps: [{ name: "Negative control verifier ran", conclusion: "success" }] }] }] }],
    [endpointIs(/actions\/runs\/8\/jobs/), { stdout: [{ jobs: [{ run_id: 8, name: "Other required", conclusion: "success", steps: [] }] }] }],
    [endpointIs(new RegExp(`commits/${prHead}$`)), { stdout: { sha: prHead, parents: [{ sha: TIP }] } }],
  ];
}
