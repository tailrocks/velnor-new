import { obj } from "./trial-5/harness/lib.ts";
import type { Obj } from "./trial-5/harness/lib.ts";

const ACTIONS_APP = 15368;
const FORMULA = { path: ".github/workflows/tap-experiment-check.yml", check: "Formula checks" } as const;
const OTHER = { path: ".github/workflows/tap-experiment-other.yml", check: "Other required" } as const;

export type Measurement = {
  head: string;
  pullNumber: number;
  branch: string;
  runs: Obj[];
  checks: Obj[];
};
export type Selected = { run: Obj; check: Obj };
export type RequiredPair = { kind: "pair"; formula: Selected; other: Selected } | { kind: "absent"; reason: string };

function byId(left: Obj, right: Obj): number {
  return Number(left.id) - Number(right.id);
}

function select(measurement: Measurement, workflow: typeof FORMULA | typeof OTHER): Selected | string {
  const { head, pullNumber, branch } = measurement;
  const run = measurement.runs
    .filter((entry) => entry.head_sha === head && entry.head_branch === branch && entry.event === "pull_request" &&
      entry.path === workflow.path && runMayBelongTo(entry, pullNumber))
    .sort(byId)
    .at(-1);
  if (run === undefined) return `no ${workflow.path} run on ${head}`;
  const check = measurement.checks
    .filter((entry) => entry.name === workflow.check && obj(entry.app).id === ACTIONS_APP && entry.head_sha === head && obj(entry.check_suite).id === run.check_suite_id)
    .sort(byId)
    .at(-1);
  if (check === undefined) return `no ${workflow.check} check run of ${head} belongs to run ${String(run.id)}`;
  return { run, check };
}

function runMayBelongTo(run: Obj, pullNumber: number): boolean {
  if (!Number.isSafeInteger(pullNumber) || pullNumber <= 0 || !Array.isArray(run.pull_requests)) return false;
  return run.pull_requests.length === 0 || run.pull_requests.every((pull) => obj(pull).number === pullNumber);
}

export function selectRequiredPair(measurement: Measurement): RequiredPair {
  const formula = select(measurement, FORMULA);
  if (typeof formula === "string") return { kind: "absent", reason: formula };
  const other = select(measurement, OTHER);
  if (typeof other === "string") return { kind: "absent", reason: other };
  return { kind: "pair", formula, other };
}
