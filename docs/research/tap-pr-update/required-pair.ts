import { obj, str } from "./trial-5/harness/lib.ts";
import type { Obj } from "./trial-5/harness/lib.ts";

const ACTIONS_APP = 15368;
const FORMULA = { path: ".github/workflows/tap-experiment-check.yml", check: "Formula checks" } as const;
const OTHER = { path: ".github/workflows/tap-experiment-other.yml", check: "Other required" } as const;

export type Measurement = {
  head: string;
  window: { from: number; to: number };
  runs: Obj[];
  checks: Obj[];
};
export type Selected = { run: Obj; check: Obj };
export type RequiredPair = { kind: "pair"; formula: Selected; other: Selected } | { kind: "absent"; reason: string };

function byId(left: Obj, right: Obj): number {
  return Number(left.id) - Number(right.id);
}

function select(measurement: Measurement, workflow: typeof FORMULA | typeof OTHER): Selected | string {
  const { head, window } = measurement;
  const from = Math.floor(window.from / 1000) * 1000;
  const run = measurement.runs
    .filter((entry) => entry.head_sha === head && entry.event === "pull_request" && entry.path === workflow.path)
    .filter((entry) => {
      const created = Date.parse(str(entry.created_at));
      return created >= from && created <= window.to;
    })
    .sort(byId)
    .at(-1);
  if (run === undefined) return `no ${workflow.path} run on ${head} inside the observation window`;
  const check = measurement.checks
    .filter((entry) => entry.name === workflow.check && obj(entry.app).id === ACTIONS_APP && entry.head_sha === head && obj(entry.check_suite).id === run.check_suite_id)
    .sort(byId)
    .at(-1);
  if (check === undefined) return `no ${workflow.check} check run of ${head} belongs to run ${String(run.id)}`;
  return { run, check };
}

export function selectRequiredPair(measurement: Measurement): RequiredPair {
  const formula = select(measurement, FORMULA);
  if (typeof formula === "string") return { kind: "absent", reason: formula };
  const other = select(measurement, OTHER);
  if (typeof other === "string") return { kind: "absent", reason: other };
  return { kind: "pair", formula, other };
}
