import type { CommandRecord, Json, Obj } from "./lib.ts";

export const sha = (char: string): string => char.repeat(40);
export const T0 = Date.parse("2026-12-05T10:00:00Z");
export const iso = (offsetSeconds: number): string => new Date(T0 + offsetSeconds * 1000).toISOString();
export const H1 = sha("a");
export const H3 = sha("b");
export const TIP = sha("1");
export const SUITES: Record<string, number> = { "Formula checks": 101, "Other required": 102, DCO: 103 };

export function cmd(tag: string, value: Json, at = iso(0), exit = 0): CommandRecord {
  return { tag, at, finished_at: at, argv: [], exit_code: exit, stdout: JSON.stringify(value), stderr: "" };
}

export function record(label: string, body: Json): CommandRecord {
  return { tag: `dispatch.${label}.log`, at: iso(0), finished_at: iso(0), argv: [], exit_code: 0, stdout: `probe\tRun\t2026-12-05T10:00:00.0000000Z RECORD ${JSON.stringify(body)}\n`, stderr: "" };
}

export const codeOwner = { asCodeOwner: true, requestedReviewer: { __typename: "User", login: "donbeave" } };
export const request = { enabledAt: iso(0), mergeMethod: "SQUASH" };

export function read(at: number, pull: Obj): CommandRecord {
  return cmd("owned.read", { data: { repository: { pullRequest: pull } } }, iso(at));
}

export function blocked(head: string, withRequest: boolean, status = "BLOCKED"): Obj {
  return { state: "OPEN", mergedAt: null, headRefOid: head, mergeStateStatus: status, autoMergeRequest: withRequest ? request : null, reviewRequests: { nodes: withRequest || head === H3 ? [codeOwner] : [] } };
}

export function checkRuns(prefix: string, head: string, completedAt: number): CommandRecord[] {
  const run = (name: string, app: number, completed: number, id: number): Obj => ({ id, name, app: { id: app }, status: "completed", conclusion: "success", completed_at: iso(completed), check_suite: { id: SUITES[name] ?? 0 } });
  const workflow = (name: string, suite: number, id: number): Obj => ({ id, name, event: "pull_request", head_sha: head, status: "completed", conclusion: "success", check_suite_id: suite });
  return [
    cmd(`${prefix}.check-runs`, [{ check_runs: [run("Formula checks", 15368, completedAt - 5, 1), run("Other required", 15368, completedAt, 2), run("DCO", 974774, completedAt - 40, 3)] }], iso(completedAt + 5)),
    cmd(`${prefix}.runs`, [{ workflow_runs: [workflow("Tap experiment check", 101, 11), workflow("Tap experiment other", 102, 12)] }], iso(completedAt + 5)),
  ];
}

export function sampled(from: number, to: number, make: (at: number) => Obj): CommandRecord[] {
  const out: CommandRecord[] = [];
  for (let at = from; at <= to; at += 30) out.push(read(at, make(at)));
  return out;
}

export const review = (state: string, commit: string): Obj => ({ user: { login: "donbeave" }, state, commit_id: commit });
export const reviews = (at: number, ...items: Obj[]): CommandRecord => cmd("owned.reviews", [items] as Json, iso(at));
export const base = (at: number, value = TIP): CommandRecord => cmd("owned.base", { ref: "refs/heads/tap-experiment", object: { sha: value } }, iso(at));
export const run = (label: string, completedAt: number, conclusion = "success"): CommandRecord => cmd(`dispatch.${label}.run`, { status: "completed", conclusion, updated_at: iso(completedAt) }, iso(completedAt + 1));

export function ownedReceipts(t3d = 930): CommandRecord[] {
  const start3 = Math.max(t3d, 950);
  return [
    record("owned-1", { path: "enabled", expectedHeadOid: H1, resultingHead: H1 }),
    cmd("owned-1.pr", { head: { sha: H1 } }),
    ...checkRuns("owned-1", H1, 100),
    cmd("owned-1.head-commit", { sha: H1, parents: [{ sha: TIP }] }),
    base(101),
    ...sampled(110, 710, () => blocked(H1, true)),
    reviews(715),
    base(716),
    record("owned-2", { path: "none", attemptedSha: null, resultingHead: H1 }),
    run("owned-2", 800),
    cmd("owned-2.pr", { head: { sha: H1 } }),
    read(805, blocked(H1, false)),
    cmd("owned.approve", { user: { login: "donbeave" }, state: "APPROVED", commit_id: H1 }, iso(810)),
    reviews(840, review("APPROVED", H1)),
    base(841),
    read(845, blocked(H1, false, "CLEAN")),
    base(846),
    record("owned-3", { resultingHead: H3 }),
    run("owned-3", 900),
    cmd("owned-3.pr", { head: { sha: H3 } }),
    reviews(t3d, review("DISMISSED", H1)),
    ...checkRuns("owned-3", H3, 950),
    cmd("owned-3.head-commit", { sha: H3, parents: [{ sha: TIP }] }),
    base(start3 + 1),
    ...sampled(start3 + 5, start3 + 605, () => ({ ...blocked(H3, false), reviewRequests: { nodes: [codeOwner] } })),
    reviews(start3 + 610, review("DISMISSED", H1)),
    base(start3 + 611),
  ];
}

export function without(cmds: CommandRecord[], predicate: (entry: CommandRecord) => boolean): CommandRecord[] {
  return cmds.filter((entry) => !predicate(entry));
}

export function swap(cmds: CommandRecord[], tag: string, at: string, next: CommandRecord): CommandRecord[] {
  return [...without(cmds, (entry) => entry.tag === tag && entry.at === at), next];
}

