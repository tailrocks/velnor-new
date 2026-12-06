import { endpointIs, fakeEnv, route, tagIs } from "./fake-env.ts";
import type { Call, Reply } from "./fake-env.ts";
import type { Obj } from "./lib.ts";

export const RERUN_PR = 500;
export const RERUN_HEAD = "5".repeat(40);

export type RerunScenario = { rejectA?: boolean; rejectB?: boolean; rejectC?: boolean };

const request = { enabledAt: "2026-12-06T00:00:01Z", mergeMethod: "SQUASH", commitHeadline: "experiment rerun hold", commitBody: "Signed-off-by: x" };

export function rerunLab(scenario: RerunScenario = {}) {
  const rejected = (label: string): boolean => (label === "rerun-a" && scenario.rejectA === true) || (label === "rerun-b" && scenario.rejectB === true) || (label === "rerun-c" && scenario.rejectC === true);
  const labelOf = (call: Call): string => /(rerun-[abc])/.exec(call.tag)?.[1] ?? "";
  const records: Record<string, Obj> = {
    "rerun-a": { pullRequestNumber: RERUN_PR, previousHead: "", leaseSha: "", attemptedSha: RERUN_HEAD, resultingHead: RERUN_HEAD, path: "enabled", expectedHeadOid: RERUN_HEAD, mergeMethod: "SQUASH", commitHeadline: "experiment rerun hold", enabledBy: { __typename: "Bot", login: "tailrocks-lab-tap-bot" }, events: [] },
    "rerun-b": { pullRequestNumber: RERUN_PR, previousHead: RERUN_HEAD, leaseSha: RERUN_HEAD, attemptedSha: null, resultingHead: RERUN_HEAD, path: "none", events: [] },
  };
  const routes: Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]> = [
    [tagIs(/^dispatch\.rerun-[abc]$/), (call) => {
      const label = labelOf(call);
      if (rejected(label)) return { exit_code: 1, stdout: 'HTTP/2.0 422 Unprocessable Entity\r\n\r\n{"message":"Unprocessable"}' };
      return { stdout: `HTTP/2.0 200 OK\r\n\r\n${JSON.stringify({ workflow_run_id: 200 + "abc".indexOf(label.slice(-1)) + 1, run_url: "u", html_url: "h" })}` };
    }],
    [endpointIs(/actions\/runs\/20[123]$/), { stdout: { status: "completed", conclusion: "success", event: "workflow_dispatch", head_sha: "m".repeat(40), created_at: "2026-12-06T00:00:00Z", updated_at: "2026-12-06T00:00:30Z" } }],
    [endpointIs(/actions\/runs\/20[123]\/jobs/), { stdout: [[]] }],
    [(call) => call.kind === "run" && /dispatch\.rerun-[abc]\.log/.test(call.tag), (call) => ({ stdout: `probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD ${JSON.stringify(records[labelOf(call)] ?? {})}\n` })],
    [endpointIs(/matching-refs\/heads\/velnor\/formula\/rerun$/), { stdout: [{ ref: "refs/heads/velnor/formula/rerun", object: { sha: RERUN_HEAD } }] }],
    [endpointIs(new RegExp(`commits/${RERUN_HEAD}/check-runs`)), { stdout: [{ check_runs: [{ id: 1, name: "Other required", app: { id: 15368 }, status: "completed", conclusion: "failure", completed_at: "2026-12-06T00:10:00Z" }] }] }],
    [endpointIs(/actions\/runs\?event=pull_request/), { stdout: [{ workflow_runs: [] }] }],
    [(call) => call.kind === "api" && new RegExp(`pulls/${RERUN_PR}$`).test(call.endpoint), { stdout: { number: RERUN_PR, state: "open", merged: false, title: "experiment rerun hold", head: { sha: RERUN_HEAD } } }],
    [(call) => call.kind === "graphql" && call.endpoint === String(RERUN_PR), { stdout: { data: { repository: { pullRequest: { state: "OPEN", mergeStateStatus: "BLOCKED", headRefOid: RERUN_HEAD, title: "experiment rerun hold", autoMergeRequest: request } } } } }],
  ];
  return fakeEnv(route(...routes));
}
