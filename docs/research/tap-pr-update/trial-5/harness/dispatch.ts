import { latest, parseDispatch, parseRecord } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { checksProbe, dispatchProbe, logProbe, mergedProbe, mergeProbe, refInventory } from "./decisions.ts";
import { finish, measurementOfDispatch, stripWait } from "./report.ts";
import type { MResult } from "./report.ts";
import { API_VERSION, REPO, flattenKey, isSha, now, obj, parse, str } from "./lib.ts";
import type { CommandRecord, Json, Obj, WaitRecord } from "./lib.ts";
import { commandsIn, refPath, repoPath, waitOn } from "./env.ts";
import type { Env } from "./env.ts";

export type Dispatch = ReturnType<typeof makeDispatch>;

export function dispatchArgv(c: string, p: string, a: string): string[] {
  return ["gh", "api", "--include", "--method", "POST", repoPath("actions/workflows/tap-experiment.yml/dispatches"), "-f", "ref=main", "-f", `inputs[case]=${c}`, "-f", `inputs[payload]=${p}`, "-f", `inputs[automerge]=${a}`, "-F", "return_run_details=true", "-H", API_VERSION];
}

export function d(entry: Obj | null): Json {
  return entry === null ? null : stripWait(entry);
}

export const MEASUREMENT_OF_LOG: Record<string, number> = { fresh: 3, rerun: 4, strict: 5, owned: 6, direct: 7 };

export const BRANCH_OF_CASE: Record<string, string> = { fresh: "velnor/formula/fresh", rerun: "velnor/formula/rerun", "strict-a": "velnor/formula/strict-a", "strict-b": "velnor/formula/strict-b", owned: "velnor/formula/owned" };

export function makeDispatch(env: Env) {
  const { api, list, graphql, run, useLog, readLog, step, record } = env;
  const L = env.ledger;
  const save = env.save;
  const clock = env.clock;
  const waitFor = waitOn(env);
  const commandsOf = (log: string): Json => commandsIn(env, log);

  async function dispatchPost(log: string, label: string, c: string, p: string, a: string): Promise<Obj> {
    return step(`post:${label}`, async () => {
      useLog(log);
      let rec = latest(readLog(log), `dispatch.${label}`);
      if (rec === undefined) {
        if (L.intents[`post:${label}`] !== undefined) throw new Error(`dispatch ${label} was attempted but left no receipt; inspect lab runs before resuming`);
        L.intents[`post:${label}`] = { at: now() };
        save();
        rec = await run(`dispatch.${label}`, dispatchArgv(c, p, a));
      }
      const parsed = parseDispatch(rec.stdout);
      const body = parsed.body ?? {};
      const runId = typeof body.workflow_run_id === "number" ? body.workflow_run_id : null;
      if (runId !== null) record("runs", runId);
      return {
        label,
        case: c,
        payload: p,
        automerge: a,
        at: rec.at,
        exit_code: rec.exit_code,
        http_status: parsed.http_status,
        run_id: runId,
        run_url: (body.run_url ?? null) as Json,
        html_url: (body.html_url ?? null) as Json,
        accepted: parsed.http_status === 200 && runId !== null && typeof body.run_url === "string" && typeof body.html_url === "string",
      };
    });
  }

  async function dispatchDone(log: string, label: string, post: Obj): Promise<Obj> {
    return step(`done:${label}`, async () => {
      useLog(log);
      const runId = post.run_id as number;
      const waited = await waitFor({
        name: `dispatch-run:${label}`,
        measures: "seconds from the start of polling, right after the accepted dispatch response was parsed, until the dispatched run reports status completed; includes hosted-runner queueing and is not a measurement of the experiment",
        intervalMs: 30_000,
        bound: "queue",
        probe: async () => {
          return dispatchProbe(obj(parse(await api(`poll.${label}.run`, repoPath(`actions/runs/${runId}`), [], { log: "polls" }))));
        },
      });
      const runState = obj(parse(await api(`dispatch.${label}.run`, repoPath(`actions/runs/${runId}`))));
      await list(`dispatch.${label}.jobs`, repoPath(`actions/runs/${runId}/jobs?per_page=100`));
      const logged = await waitFor<CommandRecord>({
        name: `dispatch-log:${label}`,
        measures: "seconds from the first read of the dispatched run's job log until it shows its RECORD line, including the time of each read",
        intervalMs: 15_000,
        bound: "log_retrieval",
        probe: async () => logProbe(await run(`dispatch.${label}.log`, ["gh", "run", "view", String(runId), "--repo", REPO, "--log"]), runState.status === "completed"),
      });
      const rec = parseRecord(logged.value.stdout);
      const head = rec === null ? "" : str(rec.resultingHead);
      if (isSha(head)) record("heads", head);
      if (rec !== null && typeof rec.pullRequestNumber === "number") record("prs", rec.pullRequestNumber);
      return {
        label,
        run_id: runId,
        event: runState.event as Json,
        head_sha: runState.head_sha as Json,
        status: runState.status as Json,
        conclusion: runState.conclusion as Json,
        created_at: runState.created_at as Json,
        wait: waited.wait as unknown as Json,
        log_wait: logged.wait as unknown as Json,
        record: rec as Json,
        record_present: rec !== null,
        pull_request: rec !== null && typeof rec.pullRequestNumber === "number" ? rec.pullRequestNumber : null,
        resulting_head: isSha(head) ? head : null,
      };
    });
  }

  async function proposal(log: string, label: string, c: string, p: string, a: string): Promise<{ post: Obj; done: Obj | null; rec: Obj | null }> {
    const post = await dispatchPost(log, label, c, p, a);
    if (post.accepted !== true) return { post, done: null, rec: null };
    const done = await dispatchDone(log, label, post);
    const rec = done.record === null ? null : obj(done.record);
    const branch = BRANCH_OF_CASE[c];
    if (branch !== undefined && rec !== null) await recordBranchAtHead(branch, str(rec.resultingHead));
    return { post, done, rec };
  }

  async function recordBranchAtHead(branch: string, head: string): Promise<boolean> {
    if (!isSha(head)) return false;
    const found = refInventory(await api(`branch.read.${branch}`, refPath(branch)), branch);
    if (!found.ok || found.refs.length !== 1 || obj(found.refs[0]!.object).sha !== head) return false;
    record("branches", branch);
    return true;
  }

  async function collect(prefix: string, pr: number): Promise<{ head: string; merged: boolean }> {
    const rest = obj(parse(await api(`${prefix}.pr`, repoPath(`pulls/${pr}`))));
    const head = str(obj(rest.head).sha);
    if (isSha(head)) record("heads", head);
    await graphql(`${prefix}.graphql`, pr);
    await list(`${prefix}.runs`, repoPath(`actions/runs?event=pull_request&head_sha=${head}&per_page=100`));
    await list(`${prefix}.check-runs`, repoPath(`commits/${head}/check-runs?per_page=100`));
    await list(`${prefix}.reviews`, repoPath(`pulls/${pr}/reviews?per_page=100`));
    await list(`${prefix}.commits`, repoPath(`pulls/${pr}/commits?per_page=100`));
    if (rest.merged === true && isSha(rest.merge_commit_sha)) await api(`${prefix}.squash-commit`, repoPath(`commits/${str(rest.merge_commit_sha)}`));
    await api(`${prefix}.proposal-commit`, repoPath(`commits/${head}`));
    return { head, merged: rest.merged === true };
  }

  async function waitMerged(prefix: string, pr: number): Promise<{ wait: WaitRecord; merged: boolean }> {
    const result = await waitFor({
      name: `${prefix}:merge`,
      measures: "seconds from the start of polling until the pull request reports merged; ends without a merge when the pull request closes unmerged, or 660 seconds after the last of the three required check runs completed (the plan's 600 second window plus 60 seconds of observation margin); includes hosted-runner queueing of the check runs",
      intervalMs: 30_000,
      bound: "queue",
      probe: async () => {
        const rest = obj(parse(await api(`poll.${prefix}.pr`, repoPath(`pulls/${pr}`), [], { log: "polls" })));
        const head = str(obj(rest.head).sha);
        return mergeProbe(rest, async () => flattenKey(parse(await list(`poll.${prefix}.checks`, repoPath(`commits/${head}/check-runs?per_page=100`), { log: "polls" })), "check_runs"), clock.now());
      },
    });
    return { wait: result.wait, merged: result.value };
  }

  async function waitChecks(prefix: string, head: string, only: string | null): Promise<{ wait: WaitRecord }> {
    const result = await waitFor({
      name: `${prefix}:checks`,
      measures: `seconds from the start of polling until ${only === null ? "the three required check runs (Formula checks, Other required, DCO)" : `the ${only} check run`} on the proposal head report completed; includes hosted-runner queueing`,
      intervalMs: 15_000,
      bound: "queue",
      probe: async () => {
        const checks = flattenKey(parse(await list(`poll.${prefix}.checks`, repoPath(`commits/${head}/check-runs?per_page=100`), { log: "polls" })), "check_runs");
        return checksProbe(checks, only);
      },
    });
    return { wait: result.wait };
  }

  async function waitMergedVisible(name: string, measures: string, pr: number): Promise<WaitRecord> {
    const result = await waitFor({ name, measures, intervalMs: 10_000, bound: "reporting", probe: async () => mergedProbe(obj(parse(await api(`poll.${name}`, repoPath(`pulls/${pr}`), [], { log: "polls" })))) });
    return result.wait;
  }

  function dispatchWaitsOf(log: string): WaitRecord[] {
    return Object.keys(L.steps)
      .filter((key) => key.startsWith("done:") && measurementOfDispatch(key.slice(5)) === MEASUREMENT_OF_LOG[log])
      .flatMap((key) => [obj(obj(L.steps[key]).wait), obj(obj(L.steps[key]).log_wait)].filter((wait) => typeof wait.name === "string") as unknown as WaitRecord[]);
  }

  function conclude(reason: string, predicates: Predicates, waits: WaitRecord[], extra: Obj, log: string, stoppedAt: string | null): MResult {
    return finish(reason, predicates, waits, extra, commandsOf(log), stoppedAt, dispatchWaitsOf(log));
  }

  return { dispatchDone, proposal, recordBranchAtHead, collect, waitMerged, waitChecks, waitMergedVisible, conclude };
}
