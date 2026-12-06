import { approveWhenAllowed, disabledProbe, reviewVisibleProbe, withValue } from "./decisions.ts";
import { pagesOf } from "./evaluate.ts";
import type { Predicates } from "./evaluate.ts";
import { completionOf, evalOwned } from "./evaluate-owned.ts";
import { SAMPLE_INTERVAL_SECONDS, parse, str, waitFor } from "./lib.ts";
import type { Clock, CommandRecord, Json, Obj, WaitRecord } from "./lib.ts";
import { fail } from "./report.ts";
import type { MResult } from "./report.ts";

export type Dispatch = { post: Obj; done: Obj | null; rec: Obj | null };

export type OwnedIo = {
  clock?: Clock;
  log: () => CommandRecord[];
  commands: () => Json;
  proposal: (label: string, caseName: string, payload: string, automerge: string) => Promise<Dispatch>;
  setId: (key: string, value: string | number) => void;
  recordHead: (head: string) => void;
  waitChecks: (prefix: string, head: string) => Promise<WaitRecord>;
  collectHead: (prefix: string, pr: number, head: string) => Promise<{ success: boolean; at: number }>;
  readPull: (tag: string, pr: number) => Promise<void>;
  samplePhase: (name: string, pr: number, startMs: number) => Promise<WaitRecord>;
  sampleApprovedPhase: (pr: number, t2Ms: number, head: string) => Promise<WaitRecord>;
  readTimeline: (pr: number) => Promise<Obj>;
  readReviews: (pr: number) => Promise<CommandRecord>;
  approve: (pr: number, head: string) => Promise<CommandRecord>;
  negativeControl: (waits: WaitRecord[]) => Promise<{ predicates: Predicates; complete: boolean }>;
  conclude: (reason: string, predicates: Predicates, waits: WaitRecord[], stoppedAt: string | null) => MResult;
};

const REASON = "code-owner predicate failed";

export async function runOwned(io: OwnedIo): Promise<MResult> {
  const waits: WaitRecord[] = [];
  const stop = (stoppedAt: string, reason = REASON): MResult => io.conclude(reason, evalOwned(io.log()), waits, stoppedAt);
  const interval = SAMPLE_INTERVAL_SECONDS * 1000;

  const o1 = await io.proposal("owned-1", "owned", "one", "yes");
  if (o1.done === null || o1.rec === null || typeof o1.rec.pullRequestNumber !== "number") return fail("the first owned dispatch produced no pull request record", { commands: io.commands() });
  const pr = o1.rec.pullRequestNumber;
  io.setId("OWNED_PR", pr);
  const head1 = str(o1.rec.resultingHead);
  waits.push(await io.waitChecks("owned-1", head1));
  const first = await io.collectHead("owned-1", pr, head1);
  if (!first.success) return stop("required checks on H1 are not green");
  waits.push(await io.samplePhase("owned:phase-1", pr, first.at));

  const o2 = await io.proposal("owned-2", "owned", "one", "no");
  if (o2.done === null) return stop("the second owned dispatch was not accepted", "the second owned dispatch was not accepted");
  await io.readPull("owned-2.pr", pr);
  const completedAt = completionOf(io.log(), "owned-2");
  const disabledWait = await waitFor<null>({
    name: "owned:request-disabled-visible",
    measures: "seconds from the completion of the second dispatch run until a timeline read shows autoMergeRequest null on H1",
    intervalMs: interval,
    bound: "reporting",
    clock: io.clock,
    probe: async () => {
      const startedAt = (io.clock?.now() ?? Date.now());
      return disabledProbe(await io.readTimeline(pr), head1, (startedAt - completedAt) / 1000);
    },
  });
  waits.push(disabledWait.wait);
  const approval = await approveWhenAllowed(io.log(), () => io.approve(pr, head1));
  if (!approval.approved) return stop("the approval gate refused", "the approval was not made: the second owned dispatch did not leave the request disabled on H1");
  if (approval.record.exit_code !== 0) return stop("the approval command failed", "the owner's approval command failed");
  const approved = await waitFor<number>({
    name: "owned:approval-visible",
    measures: "seconds from the completion of the approval command until a reviews read lists an APPROVED review by donbeave on H1",
    intervalMs: interval,
    bound: "reporting",
    clock: io.clock,
    probe: async () => {
      const rec = await io.readReviews(pr);
      return withValue(reviewVisibleProbe(pagesOf(parse(rec)), head1, "APPROVED"), Date.parse(rec.at));
    },
  });
  waits.push(approved.wait);
  if (approved.wait.outcome === "expired") return stop("the approval was not visible");
  waits.push(await io.sampleApprovedPhase(pr, approved.value, head1));

  const o3 = await io.proposal("owned-3", "owned", "three", "no");
  if (o3.done === null || o3.rec === null) return stop("the third owned dispatch was not accepted", "the third owned dispatch was not accepted");
  const head3 = str(o3.rec.resultingHead);
  io.recordHead(head3);
  const dismissed = await waitFor<number>({
    name: "owned:dismissal-visible",
    measures: "seconds from the completion of the third dispatch run until a reviews read lists the review by donbeave on H1 as DISMISSED",
    intervalMs: interval,
    bound: "reporting",
    clock: io.clock,
    probe: async () => {
      const rec = await io.readReviews(pr);
      return withValue(reviewVisibleProbe(pagesOf(parse(rec)), head1, "DISMISSED"), Date.parse(rec.at));
    },
  });
  waits.push(dismissed.wait);
  if (dismissed.wait.outcome === "expired") return stop("the dismissal was not visible");
  waits.push(await io.waitChecks("owned-3", head3));
  const third = await io.collectHead("owned-3", pr, head3);
  if (!third.success) return stop("required checks on H3 are not green");
  waits.push(await io.samplePhase("owned:phase-3", pr, Math.max(dismissed.value, third.at)));

  const predicates: Predicates = { ...evalOwned(io.log()) };
  const negative = await io.negativeControl(waits);
  Object.assign(predicates, negative.predicates);
  return io.conclude(REASON, predicates, waits, negative.complete ? null : "the negative control did not reach its administrator merge");
}
