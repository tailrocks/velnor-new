import { join } from "node:path";
import { fileURLToPath } from "node:url";

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type RecordJson = { [key: string]: Json };
type Check = { name: string; ok: boolean };

const root = new URL("./", import.meta.url);
const rawDir = new URL("raw/", root);
const rawPath = fileURLToPath(rawDir);
const checks: Check[] = [];
const plannedBranches = ["tap-experiment", "velnor/formula/fresh", "velnor/formula/rerun", "velnor/formula/strict-a", "velnor/formula/strict-b", "velnor/formula/owned", "velnor/formula/negative-control"];

function check(name: string, ok: boolean): void {
  checks.push({ name, ok });
}

function reportChecks(verdict: string): void {
  const failed = checks.filter((item) => !item.ok);
  if (failed.length > 0) {
    for (const item of failed) console.error(`evidence check failed: ${item.name}`);
    process.exitCode = 1;
    return;
  }
  console.log(`evidence ok ${verdict === "Verdict: PASS" ? "PASS" : "FAIL"}`);
}

function record(value: Json | undefined): RecordJson {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  return value;
}

function list(value: Json | undefined): Json[] {
  return Array.isArray(value) ? value : [];
}

function str(value: Json | undefined): string {
  return typeof value === "string" ? value : "";
}

function num(value: Json | undefined): number | undefined {
  return typeof value === "number" ? value : undefined;
}

function sorted(value: Json): Json {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== "object" || value === null) return value;
  return Object.fromEntries(Object.entries(value).sort(([a], [b]) => a.localeCompare(b)).map(([key, item]) => [key, sorted(item)]));
}

function equal(left: Json, right: Json): boolean {
  return JSON.stringify(sorted(left)) === JSON.stringify(sorted(right));
}

function flattenPages(value: Json): Json[] {
  return list(value).flatMap((page) => Array.isArray(page) ? page : [page]);
}

function workflowRunPages(value: Json): RecordJson[] {
  return list(value).flatMap((page) => list(record(page).workflow_runs)).map(record);
}

function apiObject(value: Json | undefined): RecordJson {
  if (Array.isArray(value)) return record(value[0]);
  return record(value);
}

function validTimestamp(value: Json | undefined): number | undefined {
  const parsed = Date.parse(str(value));
  return Number.isFinite(parsed) ? parsed : undefined;
}

function nonzeroExit(value: Json | undefined): boolean {
  return typeof value === "number" && Number.isInteger(value) && value !== 0;
}

function fullSha(value: Json | undefined): boolean {
  return /^[a-f0-9]{40}$/.test(str(value));
}

function gh(args: string[]): Json {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) throw new Error("GitHub state could not be read");
  return JSON.parse(result.stdout.toString()) as Json;
}

function ghMaybe(args: string[]): Json | null {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) return null;
  try {
    return JSON.parse(result.stdout.toString()) as Json;
  } catch {
    return null;
  }
}

function ghText(args: string[]): string | null {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) return null;
  return result.stdout.toString();
}

function normRuleset(value: Json): Json {
  const source = record(value);
  const refName = record(record(source.conditions).ref_name);
  const normalizedRules = list(source.rules).map((item) => {
    const rule = record(item);
    const parameters = record(rule.parameters);
    const cleaned: RecordJson = { ...parameters };
    delete cleaned.required_reviewers;
    delete cleaned.dismissal_restriction;
    delete cleaned.require_extra_approval_for_unattributed_changes;
    if (Array.isArray(cleaned.required_status_checks)) {
      cleaned.required_status_checks = [...cleaned.required_status_checks].sort((a, b) => str(record(a).context).localeCompare(str(record(b).context)));
    }
    return { type: rule.type ?? null, parameters: rule.parameters === null || rule.parameters === undefined ? null : cleaned } as Json;
  }).sort((a, b) => str(record(a).type).localeCompare(str(record(b).type)));
  return {
    name: source.name ?? null,
    target: source.target ?? null,
    enforcement: source.enforcement ?? null,
    bypass_actors: source.bypass_actors ?? null,
    ref_name: refName,
    rules: normalizedRules,
  };
}

function expectedRuleset(): Json {
  return {
    name: "tap-experiment",
    target: "branch",
    enforcement: "active",
    bypass_actors: [{ actor_id: 5, actor_type: "RepositoryRole", bypass_mode: "pull_request" }],
    conditions: { ref_name: { include: ["refs/heads/tap-experiment"], exclude: [] } },
    rules: [
      { type: "deletion" },
      { type: "non_fast_forward" },
      { type: "required_linear_history" },
      { type: "pull_request", parameters: { required_approving_review_count: 0, dismiss_stale_reviews_on_push: true, require_code_owner_review: true, require_last_push_approval: false, required_review_thread_resolution: false, allowed_merge_methods: ["squash"] } },
      { type: "required_status_checks", parameters: { strict_required_status_checks_policy: true, do_not_enforce_on_create: false, required_status_checks: [{ context: "Formula checks", integration_id: 15368 }, { context: "Other required", integration_id: 15368 }, { context: "DCO", integration_id: 974774 }] } },
    ],
  };
}

function hasRulesetPolicy(value: RecordJson): boolean {
  const ref = record(record(value.conditions).ref_name);
  return str(value.name) !== "" && str(value.target) !== "" && str(value.enforcement) !== "" &&
    Array.isArray(value.bypass_actors) && value.bypass_actors.every((actor) => {
      const { actor_id: id, actor_type: type, bypass_mode: mode } = record(actor);
      return (id === null || typeof id === "number" && Number.isSafeInteger(id)) && str(type) !== "" && str(mode) !== "";
    }) &&
    Array.isArray(ref.include) && ref.include.every((pattern) => typeof pattern === "string") &&
    Array.isArray(ref.exclude) && ref.exclude.every((pattern) => typeof pattern === "string") &&
    Array.isArray(value.rules) && value.rules.every((rule) => {
      const capture = record(rule);
      const params = record(capture.parameters);
      if (capture.type === "pull_request") {
        return typeof params.required_approving_review_count === "number" &&
          typeof params.dismiss_stale_reviews_on_push === "boolean" &&
          typeof params.require_code_owner_review === "boolean" &&
          Array.isArray(params.allowed_merge_methods);
      }
      if (capture.type === "required_status_checks") {
        return typeof params.strict_required_status_checks_policy === "boolean" &&
          Array.isArray(params.required_status_checks) &&
          params.required_status_checks.every((check) => str(record(check).context) !== "");
      }
      return str(capture.type) !== "";
    });
}

function checkRulesetCapture(value: RecordJson, recordedId: Json | undefined): void {
  const applicable = value.status === "pass" || recordedId !== undefined ||
    ["id", "created", "readback", "normalized_equal"].some((key) => Object.hasOwn(value, key));
  if (!applicable) return;

  const created = record(value.created);
  const payload = record(value.payload);
  const readback = record(value.readback);
  const normalizedEqual = equal(normRuleset(payload), normRuleset(readback));
  const prRule = list(readback.rules).map(record).find((item) => item.type === "pull_request");
  const prParameters = record(prRule?.parameters);
  const reviewerDefaults = equal(prParameters.required_reviewers ?? [], []);
  const dismissalRestriction = prParameters.dismissal_restriction;
  const dismissalEnabled = record(dismissalRestriction).enabled;
  const defaultFieldsValid = (prParameters.required_reviewers == null || Array.isArray(prParameters.required_reviewers)) &&
    (dismissalRestriction == null || typeof dismissalRestriction === "object" && !Array.isArray(dismissalRestriction)) &&
    (dismissalEnabled == null || typeof dismissalEnabled === "boolean");
  const dismissalDefault = (dismissalEnabled ?? false) === false;
  const observed = record(value.observed);
  check("ruleset creation, readback and normalization are consistent",
    (value.status === "pass" || value.status === "fail") &&
    typeof recordedId === "number" && Number.isSafeInteger(recordedId) && recordedId > 0 &&
    value.id === recordedId && created.id === recordedId && readback.id === recordedId &&
    equal(payload, expectedRuleset()) && hasRulesetPolicy(created) && hasRulesetPolicy(readback) &&
    defaultFieldsValid && value.normalized_equal === normalizedEqual &&
    (value.status !== "pass" || equal(normRuleset(created), normRuleset(readback))) &&
    (observed.required_reviewers_empty === undefined || observed.required_reviewers_empty === reviewerDefaults) &&
    (observed.dismissal_restriction_disabled === undefined || observed.dismissal_restriction_disabled === dismissalDefault));
  check("ruleset measurement matches the normalized policy and review defaults",
    (value.status === "pass") === (normalizedEqual && reviewerDefaults && dismissalDefault));
}

function evidenceRecord(value: Json | undefined): RecordJson {
  if (typeof value !== "string") return record(value);
  try {
    const marker = /RECORD\s+(\{.*\})/.exec(value);
    return record(JSON.parse(marker?.[1] ?? value) as Json);
  } catch {
    return {};
  }
}

function pullRequest(value: Json | undefined): RecordJson {
  const source = record(value);
  const repository = record(record(source.data).repository);
  return record(repository.pullRequest ?? value);
}

function checkRunsOf(value: Json | undefined): RecordJson[] {
  if (Array.isArray(value)) return value.flatMap((page) => list(record(page).check_runs)).map(record);
  return list(record(value).check_runs).map(record);
}

function checkFresh(files: Record<string, RecordJson>, ids: RecordJson): void {
  const fresh = record(files["fresh.json"]?.observed);
  const pr = pullRequest(fresh.pull_request);
  const recordLine = evidenceRecord(fresh.record);
  const runs = list(fresh.workflow_runs).map(record);
  const checks = checkRunsOf(fresh.check_runs);
  const timeline = list(record(pr.timelineItems).nodes);
  const mergeCommit = apiObject(fresh.merge_commit);
  const proposalCommit = apiObject(fresh.proposal_commit);
  const expectedHead = ids.FRESH_HEAD;
  const required = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const namedChecks = required.map((wanted) => checks.find((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === expectedHead && item.conclusion === "success"));
  const completionTimes = namedChecks.map((item) => validTimestamp(item?.completed_at) ?? Number.NaN);
  const mergedAt = validTimestamp(pr.mergedAt) ?? Number.NaN;
  const lastCheck = Math.max(...completionTimes);
  const squashEvents = timeline.map(record).filter((item) => item.__typename === "AutoSquashEnabledEvent");
  const mergeEvents = timeline.map(record).filter((item) => item.__typename === "AutoMergeEnabledEvent");
  const typedActor = (actor: Json | undefined): boolean => {
    const value = record(actor);
    return (value.__typename === "Bot" && value.login === "tailrocks-lab-tap-bot") || (value.__typename === "User" && value.login === "tailrocks-lab-tap-bot[bot]");
  };
  const oneParent = list(mergeCommit.parents).length === 1;
  const mergedMessage = str(record(mergeCommit.commit).message);
  const proposalMessage = str(record(proposalCommit.commit).message);
  const proposalAuthor = record(record(proposalCommit.commit).author);
  const proposalCommitter = record(record(proposalCommit.commit).committer);
  const botEmail = str(proposalAuthor.email);
  const trailer = `Signed-off-by: tailrocks-lab-tap-bot[bot] <${botEmail}>`;
  const mergeOid = str(record(pr.mergeCommit).oid);
  const enabledBy = record(recordLine.enabledBy);
  check("fresh PR author and merge bot", record(pr.author).login === "tailrocks-lab-tap-bot[bot]" && record(pr.mergedBy).__typename === "Bot" && record(pr.mergedBy).login === "tailrocks-lab-tap-bot");
  const experimentRuns = runs.filter((run) => [".github/workflows/tap-experiment-check.yml", ".github/workflows/tap-experiment-other.yml"].includes(str(run.path).split("@")[0]) && run.event === "pull_request" && run.head_sha === expectedHead);
  const formulaRuns = experimentRuns.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-check.yml");
  const otherRuns = experimentRuns.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-other.yml");
  check("fresh pull-request runs", formulaRuns.length > 0 && otherRuns.length > 0 && experimentRuns.every((run) => run.status === "completed" && run.conclusion === "success"));
  check("fresh required checks and app identities", namedChecks.every((item) => item !== undefined && item.status === "completed" && item.conclusion === "success"));
  check("fresh auto-merge record", recordLine.path === "enabled" && recordLine.expectedHeadOid === expectedHead && recordLine.mergeMethod === "SQUASH" && recordLine.commitHeadline === "experiment fresh one" && recordLine.commitBody === trailer && enabledBy.__typename === "Bot" && enabledBy.login === "tailrocks-lab-tap-bot");
  check("fresh signed squash commit", oneParent && mergeOid === ids.FRESH_MERGE && mergedMessage.split("\n")[0] === "experiment fresh one" && mergedMessage.includes(trailer) && proposalMessage.split("\n")[0] === "experiment fresh one" && proposalMessage.includes(trailer) && proposalAuthor.name === "tailrocks-lab-tap-bot[bot]" && proposalCommitter.name === "tailrocks-lab-tap-bot[bot]" && proposalAuthor.email === botEmail && proposalCommitter.email === botEmail && /^[0-9]+\+tailrocks-lab-tap-bot\[bot\]@users\.noreply\.github\.com$/.test(botEmail));
  check("fresh bounded merge and actor", Number.isFinite(mergedAt) && Number.isFinite(lastCheck) && mergedAt >= lastCheck && mergedAt - lastCheck <= 600_000 && (squashEvents.some((event) => typedActor(event.actor)) || mergeEvents.some((event) => typedActor(event.enabler))));
  check("fresh has no human review", !timeline.map(record).some((item) => item.__typename === "PullRequestReview"));
}

function checkPassEvidence(files: Record<string, RecordJson>, ids: RecordJson): void {
  const status = (name: string): string => str(files[name]?.status);
  if (status("fresh.json") !== "pass") return;
  checkFresh(files, ids);
  if (status("rerun.json") !== "pass") return;

  const rerun = record(files["rerun.json"]?.observed);
  const a = record(rerun.a);
  const b = record(rerun.b);
  const c = record(rerun.c);
  const cRecord = evidenceRecord(c.record);
  const aRecord = evidenceRecord(a.record);
  const bRecord = evidenceRecord(b.record);
  const aPr = pullRequest(a.pull_request);
  const bPr = pullRequest(b.pull_request);
  const cPr = pullRequest(c.pull_request);
  const cEvents = list(cRecord.events).map(record);
  const disableIndex = cEvents.findIndex((event) => event.type === "disable_auto_merge" && event.outcome !== "skipped");
  const disabledReadIndex = cEvents.findIndex((event) => event.type === "read_after_disable" && pullRequest(event.read).autoMergeRequest === null);
  const pushIndex = cEvents.findIndex((event) => event.type === "push");
  const cChecks = checkRunsOf(c.check_runs);
  const aChecks = checkRunsOf(a.check_runs);
  const heldCheckFailed = aChecks.some((item) => item.name === "Other required" && record(item.app).id === 15368 && item.head_sha === aRecord.resultingHead && item.conclusion === "failure");
  const disableResponse = record(record(record(cEvents[disableIndex]?.response).data).disablePullRequestAutoMerge);
  const disabledRead = pullRequest(cEvents[disabledReadIndex]?.read);
  const cRequired = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const cRequiredGreen = cRequired.every((wanted) => cChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === cRecord.resultingHead && item.conclusion === "success"));
  check("rerun stable blocked proposal", aPr.number === bPr.number && aPr.headRefOid === bPr.headRefOid && aPr.title === bPr.title && aPr.state === "OPEN" && aPr.mergeStateStatus === "BLOCKED" && aRecord.path === "enabled" && bRecord.path === "none" && b.new_commit === false && heldCheckFailed);
  check("rerun same auto-merge request", equal(record(aPr.autoMergeRequest), record(bPr.autoMergeRequest)) && aRecord.resultingHead === bRecord.resultingHead);
  check("rerun disables before leased replacement", cRecord.leaseSha === aRecord.resultingHead && fullSha(cRecord.attemptedSha) && fullSha(cRecord.resultingHead) && cRecord.resultingHead !== aRecord.resultingHead && num(cEvents[pushIndex]?.exitCode) === 0 && disableIndex >= 0 && disabledReadIndex > disableIndex && pushIndex > disabledReadIndex && record(disableResponse.pullRequest).autoMergeRequest === null && disabledRead.autoMergeRequest === null);
  check("rerun merged new proposal", cPr.number === aPr.number && cPr.title === "experiment rerun three" && cPr.state === "MERGED" && validTimestamp(cPr.mergedAt) !== undefined && cRecord.path === "enabled" && cRecord.commitHeadline === "experiment rerun three" && cRequiredGreen && str(record(apiObject(c.merge_commit).commit).message).split("\n")[0] === "experiment rerun three");

  if (status("strict.json") !== "pass") return;
  const strict = record(files["strict.json"]?.observed);
  const strictA = record(strict.strict_a);
  const strictB = record(strict.strict_b);
  const strictAPr = pullRequest(strictA.pre_merge_pull_request);
  const strictBPr = pullRequest(strictB.pre_merge_pull_request);
  const strictBRecord = evidenceRecord(strictB.record);
  const strictAPreChecks = checkRunsOf(strictA.check_runs);
  const strictBPreChecks = checkRunsOf(strictB.check_runs_before_merge);
  const strictRequired = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const strictAClean = strictAPreChecks.length > 0 && strictRequired.every((wanted) => strictAPreChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === strictAPr.headRefOid && item.conclusion === "success"));
  const strictBClean = strictBPreChecks.length > 0 && strictRequired.every((wanted) => strictBPreChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === strictBPr.headRefOid && item.conclusion === "success"));
  const strictARecord = evidenceRecord(strictA.record);
  const strictAMergeResponse = record(record(list(strictARecord.events).map(record).find((item) => item.type === "merge_directly")).response);
  const strictAMergedPr = record(record(strictAMergeResponse.data).mergePullRequest).pullRequest;
  const strictBFinalPr = pullRequest(strictB.final_pull_request);
  const strictBChecks = checkRunsOf(strictB.check_runs_after_rebuild);
  const strictBGreen = strictRequired.every((wanted) => strictBChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === strictBRecord.resultingHead && item.conclusion === "success"));
  const strictBCommit = apiObject(gh(["api", `repos/tailrocks/velnor-lab/commits/${String(ids.STRICT_B_HEAD_NEW)}`]));
  const strictAFormula = ghMaybe(["api", `repos/tailrocks/velnor-lab/contents/Formula/strict-a.txt?ref=${String(ids.STRICT_A_MERGE)}`]);
  check("strict proposals clean from same base", strictAPr.state === "OPEN" && strictBPr.state === "OPEN" && strictAPr.mergeStateStatus === "CLEAN" && strictBPr.mergeStateStatus === "CLEAN" && fullSha(strictA.base_sha) && strictA.base_sha === strictB.base_sha && strictBClean && strictAClean);
  check("strict clean direct merge", strictARecord.path === "merged_directly" && validTimestamp(record(strictAMergedPr).mergedAt) !== undefined && record(strictAMergedPr).state === "MERGED" && record(record(strictAMergedPr).mergeCommit).oid === ids.STRICT_A_MERGE);
  check("strict stale queue rebuilt on live merged parent", strictB.old_head === strictBPr.headRefOid && strictBRecord.resultingHead === ids.STRICT_B_HEAD_NEW && fullSha(ids.STRICT_B_HEAD_NEW) && str(record(list(strictBCommit.parents)[0]).sha) === ids.STRICT_A_MERGE && record(strictAFormula).path === "Formula/strict-a.txt" && strictBRecord.path === "enabled" && strictBGreen && strictBFinalPr.state === "MERGED" && validTimestamp(strictBFinalPr.mergedAt) !== undefined);

  if (status("owned.json") !== "pass") return;
  const owned = record(files["owned.json"]?.observed);
  const ownedFirst = record(owned.owned_first);
  const ownedApproved = record(owned.owned_approved);
  const ownedStale = record(owned.owned_stale);
  const negative = record(owned.negative_control);
  const ownedFirstPr = pullRequest(ownedFirst.pull_request);
  const ownedFirstRecord = evidenceRecord(ownedFirst.record);
  const ownedFirstChecks = checkRunsOf(ownedFirst.check_runs);
  const waitSamples = list(ownedFirst.samples).map(record);
  const waitStartedAt = validTimestamp(ownedFirst.wait_started_at);
  const waitEndedAt = validTimestamp(ownedFirst.wait_ended_at);
  const ownedRequired = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const ownedRequiredChecks = ownedRequired.map((wanted) => ownedFirstChecks.filter((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === ownedFirstPr.headRefOid));
  const ownedCurrentChecks = ownedRequiredChecks.map((matching) => matching.length === 1 ? matching[0] : undefined);
  const lastOwnedCheck = Math.max(...ownedCurrentChecks.map((item) => validTimestamp(item?.completed_at) ?? Number.NaN));
  const waitStartOffset = waitStartedAt === undefined ? Number.NaN : waitStartedAt - lastOwnedCheck;
  const waitDuration = waitEndedAt === undefined || waitStartedAt === undefined ? Number.NaN : waitEndedAt - waitStartedAt;
  const ownedRequiredGreen = ownedCurrentChecks.every((item) => item !== undefined && item.status === "completed" && item.conclusion === "success");
  const ownedApprovedPr = pullRequest(ownedApproved.pull_request);
  const ownedStalePr = pullRequest(ownedStale.pull_request);
  const staleReviews = list(ownedStale.reviews).map(record);
  const approvalReviews = list(ownedApproved.reviews).map(record);
  const negativeRuns = list(negative.workflow_runs).map(record);
  const negativeJobsByRun = list(negative.jobs_by_run).map(record);
  const negativeChecks = checkRunsOf(negative.check_runs);
  const negativePrNumber = pullRequest(negative.pull_request).number;
  const belongsToNegativePr = (run: RecordJson): boolean => list(run.pull_requests).map(record).some((pr) => pr.number === negativePrNumber);
  const formulaRun = [...negativeRuns].filter((run) => run.path && str(run.path).split("@")[0] === ".github/workflows/tap-experiment-check.yml" && run.head_sha === negative.head_sha && run.event === "pull_request" && belongsToNegativePr(run)).sort((a, b) => str(b.created_at).localeCompare(str(a.created_at)))[0];
  const otherRun = [...negativeRuns].filter((run) => run.path && str(run.path).split("@")[0] === ".github/workflows/tap-experiment-other.yml" && run.head_sha === negative.head_sha && run.event === "pull_request" && belongsToNegativePr(run)).sort((a, b) => str(b.created_at).localeCompare(str(a.created_at)))[0];
  const formulaJobs = negativeJobsByRun.find((item) => item.run_id === formulaRun?.id);
  const markerRan = list(record(formulaJobs).jobs).map(record).some((job) => list(job.steps).map(record).some((step) => step.name === "Negative control verifier ran" && step.conclusion === "success"));
  const formulaCurrent = negativeChecks.some((item) => item.name === "Formula checks" && record(item.app).id === 15368 && item.head_sha === negative.head_sha && record(item.check_suite).id === formulaRun?.check_suite_id && item.conclusion === "success");
  const otherCurrent = negativeChecks.some((item) => item.name === "Other required" && record(item.app).id === 15368 && item.head_sha === negative.head_sha && record(item.check_suite).id === otherRun?.check_suite_id && item.conclusion === "success");
  const dcoChecks = negativeChecks.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === negative.head_sha);
  const dcoNewestId = Math.max(...dcoChecks.map((item) => num(item.id) ?? Number.NaN));
  const latestDco = dcoChecks.filter((item) => num(item.id) === dcoNewestId);
  const dcoCurrent = latestDco.length === 1 && latestDco[0]?.status === "completed" && latestDco[0]?.conclusion === "success";
  const negativePr = pullRequest(negative.pull_request);
  const newestRunsGreen = formulaRun !== undefined && otherRun !== undefined && [formulaRun, otherRun].every((run) => run.status === "completed" && run.conclusion === "success");
  check("code owner blocks owned proposal", ownedFirstRecord.path === "enabled" && ownedFirstRecord.expectedHeadOid === ownedFirstPr.headRefOid && waitSamples.length >= 2 && Number.isFinite(lastOwnedCheck) && Number.isFinite(waitStartOffset) && waitStartOffset >= 0 && Number.isFinite(waitDuration) && waitDuration >= 600_000 && waitSamples.every((sample) => sample.reviewDecision === "REVIEW_REQUIRED" && sample.mergeStateStatus === "BLOCKED" && sample.mergedAt === null) && ownedFirstPr.reviewDecision === "REVIEW_REQUIRED" && ownedFirstPr.mergeStateStatus === "BLOCKED" && ownedFirstPr.mergedAt === null && ownedRequiredGreen);
  const ownedApprovedRecord = evidenceRecord(ownedApproved.record);
  const ownedStaleRecord = evidenceRecord(ownedStale.record);
  check("stale approval dismissed", ownedApprovedPr.reviewDecision === "APPROVED" && ownedApprovedPr.state === "OPEN" && ownedApprovedPr.headRefOid === ownedFirstPr.headRefOid && approvalReviews.some((review) => review.state === "APPROVED" && (record(review.author).login === "donbeave" || record(review.user).login === "donbeave")) && ownedStalePr.reviewDecision === "REVIEW_REQUIRED" && fullSha(ownedApprovedPr.headRefOid) && fullSha(ownedStalePr.headRefOid) && ownedStalePr.headRefOid !== ownedApprovedPr.headRefOid && ownedApprovedRecord.path === "none" && ownedStaleRecord.path === "none" && staleReviews.some((review) => review.state === "DISMISSED" && (record(review.user).login === "donbeave" || record(review.author).login === "donbeave")));
  check("negative replacement verifier ran", markerRan && formulaRun !== undefined && formulaRun.status === "completed" && formulaRun.conclusion === "success");
  check("negative current required checks and block", formulaCurrent && otherCurrent && dcoCurrent && newestRunsGreen && negativePr.reviewDecision === "REVIEW_REQUIRED" && negativePr.mergeStateStatus === "BLOCKED");
  check("negative admin bypass merge", num(negative.admin_merge_exit_code) === 0 && pullRequest(negative.final_pull_request).state === "MERGED" && validTimestamp(pullRequest(negative.final_pull_request).mergedAt) !== undefined);

  if (status("direct.json") !== "pass") return;
  const direct = record(files["direct.json"]?.observed);
  const rulesetId = Number(ids.RULESET_ID);
  const appEvaluation = record(direct.app_rule_suite_detail);
  const ownerEvaluation = record(direct.owner_rule_suite_detail);
  const failedRule = (suite: RecordJson): RecordJson => list(suite.rule_evaluations).map(record).find((item) => item.rule_type === "pull_request" && item.result === "fail" && Number(record(item.rule_source).id) === rulesetId) ?? {};
  check("App direct push rejected by experiment ruleset", nonzeroExit(direct.app_push_exit_code) && fullSha(direct.app_base_before) && direct.app_base_before === direct.app_base_after && fullSha(direct.app_attempted_sha) && appEvaluation.result === "fail" && Object.keys(failedRule(appEvaluation)).length > 0 && flattenPages(direct.app_rule_suite_listing ?? null).map(record).some((item) => item.id === appEvaluation.id && item.ref === "refs/heads/tap-experiment" && item.before_sha === direct.app_base_before && item.after_sha === direct.app_attempted_sha));
  check("owner direct push rejected by experiment ruleset", nonzeroExit(direct.owner_push_exit_code) && fullSha(direct.owner_base_before) && direct.owner_base_before === direct.owner_base_after && fullSha(direct.owner_attempted_sha) && ownerEvaluation.result === "fail" && Object.keys(failedRule(ownerEvaluation)).length > 0 && flattenPages(direct.owner_rule_suite_listing ?? null).map(record).some((item) => item.id === ownerEvaluation.id && item.ref === "refs/heads/tap-experiment" && item.before_sha === direct.owner_base_before && item.after_sha === direct.owner_attempted_sha));
}

const firstDispatchArgv = [
  "gh", "api", "--include", "--method", "POST",
  "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches",
  "-f", "ref=main",
  "-f", "inputs[case]=fresh",
  "-f", "inputs[payload]=one",
  "-f", "inputs[automerge]=yes",
  "-F", "return_run_details=true",
  "-H", "X-GitHub-Api-Version: 2022-11-28",
];
const dispatchWaitMs = 900_000;

function firstDispatchInvocationMatches(observed: RecordJson): boolean {
  return equal(list(observed.argv), firstDispatchArgv);
}

function capturedHttpBody(stdout: string, status: number): unknown {
  const statusLine = /^HTTP\/\d+(?:\.\d+)? (\d{3})(?:[ \t][^\r\n]*)?\r?\n/.exec(stdout);
  if (statusLine?.[1] !== String(status)) return undefined;

  const response = stdout.slice(statusLine[0].length);
  const headerEnd = /\r?\n\r?\n/.exec(response);
  const capturedBody = response.trimStart().startsWith("{") ? response :
    headerEnd === null ? "" : response.slice(headerEnd.index + headerEnd[0].length);
  try {
    return JSON.parse(capturedBody);
  } catch {
    return undefined;
  }
}

function capturedHttpError(status: number, stdout: string, stderr: string): string | undefined {
  const captured = capturedHttpBody(stdout, status);
  if (typeof captured !== "object" || captured === null ||
    !("status" in captured) || captured.status !== String(status) ||
    !("message" in captured) || typeof captured.message !== "string" ||
    captured.message.trim() === "" || !stderr.includes(captured.message) ||
    !stderr.includes(`(HTTP ${status})`)) return undefined;
  return captured.message;
}

function dispatchRejectionCaptured(observed: RecordJson): boolean {
  const { body, exit_code: exitCode, http_status: status, stderr, stdout } = observed;
  if (!nonzeroExit(exitCode) || typeof stdout !== "string" ||
    typeof stderr !== "string" || stderr.trim() === "") return false;
  if (status === undefined || status === null) {
    return stdout.trim() === "" && (body === undefined || body === null) &&
      !/\bHTTP(?:\/\d+(?:\.\d+)?)? \d{3}\b/i.test(stderr);
  }
  if (typeof status !== "number" || !Number.isInteger(status) || status < 400 || status > 599) return false;

  const bodyRecord = record(body);
  const message = capturedHttpError(status, stdout, stderr);
  return message !== undefined && bodyRecord.status === String(status) && bodyRecord.message === message;
}

function dispatchAcceptedCapture(observed: RecordJson, firstRunId: number): boolean {
  const { body, exit_code: exitCode, http_status: status, stderr, stdout } = observed;
  if (status !== 200 || exitCode !== 0 || typeof stdout !== "string" || typeof stderr !== "string" ||
    /\(HTTP [45]\d{2}\)/i.test(stderr)) return false;

  const response = record(body);
  if (response.workflow_run_id !== firstRunId ||
    response.run_url !== `https://api.github.com/repos/tailrocks/velnor-lab/actions/runs/${firstRunId}` ||
    response.html_url !== `https://github.com/tailrocks/velnor-lab/actions/runs/${firstRunId}` ||
    observed.run_id !== undefined && observed.run_id !== firstRunId) return false;
  const captured = capturedHttpBody(stdout, status);
  return typeof captured === "object" && captured !== null &&
    "workflow_run_id" in captured && captured.workflow_run_id === firstRunId &&
    "run_url" in captured && captured.run_url === response.run_url &&
    "html_url" in captured && captured.html_url === response.html_url;
}

function captureTimestamp(value: Json | undefined): number | undefined {
  const timestamp = str(value);
  const match = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d{1,3}))?(Z|[+-]\d{2}:\d{2})$/.exec(timestamp);
  if (match === null) return undefined;
  const parsed = Date.parse(timestamp);
  const zone = match[3];
  const offset = zone === "Z" ? 0 : (zone.startsWith("-") ? -1 : 1) * (Number(zone.slice(1, 3)) * 60 + Number(zone.slice(4)));
  const canonical = `${match[1]}.${(match[2] ?? "").padEnd(3, "0")}Z`;
  return Number.isFinite(parsed) && new Date(parsed + offset * 60_000).toISOString() === canonical ? parsed : undefined;
}

type DispatchCapture =
  | { kind: "rejected" }
  | { kind: "terminal"; id: number; acceptedAt: number; terminalAt: number }
  | { kind: "missing"; id: number; acceptedAt: number };

function dispatchRunLookupArgs(id: number): string[] {
  return ["api", "--include", `repos/tailrocks/velnor-lab/actions/runs/${id}`];
}

function parseDispatchCapture(observed: RecordJson, firstRunId: Json | undefined, now: number): DispatchCapture | undefined {
  if (!firstDispatchInvocationMatches(observed)) return undefined;
  const claimsMissing = Object.hasOwn(observed, "missing_run");
  if (!claimsMissing && dispatchRejectionCaptured(observed)) {
    return firstRunId === undefined && observed.run_id === undefined && observed.accepted_at === undefined &&
      observed.terminal_at === undefined && observed.event === undefined && observed.head_sha === undefined &&
      observed.conclusion === undefined && observed.record_line === undefined &&
      (observed.dispatches === undefined || equal(observed.dispatches, [])) ? { kind: "rejected" } : undefined;
  }
  if (typeof firstRunId !== "number" || !Number.isSafeInteger(firstRunId) || firstRunId <= 0 ||
    !dispatchAcceptedCapture(observed, firstRunId)) return undefined;

  const acceptedAt = captureTimestamp(observed.accepted_at);
  if (acceptedAt === undefined) return undefined;
  if (!claimsMissing) {
    const terminalAt = captureTimestamp(observed.terminal_at);
    return terminalAt !== undefined && acceptedAt <= terminalAt && terminalAt <= now ?
      { kind: "terminal", id: firstRunId, acceptedAt, terminalAt } : undefined;
  }

  const missing = record(observed.missing_run);
  const checkedAt = captureTimestamp(missing.checked_at);
  if (checkedAt === undefined || checkedAt - acceptedAt < dispatchWaitMs || checkedAt > now ||
    observed.terminal_at !== undefined || observed.record_line !== undefined ||
    observed.conclusion !== undefined || observed.event !== undefined || observed.head_sha !== undefined ||
    observed.dispatches !== undefined && (!Array.isArray(observed.dispatches) || observed.dispatches.length > 0) ||
    !equal(list(missing.argv), ["gh", ...dispatchRunLookupArgs(firstRunId)]) ||
    missing.http_status !== 404 || !nonzeroExit(missing.exit_code) ||
    typeof missing.stdout !== "string" || typeof missing.stderr !== "string") return undefined;

  const message = capturedHttpError(404, missing.stdout, missing.stderr);
  const body = record(missing.body);
  if (message !== "Not Found" || body.status !== "404" || body.message !== message) return undefined;
  return { kind: "missing", id: firstRunId, acceptedAt };
}

function dispatchMeasurementMatches(capture: DispatchCapture | undefined, status: string, reason: string): boolean {
  const namesTimeout = /\b(?:timed out|timeout|expired wait|wait expired)\b/i.test(reason);
  switch (capture?.kind) {
    case "rejected": return status === "fail";
    case "missing": return status === "fail" &&
      (namesTimeout || /\b(?:missing (?:workflow )?run|run (?:(?:was )?missing|did not appear|never appeared))\b/i.test(reason));
    case "terminal": return capture.terminalAt - capture.acceptedAt <= dispatchWaitMs ?
      status === "pass" : status === "fail" && namesTimeout;
    default: return false;
  }
}

type DispatchRun = {
  status: string;
  createdAt: number;
  updatedAt: number | undefined;
  conclusion: string;
  headSha: string;
};
type DispatchRunLookup =
  | { kind: "missing" | "invalid" }
  | { kind: "found"; run: DispatchRun };

function parseDispatchRun(run: unknown, id: number, now: number): DispatchRun | undefined {
  if (typeof run !== "object" || run === null || !("id" in run) || run.id !== id ||
    !("event" in run) || run.event !== "workflow_dispatch" ||
    !("head_branch" in run) || run.head_branch !== "main" ||
    !("path" in run) || typeof run.path !== "string" ||
    !/^\.github\/workflows\/tap-experiment\.yml(?:@(?:refs\/heads\/)?main)?$/.test(run.path) ||
    !("status" in run) || typeof run.status !== "string" ||
    !("created_at" in run) || typeof run.created_at !== "string") return undefined;
  const createdAt = captureTimestamp(run.created_at);
  if (createdAt === undefined || createdAt > now) return undefined;
  const updatedAt = "updated_at" in run && typeof run.updated_at === "string" ? captureTimestamp(run.updated_at) : undefined;
  if ("updated_at" in run && (updatedAt === undefined || updatedAt < createdAt || updatedAt > now)) return undefined;
  if (!("head_sha" in run) || typeof run.head_sha !== "string" || !fullSha(run.head_sha)) return undefined;
  const conclusion = "conclusion" in run && typeof run.conclusion === "string" ? run.conclusion : "";
  if (run.status === "completed" && conclusion === "") return undefined;
  return { status: run.status, createdAt, updatedAt, conclusion, headSha: run.head_sha };
}

function lookupDispatchRun(id: number, now: number): DispatchRunLookup {
  const result = Bun.spawnSync({ cmd: ["gh", ...dispatchRunLookupArgs(id)], stdout: "pipe", stderr: "pipe" });
  const stdout = result.stdout.toString();
  if (result.exitCode !== 0) {
    return capturedHttpError(404, stdout, result.stderr.toString()) === "Not Found" ?
      { kind: "missing" } : { kind: "invalid" };
  }

  const run = parseDispatchRun(capturedHttpBody(stdout, 200), id, now);
  return run === undefined ? { kind: "invalid" } : { kind: "found", run };
}

function singleWorkflowRunPage(pages: Json): Json[] | undefined {
  if (!Array.isArray(pages) || pages.length !== 1) return undefined;
  const { workflow_runs: runs, total_count: count } = record(pages[0]);
  return Array.isArray(runs) && count === runs.length ? runs : undefined;
}

function dispatchRunMatchesCapture(observed: RecordJson, run: DispatchRun, recordRequired = false): boolean {
  return run.status === "completed" &&
    (observed.event === undefined || observed.event === "workflow_dispatch") &&
    (observed.head_sha === undefined || observed.head_sha === run.headSha) &&
    (observed.conclusion === undefined || observed.conclusion === run.conclusion) &&
    (observed.record_line === undefined ? !recordRequired : str(observed.record_line).startsWith("RECORD "));
}

function dispatchRunMatchesListing(run: DispatchRun, listed: DispatchRun | undefined): boolean {
  return listed !== undefined && run.createdAt === listed.createdAt && run.status === listed.status &&
    run.headSha === listed.headSha && run.conclusion === listed.conclusion;
}

function checkAdditionalDispatches(observed: RecordJson, firstRunId: number, createdRuns: number[], setupMergedAt: number | undefined, now: number): void {
  const ids = new Set([firstRunId]);
  const extra = observed.dispatches;
  const valid = extra === undefined || Array.isArray(extra) && extra.every((item) => {
    const entry = record(item);
    const id = num(entry.run_id);
    const acceptedAt = captureTimestamp(entry.accepted_at);
    const terminalAt = captureTimestamp(entry.terminal_at);
    if (id === undefined || !Number.isSafeInteger(id) || id <= 0 || ids.has(id) || !createdRuns.includes(id) ||
      entry.http_status !== 200 || str(entry.run_url) === "" || str(entry.html_url) === "" ||
      setupMergedAt === undefined || acceptedAt === undefined || terminalAt === undefined ||
      setupMergedAt >= acceptedAt || terminalAt < acceptedAt || terminalAt > now || terminalAt - acceptedAt > dispatchWaitMs) return false;
    ids.add(id);
    const run = parseDispatchRun(gh(["api", `repos/tailrocks/velnor-lab/actions/runs/${id}`]), id, now);
    return run !== undefined && setupMergedAt < run.createdAt && run.createdAt <= terminalAt &&
      dispatchRunMatchesCapture(entry, run, run.conclusion === "success");
  });
  check("additional dispatches have tracked bounded terminal results", valid);
}

function branchInventory(values: Json[]): RecordJson | undefined {
  const refs = new Set(plannedBranches.map((branch) => `refs/heads/${branch}`));
  const state: RecordJson = {};
  for (const value of values) {
    const ref = str(record(value).ref);
    if (ref === "") return undefined;
    if (!refs.has(ref)) continue;
    const sha = record(record(value).object).sha;
    if (!fullSha(sha) || Object.hasOwn(state, ref)) return undefined;
    state[ref] = sha;
  }
  return state;
}

function pullInventory(values: Json[]): RecordJson | undefined {
  const state: RecordJson = {};
  for (const value of values) {
    const pull = record(value);
    const head = record(pull.head);
    const base = record(pull.base);
    if (head.ref === undefined) return undefined;
    const headRef = str(head.ref);
    if (headRef !== "tap-experiment" && !headRef.startsWith("velnor/formula/") && base.ref !== "tap-experiment") continue;
    const id = num(pull.number);
    if (id === undefined || !Number.isSafeInteger(id) || id <= 0 || Object.hasOwn(state, id) ||
      str(base.ref) === "" || !fullSha(head.sha)) return undefined;
    state[id] = { head: headRef, base: base.ref, sha: head.sha };
  }
  return state;
}

function runInventory(values: Json[], now: number): RecordJson | undefined {
  const state: RecordJson = {};
  for (const value of values) {
    const id = num(record(value).id);
    if (id === undefined || !Number.isSafeInteger(id) || id <= 0 || Object.hasOwn(state, id)) return undefined;
    const run = parseDispatchRun(value, id, now);
    if (run === undefined) return undefined;
    state[id] = { created_at: run.createdAt, head_sha: run.headSha };
  }
  return state;
}

async function main(): Promise<void> {
  const required = ["dispatch.json", "fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json", "cleanup.json", "ruleset.json", "lab-before.json", "lab-after.json", "setup.json", "preflight.json"];
  const files: Record<string, RecordJson> = {};
  for (const name of required) files[name] = record(JSON.parse(await Bun.file(new URL(name, rawDir)).text()) as Json);

  const allowedIds = new Set(["PLAN_PR", "SETUP_PR", "SETUP_SHA", "RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"]);
  const ids: RecordJson = {};
  let idsValid = true;
  const idsText = await Bun.file(new URL("ids.env", rawDir)).text();
  for (const line of idsText.split(/\r?\n/).filter(Boolean)) {
    const match = /^([A-Z_]+)=([a-z0-9]+)$/.exec(line);
    if (match === null || !allowedIds.has(match[1]!) || match[1]! in ids) {
      idsValid = false;
      continue;
    }
    const key = match[1]!;
    const value = match[2]!;
    const isSha = key === "SETUP_SHA" || key === "NEG_HEAD" || key.endsWith("_HEAD") || key.endsWith("_HEAD_NEW") || key.endsWith("_MERGE");
    if (isSha ? !/^[a-f0-9]{40}$/.test(value) : !/^[1-9][0-9]*$/.test(value)) idsValid = false;
    ids[key] = isSha ? value : Number(value);
  }
  const mandatoryIds = ["PLAN_PR", "SETUP_PR", "SETUP_SHA"];
  check("ids.env contains only valid plan keys", idsValid && mandatoryIds.every((key) => ids[key] !== undefined) && ids.PLAN_PR === 3202 && ids.SETUP_PR === 414 && ids.SETUP_SHA === "5225112d5038a4b896c9d3d20deca59fd3c4fa20");
  const setupObserved = record(files["setup.json"].observed);
  const setupStatus = str(files["setup.json"].status);
  const setupWorkflowFiles = record(setupObserved.workflow_files);
  check("setup evidence is valid for its recorded outcome", setupStatus === "pass" ? setupObserved.workflow_ref === "main" && setupObserved.workflow_file === ".github/workflows/tap-experiment.yml" && setupObserved.setup_sha === ids.SETUP_SHA && fullSha(setupObserved.codeowners_commit) && fullSha(setupObserved.codeowners_blob) && equal(list(setupObserved.automerge_options) as Json, ["yes", "no"]) && equal(Object.keys(setupWorkflowFiles).sort() as Json, [".github/workflows/tap-experiment-check.yml", ".github/workflows/tap-experiment-other.yml"]) && fullSha(setupWorkflowFiles[".github/workflows/tap-experiment-check.yml"]) && fullSha(setupWorkflowFiles[".github/workflows/tap-experiment-other.yml"]) : ["fail", "not_run"].includes(setupStatus) && str(files["setup.json"].reason).length > 0);
  const beforeSettings = record(files["lab-before.json"].settings);
  const beforeActions = record(beforeSettings.actions);
  const expectedRulesets = ["lab-zigbuild-tags", "protect-main", "protect-tags", "release-tags-probe"];
  const preflightAborted = files["preflight.json"].status === "fail";
  const initialRuleNames = list(files["lab-before.json"].rulesets);
  const usualRuleNames = preflightAborted ? initialRuleNames.filter((name) => name !== "tap-experiment") : initialRuleNames;
  check("passed initial lab-state measurement matches expected baseline", str(files["lab-before.json"].status) !== "pass" || beforeSettings.allow_auto_merge === false && beforeSettings.default_branch === "main" && beforeSettings.delete_branch_on_merge === true && beforeSettings.visibility === "public" && beforeActions.enabled === true && beforeActions.allowed_actions === "all" && beforeActions.sha_pinning_required === false && equal(usualRuleNames, expectedRulesets));
  checkRulesetCapture(files["ruleset.json"], ids.RULESET_ID);
  const firstDispatch = record(files["dispatch.json"].observed);

  const allRawPaths = [...new Bun.Glob("**/*").scanSync({ cwd: rawPath, dot: true, onlyFiles: true })];
  let rawClean = true;
  let allJsonHaveStatus = true;
  let allRecordsHaveObserved = true;
  const secretLike = /(gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|Bearer\s+[A-Za-z0-9._~+/-]{20,}|(?:access[_-]?token|private[_-]?key|client[_-]?secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/-]{16,})/i;
  for (const path of allRawPaths) {
    const text = await Bun.file(join(rawPath, path)).text();
    rawClean &&= !secretLike.test(text);
    if (path.endsWith(".json")) {
      const value = record(JSON.parse(text) as Json);
      allJsonHaveStatus &&= ["pass", "fail", "not_run"].includes(str(value.status));
      allRecordsHaveObserved &&= Object.hasOwn(value, "observed");
    }
  }
  check("all raw evidence is credential-free", rawClean);
  check("every raw JSON record has status and observed", allJsonHaveStatus && allRecordsHaveObserved);

  const result = await Bun.file(new URL("result.md", root)).text();
  const verdictLines = result.split(/\r?\n/).filter((line) => line.startsWith("Verdict:"));
  check("exactly one valid verdict line", verdictLines.length === 1 && ["Verdict: PASS", "Verdict: FAIL"].includes(verdictLines[0]!));
  const verdict = verdictLines[0] ?? "";
  const status = (name: string): string => str(files[name]?.status);
  const now = Date.now();
  const dispatchStatus = status("dispatch.json");
  const dispatchCapture = dispatchStatus === "not_run" ? undefined : parseDispatchCapture(firstDispatch, ids.FIRST_RUN, now);
  const consistentDispatch = dispatchStatus === "not_run" ?
    ids.FIRST_RUN === undefined && Object.keys(firstDispatch).length === 0 :
    dispatchMeasurementMatches(dispatchCapture, dispatchStatus, str(files["dispatch.json"].reason));
  check("dispatch capture supports its recorded outcome", consistentDispatch);
  if (!consistentDispatch) {
    reportChecks(verdict);
    return;
  }
  const acceptedDispatch = dispatchCapture?.kind === "terminal" || dispatchCapture?.kind === "missing" ? dispatchCapture : undefined;
  const firstRunLookup = acceptedDispatch?.kind === "missing" ? lookupDispatchRun(acceptedDispatch.id, now) : undefined;
  const firstRun = acceptedDispatch?.kind === "terminal" ?
    parseDispatchRun(gh(["api", `repos/tailrocks/velnor-lab/actions/runs/${acceptedDispatch.id}`]), acceptedDispatch.id, now) :
    firstRunLookup?.kind === "found" ? firstRunLookup.run : undefined;
  const failures = required.filter((name) => status(name) === "fail");
  const notRun = required.filter((name) => status(name) === "not_run");
  const stageByFile: Record<string, number> = { "preflight.json": 1, "setup.json": 1, "ruleset.json": 1, "lab-before.json": 1, "dispatch.json": 2, "fresh.json": 3, "rerun.json": 4, "strict.json": 5, "owned.json": 6, "direct.json": 7, "lab-after.json": 8, "cleanup.json": 8 };
  const orderByFile: Record<string, number> = { "preflight.json": 1, "lab-before.json": 2, "setup.json": 3, "ruleset.json": 4, "dispatch.json": 5, "fresh.json": 6, "rerun.json": 7, "strict.json": 8, "owned.json": 9, "direct.json": 10, "lab-after.json": 11, "cleanup.json": 12 };
  const failedStages = required.filter((name) => status(name) === "fail").map((name) => stageByFile[name] ?? 0);
  const referencedFailures = notRun.every((name) => {
    const match = /measurement ([1-8]) failed/i.exec(str(files[name]?.reason));
    return match !== null && required.some((failedName) => status(failedName) === "fail" && stageByFile[failedName] === Number(match[1]) && (orderByFile[failedName] ?? 0) < (orderByFile[name] ?? 0));
  });
  check("not_run records name an earlier failed measurement", referencedFailures);
  const firstFailedOrder = Math.min(...failures.map((name) => orderByFile[name] ?? Number.POSITIVE_INFINITY));
  const snapshotFiles = preflightAborted ? ["lab-before.json", "lab-after.json", "cleanup.json"] : ["lab-after.json", "cleanup.json"];
  check("no later measurement passes after a failure", !Number.isFinite(firstFailedOrder) || !required.some((name) => !snapshotFiles.includes(name) && status(name) === "pass" && (orderByFile[name] ?? 0) > firstFailedOrder));
  check("failed records name the failed predicate", failures.every((name) => str(files[name]?.reason).length > 0) && (failures.length === 0 || failedStages.some((stage) => new RegExp(`Failed predicate: measurement ${stage}`, "i").test(result)) || /Failed predicate: cleanup/i.test(result)));

  const before = record(files["lab-before.json"]);
  const after = record(files["lab-after.json"]);
  const projection = (value: RecordJson): Json => ({ settings: value.settings ?? null, rulesets: value.rulesets ?? null });
  check("before and after settings projection match", equal(projection(before), projection(after)));

  const created = record(files["cleanup.json"].created);
  const createdBranches = list(created.branches).map(str);
  const createdPrs = list(created.prs).map((value) => Number(value));
  const createdRuns = list(created.runs).map((value) => Number(value));
  const runIdKeys = ["FIRST_RUN", "FRESH_RUN", "RERUN_RUN_C", "STRICT_A_RUN", "STRICT_B_RUN", "OWNED_RUN_STALE", "DIRECT_RUN"];
  const pullIdKeys = ["FRESH_PR", "RERUN_PR", "STRICT_A_PR", "STRICT_B_PR", "OWNED_PR", "NEG_PR"];
  const listedRunIds = runIdKeys.map((key) => Number(ids[key])).filter((value) => Number.isInteger(value) && value > 0);
  const listedPullIds = pullIdKeys.map((key) => Number(ids[key])).filter((value) => Number.isInteger(value) && value > 0);
  const rulesetIdConsistent = created.ruleset === null ? ids.RULESET_ID === undefined : ids.RULESET_ID === created.ruleset && files["ruleset.json"].id === created.ruleset;
  check("cleanup record names only this run's resources", rulesetIdConsistent && createdBranches.every((branch) => plannedBranches.includes(branch)) && new Set(createdBranches).size === createdBranches.length && createdPrs.every((value) => Number.isInteger(value) && value > 0) && createdRuns.every((value) => Number.isInteger(value) && value > 0) && listedRunIds.every((value) => createdRuns.includes(value)) && listedPullIds.every((value) => createdPrs.includes(value)));
  const preflight = record(files["preflight.json"].observed);
  const preflightRefs = record(preflight.branch_refs);
  const preflightStatus = str(files["preflight.json"].status);
  const initialTapRefs = preflightRefs["tap-experiment"];
  const initialFormulaRefs = preflightRefs["velnor/formula"];
  const initialBranches = Array.isArray(initialTapRefs) && Array.isArray(initialFormulaRefs) ?
    branchInventory([...initialTapRefs, ...initialFormulaRefs]) : undefined;
  const initialPulls = Array.isArray(preflight.open_experiment_pull_requests) ?
    pullInventory(preflight.open_experiment_pull_requests) : undefined;
  const initialRuns = Array.isArray(preflight.workflow_dispatch_runs) ?
    runInventory(preflight.workflow_dispatch_runs, now) : undefined;
  const initialRulesets = preflight.rulesets;
  const collisions = preflight.collisions;
  const hasCollision = Object.keys(initialBranches ?? {}).length > 0 || Object.keys(initialPulls ?? {}).length > 0 ||
    Object.keys(initialRuns ?? {}).length > 0 || list(initialRulesets).includes("tap-experiment");
  const noCreatedResources = created.ruleset === null && createdBranches.length === 0 && createdPrs.length === 0 && createdRuns.length === 0;
  check("preflight evidence identifies the baseline and its outcome",
    initialBranches !== undefined && initialPulls !== undefined && initialRuns !== undefined &&
    Array.isArray(collisions) && Array.isArray(initialRulesets) && equal(initialRulesets, list(before.rulesets)) &&
    equal(list(preflight.branches), plannedBranches) &&
    (preflight.ruleset_named_tap_experiment_absent === undefined ||
      preflight.ruleset_named_tap_experiment_absent === !initialRulesets.includes("tap-experiment")) &&
    preflight.initial_open_experiment_pull_requests === Object.keys(initialPulls).length &&
    preflight.initial_experiment_workflow_runs === Object.keys(initialRuns).length &&
    (preflightStatus === "pass" ? collisions.length === 0 && !hasCollision :
      preflightStatus === "fail" && collisions.length > 0 && hasCollision && noCreatedResources));

  const liveRulePages = gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100"]);
  const liveRulesets = flattenPages(liveRulePages).map(record);
  const repo = record(gh(["api", "repos/tailrocks/velnor-lab"]));
  const actions = record(gh(["api", "repos/tailrocks/velnor-lab/actions/permissions"]));
  const liveSettings = { allow_auto_merge: repo.allow_auto_merge ?? null, default_branch: repo.default_branch ?? null, delete_branch_on_merge: repo.delete_branch_on_merge ?? null, visibility: repo.visibility ?? null, actions } as Json;
  const recordedSettings = record(after.settings);
  check("live settings restored", equal(liveSettings, recordedSettings));
  const beforeRuleNames = list(before.rulesets);
  const afterRuleNames = list(after.rulesets);
  check("created ruleset is absent and the baseline rulesets are retained",
    !liveRulesets.some((item) => ids.RULESET_ID !== undefined && item.id === ids.RULESET_ID) &&
    equal(beforeRuleNames, afterRuleNames) && equal(afterRuleNames, liveRulesets.map((item) => item.name)));

  const liveBranchRefs: Json[] = [];
  let liveRefsValid = true;
  for (const branch of plannedBranches) {
    const refs = gh(["api", `repos/tailrocks/velnor-lab/git/matching-refs/heads/${branch}`]);
    liveRefsValid &&= Array.isArray(refs) && refs.every((item) => str(record(item).ref) !== "");
    liveBranchRefs.push(...list(refs).filter((item) => record(item).ref === `refs/heads/${branch}`));
  }
  const liveBranches = branchInventory(liveBranchRefs);
  const exactBranchesLeft = createdBranches.filter((branch) => Object.hasOwn(liveBranches ?? {}, `refs/heads/${branch}`)).length;
  const branchesRestored = liveRefsValid && liveBranches !== undefined && initialBranches !== undefined &&
    equal(liveBranches, initialBranches);
  check("created branches are absent and the baseline refs are preserved",
    branchesRestored && exactBranchesLeft === 0 && files["cleanup.json"].branches_left === exactBranchesLeft);

  const livePullPages = gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls?state=open&per_page=100"]);
  const livePulls = Array.isArray(livePullPages) && livePullPages.length > 0 && livePullPages.every(Array.isArray) ?
    pullInventory(flattenPages(livePullPages)) : undefined;
  check("open experiment pull requests match the baseline",
    livePulls !== undefined && initialPulls !== undefined && equal(livePulls, initialPulls));
  let recordedPullsClosed = true;
  for (const number of createdPrs) recordedPullsClosed &&= record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${number}`])).state === "closed";
  check("every recorded pull request is closed", recordedPullsClosed && equal(list(files["cleanup.json"].prs_closed).map(Number) as Json, createdPrs.slice().sort((a, b) => a - b) as Json));

  let recordedRunsTerminal = true;
  const runsCancelled = list(files["cleanup.json"].runs_cancelled).map(Number);
  for (const id of createdRuns) {
    if (id === acceptedDispatch?.id) {
      recordedRunsTerminal &&= firstRun?.status === "completed" ||
        firstRunLookup?.kind === "missing" && !runsCancelled.includes(id);
    } else {
      recordedRunsTerminal &&= record(gh(["api", `repos/tailrocks/velnor-lab/actions/runs/${id}`])).status === "completed";
    }
  }
  check("every recorded probe run is terminal or verified absent", recordedRunsTerminal && files["cleanup.json"].runs_terminal === true && runsCancelled.every((id) => createdRuns.includes(id)));
  const cleanupOkay = files["cleanup.json"].ruleset_deleted === true && files["cleanup.json"].preexisting_untouched === true && files["cleanup.json"].runs_terminal === true && exactBranchesLeft === 0 && branchesRestored && createdPrs.length === list(files["cleanup.json"].prs_closed).length;
  check("cleanup predicates are true", cleanupOkay && (status("cleanup.json") === "pass" || verdict === "Verdict: FAIL"));
  check("verdict matches recorded failure state", verdict === "Verdict: PASS" ? failures.length === 0 && notRun.length === 0 && cleanupOkay : failures.length > 0 || !cleanupOkay);

  const plan = record(gh(["api", `repos/tailrocks/velnor-new/pulls/${ids.PLAN_PR}`]));
  const setup = record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${ids.SETUP_PR}`]));
  const planMergedAt = validTimestamp(plan.merged_at);
  const setupMergedAt = validTimestamp(setup.merged_at);
  check("preregistration and setup merged in order", planMergedAt !== undefined && setupMergedAt !== undefined && planMergedAt < setupMergedAt && str(setup.merge_commit_sha) === ids.SETUP_SHA);
  const workflowPages = gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100"]);
  const workflowPagesValid = Array.isArray(workflowPages) && workflowPages.length > 0 &&
    workflowPages.every((page) => Array.isArray(record(page).workflow_runs));
  check("experiment workflow runs were listed successfully", workflowPagesValid);
  const workflowRuns = workflowRunPages(workflowPages);
  const experimentRuns = workflowRuns.filter((run) => str(run.path).split("@")[0].endsWith("tap-experiment.yml") || str(record(run.workflow).path).split("@")[0].endsWith("tap-experiment.yml"));
  const earliest = [...experimentRuns].sort((left, right) => str(left.created_at).localeCompare(str(right.created_at)))[0];
  if (acceptedDispatch !== undefined) {
    check("the dispatch and run follow preregistration and setup", setupMergedAt !== undefined &&
      setupMergedAt < acceptedDispatch.acceptedAt && (firstRun === undefined || setupMergedAt < firstRun.createdAt));
  }
  if (acceptedDispatch?.kind === "missing") {
    check("missing dispatch cleanup tracks only its accepted run", createdRuns.length === 1 && createdRuns[0] === acceptedDispatch.id);
    const runs = singleWorkflowRunPage(workflowPages);
    if (firstRunLookup?.kind === "missing") {
      check("missing dispatch run remains absent from the workflow listing", runs?.length === 0);
    } else {
      const listed = runs?.length === 1 ? parseDispatchRun(runs[0], acceptedDispatch.id, now) : undefined;
      check("a run found after its missing-run observation agrees with live workflow data",
        firstRun !== undefined && dispatchRunMatchesCapture(firstDispatch, firstRun) && dispatchRunMatchesListing(firstRun, listed));
    }
  } else if (acceptedDispatch?.kind === "terminal") {
    const listed = parseDispatchRun(earliest, acceptedDispatch.id, now);
    const deadline = acceptedDispatch.acceptedAt + dispatchWaitMs;
    check("first dispatch reached the reported terminal result on the planned run",
      firstRun !== undefined &&
      dispatchRunMatchesCapture(firstDispatch, firstRun, acceptedDispatch.terminalAt <= deadline && firstRun.conclusion === "success") &&
      dispatchRunMatchesListing(firstRun, listed) && firstRun.createdAt <= acceptedDispatch.terminalAt &&
      (acceptedDispatch.terminalAt <= deadline || firstRun.updatedAt === undefined || firstRun.updatedAt > deadline));
    if (dispatchStatus === "pass") checkAdditionalDispatches(firstDispatch, acceptedDispatch.id, createdRuns, setupMergedAt, now);
    else check("a first dispatch timeout has no later dispatch captures", firstDispatch.dispatches === undefined || equal(firstDispatch.dispatches, []));
  } else {
    const liveRuns = runInventory(workflowRuns, now);
    check("workflow runs match the baseline when none were accepted", verdict !== "Verdict: PASS" &&
      liveRuns !== undefined && initialRuns !== undefined && equal(liveRuns, initialRuns) && createdRuns.length === 0 &&
      (dispatchStatus === "fail" || dispatchStatus === "not_run"));
  }

  checkPassEvidence(files, ids);
  if (verdict === "Verdict: PASS") {
    check("all measurements pass", required.every((name) => status(name) === "pass"));
    const passIds = ["RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"];
    check("PASS has every plan-required resource ID", passIds.every((key) => ids[key] !== undefined));
    const freshPr = pullRequest(record(files["fresh.json"].observed).pull_request);
    const freshRecord = evidenceRecord(record(files["fresh.json"].observed).record);
    const rerunObserved = record(files["rerun.json"].observed);
    const strictObserved = record(files["strict.json"].observed);
    const ownedObserved = record(files["owned.json"].observed);
    const negativeObserved = record(ownedObserved.negative_control);
    const directObserved = record(files["direct.json"].observed);
    check("plan IDs match recorded observations", freshPr.number === ids.FRESH_PR && freshRecord.resultingHead === ids.FRESH_HEAD && record(freshPr.mergeCommit).oid === ids.FRESH_MERGE && pullRequest(record(rerunObserved.a).pull_request).number === ids.RERUN_PR && Number(record(rerunObserved.c).run_id) === ids.RERUN_RUN_C && pullRequest(record(strictObserved.strict_a).pre_merge_pull_request).number === ids.STRICT_A_PR && Number(record(strictObserved.strict_a).run_id) === ids.STRICT_A_RUN && record(strictObserved.strict_a).merge_commit_sha === ids.STRICT_A_MERGE && pullRequest(record(strictObserved.strict_b).pre_merge_pull_request).number === ids.STRICT_B_PR && Number(record(strictObserved.strict_b).run_id) === ids.STRICT_B_RUN && evidenceRecord(record(strictObserved.strict_b).record).resultingHead === ids.STRICT_B_HEAD_NEW && pullRequest(record(ownedObserved.owned_first).pull_request).number === ids.OWNED_PR && Number(record(ownedObserved.owned_stale).run_id) === ids.OWNED_RUN_STALE && pullRequest(negativeObserved.pull_request).number === ids.NEG_PR && negativeObserved.head_sha === ids.NEG_HEAD && Number(directObserved.run_id) === ids.DIRECT_RUN);
    const livePr = (id: Json): RecordJson => record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${String(id)}`]));
    const liveFreshPr = livePr(ids.FRESH_PR);
    const liveRerunPr = livePr(ids.RERUN_PR);
    const liveStrictAPr = livePr(ids.STRICT_A_PR);
    const liveStrictBPr = livePr(ids.STRICT_B_PR);
    const liveOwnedPr = livePr(ids.OWNED_PR);
    const liveNegativePr = livePr(ids.NEG_PR);
    check("live pull requests agree with recorded merges", liveFreshPr.state === "closed" && liveFreshPr.merged_at !== null && record(liveFreshPr.head).sha === ids.FRESH_HEAD && liveFreshPr.merge_commit_sha === ids.FRESH_MERGE && liveRerunPr.state === "closed" && liveRerunPr.merged_at !== null && liveStrictAPr.state === "closed" && liveStrictAPr.merge_commit_sha === ids.STRICT_A_MERGE && liveStrictBPr.state === "closed" && liveStrictBPr.merged_at !== null && liveOwnedPr.state === "closed" && liveOwnedPr.merged_at === null && liveNegativePr.state === "closed" && liveNegativePr.merged_at !== null && record(liveNegativePr.head).sha === ids.NEG_HEAD);
    const requiredHeads = [ids.FRESH_HEAD, evidenceRecord(record(rerunObserved.c).record).resultingHead, ids.STRICT_B_HEAD_NEW, pullRequest(record(ownedObserved.owned_first).pull_request).headRefOid, ids.NEG_HEAD].map(str);
    const requiredContexts = [{ name: "Formula checks", app: 15368 }, { name: "Other required", app: 15368 }, { name: "DCO", app: 974774 }];
    let liveRequiredChecks = true;
    for (const head of requiredHeads) {
      const checkData = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${head}/check-runs?per_page=100`]);
      const liveChecks = checkRunsOf(checkData);
      liveRequiredChecks &&= fullSha(head) && requiredContexts.every((wanted) => liveChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === head && item.status === "completed" && item.conclusion === "success"));
    }
    check("live required checks attached to every final head", liveRequiredChecks);
    let liveWorkflowRunsValid = true;
    for (const head of requiredHeads) {
      const runs = workflowRunPages(gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${head}&per_page=100`]));
      const experimentRuns = runs.filter((run) => [".github/workflows/tap-experiment-check.yml", ".github/workflows/tap-experiment-other.yml"].includes(str(run.path).split("@")[0]) && run.head_sha === head && run.event === "pull_request");
      const checkRuns = experimentRuns.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-check.yml");
      const otherRuns = experimentRuns.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-other.yml");
      liveWorkflowRunsValid &&= checkRuns.length > 0 && otherRuns.length > 0 && experimentRuns.every((run) => run.status === "completed" && run.conclusion !== "action_required");
    }
    check("live pull-request workflow runs match each recorded head", liveWorkflowRunsValid);
    const directEvidence = record(files["direct.json"].observed);
    const liveRuleSuites = flattenPages(gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100"])).map(record);
    const appSuiteId = num(record(directEvidence.app_rule_suite_detail).id);
    const ownerSuiteId = num(record(directEvidence.owner_rule_suite_detail).id);
    const liveAppSuite = appSuiteId === undefined ? {} : record(gh(["api", `repos/tailrocks/velnor-lab/rulesets/rule-suites/${appSuiteId}`]));
    const liveOwnerSuite = ownerSuiteId === undefined ? {} : record(gh(["api", `repos/tailrocks/velnor-lab/rulesets/rule-suites/${ownerSuiteId}`]));
    const suiteFailedFromRuleset = (suite: RecordJson): boolean => suite.result === "fail" && list(suite.rule_evaluations).map(record).some((item) => item.rule_type === "pull_request" && item.result === "fail" && record(item.rule_source).id === ids.RULESET_ID);
    check("live direct-push rule suites match experiment evidence", appSuiteId !== undefined && ownerSuiteId !== undefined && liveRuleSuites.some((item) => item.id === appSuiteId) && liveRuleSuites.some((item) => item.id === ownerSuiteId) && suiteFailedFromRuleset(liveAppSuite) && suiteFailedFromRuleset(liveOwnerSuite));
    const liveNegativeRuns = workflowRunPages(gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${String(ids.NEG_HEAD)}&per_page=100`]));
    const latestNegativeRun = (workflow: string): RecordJson | undefined => [...liveNegativeRuns].filter((run) => str(run.path).split("@")[0] === `.github/workflows/${workflow}` && run.head_sha === ids.NEG_HEAD && list(run.pull_requests).map(record).some((pr) => pr.number === ids.NEG_PR)).sort((left, right) => str(right.created_at).localeCompare(str(left.created_at)))[0];
    const liveFormulaRun = latestNegativeRun("tap-experiment-check.yml");
    const liveOtherRun = latestNegativeRun("tap-experiment-other.yml");
    const liveNegativeChecks = checkRunsOf(gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${String(ids.NEG_HEAD)}/check-runs?filter=all&per_page=100`]));
    const liveFormulaJobs = liveFormulaRun === undefined ? [] : list(gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs/${String(liveFormulaRun.id)}/jobs?per_page=100`])).flatMap((page) => list(record(page).jobs)).map(record);
    const liveMarker = liveFormulaJobs.some((job) => list(job.steps).map(record).some((step) => step.name === "Negative control verifier ran" && step.conclusion === "success"));
    const liveFormulaCheck = liveNegativeChecks.some((item) => item.name === "Formula checks" && record(item.app).id === 15368 && record(item.check_suite).id === liveFormulaRun?.check_suite_id && item.head_sha === ids.NEG_HEAD && item.status === "completed" && item.conclusion === "success");
    const liveOtherCheck = liveNegativeChecks.some((item) => item.name === "Other required" && record(item.app).id === 15368 && record(item.check_suite).id === liveOtherRun?.check_suite_id && item.head_sha === ids.NEG_HEAD && item.status === "completed" && item.conclusion === "success");
    const liveDcoChecks = liveNegativeChecks.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === ids.NEG_HEAD);
    const liveDcoNewestId = Math.max(...liveDcoChecks.map((item) => num(item.id) ?? Number.NaN));
    const liveLatestDco = liveDcoChecks.filter((item) => num(item.id) === liveDcoNewestId);
    const recordedNegativeChecks = checkRunsOf(record(ownedObserved.negative_control).check_runs);
    const recordedDcoChecks = recordedNegativeChecks.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === ids.NEG_HEAD);
    const recordedDcoNewestId = Math.max(...recordedDcoChecks.map((item) => num(item.id) ?? Number.NaN));
    const recordedLatestDco = recordedDcoChecks.filter((item) => num(item.id) === recordedDcoNewestId);
    const recordedLatestDcoId = recordedLatestDco.length === 1 ? num(recordedLatestDco[0]?.id) : undefined;
    check("live negative control uses latest runs, jobs and checks", liveFormulaRun?.status === "completed" && liveFormulaRun.conclusion === "success" && liveOtherRun?.status === "completed" && liveOtherRun.conclusion === "success" && liveMarker && liveFormulaCheck && liveOtherCheck && liveLatestDco.length === 1 && liveLatestDco[0]?.status === "completed" && liveLatestDco[0]?.conclusion === "success" && num(liveLatestDco[0]?.id) === recordedLatestDcoId);
    const negativeChecksCapture = record(record(ownedObserved.negative_control).pr_checks);
    let capturedPrChecks: Json = null;
    try {
      capturedPrChecks = JSON.parse(str(negativeChecksCapture.stdout)) as Json;
    } catch {
      capturedPrChecks = null;
    }
    check("negative control recorded the current pull-request check results", num(negativeChecksCapture.exit_code) === 0 && num(negativeChecksCapture.pull_request_number) === ids.NEG_PR && ["Formula checks", "Other required", "DCO"].every((name) => list(capturedPrChecks).some((item) => record(item).name === name && record(item).state === "SUCCESS")));
    let liveDispatchLogs = true;
    const measurementPairs: Array<{ id: number; record: RecordJson }> = [];
    const addPair = (value: Json | undefined): void => {
      const entry = record(value);
      const id = num(entry.run_id);
      const line = evidenceRecord(entry.record);
      if (id !== undefined && Object.keys(line).length > 0) measurementPairs.push({ id, record: line });
    };
    addPair(record(files["fresh.json"].observed));
    for (const name of ["a", "b", "c"]) addPair(record(rerunObserved[name]));
    const strictDispatches = list(strictObserved.dispatches).map(record);
    const ownedDispatches = list(ownedObserved.dispatches).map(record);
    for (const entry of strictDispatches) addPair(entry);
    for (const entry of ownedDispatches) addPair(entry);
    const strictNamedRunIds = [num(record(strictObserved.strict_a).run_id), num(record(strictObserved.strict_b).run_id)];
    const ownedNamedRunIds = [num(record(ownedObserved.owned_first).run_id), num(record(ownedObserved.owned_approved).run_id), num(record(ownedObserved.owned_stale).run_id)];
    const namedDispatchMatches = (entries: RecordJson[], snapshots: RecordJson[]): boolean => snapshots.every((snapshot) => {
      const id = num(snapshot.run_id);
      const matches = entries.filter((entry) => num(entry.run_id) === id);
      return id !== undefined && matches.length === 1 && equal(evidenceRecord(snapshot.record), evidenceRecord(matches[0]?.record));
    });
    liveDispatchLogs &&= strictDispatches.length === 4 && ownedDispatches.length === 3 && namedDispatchMatches(strictDispatches, [record(strictObserved.strict_a), record(strictObserved.strict_b)]) && namedDispatchMatches(ownedDispatches, [record(ownedObserved.owned_first), record(ownedObserved.owned_approved), record(ownedObserved.owned_stale)]);
    addPair(directObserved);
    const dispatchObserved = record(files["dispatch.json"].observed);
    const dispatchRecords = [
      { id: num(record(dispatchObserved.body).workflow_run_id), record: evidenceRecord(dispatchObserved.record_line) },
      ...list(dispatchObserved.dispatches).map((item) => ({ id: num(record(item).run_id), record: evidenceRecord(record(item).record_line) })),
    ];
    for (const entry of dispatchRecords) {
      if (entry.id === undefined || Object.keys(entry.record).length === 0) {
        liveDispatchLogs = false;
        continue;
      }
      const measured = measurementPairs.find((item) => item.id === entry.id);
      const log = ghText(["run", "view", String(entry.id), "--repo", "tailrocks/velnor-lab", "--log"]);
      const lines = (log ?? "").split(/\r?\n/).flatMap((line) => {
        const match = /\t(?:\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z )?(RECORD \{.*\})$/.exec(line);
        return match === null ? [] : [match[1]!];
      });
      const logRecord = lines[0];
      liveDispatchLogs &&= measured !== undefined && lines.length === 1 && !secretLike.test(logRecord ?? "") && equal(evidenceRecord(logRecord), entry.record) && equal(entry.record as Json, measured.record as Json);
    }
    const dispatchedIds = dispatchRecords.map((entry) => entry.id);
    const measuredIds = measurementPairs.map((entry) => entry.id);
    liveDispatchLogs &&= dispatchRecords.length === 12 && measurementPairs.length === 12 && dispatchedIds.every((id): id is number => id !== undefined) && new Set(dispatchedIds).size === 12 && new Set(measuredIds).size === 12 && dispatchedIds.every((id) => measuredIds.includes(id)) && measuredIds.every((id) => dispatchedIds.includes(id));
    check("live dispatch logs corroborate credential-free RECORD lines", liveDispatchLogs);
    const runKeys = ["FIRST_RUN", "FRESH_RUN", "RERUN_RUN_C", "STRICT_A_RUN", "STRICT_B_RUN", "OWNED_RUN_STALE", "DIRECT_RUN"];
    const idRuns = runKeys.map((key) => Number(ids[key])).filter((value) => Number.isInteger(value) && value > 0);
    const dispatches = list(record(files["dispatch.json"].observed).dispatches).map(record);
    const allDispatchRuns = [num(record(record(files["dispatch.json"].observed).body).workflow_run_id), ...dispatches.map((item) => num(item.run_id))].filter((value): value is number => value !== undefined);
    check("cleanup lists every identified and dispatched run", idRuns.every((id) => createdRuns.includes(id)) && allDispatchRuns.every((id) => createdRuns.includes(id)));
    const prKeys = ["FRESH_PR", "RERUN_PR", "STRICT_A_PR", "STRICT_B_PR", "OWNED_PR", "NEG_PR"];
    const idPrs = prKeys.map((key) => Number(ids[key])).filter((value) => Number.isInteger(value) && value > 0);
    check("cleanup lists every identified pull request", idPrs.every((id) => createdPrs.includes(id)));
  } else {
    check("FAIL has a named failed predicate", failures.length > 0 && (failedStages.some((stage) => new RegExp(`Failed predicate: measurement ${stage}`, "i").test(result)) || /Failed predicate: cleanup/i.test(result)));
  }

  reportChecks(verdict);
}

await main();
