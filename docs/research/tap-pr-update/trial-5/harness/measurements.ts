import { evalFresh, evalRerunA, evalRerunB, evalRerunC, J } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { evalStrict } from "./evaluate-controls.ts";
import { bothCleanProbe, withValue } from "./decisions.ts";
import { fail } from "./report.ts";
import type { MResult } from "./report.ts";
import { BASE_BRANCH, SAMPLE_INTERVAL_SECONDS, arr, isSha, now, obj, parse, str } from "./lib.ts";
import type { CommandRecord, Json, Obj, WaitRecord } from "./lib.ts";
import { commandsIn, refPath, repoPath, waitOn } from "./env.ts";
import type { Env } from "./env.ts";
import { d } from "./dispatch.ts";
import type { Dispatch } from "./dispatch.ts";

export function gqlStatus(rec: CommandRecord): Json {
  return obj(obj(obj(obj(parse(rec)).data).repository).pullRequest).mergeStateStatus as Json;
}

export function makeMeasurements(env: Env, dispatch: Dispatch) {
  const { api, list, graphql, useLog, readLog, appendRecord, record, setId } = env;
  const waitFor = waitOn(env);
  const commandsOf = (log: string): Json => commandsIn(env, log);
  const { proposal, collect, waitMerged, waitChecks, waitMergedVisible, conclude } = dispatch;

  async function mFresh(): Promise<MResult | "dispatch-failed"> {
    const log = "fresh";
    useLog(log);
    const { post, done, rec } = await proposal(log, "fresh", "fresh", "one", "yes");
    if (done === null) return "dispatch-failed";
    const waits: WaitRecord[] = [];
    let predicates: Predicates = {};
    let stopped: string | null = null;
    const extra: Obj = { dispatch: d(done), post: post as Json };
    if (rec !== null && typeof rec.pullRequestNumber === "number") {
      const pr = rec.pullRequestNumber;
      setId("FRESH_PR", pr);
      if (isSha(rec.resultingHead)) setId("FRESH_HEAD", str(rec.resultingHead));
      const merged = await waitMerged("fresh", pr);
      waits.push(merged.wait);
      const collected = await collect("fresh", pr);
      const mergeSha = str(obj(J(readLog(log), "fresh.pr")).merge_commit_sha);
      if (isSha(mergeSha)) setId("FRESH_MERGE", mergeSha);
      extra.merged_observed = collected.merged;
      predicates = evalFresh(readLog(log));
    } else {
      stopped = "the run printed no RECORD with a pull request number";
      predicates = { dispatch_record_present: { value: false, evaluated_at: now(), rule: "the run printed a RECORD with a pull request number", inputs: ["dispatch.fresh.log"] } };
    }
    setId("FRESH_RUN", post.run_id as number);
    setId("FIRST_RUN", post.run_id as number);
    return conclude("fresh proposal predicate failed", predicates, waits, extra, log, stopped);
  }

  async function mRerun(): Promise<MResult> {
    const log = "rerun";
    useLog(log);
    const waits: WaitRecord[] = [];
    const extra: Obj = {};
    const a = await proposal(log, "rerun-a", "rerun", "hold", "yes");
    if (a.done === null || a.rec === null || typeof a.rec.pullRequestNumber !== "number") return fail("observation a did not produce a pull request record", { a: d(a.done ?? a.post), commands: commandsOf(log) });
    const pr = a.rec.pullRequestNumber;
    setId("RERUN_PR", pr);
    const aHead = str(a.rec.resultingHead);
    waits.push((await waitChecks("rerun-a", aHead, "Other required")).wait);
    await list("rerun-a.runs", repoPath(`actions/runs?event=pull_request&head_sha=${aHead}&per_page=100`));
    await list("rerun-a.check-runs", repoPath(`commits/${aHead}/check-runs?per_page=100`));
    await api("rerun-a.after.rest", repoPath(`pulls/${pr}`));
    await graphql("rerun-a.after.graphql", pr);
    const predicates: Predicates = { ...evalRerunA(readLog(log)) };
    await api("rerun-b.ref-before", refPath("velnor/formula/rerun"));
    const b = await proposal(log, "rerun-b", "rerun", "hold", "yes");
    if (b.done === null) return conclude("observation b dispatch was not accepted", predicates, waits, { a: d(a.done), b: b.post as Json }, log, "observation b dispatch was not accepted");
    await api("rerun-b.after.rest", repoPath(`pulls/${pr}`));
    await graphql("rerun-b.after.graphql", pr);
    await api("rerun-b.ref-after", refPath("velnor/formula/rerun"));
    Object.assign(predicates, evalRerunB(readLog(log)));
    const c = await proposal(log, "rerun-c", "rerun", "three", "yes");
    if (c.done === null) return conclude("observation c dispatch was not accepted", predicates, waits, { a: d(a.done), b: d(b.done), c: c.post as Json }, log, "observation c dispatch was not accepted");
    setId("RERUN_RUN_C", c.post.run_id as number);
    const merged = await waitMerged("rerun-c", pr);
    waits.push(merged.wait);
    const cRest = obj(parse(await api("rerun-c.after.rest", repoPath(`pulls/${pr}`))));
    const cHead = str(obj(cRest.head).sha);
    await graphql("rerun-c.after.graphql", pr);
    await list("rerun-c.runs", repoPath(`actions/runs?event=pull_request&head_sha=${cHead}&per_page=100`));
    await list("rerun-c.check-runs", repoPath(`commits/${cHead}/check-runs?per_page=100`));
    const mergeSha = str(obj(J(readLog(log), "rerun-c.after.rest")).merge_commit_sha);
    if (isSha(mergeSha)) await api("rerun-c.squash-commit", repoPath(`commits/${mergeSha}`));
    if (isSha(cHead)) record("heads", cHead);
    Object.assign(predicates, evalRerunC(readLog(log)));
    Object.assign(extra, { a: d(a.done), b: d(b.done), c: d(c.done) });
    return conclude("re-proposal predicate failed", predicates, waits, extra, log, null);
  }

  async function mStrict(): Promise<MResult> {
    const log = "strict";
    useLog(log);
    const waits: WaitRecord[] = [];
    await api("strict.tip-a", refPath(BASE_BRANCH));
    const openA = await proposal(log, "strict-a-open", "strict-a", "one", "no");
    await api("strict.tip-b", refPath(BASE_BRANCH));
    const openB = await proposal(log, "strict-b-open", "strict-b", "one", "no");
    if (openA.done === null || openB.done === null || openA.rec === null || openB.rec === null || typeof openA.rec.pullRequestNumber !== "number" || typeof openB.rec.pullRequestNumber !== "number") {
      return fail("an opening dispatch produced no pull request record", { commands: commandsOf(log) });
    }
    const prA = openA.rec.pullRequestNumber;
    const prB = openB.rec.pullRequestNumber;
    setId("STRICT_A_PR", prA);
    setId("STRICT_B_PR", prB);
    setId("STRICT_A_RUN", openA.post.run_id as number);
    setId("STRICT_B_RUN", openB.post.run_id as number);
    for (const [label, head] of [["strict-a", str(openA.rec.resultingHead)], ["strict-b", str(openB.rec.resultingHead)]] as const) await api(`${label}.open-commit`, repoPath(`commits/${head}`));
    const cleanWait = await waitFor<[CommandRecord, CommandRecord] | null>({
      name: "strict:both-clean",
      measures: "seconds from the start of polling until one poll reads both pull requests with mergeStateStatus CLEAN; non-required checks that are still running read UNSTABLE and the wait continues",
      intervalMs: SAMPLE_INTERVAL_SECONDS * 1000,
      bound: "queue",
      probe: async () => {
        const reads: CommandRecord[] = [];
        for (const pr of [prA, prB]) reads.push(await graphql(`poll.strict.${pr}`, pr, { retry: false, log: "polls" }));
        return withValue(bothCleanProbe(reads.map((read) => str(gqlStatus(read)))), [reads[0]!, reads[1]!] as [CommandRecord, CommandRecord]);
      },
    });
    waits.push(cleanWait.wait);
    if (cleanWait.value !== null) {
      appendRecord(log, { ...cleanWait.value[0], tag: "strict-a.clean" });
      appendRecord(log, { ...cleanWait.value[1], tag: "strict-b.clean" });
    }
    for (const [label, pr] of [["strict-a", prA], ["strict-b", prB]] as const) await api(`${label}.clean-rest`, repoPath(`pulls/${pr}`));
    if (cleanWait.wait.outcome === "expired") return conclude("strict queue predicate failed", evalStrict(readLog(log)), waits, { strict_a_open: d(openA.done), strict_b_open: d(openB.done) }, log, "strict:both-clean wait expired");
    const mergeA = await proposal(log, "strict-a-merge", "strict-a", "one", "yes");
    if (mergeA.done === null || mergeA.rec === null) return fail("the strict-a merge dispatch produced no record", { commands: commandsOf(log) });
    waits.push(await waitMergedVisible("strict-a:merged-visible", "seconds until the pull request API reports strict-a merged after its directly merging run completed; GitHub propagation, not queueing", prA));
    await collect("strict-a", prA);
    const mergeShaA = str(obj(J(readLog(log), "strict-a.pr")).merge_commit_sha);
    if (isSha(mergeShaA)) setId("STRICT_A_MERGE", mergeShaA);
    await api("strict.tip-after-a", refPath(BASE_BRANCH));
    const mergeB = await proposal(log, "strict-b-merge", "strict-b", "one", "yes");
    if (mergeB.done === null || mergeB.rec === null) return fail("the strict-b merge dispatch produced no record", { commands: commandsOf(log) });
    const merged = await waitMerged("strict-b", prB);
    waits.push(merged.wait);
    const collected = await collect("strict-b", prB);
    if (isSha(collected.head)) {
      setId("STRICT_B_HEAD_NEW", collected.head);
      await api("strict-b.new-head-commit", repoPath(`commits/${collected.head}`));
      const parent = str(obj(arr(obj(J(readLog(log), "strict-b.new-head-commit")).parents)[0]).sha);
      if (isSha(parent)) await api("strict-b.a-file-in-parent", repoPath(`contents/Formula/strict-a.txt?ref=${parent}`));
    }
    return conclude("strict queue predicate failed", evalStrict(readLog(log)), waits, { strict_a_open: d(openA.done), strict_b_open: d(openB.done), strict_a_merge: d(mergeA.done), strict_b_merge: d(mergeB.done) }, log, null);
  }

  return { mFresh, mRerun, mStrict };
}
