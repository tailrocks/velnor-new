import { join } from "node:path";
import { latest, parseDispatch } from "./evaluate.ts";
import { nextStop, recoveredProbe, watchdogProbe, watchdogVerdict } from "./decisions.ts";
import type { WatchdogState, WatchdogVerdict } from "./decisions.ts";
import { MEASUREMENT_NAMES, continuePast, dispatchEntries, dispatchFile, dispatchStatus, summarize } from "./report.ts";
import type { MResult, MeasurementFile } from "./report.ts";
import { EXPERIMENT_WORKFLOW_PREFIX, SETUP_SHA, WAIT_BOUNDS, arr, now, obj, parse, same, str } from "./lib.ts";
import { keyedPagesOf } from "./evaluate.ts";
import type { Json, Obj } from "./lib.ts";
import { commandsIn, repoPath, waitOn } from "./env.ts";
import type { Env } from "./env.ts";
import { makeDispatch } from "./dispatch.ts";
import { cleanupOk, makeLab, projectionOf } from "./lab.ts";
import { makeMeasurements } from "./measurements.ts";
import { makeControls } from "./controls.ts";

export const HEARTBEAT_FRESH_MS = 90_000;

export function makeTrial(env: Env) {
  const { api, list, useLog, readLog, step, writeJson, writeAtomic, startHeartbeat, print } = env;
  const { existsSync, writeFileSync, readFileSync } = env.fs;
  const L = env.ledger;
  const save = env.save;
  const clock = env.clock;
  const waitFor = waitOn(env);
  const RAW = env.paths.raw;
  const STATE = env.paths.state;
  const commandsOf = (log: string): Json => commandsIn(env, log);
  const lab = makeLab(env);
  const dispatch = makeDispatch(env);
  const { mFresh, mRerun, mStrict } = makeMeasurements(env, dispatch);
  const { mOwned, mDirect } = makeControls(env, dispatch);
  const { preflight, cleanup, setup } = lab;

  function writeMeasurement(name: string, result: MResult | MeasurementFile): void {
    const body: Obj = { status: result.status, ...(result.status === "pass" ? {} : { reason: str(result.reason) }), observed: result.observed };
    writeJson(join(RAW, name), body);
  }

  async function queueTimes(): Promise<Json> {
    useLog("queue");
    const ids = new Set<number>(L.created.runs);
    const unreadable: string[] = [];
    for (const log of ["fresh", "rerun", "strict", "owned", "direct"]) {
      for (const cmd of readLog(log)) {
        if (!/\.runs$/.test(cmd.tag)) continue;
        const read = keyedPagesOf(cmd, "workflow_runs");
        if (!read.ok) unreadable.push(read.reason);
        else for (const entry of read.value) if (str(entry.name).startsWith(EXPERIMENT_WORKFLOW_PREFIX)) ids.add(Number(entry.id));
      }
    }
    const rows: Json[] = [];
    for (const id of [...ids].sort((a, b) => a - b)) {
      const runRead = await api(`queue.run.${id}`, repoPath(`actions/runs/${id}`));
      if (runRead.exit_code !== 0) unreadable.push(`${runRead.tag} exited ${runRead.exit_code}`);
      const runState = obj(parse(runRead));
      const jobsRead = keyedPagesOf(await list(`queue.jobs.${id}`, repoPath(`actions/runs/${id}/jobs?per_page=100`)), "jobs");
      if (!jobsRead.ok) unreadable.push(jobsRead.reason);
      for (const job of jobsRead.ok ? jobsRead.value : []) {
        const created = Date.parse(str(job.created_at));
        const started = Date.parse(str(job.started_at));
        rows.push({ run_id: id, workflow: runState.name as Json, event: runState.event as Json, job: job.name as Json, created_at: job.created_at as Json, started_at: job.started_at as Json, queued_minutes: Number.isFinite(created) && Number.isFinite(started) ? Math.round(((started - created) / 60000) * 10) / 10 : null });
      }
    }
    const values = rows.map((row) => Number(obj(row).queued_minutes)).filter((value) => Number.isFinite(value));
    return {
      note: "Deviation record, not a measurement. queued_minutes is a job's started_at minus its created_at as the jobs API reports them. No wait field is derived from it.",
      max_queued_minutes: values.length === 0 ? null : Math.max(...values),
      unreadable,
      rows,
      commands: commandsOf("queue"),
    };
  }

  function idsEnv(): string {
    const order = ["SETUP_SHA", "RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"];
    const ids = { SETUP_SHA, ...obj(L.intents.ids) } as Record<string, Json>;
    return `${order.filter((key) => Object.hasOwn(ids, key)).map((key) => `${key}=${String(ids[key])}`).join("\n")}\n`;
  }

  async function trial(): Promise<void> {
    const stop = startHeartbeat();
    try {
      const pre = await step("preflight", async () => {
        const result = await preflight();
        writeJson(join(RAW, "preflight.json"), { status: result.status, ...(result.status === "pass" ? {} : { reason: result.reasons.join("; ") }), observed: result.observed });
        writeJson(join(RAW, "lab-before.json"), { status: "pass", observed: { ...result.before, captured_at: now(), commands: readLog("preflight").filter((cmd) => cmd.tag.startsWith("before.")) as unknown as Json } } as Json);
        L.original.allow_auto_merge = obj(result.before.settings).allow_auto_merge as boolean;
        L.original.projection = projectionOf(result.before);
        save();
        return { status: result.status, reasons: result.reasons, before: result.before as Json };
      });
      let failedAt: number | null = null;
      const continuedPast = arr(L.intents.continue_past) as number[];
      if (pre.status !== "pass") {
        failedAt = 1;
        const reason = `Measurement 1 failed (${MEASUREMENT_NAMES[1]}): a prerequisite failed (${(pre.reasons as string[]).join("; ")}); nothing was written.`;
        writeMeasurement("ruleset.json", { status: "not_run", reason, observed: null });
        writeMeasurement("branch-rules.json", { status: "not_run", reason, observed: null });
      } else {
        const armed = await step("arm", async () => {
          const heartbeat = join(STATE, "watchdog.hb");
          if (!existsSync(heartbeat) || clock.now() - Date.parse(readFileSync(heartbeat, "utf8")) > 120_000) throw new Error("the watchdog is not running; start it before the first write");
          const exercised = await cleanup("armed");
          writeJson(join(RAW, "cleanup-armed.json"), { status: cleanupOk(exercised) ? "pass" : "fail", ...(cleanupOk(exercised) ? {} : { reason: "the armed cleanup could not read the lab or its projection differs from the preflight" }), observed: exercised as Json });
          return { armed_at: now(), cleanup_exercised_against_empty_ledger: cleanupOk(exercised), watchdog_heartbeat_at: readFileSync(heartbeat, "utf8") };
        });
        if (armed.cleanup_exercised_against_empty_ledger === true) {
          delete L.steps.recheck;
          save();
        }
        const rechecked = armed.cleanup_exercised_against_empty_ledger !== true ? null : await step("recheck", async () => {
          const result = await lab.recheck();
          writeJson(join(RAW, "collision-recheck.json"), { status: result.status, ...(result.status === "pass" ? {} : { reason: result.reasons.join("; ") }), observed: result.observed });
          return { status: result.status, reasons: result.reasons };
        });
        if (armed.cleanup_exercised_against_empty_ledger !== true) {
          failedAt = 1;
          const reason = `Measurement 1 failed (${MEASUREMENT_NAMES[1]}): the armed cleanup could not read the lab or its projection differs from the preflight; nothing was written.`;
          writeMeasurement("ruleset.json", { status: "not_run", reason, observed: null });
          writeMeasurement("branch-rules.json", { status: "not_run", reason, observed: null });
        } else if (rechecked?.status !== "pass") {
          failedAt = 1;
          const reason = `Measurement 1 failed (${MEASUREMENT_NAMES[1]}): the collision check repeated right before the first write failed (${(rechecked?.reasons as string[]).join("; ")}); nothing was written.`;
          writeMeasurement("ruleset.json", { status: "not_run", reason, observed: null });
          writeMeasurement("branch-rules.json", { status: "not_run", reason, observed: null });
        } else {
          const m1 =(await step("m1", async () => (await setup(pre.before as Obj)) as unknown as Json)) as unknown as { ruleset: MResult; branchRules: MeasurementFile };
          writeMeasurement("ruleset.json", m1.ruleset);
          writeMeasurement("branch-rules.json", m1.branchRules);
          if (m1.ruleset.status === "fail" || m1.branchRules.status === "fail") failedAt = 1;
        }
      }
      const chain: Array<{ n: number; file: string; fn: () => Promise<MResult | "dispatch-failed"> }> = [
        { n: 3, file: "fresh.json", fn: mFresh },
        { n: 4, file: "rerun.json", fn: mRerun },
        { n: 5, file: "strict.json", fn: mStrict },
        { n: 6, file: "owned.json", fn: mOwned },
        { n: 7, file: "direct.json", fn: mDirect },
      ];
      let dispatchFailed = false;
      for (const entry of chain) {
        if (failedAt !== null) {
          writeMeasurement(entry.file, { status: "not_run", reason: `Measurement ${failedAt} failed (${MEASUREMENT_NAMES[failedAt]}); this measurement was not run.`, observed: null });
          continue;
        }
        const result = (await step(`m${entry.n}`, async () => (await entry.fn()) as unknown as Json)) as unknown as MResult | "dispatch-failed";
        if (result === "dispatch-failed") {
          dispatchFailed = true;
          failedAt = 2;
          writeMeasurement(entry.file, { status: "not_run", reason: "Measurement 2 failed (dispatch contract); this measurement was not run.", observed: null });
          continue;
        }
        writeMeasurement(entry.file, result);
        if (result.status === "fail" && !continuedPast.includes(entry.n)) failedAt = entry.n;
        failedAt = nextStop(failedAt, L.steps);
      }
      const wrote = L.created.branches.length > 0 || L.created.auto_merge_intent;
      const ds = dispatchStatus(L.steps);
      const allCommands = ["fresh", "rerun", "strict", "owned", "direct"].flatMap((name) => readLog(name));
      const entries = dispatchEntries(L.steps, (label) => {
        const rec = latest(allCommands, `dispatch.${label}`);
        return rec === undefined ? null : { argv: rec.argv, exit_code: rec.exit_code, stdout: rec.stdout, stderr: rec.stderr, body: parseDispatch(rec.stdout).body as Json };
      });
      const dispatchBody: Obj = ds.status === "not_run" ? { status: "not_run", reason: ds.reason ?? "", observed: null } : { status: ds.status, ...(ds.status === "pass" ? {} : { reason: ds.reason ?? "" }), observed: dispatchFile(entries, failedAt, ds.status === "pass" ? null : (ds.reason ?? "")) as Json };
      if (ds.status === "fail" && !dispatchFailed) failedAt = failedAt ?? 2;
      writeJson(join(RAW, "dispatch.json"), dispatchBody);
      if (wrote) {
        const queued = (await step("queue-times", queueTimes)) as unknown as Obj;
        const queueUnreadable = arr(queued.unreadable).map(str);
        writeJson(join(RAW, "queue-times.json"), { status: queueUnreadable.length === 0 ? "pass" : "fail", ...(queueUnreadable.length === 0 ? {} : { reason: `unreadable: ${queueUnreadable.join("; ")}` }), observed: queued as Json });
        const cleaned = (await step("cleanup", async () => cleanup("cleanup") as unknown as Promise<Json>)) as unknown as Obj;
        const ok = cleanupOk(cleaned);
        writeJson(join(RAW, "cleanup.json"), { status: ok ? "pass" : "fail", ...(ok ? {} : { reason: "cleanup did not restore the lab" }), observed: cleaned as Json });
        writeJson(join(RAW, "lab-after.json"), { status: ok ? "pass" : "fail", ...(ok ? {} : { reason: "after projection differs or recorded resources remain" }), observed: { captured_at: cleaned.finished_at as Json, projection: cleaned.projection_after as Json, projection_before: L.original.projection, projections_equal: cleaned.projections_equal as Json, commands: readLog("cleanup").filter((cmd) => cmd.tag.startsWith("cleanup.after.")) as unknown as Json } });
      } else {
        const reason = `Measurement ${failedAt ?? 1} failed (${MEASUREMENT_NAMES[failedAt ?? 1]}) before any write; nothing was created, so there is nothing to clean up.`;
        writeJson(join(RAW, "cleanup.json"), { status: "not_run", reason, observed: null });
        const unchanged = (await step("unchanged", async () => {
          useLog("unchanged");
          const snapshot = await lab.capture("unchanged");
          return { captured_at: now(), projection: projectionOf(snapshot), unreadable: snapshot.unreadable as Json, commands: commandsOf("unchanged") };
        })) as unknown as Obj;
        const equal = same(unchanged.projection ?? null, L.original.projection);
        const readable = arr(unchanged.unreadable).length === 0;
        writeJson(join(RAW, "lab-after.json"), { status: equal && readable ? "pass" : "fail", ...(equal && readable ? {} : { reason: "the lab read after the aborted trial is unreadable or differs from the lab before it" }), observed: { captured_at: unchanged.captured_at ?? null, projection: unchanged.projection ?? null, projection_before: L.original.projection, projections_equal: equal && readable, unreadable: unchanged.unreadable ?? null, commands: unchanged.commands ?? null } });
      }
      writeAtomic(join(RAW, "ids.env"), idsEnv());
      const readFile = (name: string): MeasurementFile => JSON.parse(readFileSync(join(RAW, name), "utf8")) as MeasurementFile;
      const summary = summarize(
        { 1: [readFile("preflight.json"), ...["cleanup-armed.json", "collision-recheck.json"].filter((name) => existsSync(join(RAW, name))).map(readFile), readFile("ruleset.json"), readFile("branch-rules.json")], 2: [readFile("dispatch.json")], 3: [readFile("fresh.json")], 4: [readFile("rerun.json")], 5: [readFile("strict.json")], 6: [readFile("owned.json")], 7: [readFile("direct.json")], 8: [readFile("cleanup.json"), readFile("lab-after.json")] },
        { continued_past: continuedPast, deviations: arr(L.intents.deviations), summarized_at: now() },
      );
      writeJson(join(RAW, "summary.json"), summary as Json);
      writeFileSync(join(STATE, "finished"), now());
      print(JSON.stringify({ verdict: summary.verdict, first_failed_measurement: summary.first_failed_measurement }));
    } finally {
      stop();
    }
  }

  async function watchdog(): Promise<void> {
    const beat = join(STATE, "heartbeat");
    const stateOf = (): WatchdogState => ({ finished: existsSync(join(STATE, "finished")), heartbeatAgeSeconds: existsSync(beat) ? (clock.now() - Date.parse(readFileSync(beat, "utf8"))) / 1000 : null });
    for (;;) {
      const watched = await waitFor<WatchdogVerdict>({
        name: "watchdog:poll",
        measures: "seconds until the trial finished or the heartbeat went stale, polled every 30 seconds and renewed after each bound",
        intervalMs: 30_000,
        bound: "watchdog_recheck",
        probe: async () => {
          writeFileSync(join(STATE, "watchdog.hb"), now());
          return watchdogProbe(stateOf(), WAIT_BOUNDS.watchdog_stale.seconds);
        },
      });
      if (watched.value === "finished") return;
      if (watched.value === "waiting") continue;
      const recheck = await waitFor<WatchdogVerdict>({
        name: "watchdog:recheck",
        measures: "seconds the stale heartbeat stays stale after it was first seen; a recovery or the finish of the trial ends it satisfied",
        intervalMs: 30_000,
        bound: "watchdog_recheck",
        probe: async () => recoveredProbe(stateOf(), WAIT_BOUNDS.watchdog_stale.seconds),
      });
      if (recheck.wait.outcome === "expired" && watchdogVerdict(stateOf(), WAIT_BOUNDS.watchdog_stale.seconds) === "stale") {
        const result = await cleanup("cleanup-watchdog");
        writeJson(join(STATE, "watchdog-fired.json"), { fired_at: now(), ok: cleanupOk(result), result: result as Json });
        writeFileSync(join(STATE, "finished"), now());
        return;
      }
    }
  }

  async function main(args: string[]): Promise<void> {
    const command = args[0];
    if (command === "trial") await trial();
    else if (command === "watchdog") await watchdog();
    else if (command === "cleanup") {
      const result = await cleanup("cleanup-manual");
      print(JSON.stringify({ ok: cleanupOk(result) }));
    } else if (command === "preflight") {
      const result = await preflight();
      print(JSON.stringify({ status: result.status, reasons: result.reasons }));
    } else if (command === "continue-past") {
      const beat = join(STATE, "heartbeat");
      if (existsSync(join(STATE, "finished"))) throw new Error("the trial already finished; there is nothing to continue past");
      if (existsSync(beat) && clock.now() - Date.parse(readFileSync(beat, "utf8")) < HEARTBEAT_FRESH_MS) throw new Error("the harness is running; stop it and wait for the heartbeat to age before recording continue-past");
      const measurement = Number(args[1]);
      continuePast(L, measurement, args.slice(2).join(" "), now());
      save();
      print(JSON.stringify({ continue_past: L.intents.continue_past, deviations: L.intents.deviations }));
    } else throw new Error(`unknown command ${String(command)}; expected trial, watchdog, cleanup, preflight or continue-past <measurement 3 to 6> <reason>`);
  }


  return { trial, watchdog, main };
}
