import { endpointIs, fakeEnv, route, tagIs } from "./fake-env.ts";
import type { Call, Reply } from "./fake-env.ts";
import { negativeRoutes, TIP } from "./negative-lab.ts";
import type { NegativeScenario } from "./negative-lab.ts";
import { H1, H3 } from "./owned-fixtures.ts";
import type { Json, Obj } from "./lib.ts";

export const PR = 434;
const SUITES: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };
const codeOwner = { asCodeOwner: true, requestedReviewer: { __typename: "User", login: "donbeave" } };

export type OwnedScenario = {
  secondRunConclusion?: string;
  reads?: (state: OwnedState) => Obj | null;
  approvalCommit?: string;
  neverApproved?: boolean;
  approveExit?: number;
  readPullMs?: number;
  branchReadsFail?: boolean;
  firstRunStuck?: boolean;
  negative?: NegativeScenario;
  runExpiresAfterSeconds?: number;
  logReadMs?: number;
};

export type OwnedState = { disabled: boolean; approved: boolean; head: string };

export function ownedLab(scenario: OwnedScenario = {}) {
  const state: OwnedState = { disabled: false, approved: false, head: H1 };
  const dispatched: string[] = [];
  const checksAt = new Map<string, number>();
  let now = (): number => 0;
  const iso = (ms: number): string => new Date(ms).toISOString();
  const records: Record<string, Obj> = {
    "owned-1": { pullRequestNumber: PR, path: "enabled", expectedHeadOid: H1, resultingHead: H1, attemptedSha: H1 },
    "owned-2": { pullRequestNumber: PR, path: "none", resultingHead: H1, attemptedSha: null },
    "owned-3": { pullRequestNumber: PR, resultingHead: H3 },
  };
  const labelOf = (call: Call): string => /(owned-[123])/.exec(call.tag)?.[1] ?? /actions\/runs\/10([123])/.exec(call.endpoint)?.[1]?.replace(/^/, "owned-") ?? "";
  const pull = (): Obj => {
    const base = { state: "OPEN", mergedAt: null };
    if (state.head === H3) return { ...base, headRefOid: H3, mergeStateStatus: "BLOCKED", autoMergeRequest: null, reviewRequests: { nodes: [codeOwner] } };
    if (state.approved) return { ...base, headRefOid: H1, mergeStateStatus: "CLEAN", autoMergeRequest: null, reviewRequests: { nodes: [] } };
    if (state.disabled) return { ...base, headRefOid: H1, mergeStateStatus: "BLOCKED", autoMergeRequest: null, reviewRequests: { nodes: [codeOwner] } };
    return { ...base, headRefOid: H1, mergeStateStatus: "BLOCKED", autoMergeRequest: { enabledAt: iso(now()), mergeMethod: "SQUASH" }, reviewRequests: { nodes: [codeOwner] } };
  };
  const check = (name: string, app: number, completed: number): Obj => ({ id: app + completed, name, app: { id: app }, status: "completed", conclusion: "success", completed_at: iso(completed), check_suite: { id: SUITES[name] ?? 0 } });
  const checkRuns = (head: string): Json => {
    if (!checksAt.has(head)) checksAt.set(head, now() - 3000);
    const at = checksAt.get(head)!;
    return [{ check_runs: [check("Formula checks", 15368, at), check("Other required", 15368, at), check("DCO", 974774, at)] }];
  };
  const workflowRuns = (head: string): Json => [
    { workflow_runs: [{ id: 11, name: "Tap experiment check", event: "pull_request", head_sha: head, status: "completed", conclusion: "success", check_suite_id: 101 }, { id: 12, name: "Tap experiment other", event: "pull_request", head_sha: head, status: "completed", conclusion: "success", check_suite_id: 102 }] },
  ];
  const headRe = new RegExp(`(${H1}|${H3})`);

  const owned: Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]> = [
    [tagIs(/^dispatch\.owned-[123]$/), (call) => {
      const label = labelOf(call);
      dispatched.push(label);
      if (label === "owned-2") state.disabled = true;
      if (label === "owned-3") state.head = H3;
      return { stdout: `HTTP/2.0 200 OK\r\n\r\n${JSON.stringify({ workflow_run_id: 100 + Number(label.slice(-1)), run_url: "u", html_url: "h" })}` };
    }],
    [endpointIs(/actions\/runs\/10[123]$/), (call) => {
      const n = Number(/10([123])$/.exec(call.endpoint)![1]);
      const conclusion = n === 2 ? (scenario.secondRunConclusion ?? "success") : "success";
      if (n === 1 && scenario.firstRunStuck === true) return { stdout: { status: "in_progress", conclusion: null, event: "workflow_dispatch", head_sha: "m".repeat(40), created_at: iso(now()), updated_at: iso(now()) } };
      return { stdout: { status: "completed", conclusion, event: "workflow_dispatch", head_sha: "m".repeat(40), created_at: iso(now()), updated_at: iso(now()) } };
    }],
    [endpointIs(/actions\/runs\/10[123]\/jobs/), { stdout: [[]] }],
    [(call) => call.kind === "run" && /dispatch\.owned-[123]\.log/.test(call.tag), (call) => ({ stdout: `probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD ${JSON.stringify(records[labelOf(call)] ?? {})}\n`, elapsed_ms: scenario.logReadMs ?? 200 })],
    [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => (scenario.branchReadsFail === true ? { exit_code: 1, stdout: { message: "Server Error" } } : { stdout: [{ ref: "refs/heads/velnor/formula/owned", object: { sha: state.head } }] })],
    [endpointIs(new RegExp(`commits/${H1}/check-runs|commits/${H3}/check-runs`)), (call) => ({ stdout: checkRuns(headRe.exec(call.endpoint)![1]!) })],
    [endpointIs(new RegExp(`actions/runs\\?event=pull_request&head_sha=(${H1}|${H3})`)), (call) => ({ stdout: workflowRuns(headRe.exec(call.endpoint)![1]!) })],
    [endpointIs(new RegExp(`commits/(${H1}|${H3})$`)), (call) => ({ stdout: { sha: headRe.exec(call.endpoint)![1]!, parents: [{ sha: TIP }] } })],
    [(call) => call.kind === "api" && new RegExp(`pulls/${PR}$`).test(call.endpoint), (call) => ({ stdout: { head: { sha: state.head } }, elapsed_ms: call.tag === "owned-2.pr" ? scenario.readPullMs : undefined })],
    [(call) => call.kind === "api" && /git\/ref\/heads\/tap-experiment$/.test(call.endpoint), { stdout: { ref: "refs/heads/tap-experiment", object: { sha: TIP } } }],
    [(call) => call.kind === "graphql" && call.endpoint === String(PR), () => ({ stdout: { data: { repository: { pullRequest: scenario.reads?.(state) ?? pull() } } } })],
    [(call) => call.kind === "list" && new RegExp(`pulls/${PR}/reviews`).test(call.endpoint), () => ({
      stdout: state.approved ? [[{ user: { login: "donbeave" }, state: state.head === H3 ? "DISMISSED" : "APPROVED", commit_id: H1 }]] : [[]],
    })],
    [(call) => call.kind === "run" && call.tag === "owned.approve", (): Reply => {
      if ((scenario.approveExit ?? 0) !== 0) return { exit_code: scenario.approveExit ?? 1, stdout: { message: "Forbidden" } };
      state.approved = scenario.neverApproved !== true;
      return { stdout: { user: { login: "donbeave" }, state: "APPROVED", commit_id: scenario.approvalCommit ?? H1 } };
    }],
  ];
  const lab = fakeEnv(route(...owned, ...negativeRoutes(scenario.negative), [(call) => call.kind === "run", { stdout: "" }]));
  now = lab.env.clock.now;
  return { ...lab, state, dispatched };
}
