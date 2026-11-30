import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";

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

function parseArchivedJson(source: string): Json {
  try {
    return JSON.parse(source) as Json;
  } catch {
    throw new Error("Archived evidence could not be parsed");
  }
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

function validItems(value: Json, key: "workflow_runs" | "check_runs" | "jobs"): boolean {
  if (!Array.isArray(value) || value.length === 0) return false;
  const pages = value.map(record);
  if (!pages.every((page) => Number.isSafeInteger(page.total_count) && num(page.total_count) !== undefined &&
    (num(page.total_count) ?? -1) >= 0 && Array.isArray(page[key]) &&
    list(page[key]).every((item) => typeof item === "object" && item !== null && !Array.isArray(item)))) return false;
  const total = num(pages[0]?.total_count);
  return total !== undefined && pages.every((page) => page.total_count === total) &&
    pages.flatMap((page) => list(page[key])).length === total &&
    (total === 0 ? pages.length === 1 : pages.every((page) => list(page[key]).length > 0));
}

function validWorkflowRunPages(value: Json): boolean {
  return validItems(value, "workflow_runs") && workflowRunPages(value).every((run) =>
    Number.isSafeInteger(run.id) && str(run.path) !== "" && fullSha(run.head_sha) && str(run.event) !== "" && str(run.status) !== "");
}

function validCheckRunPages(value: Json): boolean {
  return validItems(value, "check_runs") && checkRunsOf(value).every((run) =>
    Number.isSafeInteger(run.id) && str(run.name) !== "" && fullSha(run.head_sha) &&
    Number.isSafeInteger(record(run.app).id) && str(run.status) !== "");
}

function jobsOf(value: Json): RecordJson[] {
  return list(value).flatMap((page) => list(record(page).jobs)).map(record);
}

function validJobPages(value: Json): boolean {
  return validItems(value, "jobs") &&
    jobsOf(value).every((job) => Number.isSafeInteger(job.id) && Number.isSafeInteger(job.run_id) &&
      fullSha(job.head_sha) && str(job.status) !== "" && str(job.name) !== "");
}

function apiObject(value: Json | undefined): RecordJson {
  if (Array.isArray(value)) return record(value[0]);
  return record(value);
}

function nonzeroExit(value: Json | undefined): boolean {
  return typeof value === "number" && Number.isInteger(value) && value !== 0;
}

function fullSha(value: Json | undefined): boolean {
  return /^[a-f0-9]{40}$/.test(str(value));
}

function workflowPanelRevision(html: string, expectedPath: string): string | undefined {
  const divs: { start: number; contentStart: number; end: number }[] = [];
  const stack: { start: number; contentStart: number; panel: boolean }[] = [];
  for (const match of html.matchAll(/<div\b([^>]*)>|<\/div\s*>/gi)) {
    const token = match[0] ?? "";
    const offset = match.index ?? 0;
    if (/^<div\b/i.test(token)) {
      const classes = token.match(/\bclass\s*=\s*["']([^"']*)["']/i)?.[1]?.split(/\s+/) ?? [];
      stack.push({ start: offset, contentStart: offset + token.length, panel: classes.includes("Box") });
    } else {
      const opened = stack.pop();
      if (opened?.panel) divs.push({ start: opened.start, contentStart: opened.contentStart, end: offset });
    }
  }
  const headings = [...html.matchAll(/<h4\b[^>]*>\s*Workflow file for this run\s*<\/h4>/gi)];
  if (headings.length !== 1) return undefined;
  const headingOffset = headings[0]!.index ?? 0;
  const panels = divs.filter(({ start, end }) => start < headingOffset && end > headingOffset);
  panels.sort((left, right) => left.end - left.start - (right.end - right.start));
  if (panels.length === 0) return undefined;
  const panel = html.slice(panels[0]!.contentStart, panels[0]!.end);
  const hrefs = [...panel.matchAll(/<a\b([^>]*)>/gi)].map((match) => {
    const attrs = match[1] ?? "";
    const found = [...attrs.matchAll(/\bhref\s*=\s*(["'])(.*?)\1/gi)];
    return found.length === 1 ? found[0]![2] ?? "" : "";
  });
  const canonical = (href: string, kind: "blob" | "commit"): string | undefined => {
    const path = kind === "blob" ? `/blob/([a-f0-9]{40})/${expectedPath.replaceAll(".", "\\.")}` : `/commit/([a-f0-9]{40})`;
    const match = href.match(new RegExp(`^(?:https://github\\.com)?/tailrocks/velnor-lab${path}$`));
    return match?.[1];
  };
  const blobLinks = hrefs.filter((href) => href.includes("/tailrocks/velnor-lab/blob/"));
  const commitLinks = hrefs.filter((href) => href.includes("/tailrocks/velnor-lab/commit/"));
  if (blobLinks.length !== 1 || commitLinks.length !== 1) return undefined;
  const blob = canonical(blobLinks[0] ?? "", "blob");
  const commit = canonical(commitLinks[0] ?? "", "commit");
  return blob !== undefined && blob === commit ? commit : undefined;
}

function gh(args: string[]): Json {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) throw new Error("GitHub state could not be read");
  return JSON.parse(result.stdout.toString()) as Json;
}

function ghMaybe(args: string[]): Json | null {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) return null;
  try {
    return JSON.parse(result.stdout.toString()) as Json;
  } catch {
    return null;
  }
}

const expectedWorkflowBlobs: Record<string, string> = {
  ".github/workflows/tap-experiment.yml": "c7b0dce52b6ec54b4144e17e5ffe231c4be390f0",
  ".github/workflows/tap-experiment-check.yml": "843325810b33e2cd0609f6f0b3766386f820f734",
  ".github/workflows/tap-experiment-other.yml": "dbe603f161899faf4ab3269b5e360b53efa1dcfc",
};

function immutableWorkflowContent(run: RecordJson, expectedPath: string, expectedBlob?: string | null): string | undefined {
  const runId = num(run.id);
  if (runId === undefined || !Number.isSafeInteger(runId) || runId <= 0 || str(run.path).split("@")[0] !== expectedPath || run.run_attempt !== 1) return undefined;
  const before = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/actions/runs/${runId}`]) ?? null);
  const attributable = (candidate: RecordJson): boolean => candidate.id === runId && candidate.path === run.path && candidate.run_attempt === 1 &&
    Number.isSafeInteger(candidate.check_suite_id) && num(candidate.check_suite_id) !== undefined && (num(candidate.check_suite_id) ?? 0) > 0 &&
    candidate.head_sha === run.head_sha && candidate.event === run.event && (run.check_suite_id === null ? candidate.check_suite_id === undefined : candidate.check_suite_id === run.check_suite_id) &&
    equal(list(candidate.pull_requests), list(run.pull_requests));
  if (!attributable(before)) return undefined;
  const endpoint = `https://github.com/tailrocks/velnor-lab/actions/runs/${runId}/workflow`;
  const response = Bun.spawnSync({ cmd: ["curl", "--silent", "--show-error", "--max-redirs", "0", "--dump-header", "-", endpoint], env: { ...process.env }, stdout: "pipe", stderr: "pipe" });
  if (response.exitCode !== 0) return undefined;
  const output = response.stdout.toString();
  const separator = output.indexOf("\r\n\r\n");
  if (separator < 0) return undefined;
  const headers = output.slice(0, separator);
  if (!/^HTTP\/\d(?:\.\d)? 200\b/m.test(headers) || /^location:/im.test(headers)) return undefined;
  const html = output.slice(separator + 4);
  const revision = workflowPanelRevision(html, expectedPath);
  if (revision === undefined) return undefined;
  const content = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/contents/${expectedPath}?ref=${revision}`]) ?? null);
  const after = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/actions/runs/${runId}`]) ?? null);
  if (!attributable(after) || before.run_attempt !== after.run_attempt || before.head_sha !== after.head_sha || before.path !== after.path ||
    before.event !== after.event || before.check_suite_id !== after.check_suite_id || !equal(list(before.pull_requests), list(after.pull_requests)) ||
    content.path !== expectedPath || content.encoding !== "base64" ||
    expectedBlob !== null && content.sha !== (expectedBlob ?? expectedWorkflowBlobs[expectedPath]) || typeof content.content !== "string") return undefined;
  try {
    const encoded = str(content.content).replace(/\s/g, "");
    if (encoded.length === 0) return undefined;
    return atob(encoded);
  } catch {
    return undefined;
  }
}

function immutableWorkflowRevision(run: RecordJson, expectedPath: string): boolean {
  return immutableWorkflowContent(run, expectedPath) !== undefined;
}

function isUnknownRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function negativeFormulaSemantics(source: string): boolean {
  try {
    const parsed: unknown = Bun.YAML.parse(source);
    if (!isUnknownRecord(parsed)) return false;
    const workflow = parsed;
    const events = workflow.on;
    const jobs = workflow.jobs;
    if (typeof workflow.name !== "string" || Object.keys(workflow).sort().join(",") !== "jobs,name,on" ||
      !isUnknownRecord(events) || Object.keys(events).join(",") !== "pull_request") return false;
    const pullRequest = events.pull_request;
    if (!isUnknownRecord(pullRequest) || Object.keys(pullRequest).join(",") !== "branches" || !Array.isArray(pullRequest.branches) ||
      pullRequest.branches.length !== 1 || pullRequest.branches[0] !== "tap-experiment" ||
      !isUnknownRecord(jobs)) return false;
    const jobEntries = Object.entries(jobs);
    if (jobEntries.length !== 1 || !isUnknownRecord(jobEntries[0]?.[1])) return false;
    const job = jobEntries[0][1];
    if (job.name !== "Formula checks" || typeof job["runs-on"] !== "string" || job["runs-on"].length === 0 ||
      Object.keys(job).sort().join(",") !== "name,runs-on,steps" || !Array.isArray(job.steps) || job.steps.length !== 1) return false;
    const step = job.steps[0];
    return isUnknownRecord(step) &&
      Object.keys(step).sort().join(",") === "name,run" && step.name === "Negative control verifier ran" &&
      step.run === "echo negative-control-verifier-ran";
  } catch {
    return false;
  }
}

function ghText(args: string[]): string | null {
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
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

function measuredCommit(value: Json | undefined, sha: Json | undefined): RecordJson {
  const captured = apiObject(value);
  if (!fullSha(sha) || captured.sha !== sha) return {};
  const live = apiObject(gh(["api", `repos/tailrocks/velnor-lab/commits/${str(sha)}`]));
  const metadata = (commit: RecordJson): Json => {
    const data = record(commit.commit);
    return {
      sha: commit.sha ?? null,
      message: data.message ?? null,
      author: data.author ?? null,
      committer: data.committer ?? null,
      parents: list(commit.parents).map((parent) => record(parent).sha ?? null),
    };
  };
  return live.sha === sha && equal(metadata(captured), metadata(live)) ? captured : {};
}

function enabledBeforeChecks(time: Json | undefined, checks: Json | undefined, head: Json | undefined, number: Json | undefined): boolean {
  const enabledAt = captureTimestamp(time);
  const required = requiredChecks.map(({ name, app }) =>
    checkRunsOf(checks).filter((item) => item.name === name && record(item.app).id === app && item.head_sha === head));
  const runPages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${str(head)}&per_page=100`]);
  if (!validWorkflowRunPages(runPages)) return false;
  const runs = workflowRunPages(runPages);
  const other = runs.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-other.yml" && run.head_sha === head && run.event === "pull_request" && list(run.pull_requests).map(record).some((pr) => pr.number === number))
    .sort((a, b) => str(b.created_at).localeCompare(str(a.created_at)) || (num(b.id) ?? 0) - (num(a.id) ?? 0))[0];
  const designated = required[1]?.filter((item) => record(item.check_suite).id === other?.check_suite_id).sort((a, b) => (num(b.id) ?? 0) - (num(a.id) ?? 0))[0];
  return enabledAt !== undefined && required.every((matching) =>
    matching.length > 0 && matching.every((item) => item.status === "completed" && captureTimestamp(item.completed_at) !== undefined)) &&
    typeof other?.check_suite_id === "number" && designated !== undefined && (captureTimestamp(designated.completed_at) ?? Number.NEGATIVE_INFINITY) > enabledAt;
}

function selectedWorkflowRun(
  runs: Json | undefined,
  path: string,
  head: Json | undefined,
  number: Json | undefined,
): RecordJson | undefined {
  const runEvidence = runs ?? gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${str(head)}&per_page=100`]);
  const runList = Array.isArray(runEvidence) && list(runEvidence).every((item) => str(record(item).path) !== "") ?
    list(runEvidence).map(record) : validWorkflowRunPages(runEvidence) ? workflowRunPages(runEvidence) : [];
  const candidates = runList.filter((run) =>
    str(run.path).split("@")[0] === path && run.event === "pull_request" && run.head_sha === head &&
    list(run.pull_requests).map(record).some((pr) => pr.number === number) && Number.isSafeInteger(run.check_suite_id));
  if (candidates.length === 0) return undefined;
  return candidates.sort((left, right) =>
    str(right.created_at).localeCompare(str(left.created_at)) || (num(right.id) ?? 0) - (num(left.id) ?? 0))[0];
}

function selectedWorkflowCheck(
  checks: Json | undefined,
  runs: Json | undefined,
  path: string,
  name: string,
  head: Json | undefined,
  number: Json | undefined,
): RecordJson | undefined {
  const selected = selectedWorkflowRun(runs, path, head, number);
  if (selected === undefined) return undefined;
  const matching = checkRunsOf(checks).filter((item) => item.name === name && record(item.app).id === 15368 &&
    item.head_sha === head && record(item.check_suite).id === selected?.check_suite_id);
  return matching.length === 1 ? matching[0] : undefined;
}

function enableEvent(pr: RecordJson): Json | undefined {
  return list(record(pr.timelineItems).nodes).map(record).find((event) =>
    ["AutoSquashEnabledEvent", "AutoMergeEnabledEvent"].includes(str(event.__typename)) &&
    ((record(event.actor ?? event.enabler).__typename === "Bot" && record(event.actor ?? event.enabler).login === "tailrocks-lab-tap-bot") ||
      (record(event.actor ?? event.enabler).__typename === "User" && record(event.actor ?? event.enabler).login === "tailrocks-lab-tap-bot[bot]")))?.createdAt;
}

function appMerger(pr: RecordJson, live: RecordJson | undefined): boolean {
  const graphql = record(pr.mergedBy);
  const rest = record(live?.merged_by);
  return graphql.__typename === "Bot" && graphql.login === "tailrocks-lab-tap-bot" &&
    rest.type === "Bot" && rest.login === "tailrocks-lab-tap-bot[bot]";
}

function proposalDescendsFromSetup(head: Json | undefined): boolean {
  if (!fullSha(head)) return false;
  const commit = record(ghMaybe(["api", `repos/tailrocks/velnor-lab/commits/${str(head)}`]));
  const parents = list(commit.parents).map(record);
  const parent = parents[0]?.sha;
  if (commit.sha !== head || parents.length !== 1 || !fullSha(parent)) return false;
  const base = "48af9e9870beea1a74e55865af15df8cb836c15b";
  const comparison = record(ghMaybe(["api", `repos/tailrocks/velnor-lab/compare/${base}...${str(parent)}`]));
  return ["ahead", "identical"].includes(str(comparison.status)) && record(comparison.base_commit).sha === base &&
    record(comparison.merge_base_commit).sha === base;
}

function checkFresh(files: Record<string, RecordJson>, ids: RecordJson, livePulls: Map<number, RecordJson>): void {
  const fresh = record(files["fresh.json"]?.observed);
  const pr = pullRequest(fresh.pull_request);
  const recordLine = evidenceRecord(fresh.record);
  const runs = list(fresh.workflow_runs).map(record);
  const checks = checkRunsOf(fresh.check_runs);
  const timeline = list(record(pr.timelineItems).nodes);
  const mergeCommit = measuredCommit(fresh.merge_commit, ids.FRESH_MERGE);
  const proposalCommit = measuredCommit(fresh.proposal_commit, ids.FRESH_HEAD);
  check("fresh proposal descends from branch-only setup", proposalDescendsFromSetup(ids.FRESH_HEAD));
  const expectedHead = ids.FRESH_HEAD;
  const required = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const namedChecks = [
    selectedWorkflowCheck(fresh.check_runs, fresh.workflow_runs, checkWorkflowPaths[0]!, required[0]!.name, expectedHead, ids.FRESH_PR),
    selectedWorkflowCheck(fresh.check_runs, fresh.workflow_runs, checkWorkflowPaths[1]!, required[1]!.name, expectedHead, ids.FRESH_PR),
    checks.filter((item) => item.name === required[2]!.name && record(item.app).id === required[2]!.app && item.head_sha === expectedHead).length === 1 ?
      checks.find((item) => item.name === required[2]!.name && record(item.app).id === required[2]!.app && item.head_sha === expectedHead) : undefined,
  ];
  const completionTimes = namedChecks.map((item) => captureTimestamp(item?.completed_at) ?? Number.NaN);
  const mergedAt = captureTimestamp(pr.mergedAt) ?? Number.NaN;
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
  const live = typeof ids.FRESH_PR === "number" ? livePulls.get(ids.FRESH_PR) : undefined;
  const liveAuthor = record(live?.user);
  check("fresh PR author and merge bot", record(pr.author).login === "tailrocks-lab-tap-bot[bot]" && record(pr.mergedBy).__typename === "Bot" && record(pr.mergedBy).login === "tailrocks-lab-tap-bot" &&
    liveAuthor.type === "Bot" && liveAuthor.login === record(pr.author).login &&
    appMerger(pr, live));
  const experimentRuns = runs.filter((run) => [".github/workflows/tap-experiment-check.yml", ".github/workflows/tap-experiment-other.yml"].includes(str(run.path).split("@")[0]) && run.event === "pull_request" && run.head_sha === expectedHead);
  const formulaRuns = experimentRuns.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-check.yml");
  const otherRuns = experimentRuns.filter((run) => str(run.path).split("@")[0] === ".github/workflows/tap-experiment-other.yml");
  check("fresh pull-request runs", formulaRuns.length > 0 && otherRuns.length > 0 && experimentRuns.every((run) => run.status === "completed" && run.conclusion === "success"));
  check("fresh required checks and app identities", namedChecks.every((item) => item !== undefined && item.status === "completed" && item.conclusion === "success"));
  check("fresh auto-merge record", recordLine.path === "enabled" && recordLine.expectedHeadOid === expectedHead && recordLine.mergeMethod === "SQUASH" && recordLine.commitHeadline === "experiment fresh one" && recordLine.commitBody === trailer && enabledBy.__typename === "Bot" && enabledBy.login === "tailrocks-lab-tap-bot");
  check("fresh signed squash commit", oneParent && mergeOid === ids.FRESH_MERGE && mergedMessage.split("\n")[0] === "experiment fresh one" && mergedMessage.split("\n").includes(trailer) && proposalMessage.split("\n")[0] === "experiment fresh one" && proposalMessage.split("\n").includes(trailer) && proposalAuthor.name === "tailrocks-lab-tap-bot[bot]" && proposalCommitter.name === "tailrocks-lab-tap-bot[bot]" && proposalAuthor.email === botEmail && proposalCommitter.email === botEmail && /^[0-9]+\+tailrocks-lab-tap-bot\[bot\]@users\.noreply\.github\.com$/.test(botEmail));
  check("fresh bounded merge and actor", Number.isFinite(mergedAt) && Number.isFinite(lastCheck) && mergedAt >= lastCheck && mergedAt - lastCheck <= 600_000 && (squashEvents.some((event) => typedActor(event.actor)) || mergeEvents.some((event) => typedActor(event.enabler))));
  const reviews = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/pulls/${String(ids.FRESH_PR)}/reviews?per_page=100`]);
  const timelineReviews = timeline.map(record).filter((item) => item.__typename === "PullRequestReview");
  const liveReviews = flattenPages(reviews).map(record);
  const matchesReview = (event: RecordJson, review: RecordJson): boolean =>
    str(record(event.author).login).length > 0 && ["APPROVED", "CHANGES_REQUESTED", "COMMENTED", "DISMISSED"].includes(str(event.state)) &&
    record(event.author).login === record(review.user).login && event.state === review.state &&
    captureTimestamp(event.submittedAt) !== undefined && captureTimestamp(event.submittedAt) === captureTimestamp(review.submitted_at) && review.commit_id === expectedHead;
  const reviewGroups = timelineReviews.reduce((groups, event) => {
    const key = JSON.stringify([record(event.author).login, event.state, captureTimestamp(event.submittedAt)]);
    const group = groups.get(key) ?? [];
    group.push(event);
    groups.set(key, group);
    return groups;
  }, new Map<string, RecordJson[]>());
  const allocatedReviewIds = [...reviewGroups.values()].flatMap((events) => {
    const matching = liveReviews.filter((review) => record(review.user).type === "Bot" &&
      Number.isSafeInteger(review.id) && events.some((event) => matchesReview(event, review)));
    return matching.length === events.length && new Set(matching.map((review) => review.id)).size === matching.length ?
      matching.map((review) => review.id) : [];
  });
  check("fresh has no human review", allocatedReviewIds.length === timelineReviews.length &&
    new Set(allocatedReviewIds).size === allocatedReviewIds.length);
  check("fresh live reviews contain no human review before merge", Array.isArray(reviews) && reviews.length > 0 && reviews.every(Array.isArray) &&
    liveReviews.every((review) => record(review.user).type === "Bot" && typeof review.id === "number" && timelineReviews.some((event) => matchesReview(event, review)) ||
      (captureTimestamp(review.submitted_at) ?? Number.NEGATIVE_INFINITY) > mergedAt));
  check("fresh auto-merge precedes required checks", enabledBeforeChecks(enableEvent(pr), fresh.check_runs, expectedHead, ids.FRESH_PR));
}

type HeldProof = { kind: "unobserved" } | { kind: "run-only" } | {
  kind: "paired"; run: RecordJson; check: RecordJson; createdAt: number; startedAt: number; updatedAt: number;
};
type MeasuredPair = Pick<Extract<HeldProof, { kind: "paired" }>, "run" | "check" | "createdAt">;
type StrictProof = { formula: MeasuredPair; other: MeasuredPair } | undefined;
type NegativeProof = { formula?: RecordJson; other?: RecordJson };
type OwnedBaseWitness = { number: number; head: string; base: string };

function checkPassEvidence(files: Record<string, RecordJson>, ids: RecordJson, livePulls: Map<number, RecordJson>, held: HeldProof, strictProof: StrictProof, negativeProof: NegativeProof): void {
  const status = (name: string): string => str(files[name]?.status);
  if (status("fresh.json") !== "pass") return;
  checkFresh(files, ids, livePulls);
  if (status("rerun.json") !== "pass") return;

  const rerun = record(files["rerun.json"]?.observed);
  const a = record(rerun.a);
  const b = record(rerun.b);
  const c = record(rerun.c);
  const cRecord = evidenceRecord(c.record);
  const aRecord = evidenceRecord(a.record);
  const bRecord = evidenceRecord(b.record);
  check("rerun proposals descend from branch-only setup", [aRecord.resultingHead, cRecord.resultingHead].every(proposalDescendsFromSetup));
  const aPr = pullRequest(a.pull_request);
  const bPr = pullRequest(b.pull_request);
  const cPr = pullRequest(c.pull_request);
  const cEvents = list(cRecord.events).map(record);
  const disableIndex = cEvents.findIndex((event) => event.type === "disable_auto_merge" && event.outcome !== "skipped");
  const disabledReadIndex = cEvents.findIndex((event) => event.type === "read_after_disable" && pullRequest(event.read).autoMergeRequest === null);
  const pushIndex = cEvents.findIndex((event) => event.type === "push");
  const cChecks = checkRunsOf(c.check_runs);
  const aChecks = checkRunsOf(a.check_runs);
  const heldOtherRun = held.kind === "paired" ? held.run : undefined;
  const heldOther = held.kind === "paired" ? held.check : undefined;
  const heldCompletion = captureTimestamp(heldOther?.completed_at);
  const heldDispatches = list(record(files["dispatch.json"]?.observed).dispatches).map(record);
  const heldAcceptedAt = captureTimestamp(heldDispatches[0]?.accepted_at);
  const heldReleaseAt = captureTimestamp(heldDispatches[1]?.accepted_at);
  const heldEnabledAt = captureTimestamp(record(aPr.autoMergeRequest).enabledAt);
  const heldCreatedAt = held.kind === "paired" ? held.createdAt : undefined;
  const heldStartedAt = held.kind === "paired" ? held.startedAt : undefined;
  const heldUpdatedAt = held.kind === "paired" ? held.updatedAt : undefined;
  const heldCheckFailed = heldOther?.status === "completed" && heldOther.conclusion === "failure" && heldCompletion !== undefined &&
    heldOtherRun?.status === "completed" && heldOtherRun.conclusion === "failure" &&
    within(heldOtherRun.created_at, heldAcceptedAt ?? Number.NaN, heldReleaseAt ?? Number.NaN) &&
    heldCreatedAt !== undefined && heldStartedAt !== undefined && heldUpdatedAt !== undefined && heldEnabledAt !== undefined && heldAcceptedAt !== undefined && heldReleaseAt !== undefined &&
    heldAcceptedAt <= heldCreatedAt && heldCreatedAt <= heldStartedAt && heldStartedAt <= heldCompletion &&
    heldCompletion <= heldUpdatedAt && heldUpdatedAt <= heldReleaseAt && heldEnabledAt < heldCompletion;
  const disableResponse = record(record(record(cEvents[disableIndex]?.response).data).disablePullRequestAutoMerge);
  const disabledRead = pullRequest(cEvents[disabledReadIndex]?.read);
  const cRequired = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const cRequiredGreen = cRequired.every((wanted) => cChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === cRecord.resultingHead && item.conclusion === "success"));
  check("rerun stable blocked proposal", matchesPullSnapshot(aPr, ids.RERUN_PR, aRecord.resultingHead) && matchesPullSnapshot(bPr, ids.RERUN_PR, bRecord.resultingHead) && aPr.headRefOid === bPr.headRefOid && aPr.title === bPr.title && aPr.state === "OPEN" && aPr.mergeStateStatus === "BLOCKED" && aRecord.path === "enabled" && bRecord.path === "none" && b.new_commit === false && heldCheckFailed);
  const heldRequest = record(aPr.autoMergeRequest);
  check("rerun same auto-merge request", heldRequest.mergeMethod === "SQUASH" && heldRequest.commitHeadline === aPr.title &&
    equal(heldRequest, record(bPr.autoMergeRequest)) && aRecord.resultingHead === bRecord.resultingHead &&
    held.kind === "paired" && heldEnabledAt !== undefined && heldCompletion !== undefined && heldEnabledAt < heldCompletion &&
    requiredChecks.every(({ name, app }) => {
      const matching = aChecks.filter((item) => item.name === name && record(item.app).id === app && item.head_sha === aRecord.resultingHead);
      return matching.length > 0 && matching.every((item) => item.status === "completed" && captureTimestamp(item.completed_at) !== undefined);
    }));
  const disabledMutation = record(disableResponse.pullRequest);
  check("rerun disables before leased replacement", cRecord.leaseSha === aRecord.resultingHead &&
    fullSha(cRecord.attemptedSha) && cRecord.attemptedSha === cRecord.resultingHead && cRecord.resultingHead !== aRecord.resultingHead &&
    cEvents[pushIndex]?.exitCode === 0 && disableIndex >= 0 && disabledReadIndex > disableIndex && pushIndex > disabledReadIndex &&
    typeof ids.RERUN_PR === "number" && typeof disabledMutation.id === "string" && disabledMutation.id === livePulls.get(ids.RERUN_PR)?.node_id && disabledMutation.autoMergeRequest === null &&
    matchesPullSnapshot(disabledRead, ids.RERUN_PR, aRecord.resultingHead) && disabledRead.title === aPr.title && disabledRead.autoMergeRequest === null);
  const rerunCommit = measuredCommit(c.merge_commit, record(cPr.mergeCommit).oid);
  check("rerun merged new proposal", matchesPullSnapshot(cPr, ids.RERUN_PR, cRecord.resultingHead) && cPr.title === "experiment rerun three" && cPr.state === "MERGED" && captureTimestamp(cPr.mergedAt) !== undefined && cRecord.path === "enabled" && cRecord.expectedHeadOid === cRecord.resultingHead && cRecord.commitHeadline === "experiment rerun three" && appMerger(cPr, typeof ids.RERUN_PR === "number" ? livePulls.get(ids.RERUN_PR) : undefined) && cRequiredGreen && str(record(rerunCommit.commit).message).split("\n")[0] === "experiment rerun three");

  if (status("strict.json") !== "pass") return;
  const strict = record(files["strict.json"]?.observed);
  const strictA = record(strict.strict_a);
  const strictB = record(strict.strict_b);
  const strictAPr = pullRequest(strictA.pre_merge_pull_request);
  const strictBPr = pullRequest(strictB.pre_merge_pull_request);
  const strictBRecord = evidenceRecord(strictB.record);
  check("strict proposals descend from branch-only setup", [pullRequest(strictA.pre_merge_pull_request).headRefOid, pullRequest(strictB.pre_merge_pull_request).headRefOid, strictBRecord.resultingHead].every(proposalDescendsFromSetup));
  const strictAPreChecks = checkRunsOf(strictA.check_runs);
  const strictBPreChecks = checkRunsOf(strictB.check_runs_before_merge);
  const strictRequired = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const strictAClean = strictAPreChecks.length > 0 && [
    selectedWorkflowCheck(strictA.check_runs, strictA.workflow_runs, checkWorkflowPaths[0]!, "Formula checks", strictAPr.headRefOid, ids.STRICT_A_PR),
    selectedWorkflowCheck(strictA.check_runs, strictA.workflow_runs, checkWorkflowPaths[1]!, "Other required", strictAPr.headRefOid, ids.STRICT_A_PR),
  ].every((item) => item?.status === "completed" && item.conclusion === "success") &&
    strictAPreChecks.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === strictAPr.headRefOid && item.conclusion === "success").length === 1;
  const strictBClean = strictBPreChecks.length > 0 && [
    selectedWorkflowCheck(strictB.check_runs_before_merge, strictB.workflow_runs_before_merge, checkWorkflowPaths[0]!, "Formula checks", strictBPr.headRefOid, ids.STRICT_B_PR),
    selectedWorkflowCheck(strictB.check_runs_before_merge, strictB.workflow_runs_before_merge, checkWorkflowPaths[1]!, "Other required", strictBPr.headRefOid, ids.STRICT_B_PR),
  ].every((item) => item?.status === "completed" && item.conclusion === "success") &&
    strictBPreChecks.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === strictBPr.headRefOid && item.conclusion === "success").length === 1;
  const strictARecord = evidenceRecord(strictA.record);
  const strictAMergeResponse = record(record(list(strictARecord.events).map(record).find((item) => item.type === "merge_directly")).response);
  const strictAMergedPr = record(record(strictAMergeResponse.data).mergePullRequest).pullRequest;
  const strictBFinalPr = pullRequest(strictB.final_pull_request);
  check("strict-b live merger is the App", appMerger(strictBFinalPr, typeof ids.STRICT_B_PR === "number" ? livePulls.get(ids.STRICT_B_PR) : undefined));
  const strictBChecks = checkRunsOf(strictB.check_runs_after_rebuild);
  const strictBGreen = strictRequired.every((wanted) => strictBChecks.some((item) => item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === strictBRecord.resultingHead && item.conclusion === "success"));
  const strictBCommit = apiObject(gh(["api", `repos/tailrocks/velnor-lab/commits/${String(ids.STRICT_B_HEAD_NEW)}`]));
  const strictAFormula = ghMaybe(["api", `repos/tailrocks/velnor-lab/contents/Formula/strict-a.txt?ref=${String(ids.STRICT_A_MERGE)}`]);
  const strictBContentMatches = [strictB.old_head, ids.STRICT_B_HEAD_NEW].every((head) => {
    if (!fullSha(head)) return false;
    const content = record(ghMaybe(["api", `repos/tailrocks/velnor-lab/contents/Formula/strict-b.txt?ref=${str(head)}`]));
    return content.path === "Formula/strict-b.txt" && content.encoding === "base64" && str(content.content).replace(/\s/g, "") === "b25lCg==";
  });
  const initialParentsMatch = [strictAPr, strictBPr].every((pr) => {
    if (!fullSha(pr.headRefOid)) return false;
    const commit = apiObject(gh(["api", `repos/tailrocks/velnor-lab/commits/${str(pr.headRefOid)}`]));
    return commit.sha === pr.headRefOid && list(commit.parents).length === 1 && record(list(commit.parents)[0]).sha === strictA.base_sha;
  });
  check("strict proposals clean from same base", strictAPr.state === "OPEN" && strictBPr.state === "OPEN" && strictAPr.mergeStateStatus === "CLEAN" && strictBPr.mergeStateStatus === "CLEAN" && fullSha(strictA.base_sha) && strictA.base_sha === strictB.base_sha && initialParentsMatch && strictBClean && strictAClean);
  check("strict clean direct merge", strictARecord.path === "merged_directly" && captureTimestamp(record(strictAMergedPr).mergedAt) !== undefined && record(strictAMergedPr).state === "MERGED" && record(record(strictAMergedPr).mergeCommit).oid === ids.STRICT_A_MERGE);
  check("strict stale queue rebuilt on live merged parent", strictB.old_head === strictBPr.headRefOid && strictBRecord.leaseSha === strictB.old_head &&
    strictBRecord.resultingHead === ids.STRICT_B_HEAD_NEW && fullSha(ids.STRICT_B_HEAD_NEW) && strictBCommit.sha === ids.STRICT_B_HEAD_NEW &&
    list(strictBCommit.parents).length === 1 && str(record(list(strictBCommit.parents)[0]).sha) === ids.STRICT_A_MERGE && strictBRecord.expectedHeadOid === strictBRecord.resultingHead &&
    record(strictAFormula).path === "Formula/strict-a.txt" && strictBContentMatches && strictBRecord.path === "enabled" && strictBGreen &&
    strictBFinalPr.state === "MERGED" && captureTimestamp(strictBFinalPr.mergedAt) !== undefined &&
    strictProof !== undefined && (captureTimestamp(enableEvent(strictBFinalPr)) ?? Number.POSITIVE_INFINITY) < (captureTimestamp(strictProof.other.check.completed_at) ?? Number.NEGATIVE_INFINITY));

  if (status("owned.json") !== "pass") return;
  const owned = record(files["owned.json"]?.observed);
  const ownedFirst = record(owned.owned_first);
  const ownedApproved = record(owned.owned_approved);
  const ownedStale = record(owned.owned_stale);
  const negative = record(owned.negative_control);
  check("negative control descends from branch-only setup", proposalDescendsFromSetup(ids.NEG_HEAD));
  const ownedFirstPr = pullRequest(ownedFirst.pull_request);
  const ownedFirstRecord = evidenceRecord(ownedFirst.record);
  check("owned proposals descend from branch-only setup", [ownedFirstRecord.resultingHead, evidenceRecord(ownedStale.record).resultingHead].every(proposalDescendsFromSetup));
  const ownedFirstChecks = checkRunsOf(ownedFirst.check_runs);
  const ownedRequired = [
    { name: "Formula checks", app: 15368 },
    { name: "Other required", app: 15368 },
    { name: "DCO", app: 974774 },
  ];
  const ownedCurrentChecks = [
    selectedWorkflowCheck(ownedFirst.check_runs, ownedFirst.workflow_runs, checkWorkflowPaths[0]!, "Formula checks", ownedFirstPr.headRefOid, ids.OWNED_PR),
    selectedWorkflowCheck(ownedFirst.check_runs, ownedFirst.workflow_runs, checkWorkflowPaths[1]!, "Other required", ownedFirstPr.headRefOid, ids.OWNED_PR),
    ownedFirstChecks.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === ownedFirstPr.headRefOid).length === 1 ?
      ownedFirstChecks.find((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === ownedFirstPr.headRefOid) : undefined,
  ];
  const ownedRequiredGreen = ownedCurrentChecks.every((item) => item !== undefined && item.status === "completed" && item.conclusion === "success");
  const ownedApprovedPr = pullRequest(ownedApproved.pull_request);
  const ownedStalePr = pullRequest(ownedStale.pull_request);
  const staleReviews = list(ownedStale.reviews).map(record);
  const approvalReviews = list(ownedApproved.reviews).map(record);
  const negativeJobsByRun = list(negative.jobs_by_run).map(record);
  const negativeChecks = checkRunsOf(negative.check_runs);
  const formulaRun = negativeProof.formula;
  const otherRun = negativeProof.other;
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
  check("code owner blocks owned proposal", ownedFirstRecord.path === "enabled" && ownedFirstRecord.expectedHeadOid === ownedFirstPr.headRefOid && ownedFirstPr.reviewDecision === "REVIEW_REQUIRED" && ownedFirstPr.mergeStateStatus === "BLOCKED" && ownedFirstPr.mergedAt === null && ownedRequiredGreen);
  const ownedApprovedRecord = evidenceRecord(ownedApproved.record);
  const ownedStaleRecord = evidenceRecord(ownedStale.record);
  check("stale approval dismissed", ownedApprovedPr.autoMergeRequest === null && ownedApprovedPr.reviewDecision === "APPROVED" && ownedApprovedPr.state === "OPEN" && ownedApprovedPr.headRefOid === ownedFirstPr.headRefOid && approvalReviews.some((review) => review.state === "APPROVED" && (record(review.author).login === "donbeave" || record(review.user).login === "donbeave")) && ownedStalePr.reviewDecision === "REVIEW_REQUIRED" && fullSha(ownedApprovedPr.headRefOid) && fullSha(ownedStalePr.headRefOid) && ownedStalePr.headRefOid !== ownedApprovedPr.headRefOid && ownedApprovedRecord.path === "none" && ownedStaleRecord.path === "none" && staleReviews.some((review) => review.state === "DISMISSED" && (record(review.user).login === "donbeave" || record(review.author).login === "donbeave")));
  check("negative replacement verifier ran", markerRan && formulaRun !== undefined && formulaRun.status === "completed" && formulaRun.conclusion === "success");
  check("negative current required checks and block", formulaCurrent && otherCurrent && dcoCurrent && newestRunsGreen && negativePr.reviewDecision === "REVIEW_REQUIRED" && negativePr.mergeStateStatus === "BLOCKED");
  const negativeLive = typeof ids.NEG_PR === "number" ? livePulls.get(ids.NEG_PR) : undefined;
  check("negative admin bypass merge", record(negativeLive?.user).login === "donbeave" && record(negativeLive?.merged_by).login === "donbeave" && num(negative.admin_merge_exit_code) === 0 && pullRequest(negative.final_pull_request).state === "MERGED" && captureTimestamp(pullRequest(negative.final_pull_request).mergedAt) !== undefined);

  if (status("direct.json") !== "pass") return;
  const direct = record(files["direct.json"]?.observed);
  const rulesetId = Number(ids.RULESET_ID);
  const appEvaluation = record(direct.app_rule_suite_detail);
  const ownerEvaluation = record(direct.owner_rule_suite_detail);
  const failedRule = (suite: RecordJson): RecordJson => list(suite.rule_evaluations).map(record).find((item) => item.rule_type === "pull_request" && item.result === "fail" && Number(record(item.rule_source).id) === rulesetId) ?? {};
  check("App direct push rejected by experiment ruleset", nonzeroExit(direct.app_push_exit_code) && fullSha(direct.app_base_before) && direct.app_base_before === direct.app_base_after && fullSha(direct.app_attempted_sha) && appEvaluation.result === "fail" && Object.keys(failedRule(appEvaluation)).length > 0 && flattenPages(direct.app_rule_suite_listing ?? null).map(record).some((item) => item.id === appEvaluation.id && item.ref === "refs/heads/tap-experiment" && item.before_sha === direct.app_base_before && item.after_sha === direct.app_attempted_sha));
  check("owner direct push rejected by experiment ruleset", nonzeroExit(direct.owner_push_exit_code) && fullSha(direct.owner_base_before) && direct.owner_base_before === direct.owner_base_after && fullSha(direct.owner_attempted_sha) && ownerEvaluation.result === "fail" && Object.keys(failedRule(ownerEvaluation)).length > 0 && flattenPages(direct.owner_rule_suite_listing ?? null).map(record).some((item) => item.id === ownerEvaluation.id && item.ref === "refs/heads/tap-experiment" && item.before_sha === direct.owner_base_before && item.after_sha === direct.owner_attempted_sha));
}

const dispatchWaitMs = 900_000;
const dispatchPlan = [
  { file: "fresh.json", probe: "fresh", payload: "one", automerge: "yes", idKey: "FRESH_RUN" },
  { file: "rerun.json", probe: "rerun", payload: "hold", automerge: "yes", observation: "a" },
  { file: "rerun.json", probe: "rerun", payload: "hold", automerge: "yes", observation: "b" },
  { file: "rerun.json", probe: "rerun", payload: "three", automerge: "yes", observation: "c", idKey: "RERUN_RUN_C" },
  { file: "strict.json", probe: "strict-a", payload: "one", automerge: "no" },
  { file: "strict.json", probe: "strict-b", payload: "one", automerge: "no" },
  { file: "strict.json", probe: "strict-a", payload: "one", automerge: "yes", observation: "strict_a", idKey: "STRICT_A_RUN" },
  { file: "strict.json", probe: "strict-b", payload: "one", automerge: "yes", observation: "strict_b", idKey: "STRICT_B_RUN" },
  { file: "owned.json", probe: "owned", automerge: "yes", observation: "owned_first" },
  { file: "owned.json", probe: "owned", automerge: "no", observation: "owned_approved" },
  { file: "owned.json", probe: "owned", payload: "three", automerge: "no", observation: "owned_stale", idKey: "OWNED_RUN_STALE" },
  { file: "direct.json", probe: "direct-control", idKey: "DIRECT_RUN" },
];
type DispatchSlot = (typeof dispatchPlan)[number];

function dispatchInvocationMatches(observed: RecordJson, slot: DispatchSlot, ownedPayload: string | undefined): boolean {
  return (slot.payload === undefined ? ownedPayload === undefined ? ["one", "hold", "three"] : [ownedPayload] : [slot.payload]).some((payload) =>
    (slot.automerge === undefined ? ["yes", "no"] : [slot.automerge]).some((automerge) =>
      equal(observed.argv ?? null, [
        "gh", "api", "--include", "--method", "POST",
        "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches",
        "-f", "ref=main",
        "-f", `inputs[case]=${slot.probe}`,
        "-f", `inputs[payload]=${payload}`,
        "-f", `inputs[automerge]=${automerge}`,
        "-F", "return_run_details=true",
        "-H", "X-GitHub-Api-Version: 2022-11-28",
      ])));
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
    observed.run_id !== undefined && observed.run_id !== firstRunId ||
    observed.run_url !== undefined && observed.run_url !== response.run_url ||
    observed.html_url !== undefined && observed.html_url !== response.html_url ||
    observed.workflow_run_id !== undefined && observed.workflow_run_id !== firstRunId) return false;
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
  const local = new Date(`${match[1]}.${(match[2] ?? "").padEnd(3, "0")}Z`);
  const zone = match[3];
  const hours = zone === "Z" ? 0 : Number(zone.slice(1, 3));
  const minutes = zone === "Z" ? 0 : Number(zone.slice(4));
  const offset = zone === "Z" ? 0 : (zone.startsWith("-") ? -1 : 1) * (hours * 60 + minutes);
  return Number.isFinite(parsed) && Number.isFinite(local.getTime()) &&
    new Date(local.getTime()).toISOString().startsWith(`${match[1]}.${(match[2] ?? "").padEnd(3, "0")}`) &&
    minutes < 60 && hours <= 23 &&
    parsed === local.getTime() - offset * 60_000 ? parsed : undefined;
}

type DispatchCapture =
  | { kind: "rejected" }
  | { kind: "terminal"; id: number; acceptedAt: number; terminalAt: number }
  | { kind: "missing"; id: number; acceptedAt: number; checkedAt: number };

function dispatchRunLookupArgs(id: number): string[] {
  return ["api", "--include", `repos/tailrocks/velnor-lab/actions/runs/${id}`];
}

function parseDispatchCapture(observed: RecordJson, runId: Json | undefined, now: number): DispatchCapture | undefined {
  const claimsMissing = Object.hasOwn(observed, "missing_run");
  if (!claimsMissing && dispatchRejectionCaptured(observed)) {
    return runId === undefined && observed.run_id === undefined && observed.accepted_at === undefined &&
      observed.terminal_at === undefined && observed.event === undefined && observed.head_sha === undefined &&
      observed.conclusion === undefined && observed.record_line === undefined ? { kind: "rejected" } : undefined;
  }
  if (typeof runId !== "number" || !Number.isSafeInteger(runId) || runId <= 0 ||
    !dispatchAcceptedCapture(observed, runId)) return undefined;

  const acceptedAt = captureTimestamp(observed.accepted_at);
  const dateHeader = /^Date:\s*([^\r\n]+)\r?$/im.exec(str(observed.stdout))?.[1];
  const responseAt = dateHeader === undefined ? Number.NaN : Date.parse(dateHeader);
  if (acceptedAt === undefined || !Number.isFinite(responseAt) || acceptedAt < responseAt - 999) return undefined;
  if (!claimsMissing) {
    const terminalAt = captureTimestamp(observed.terminal_at);
    return terminalAt !== undefined && acceptedAt <= terminalAt && terminalAt <= now ?
      { kind: "terminal", id: runId, acceptedAt, terminalAt } : undefined;
  }

  const missing = record(observed.missing_run);
  const checkedAt = captureTimestamp(missing.checked_at);
  const missingDate = /^Date:\s*([^\r\n]+)\r?$/im.exec(str(missing.stdout))?.[1];
  const missingResponseAt = missingDate === undefined ? Number.NaN : Date.parse(missingDate);
  if (checkedAt === undefined || checkedAt - acceptedAt < dispatchWaitMs || checkedAt > now ||
    !Number.isFinite(missingResponseAt) || missingResponseAt + 999 < acceptedAt + dispatchWaitMs || missingResponseAt > checkedAt + 999 ||
    observed.terminal_at !== undefined || observed.record_line !== undefined ||
    observed.conclusion !== undefined || observed.event !== undefined || observed.head_sha !== undefined ||
    !equal(list(missing.argv), ["gh", ...dispatchRunLookupArgs(runId)]) ||
    missing.http_status !== 404 || !nonzeroExit(missing.exit_code) ||
    typeof missing.stdout !== "string" || typeof missing.stderr !== "string") return undefined;

  const message = capturedHttpError(404, missing.stdout, missing.stderr);
  const body = record(missing.body);
  if (message !== "Not Found" || body.status !== "404" || body.message !== message) return undefined;
  return { kind: "missing", id: runId, acceptedAt, checkedAt };
}

function dispatchMeasurementMatches(capture: DispatchCapture | undefined, status: string, reason: string): boolean {
  switch (capture?.kind) {
    case "rejected": return status === "fail";
    case "missing": return status === "fail" && describesMissingRun(reason);
    case "terminal": return capture.terminalAt - capture.acceptedAt <= dispatchWaitMs ?
      status === "pass" : status === "fail" && describesTimeout(reason);
    default: return false;
  }
}

function describesTimeout(reason: string): boolean {
  return /\b(?:timed out|timeout|expired wait|wait expired)\b/i.test(reason);
}

function describesMissingRun(reason: string): boolean {
  return describesTimeout(reason) || /\b(?:missing (?:workflow )?run|run (?:(?:was )?missing|did not appear|never appeared))\b/i.test(reason);
}

type DispatchRun = {
  raw: RecordJson;
  status: string;
  createdAt: number;
  startedAt: number | undefined;
  updatedAt: number | undefined;
  attempt: number | undefined;
  conclusion: string;
  headSha: string;
  suiteId: number;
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
    !("created_at" in run) || typeof run.created_at !== "string" ||
    !("check_suite_id" in run) || typeof run.check_suite_id !== "number" || !Number.isSafeInteger(run.check_suite_id) || run.check_suite_id <= 0) return undefined;
  const createdAt = captureTimestamp(run.created_at);
  if (createdAt === undefined || createdAt > now) return undefined;
  const startedAt = "run_started_at" in run && typeof run.run_started_at === "string" ? captureTimestamp(run.run_started_at) : undefined;
  if ("run_started_at" in run && run.run_started_at !== null && (startedAt === undefined || startedAt < createdAt || startedAt > now)) return undefined;
  const updatedAt = "updated_at" in run && typeof run.updated_at === "string" ? captureTimestamp(run.updated_at) : undefined;
  if ("updated_at" in run && (updatedAt === undefined || updatedAt < (startedAt ?? createdAt) || updatedAt > now)) return undefined;
  const attempt = "run_attempt" in run && typeof run.run_attempt === "number" ? run.run_attempt : undefined;
  if ("run_attempt" in run && (attempt === undefined || !Number.isSafeInteger(attempt) || attempt <= 0)) return undefined;
  if (!("head_sha" in run) || typeof run.head_sha !== "string" || !fullSha(run.head_sha)) return undefined;
  const conclusion = "conclusion" in run && typeof run.conclusion === "string" ? run.conclusion : "";
  if (run.status === "completed" && conclusion === "") return undefined;
  return { raw: { id, path: run.path, run_attempt: attempt ?? null, head_sha: run.head_sha, event: run.event, check_suite_id: run.check_suite_id, pull_requests: [] }, status: run.status, createdAt, startedAt, updatedAt, attempt, conclusion, headSha: run.head_sha, suiteId: run.check_suite_id };
}

function lookupDispatchRun(id: number, now: number): DispatchRunLookup {
  const result = Bun.spawnSync({ cmd: ["gh", ...dispatchRunLookupArgs(id)], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  const stdout = result.stdout.toString();
  if (result.exitCode !== 0) {
    return capturedHttpError(404, stdout, result.stderr.toString()) === "Not Found" ?
      { kind: "missing" } : { kind: "invalid" };
  }

  const run = parseDispatchRun(capturedHttpBody(stdout, 200), id, now);
  return run === undefined ? { kind: "invalid" } : { kind: "found", run };
}

function dispatchRunMatchesCapture(observed: RecordJson, run: DispatchRun, recordRequired = false): boolean {
  return run.status === "completed" &&
    (observed.created_at === undefined || captureTimestamp(observed.created_at) === run.createdAt) &&
    (observed.run_started_at === undefined || observed.run_started_at === null && run.startedAt === undefined ||
      run.startedAt !== undefined && captureTimestamp(observed.run_started_at) === run.startedAt) &&
    (observed.run_attempt === undefined ? run.attempt === undefined || run.attempt === 1 : observed.run_attempt === run.attempt) &&
    (observed.event === undefined || observed.event === "workflow_dispatch") &&
    (observed.head_sha === undefined || observed.head_sha === run.headSha) &&
    (observed.check_suite_id === undefined || observed.check_suite_id === run.suiteId) &&
    (observed.conclusion === undefined || observed.conclusion === run.conclusion) &&
    (observed.record_line === undefined ? !recordRequired : str(observed.record_line).startsWith("RECORD "));
}

function dispatchRunMatchesListing(run: DispatchRun, listed: DispatchRun | undefined): boolean {
  return listed !== undefined && run.createdAt === listed.createdAt && run.status === listed.status &&
    run.startedAt === listed.startedAt && run.updatedAt === listed.updatedAt && run.attempt === listed.attempt &&
    run.headSha === listed.headSha && run.conclusion === listed.conclusion && run.suiteId === listed.suiteId;
}

function timely(capture: DispatchCapture): boolean {
  return capture.kind === "terminal" && capture.terminalAt - capture.acceptedAt <= dispatchWaitMs;
}

type RecordedDispatch = { slot: DispatchSlot; evidence: RecordJson; capture: DispatchCapture };
type CompletedDispatch = { slot: DispatchSlot; evidence: RecordJson; capture: Extract<DispatchCapture, { kind: "terminal" }>; run: DispatchRun };

function readDispatches(observed: RecordJson, firstRunId: Json | undefined, now: number): RecordedDispatch[] | undefined {
  if (observed.dispatches !== undefined && !Array.isArray(observed.dispatches)) return undefined;
  const entries = [observed, ...list(observed.dispatches).map(record)];
  const ids = new Set<number>();
  const dispatches: RecordedDispatch[] = [];
  let previousAcceptance = 0;
  let previousTerminal = 0;
  let ownedPayload: string | undefined;
  for (const [index, evidence] of entries.entries()) {
    const slot = dispatchPlan[index];
    if (slot === undefined || !dispatchInvocationMatches(evidence, slot, slot.probe === "owned" ? ownedPayload : undefined)) return undefined;
    if (slot.observation === "owned_first") ownedPayload = str(list(evidence.argv)[11]).slice("inputs[payload]=".length);
    if (slot.observation === "owned_approved") ownedPayload = undefined;
    const capture = parseDispatchCapture(evidence, index === 0 ? firstRunId : evidence.run_id, now);
    if (capture === undefined || !timely(capture) && index !== entries.length - 1) return undefined;
    if (capture.kind !== "rejected") {
      const independentStrictProposal = slot.probe === "strict-b" && slot.automerge === "no";
      if (ids.has(capture.id) || capture.acceptedAt < (independentStrictProposal ? previousAcceptance : previousTerminal)) return undefined;
      ids.add(capture.id);
      previousAcceptance = capture.acceptedAt;
      if (capture.kind === "terminal") previousTerminal = Math.max(previousTerminal, capture.terminalAt);
    }
    dispatches.push({ slot, evidence, capture });
  }
  return dispatches;
}

function checkDispatchReadbacks(
  dispatches: RecordedDispatch[],
  workflowRuns: RecordJson[],
  createdRuns: number[],
  setupMergedAt: number | undefined,
  now: number,
  runsCancelled: number[],
): CompletedDispatch[] {
  const accepted = dispatches.flatMap(({ evidence, capture }) => capture.kind === "rejected" ? [] : [{ evidence, capture }]);
  const runIds = accepted.map(({ capture }) => capture.id);
  check("cleanup tracks exactly the accepted dispatch runs", new Set(createdRuns).size === createdRuns.length &&
    createdRuns.length === runIds.length && createdRuns.every((id) => runIds.includes(id)) &&
    runsCancelled.every((id) => runIds.includes(id)));
  const earliest = [...workflowRuns].sort((a, b) => (captureTimestamp(a.created_at) ?? 0) - (captureTimestamp(b.created_at) ?? 0))[0];
  const listedIds = workflowRuns.map((run) => num(run.id));
  check("experiment workflow inventory contains only recorded dispatches", new Set(listedIds).size === listedIds.length &&
    listedIds.every((id) => id !== undefined && runIds.includes(id)) &&
    (earliest === undefined || earliest.id === runIds[0]));
  const completed: CompletedDispatch[] = [];
  for (const { slot, evidence, capture } of dispatches) {
    if (capture.kind === "rejected") continue;
    const listed = parseDispatchRun(workflowRuns.find((run) => run.id === capture.id), capture.id, now);
    const lookup = capture.kind === "missing" ?
      lookupDispatchRun(capture.id, now) :
      { kind: "found", run: parseDispatchRun(gh(["api", `repos/tailrocks/velnor-lab/actions/runs/${capture.id}`]), capture.id, now) };
    const run = lookup.kind === "found" ? lookup.run : undefined;
    const runBound = run !== undefined && setupMergedAt !== undefined && setupMergedAt < run.createdAt &&
      dispatchRunMatchesListing(run, listed) && dispatchRunMatchesCapture(evidence, run, timely(capture) && run.conclusion === "success");
    const workflowRevisionBound = run === undefined || !runBound || immutableWorkflowRevision(run.raw, ".github/workflows/tap-experiment.yml");
    const actualWaitIsTimely = run === undefined || capture.kind !== "terminal" || !timely(capture) ||
      capture.terminalAt - Math.min(capture.acceptedAt, run.createdAt + 999) <= dispatchWaitMs;
    const observationBound = capture.kind === "terminal" ?
      runBound && capture.acceptedAt <= (run.updatedAt ?? run.startedAt ?? run.createdAt) + 999 &&
        Math.max(run.createdAt, run.startedAt ?? 0, run.updatedAt ?? 0) <= capture.terminalAt &&
        (timely(capture) || run.updatedAt === undefined || run.updatedAt > capture.acceptedAt + dispatchWaitMs) :
      lookup.kind === "missing" ?
        !listedIds.includes(capture.id) && !runsCancelled.includes(capture.id) :
        runBound && run.createdAt > capture.checkedAt;
    check("recorded dispatch matches its live run, attempt and bounded observation",
      setupMergedAt !== undefined && setupMergedAt < capture.acceptedAt && actualWaitIsTimely && observationBound && workflowRevisionBound);
    if (capture.kind === "terminal" && run !== undefined && observationBound) completed.push({ slot, evidence, capture, run });
  }
  return completed;
}

function checkDispatchObservations(
  files: Record<string, RecordJson>,
  ids: RecordJson,
  recordedDispatches: RecordedDispatch[],
  runs: CompletedDispatch[],
  secretLike: RegExp,
): void {
  const snapshotFor = (slot: DispatchSlot): RecordJson => {
    const observed = record(files[slot.file].observed);
    return slot.observation === undefined ?
      slot.file === "fresh.json" || slot.file === "direct.json" ? observed : {} :
      record(observed[slot.observation]);
  };
  for (const slot of dispatchPlan) {
    const snapshot = snapshotFor(slot);
    if (Object.keys(snapshot).length === 0) continue;
    check("each measurement observation has the planned dispatch",
      runs.some((run) => run.slot === slot && run.capture.id === snapshot.run_id) ||
      recordedDispatches.some(({ slot: recordedSlot, capture }) => recordedSlot === slot && capture.kind === "missing" &&
        capture.id === snapshot.run_id && Object.keys(snapshot).every((key) => key === "run_id")));
  }
  for (const { slot, evidence, capture, run } of runs) {
    const measurement = files[slot.file];
    const observed = record(measurement.observed);
    const nested = list(observed.dispatches).map(record);
    const snapshot = snapshotFor(slot);
    const dispatchSummary = nested.find((entry) => entry.run_id === capture.id);
    const recorded = evidenceRecord(evidence.record_line);
    const hasRecord = Object.keys(recorded).length > 0;
    check("recorded dispatch log line is parseable", evidence.record_line === undefined || hasRecord);
    const matches = (entry: RecordJson): boolean => entry.run_id === capture.id &&
      (entry.event === undefined || entry.event === "workflow_dispatch") &&
      (entry.run_head_sha === undefined || entry.run_head_sha === run.headSha) &&
      (entry.conclusion === undefined || entry.conclusion === run.conclusion) &&
      (entry.terminal_at === undefined || captureTimestamp(entry.terminal_at) === capture.terminalAt) &&
      (entry.accepted_at === undefined || captureTimestamp(entry.accepted_at) === capture.acceptedAt) &&
      (entry.record === undefined || hasRecord && equal(evidenceRecord(entry.record), recorded));
    const snapshotExists = Object.keys(snapshot).length > 0;
    if (slot.idKey !== undefined && (snapshotExists || measurement.status === "pass")) check("dispatch run matches its measured ID", ids[slot.idKey] === capture.id);
    check("measurement observations belong to their dispatch",
      (!snapshotExists || matches(snapshot)) &&
      (dispatchSummary === undefined || matches(dispatchSummary) &&
        (dispatchSummary.head_sha === undefined || dispatchSummary.head_sha === run.headSha)) &&
      (measurement.status !== "pass" || hasRecord &&
        (slot.observation === undefined && (slot.file === "strict.json" || slot.file === "owned.json") ||
          snapshotExists && snapshot.record !== undefined) &&
        (!["strict.json", "owned.json"].includes(slot.file) || dispatchSummary?.record !== undefined)));
    if (hasRecord) {
      const log = ghText(["run", "view", String(capture.id), "--repo", "tailrocks/velnor-lab", "--log"]);
      const lines = (log ?? "").split(/\r?\n/).flatMap((line) => {
        const match = /\t(?:(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z) )?(RECORD \{.*\})$/.exec(line);
        return match?.[2] === undefined ? [] : [{ timestamp: match[1], text: match[2] }];
      });
      const line = lines[0];
      const timestamp = captureTimestamp(line?.timestamp?.replace(/(\.\d{3})\d+Z$/, "$1Z"));
      check("live dispatch log corroborates the measured RECORD",
        lines.length === 1 && line !== undefined && !secretLike.test(line.text) &&
        equal(evidenceRecord(line.text), recorded) &&
        (line.timestamp === undefined || timestamp !== undefined &&
          timestamp >= (run.startedAt ?? run.createdAt) && timestamp <= capture.terminalAt));
    }
  }
  for (const { slot, capture } of recordedDispatches) {
    if (slot.idKey !== undefined && ids[slot.idKey] !== undefined) check("recorded run ID belongs to its planned dispatch",
      capture.kind !== "rejected" && ids[slot.idKey] === capture.id);
  }
  for (const file of ["strict.json", "owned.json"]) {
    const observed = record(files[file].observed);
    if (observed.dispatches === undefined) continue;
    const entries = list(observed.dispatches).map(record);
    const ids = entries.map((entry) => entry.run_id);
    check("each nested dispatch observation is unique and measured",
      Array.isArray(observed.dispatches) && new Set(ids).size === ids.length &&
      entries.every((entry) => runs.some(({ slot, capture }) => slot.file === file && capture.id === entry.run_id) ||
        recordedDispatches.some(({ slot, capture }) => slot.file === file && capture.kind === "missing" &&
          capture.id === entry.run_id && Object.keys(entry).every((key) => key === "run_id"))));
  }
}

const requiredChecks = [
  { name: "Formula checks", app: 15368 },
  { name: "Other required", app: 15368 },
  { name: "DCO", app: 974774 },
];
const checkWorkflowPaths = [".github/workflows/tap-experiment-check.yml", ".github/workflows/tap-experiment-other.yml"];

function matchesPullSnapshot(snapshot: RecordJson, number: Json | undefined, head: Json | undefined): boolean {
  return typeof number === "number" && Number.isSafeInteger(number) && number > 0 &&
    (snapshot.number === undefined || snapshot.number === number) && fullSha(head) && snapshot.headRefOid === head;
}

function checkPullReadback(snapshot: RecordJson, live: RecordJson | undefined, number: Json | undefined, now: number, final: boolean, witness?: OwnedBaseWitness): void {
  const mergedAt = captureTimestamp(snapshot.mergedAt);
  const liveMergedAt = captureTimestamp(live?.merged_at);
  check("pull-request observation belongs to the measured pull request and time",
    live !== undefined && live.number === number &&
    record(live.base).ref === "tap-experiment" &&
    (snapshot.baseRefOid === undefined || fullSha(snapshot.baseRefOid) && (record(live.base).sha === snapshot.baseRefOid || witness !== undefined && witness.number === number && witness.head === snapshot.headRefOid && witness.base === snapshot.baseRefOid)) &&
    (snapshot.id === undefined || snapshot.id === live.node_id) &&
    (snapshot.baseRefName === undefined || snapshot.baseRefName === record(live.base).ref) &&
    (snapshot.headRefName === undefined || snapshot.headRefName === record(live.head).ref) &&
    (snapshot.state === "MERGED" ?
      fullSha(record(snapshot.mergeCommit).oid) && record(snapshot.mergeCommit).oid === live.merge_commit_sha &&
        mergedAt !== undefined && mergedAt <= now && mergedAt === liveMergedAt :
      (snapshot.mergedAt === undefined || snapshot.mergedAt === null) && (!final || live.merged_at === null)) &&
    (!final || record(live.head).sha === snapshot.headRefOid && live.state === "closed"));
}

function effectiveOwnedCodeowners(snapshot: RecordJson, baseProof: Json | undefined, live: RecordJson | undefined, historicalBase: boolean): boolean {
  const baseSha = record(baseProof).oid;
  if (record(baseProof).__typename !== "Commit" || !fullSha(baseSha) || snapshot.baseRefOid !== undefined && snapshot.baseRefOid !== baseSha || record(live?.base).sha !== baseSha && !historicalBase) return false;
  const proposal = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/commits/${str(snapshot.headRefOid)}`]) ?? null);
  if (proposal.sha !== snapshot.headRefOid || list(proposal.parents).length !== 1 || record(list(proposal.parents)[0]).sha !== baseSha) return false;
  const commit = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/commits/${str(baseSha)}`]) ?? null);
  const treeSha = record(commit.commit).tree;
  if (commit.sha !== baseSha || !fullSha(record(treeSha).sha)) return false;
  const tree = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/git/trees/${str(record(treeSha).sha)}?recursive=1`]) ?? null);
  if (tree.sha !== record(treeSha).sha || tree.truncated !== false || !Array.isArray(tree.tree) ||
    !list(tree.tree).every((item) => typeof item === "object" && item !== null && !Array.isArray(item) && str(record(item).path) !== "" && ["blob", "tree", "commit"].includes(str(record(item).type)) && fullSha(record(item).sha))) return false;
  const entries = list(tree.tree).map(record);
  const ownersPaths = [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"];
  const matching = entries.filter((entry) => ownersPaths.includes(str(entry.path)));
  if (new Set(matching.map((entry) => entry.path)).size !== matching.length) return false;
  const selected = ownersPaths.map((path) => matching.find((entry) => entry.path === path && entry.type === "blob")).find((entry) => entry !== undefined);
  if (selected === undefined) return false;
  const effective = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/contents/${str(selected.path)}?ref=${str(baseSha)}`]) ?? null);
  return effective.path === ".github/CODEOWNERS" && effective.sha === "a99189f09e77f34503d6a3f81cb14f4da1cfaf97" &&
    effective.encoding === "base64" && effective.sha === selected.sha &&
    str(effective.content).replace(/\s/g, "") === "Ly5naXRodWIvIEBkb25iZWF2ZQovQ09ERU9XTkVSUyBAZG9uYmVhdmUK";
}

function completedChecks(value: Json | undefined, head: Json | undefined, firstAt: number, lastAt: number): boolean {
  return requiredChecks.every((wanted) => checkRunsOf(value).some((item) => {
    const completedAt = captureTimestamp(item.completed_at);
    return item.name === wanted.name && record(item.app).id === wanted.app && item.head_sha === head &&
      item.status === "completed" && item.conclusion === "success" &&
      completedAt !== undefined && completedAt >= firstAt && completedAt <= lastAt;
  }));
}

function checkChecksReadback(
  observed: RecordJson,
  head: Json | undefined,
  number: Json | undefined,
  window: { start: number; end: number },
  needsGreen: boolean,
  needsWorkflows = false,
  workflowProofPaths: string[] = needsWorkflows ? checkWorkflowPaths : [],
): void {
  if (!fullSha(head)) {
    check("required check evidence names the measured head", !needsGreen && observed.check_runs === undefined && observed.workflow_runs === undefined);
    return;
  }
  if (needsGreen || observed.check_runs !== undefined) {
    const live = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${str(head)}/check-runs?per_page=100`]);
    const liveValid = validCheckRunPages(live);
    const measured = checkRunsOf(observed.check_runs).filter((entry) =>
      requiredChecks.some(({ name, app }) => entry.name === name && record(entry.app).id === app));
    const current = checkRunsOf(live);
    const measuredValid = observed.check_runs === undefined || Array.isArray(observed.check_runs) ||
      Array.isArray(record(observed.check_runs).check_runs) && list(record(observed.check_runs).check_runs).every((item) =>
        typeof item === "object" && item !== null && !Array.isArray(item));
    const measuredComplete = !needsGreen || [
      selectedWorkflowCheck(observed.check_runs, observed.workflow_runs, checkWorkflowPaths[0]!, "Formula checks", head, number),
      selectedWorkflowCheck(observed.check_runs, observed.workflow_runs, checkWorkflowPaths[1]!, "Other required", head, number),
    ].every((item) => item !== undefined && item.status === "completed" && item.conclusion === "success") &&
      measured.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === head).length === 1;
    check("live check runs agree with measured IDs, heads and timestamps",
      liveValid && measuredValid && measuredComplete &&
      measured.every((entry) => entry.head_sha === head &&
        (entry.status !== "completed" || within(entry.completed_at, window.start, window.end)) && current.some((item) =>
        typeof entry.id === "number" && item.id === entry.id && item.head_sha === entry.head_sha &&
        item.name === entry.name && record(item.app).id === record(entry.app).id &&
        item.status === entry.status && item.conclusion === entry.conclusion &&
        (record(entry.app).id !== 15368 || record(item.check_suite).id === record(entry.check_suite).id) &&
        captureTimestamp(item.completed_at) === captureTimestamp(entry.completed_at))) &&
      (!needsGreen || completedChecks(live, head, window.start, window.end) && completedChecks(observed.check_runs, head, window.start, window.end)));
  }
  if (needsWorkflows || observed.workflow_runs !== undefined) {
    const livePages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${str(head)}&per_page=100`]);
    const liveValid = validWorkflowRunPages(livePages);
    const live = workflowRunPages(livePages);
    const relevant = (entry: RecordJson): boolean => checkWorkflowPaths.includes(str(entry.path).split("@")[0]);
    const attributable = (entry: RecordJson): boolean => {
      const createdAt = captureTimestamp(entry.created_at);
      return entry.event === "pull_request" && entry.head_sha === head &&
        list(entry.pull_requests).map(record).some((pr) => pr.number === number) &&
        createdAt !== undefined && createdAt >= window.start && createdAt <= window.end;
    };
    const measured = list(observed.workflow_runs).map(record).filter(relevant);
    const current = live.filter((entry) => relevant(entry) && attributable(entry));
    const measuredValid = Array.isArray(observed.workflow_runs) && list(observed.workflow_runs).every((item) =>
      typeof item === "object" && item !== null && !Array.isArray(item) && Number.isSafeInteger(record(item).id) &&
      str(record(item).path) !== "" && fullSha(record(item).head_sha));
    const currentCheckPages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${str(head)}/check-runs?per_page=100`]);
    const currentChecksValid = validCheckRunPages(currentCheckPages);
    const selectedRuns = checkWorkflowPaths.map((path) => selectedWorkflowRun(observed.workflow_runs, path, head, number));
    const immutableRevisions = workflowProofPaths.every((path) => {
      const selected = selectedWorkflowRun(observed.workflow_runs, path, head, number);
      const index = checkWorkflowPaths.indexOf(path);
      const name = requiredChecks[index]?.name;
      if (selected === undefined || name === undefined || !immutableWorkflowRevision(selected, path)) return false;
      const liveCheck = selectedWorkflowCheck(currentCheckPages, observed.workflow_runs, path, name, head, number);
      const liveMatches = liveCheck !== undefined && liveCheck.status === "completed" && liveCheck.conclusion === selected.conclusion &&
        within(liveCheck.completed_at, captureTimestamp(selected.created_at) ?? Number.POSITIVE_INFINITY, window.end);
      if (observed.check_runs === undefined && !needsWorkflows) {
        return liveMatches || !checkRunsOf(currentCheckPages).some((item) =>
          item.name === name && item.head_sha === head && record(item.app).id === 15368 &&
          record(item.check_suite).id === selected.check_suite_id);
      }
      const selectedCheck = selectedWorkflowCheck(observed.check_runs, observed.workflow_runs, path, name, head, number);
      return liveMatches && selectedCheck !== undefined && selectedCheck.id === liveCheck?.id &&
        selectedCheck.status === "completed" && selectedCheck.conclusion === selected.conclusion;
    });
    check("live workflow runs agree with measured IDs, heads and timestamps",
      liveValid && currentChecksValid && measuredValid && immutableRevisions && measured.length === current.length && measured.every((entry) => attributable(entry) && current.some((item) =>
        typeof entry.id === "number" && entry.id === item.id && entry.path === item.path && entry.check_suite_id === item.check_suite_id &&
        entry.status === item.status && entry.conclusion === item.conclusion &&
        captureTimestamp(entry.created_at) === captureTimestamp(item.created_at))) &&
      (!needsWorkflows || checkWorkflowPaths.every((path) =>
        measured.some((entry) => str(entry.path).split("@")[0] === path) && current.some((entry) => str(entry.path).split("@")[0] === path)) &&
        (!needsGreen || current.every((entry) => entry.status === "completed" && entry.conclusion === "success") &&
          selectedRuns[0] !== undefined && selectedRuns[1] !== undefined && selectedRuns[0].check_suite_id !== selectedRuns[1].check_suite_id)));
  }
}

function heldReadback(observed: RecordJson, head: Json | undefined, number: Json | undefined, window: { start: number; end: number }): HeldProof {
  const checksOnly: RecordJson = {};
  if (observed.check_runs !== undefined) checksOnly.check_runs = observed.check_runs;
  checkChecksReadback(checksOnly, head, number, window, false);
  if (observed.workflow_runs === undefined) return { kind: "unobserved" };
  const pages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${str(head)}&per_page=100`]);
  const checkPages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${str(head)}/check-runs?per_page=100`]);
  const attributable = (run: RecordJson): boolean => checkWorkflowPaths.includes(str(run.path).split("@")[0]) &&
    run.head_sha === head && run.event === "pull_request" && list(run.pull_requests).map(record).some((pr) => pr.number === number) &&
    within(run.created_at, window.start, window.end);
  const archivedItems = list(observed.workflow_runs);
  const archived = archivedItems.map(record).filter((run) => checkWorkflowPaths.includes(str(run.path).split("@")[0]));
  const live = workflowRunPages(pages);
  const fields = ["id", "path", "head_sha", "event", "check_suite_id", "run_attempt", "status", "conclusion", "created_at", "run_started_at", "updated_at"];
  const same = (left: RecordJson, right: RecordJson, optional: boolean): boolean => fields.every((field) =>
    optional && ["run_started_at", "updated_at"].includes(field) && left[field] === undefined || left[field] === right[field]) &&
    equal(list(left.pull_requests), list(right.pull_requests));
  let valid = Array.isArray(observed.workflow_runs) && archivedItems.every((item) => typeof item === "object" && item !== null && !Array.isArray(item) &&
    Number.isSafeInteger(record(item).id) && str(record(item).path) !== "" && fullSha(record(item).head_sha)) &&
    validWorkflowRunPages(pages) && validCheckRunPages(checkPages) &&
    archived.every((run) => attributable(run) && Number.isSafeInteger(run.id) && (num(run.id) ?? 0) > 0 &&
      Number.isSafeInteger(run.check_suite_id) && (num(run.check_suite_id) ?? 0) > 0 && run.run_attempt === 1);
  let proof: HeldProof = { kind: "run-only" };
  for (const path of checkWorkflowPaths) {
    const candidates = archived.filter((run) => str(run.path).split("@")[0] === path);
    if (candidates.length === 0) continue;
    const selected = candidates.sort((left, right) => (captureTimestamp(right.created_at) ?? Number.NEGATIVE_INFINITY) -
      (captureTimestamp(left.created_at) ?? Number.NEGATIVE_INFINITY) || (num(right.id) ?? 0) - (num(left.id) ?? 0))[0];
    if (selected === undefined) { valid = false; continue; }
    for (const run of candidates) {
      const matching = live.filter((item) => item.id === run.id && attributable(item));
      valid &&= matching.length === 1 && same(run, matching[0] ?? {}, true);
    }
    const listing = live.find((item) => item.id === selected.id && attributable(item));
    const before = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/actions/runs/${selected.id}`]) ?? null);
    const revision = immutableWorkflowRevision(selected, path);
    const after = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/actions/runs/${selected.id}`]) ?? null);
    valid &&= listing !== undefined && same(selected, listing, true) && same(listing ?? {}, before, false) && same(before, after, false) && revision;
    const name = requiredChecks[checkWorkflowPaths.indexOf(path)]?.name;
    const matchingChecks = checkRunsOf(checkPages).filter((item) => item.name === name && item.head_sha === head &&
      record(item.app).id === 15368 && record(item.check_suite).id === selected.check_suite_id);
    valid &&= matchingChecks.length === 0 || matchingChecks.length === 1 && matchingChecks[0]?.status === "completed" &&
      matchingChecks[0]?.conclusion === selected.conclusion && within(matchingChecks[0]?.completed_at, captureTimestamp(selected.created_at) ?? Number.POSITIVE_INFINITY, window.end);
    const capturedChecks = checkRunsOf(observed.check_runs).filter((item) => item.name === name && item.head_sha === head &&
      record(item.app).id === 15368 && record(item.check_suite).id === selected.check_suite_id);
    const captured = capturedChecks.length === 1 ? capturedChecks[0] : undefined;
    if (captured !== undefined) valid &&= matchingChecks.length === 1 && captured.id === matchingChecks[0]?.id &&
      captured.status === matchingChecks[0]?.status && captured.conclusion === matchingChecks[0]?.conclusion &&
      captureTimestamp(captured.completed_at) === captureTimestamp(matchingChecks[0]?.completed_at);
    const createdAt = captureTimestamp(listing?.created_at);
    const startedAt = captureTimestamp(listing?.run_started_at);
    const updatedAt = captureTimestamp(listing?.updated_at);
    if (path === checkWorkflowPaths[1] && captured !== undefined && createdAt !== undefined && startedAt !== undefined && updatedAt !== undefined) {
      proof = { kind: "paired", run: selected, check: captured, createdAt, startedAt, updatedAt };
    }
  }
  check("live workflow runs agree with measured IDs, heads and timestamps", valid);
  return valid ? proof : { kind: "run-only" };
}

function strictRebuiltReadback(observed: RecordJson, head: Json | undefined, number: Json | undefined, window: { start: number; end: number }): StrictProof {
  const pages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${str(head)}&per_page=100`]);
  const checks = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${str(head)}/check-runs?per_page=100`]);
  const attributable = (run: RecordJson): boolean => checkWorkflowPaths.includes(str(run.path).split("@")[0]) &&
    run.head_sha === head && run.event === "pull_request" && list(run.pull_requests).map(record).some((pr) => pr.number === number) &&
    within(run.created_at, window.start, window.end);
  const archived = list(observed.workflow_runs).map(record).filter((run) => checkWorkflowPaths.includes(str(run.path).split("@")[0]));
  const live = workflowRunPages(pages).filter(attributable);
  const dco = checkRunsOf(observed.check_runs).filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === head);
  let valid = Array.isArray(observed.workflow_runs) && list(observed.workflow_runs).every((item) =>
    typeof item === "object" && item !== null && !Array.isArray(item) && Number.isSafeInteger(record(item).id) &&
    str(record(item).path) !== "" && fullSha(record(item).head_sha)) && validWorkflowRunPages(pages) && validCheckRunPages(checks) &&
    archived.every(attributable) && archived.length === live.length && live.every((run) => run.status === "completed" && run.conclusion === "success") &&
    dco.length === 1 && dco[0]?.status === "completed" && dco[0]?.conclusion === "success" && within(dco[0]?.completed_at, window.start, window.end);
  const pairs = checkWorkflowPaths.map((path, index): MeasuredPair | undefined => {
    const select = (runs: RecordJson[]): RecordJson | undefined => runs.filter((run) => attributable(run) && str(run.path).split("@")[0] === path &&
      Number.isSafeInteger(run.id) && (num(run.id) ?? 0) > 0).sort((a, b) =>
      (captureTimestamp(b.created_at) ?? 0) - (captureTimestamp(a.created_at) ?? 0) || (num(b.id) ?? 0) - (num(a.id) ?? 0))[0];
    const run = select(archived);
    const current = select(live);
    const createdAt = captureTimestamp(run?.created_at);
    if (run === undefined || current === undefined || createdAt === undefined || run.id !== current.id ||
      !Number.isSafeInteger(run.check_suite_id) || (num(run.check_suite_id) ?? 0) <= 0 ||
      !Number.isSafeInteger(run.run_attempt) || (num(run.run_attempt) ?? 0) <= 0 || run.run_attempt !== current.run_attempt ||
      run.path !== current.path || run.check_suite_id !== current.check_suite_id || run.status !== current.status ||
      run.conclusion !== current.conclusion || createdAt !== captureTimestamp(current.created_at)) return undefined;
    const matching = (value: Json | undefined): RecordJson[] => checkRunsOf(value).filter((item) =>
      item.name === requiredChecks[index]?.name && record(item.app).id === 15368 && item.head_sha === head &&
      record(item.check_suite).id === run.check_suite_id);
    const captured = matching(observed.check_runs);
    const actual = matching(checks);
    const checkRun = captured[0];
    const liveCheck = actual[0];
    const before = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/actions/runs/${run.id}`]) ?? null);
    const revision = immutableWorkflowRevision(run, path);
    const after = apiObject(ghMaybe(["api", `repos/tailrocks/velnor-lab/actions/runs/${run.id}`]) ?? null);
    const sameRun = (item: RecordJson): boolean => item.id === current.id && item.path === current.path &&
      item.head_sha === head && item.event === current.event && item.check_suite_id === current.check_suite_id &&
      item.run_attempt === current.run_attempt && item.status === current.status && item.conclusion === current.conclusion &&
      captureTimestamp(item.created_at) === captureTimestamp(current.created_at) &&
      list(item.pull_requests).map(record).some((pr) => pr.number === number);
    if (captured.length !== 1 || actual.length !== 1 || checkRun === undefined || liveCheck === undefined ||
      !Number.isSafeInteger(checkRun.id) || checkRun.id !== liveCheck.id || checkRun.status !== "completed" ||
      checkRun.conclusion !== run.conclusion || liveCheck.status !== checkRun.status || liveCheck.conclusion !== checkRun.conclusion ||
      captureTimestamp(checkRun.completed_at) !== captureTimestamp(liveCheck.completed_at) ||
      !within(checkRun.completed_at, createdAt, window.end) || !sameRun(before) || !revision || !sameRun(after)) return undefined;
    return { run, check: checkRun, createdAt };
  });
  valid &&= archived.every((run) => live.filter((item) => item.id === run.id && item.path === run.path &&
    item.check_suite_id === run.check_suite_id && item.run_attempt === run.run_attempt && item.status === run.status &&
    item.conclusion === run.conclusion && captureTimestamp(item.created_at) === captureTimestamp(run.created_at)).length === 1);
  const [formula, other] = pairs;
  valid &&= formula !== undefined && other !== undefined && formula.run.check_suite_id !== other.run.check_suite_id;
  check("live workflow runs agree with measured IDs, heads and timestamps", valid);
  return valid && formula !== undefined && other !== undefined ? { formula, other } : undefined;
}

function checkMeasurementReadbacks(
  files: Record<string, RecordJson>,
  ids: RecordJson,
  livePulls: Map<number, RecordJson>,
  recordedDispatches: RecordedDispatch[],
  dispatches: CompletedDispatch[],
  now: number,
): { held: HeldProof; strict: StrictProof; negative: NegativeProof } {
  const observed = (name: string): RecordJson => record(files[name].observed);
  const passed = (name: string): boolean => files[name].status === "pass";
  const attempts = (name: string): CompletedDispatch[] => dispatches.filter(({ slot }) => slot.file === name);
  const captures = (name: string): DispatchCapture[] => recordedDispatches.filter(({ slot }) => slot.file === name).map(({ capture }) => capture);
  const start = (attempt: CompletedDispatch | undefined): number => attempt?.run.startedAt ?? attempt?.run.createdAt ?? Number.POSITIVE_INFINITY;
  const acceptedAt = (capture: DispatchCapture | undefined): number | undefined => capture === undefined || capture.kind === "rejected" ? undefined : capture.acceptedAt;
  const endedByNext = (name: string): number => {
    const last = recordedDispatches.findLastIndex(({ slot }) => slot.file === name);
    return last < 0 ? now : acceptedAt(recordedDispatches[last + 1]?.capture) ?? now;
  };
  const verifyPull = (args: { snapshot: RecordJson; number: Json | undefined; head: Json | undefined; start: number; end: number; final?: boolean; witness?: OwnedBaseWitness }): void => {
    if (Object.keys(args.snapshot).length === 0) return;
    const live = typeof args.number === "number" ? livePulls.get(args.number) : undefined;
    const mergeTime = captureTimestamp(args.snapshot.mergedAt);
    check("captured pull request has the measured PR, head and observation interval",
      matchesPullSnapshot(args.snapshot, args.number, args.head) &&
      (args.snapshot.observed_at === undefined || within(args.snapshot.observed_at, args.start, args.end)) &&
      (mergeTime === undefined || mergeTime >= args.start && mergeTime <= args.end));
    checkPullReadback(args.snapshot, live, args.number, now, args.final === true, args.witness);
  };
  const verifyRecord = (value: Json | undefined, number: Json | undefined, head: Json | undefined): void => {
    if (value === undefined) return;
    const line = evidenceRecord(value);
    check("proposal RECORD belongs to the measured pull request and head",
      typeof number === "number" && line.pullRequestNumber === number && fullSha(head) && line.resultingHead === head);
  };
  const fresh = observed("fresh.json");
  if (Object.keys(fresh).length > 0) {
    const first = attempts("fresh.json")[0];
    const freshPr = pullRequest(fresh.pull_request);
    const firstAt = start(first);
    const lastAt = captureTimestamp(freshPr.mergedAt) ?? endedByNext("fresh.json");
    if (passed("fresh.json")) check("fresh enablement belongs to its dispatch run", within(enableEvent(freshPr), firstAt, first?.capture.terminalAt ?? 0));
    verifyPull({ snapshot: freshPr, number: ids.FRESH_PR, head: ids.FRESH_HEAD, start: firstAt, end: endedByNext("fresh.json"), final: passed("fresh.json") });
    verifyRecord(fresh.record, ids.FRESH_PR, ids.FRESH_HEAD);
    checkChecksReadback(fresh, ids.FRESH_HEAD, ids.FRESH_PR, { start: firstAt, end: lastAt }, passed("fresh.json"), passed("fresh.json"));
    if (!passed("fresh.json")) {
      if (fresh.proposal_commit !== undefined) check("recorded fresh proposal metadata is corroborated", Object.keys(measuredCommit(fresh.proposal_commit, ids.FRESH_HEAD)).length > 0);
      if (fresh.merge_commit !== undefined) check("recorded fresh merge metadata is corroborated", Object.keys(measuredCommit(fresh.merge_commit, ids.FRESH_MERGE)).length > 0);
    }
  }
  const rerun = observed("rerun.json");
  const rerunRuns = attempts("rerun.json");
  const rerunFirst = pullRequest(record(rerun.a).pull_request);
  let held: HeldProof = { kind: "unobserved" };
  let strictProof: StrictProof;
  if (passed("rerun.json")) check("held enablement belongs to its dispatch run", within(record(rerunFirst.autoMergeRequest).enabledAt, start(rerunRuns[0]), rerunRuns[0]?.capture.terminalAt ?? 0));
  for (const [index, key] of ["a", "b", "c"].entries()) {
    const observation = record(rerun[key]);
    if (Object.keys(observation).length === 0) continue;
    const snapshot = pullRequest(observation.pull_request);
    const head = key === "c" ? evidenceRecord(observation.record).resultingHead : rerunFirst.headRefOid;
    const firstAt = start(rerunRuns[key === "b" ? 0 : index]);
    const lastAt = acceptedAt(captures("rerun.json")[index + 1]) ?? endedByNext("rerun.json");
    verifyPull({ snapshot, number: ids.RERUN_PR, head, start: firstAt, end: lastAt, final: key === "c" && passed("rerun.json") });
    verifyRecord(observation.record, ids.RERUN_PR, head);
    const window = { start: firstAt, end: captureTimestamp(snapshot.mergedAt) ?? lastAt };
    if (key === "a") held = heldReadback(observation, head, ids.RERUN_PR, window);
    else checkChecksReadback(observation, head, ids.RERUN_PR, window, key === "c" && passed("rerun.json"), key === "c" && passed("rerun.json"));
    if (!passed("rerun.json") && observation.merge_commit !== undefined) check("recorded rerun merge metadata is corroborated",
      Object.keys(measuredCommit(observation.merge_commit, record(snapshot.mergeCommit).oid)).length > 0);
  }
  const strict = observed("strict.json");
  const strictRuns = attempts("strict.json");
  for (const [index, { key, number }] of [{ key: "strict_a", number: ids.STRICT_A_PR }, { key: "strict_b", number: ids.STRICT_B_PR }].entries()) {
    const observation = record(strict[key]);
    if (Object.keys(observation).length === 0) continue;
    const preMerge = pullRequest(observation.pre_merge_pull_request);
    const initial = list(strict.dispatches)[index];
    const initialHead = evidenceRecord(record(initial).record).resultingHead;
    const newHead = index === 0 ? initialHead : ids.STRICT_B_HEAD_NEW;
    const initialTime = start(strictRuns[index]);
    const mergeAttempt = strictRuns[index + 2];
    const mergeTime = start(mergeAttempt);
    const cleanBy = acceptedAt(captures("strict.json")[2]) ?? endedByNext("strict.json");
    verifyPull({ snapshot: preMerge, number, head: initialHead, start: initialTime, end: cleanBy });
    verifyRecord(record(initial).record, number, initialHead);
    verifyRecord(observation.record, number, newHead);
    const preChecks = index === 0 ? observation.check_runs : observation.check_runs_before_merge;
    const preEvidence = index === 0 ? observation : { check_runs: preChecks };
    checkChecksReadback({ ...preEvidence, workflow_runs: observation.workflow_runs_before_merge }, initialHead, number,
      { start: initialTime, end: cleanBy }, passed("strict.json"), passed("strict.json"));
    if (index === 0) {
      const line = evidenceRecord(observation.record);
      const response = record(list(line.events).map(record).find((item) => item.type === "merge_directly")?.response);
      const actual = record(record(record(response.data).mergePullRequest).pullRequest);
      if (Object.keys(actual).length > 0) {
        check("strict direct merge response has the measured PR node",
          typeof actual.id === "string" && typeof number === "number" && actual.id === livePulls.get(number)?.node_id);
        verifyPull({ snapshot: { ...actual, number: number ?? null }, number, head: newHead, start: mergeTime, end: mergeAttempt?.capture.terminalAt ?? now, final: passed("strict.json") });
      }
      verifyPull({ snapshot: pullRequest(observation.final_pull_request), number, head: newHead, start: mergeTime, end: endedByNext("strict.json"), final: passed("strict.json") });
    } else {
      const final = pullRequest(observation.final_pull_request);
      if (passed("strict.json")) {
        const rebuilt = apiObject(gh(["api", `repos/tailrocks/velnor-lab/commits/${str(newHead)}`]));
        const rebuiltAt = captureTimestamp(record(record(rebuilt.commit).committer).date);
        const strictAMergedAt = captureTimestamp(pullRequest(record(strict.strict_a).final_pull_request).mergedAt);
        const enabledAt = captureTimestamp(enableEvent(final));
        check("rebuilt enablement follows its dispatch, merged parent and rebuilt commit", enabledAt !== undefined &&
          strictAMergedAt !== undefined && rebuiltAt !== undefined && enabledAt >= strictAMergedAt && enabledAt >= rebuiltAt &&
          within(enableEvent(final), mergeTime, mergeAttempt?.capture.terminalAt ?? 0));
      }
      verifyPull({ snapshot: final, number, head: newHead, start: mergeTime, end: endedByNext("strict.json"), final: passed("strict.json") });
      const window = { start: mergeTime, end: captureTimestamp(final.mergedAt) ?? endedByNext("strict.json") };
      checkChecksReadback({ check_runs: observation.check_runs_after_rebuild }, newHead, number, window, false);
      if (passed("strict.json")) strictProof = strictRebuiltReadback({ check_runs: observation.check_runs_after_rebuild, workflow_runs: observation.workflow_runs }, newHead, number, window);
      else checkChecksReadback({ workflow_runs: observation.workflow_runs }, newHead, number, window, false);
      if (observation.rebuilt_commit !== undefined) check("recorded strict rebuild metadata is corroborated",
        Object.keys(measuredCommit(observation.rebuilt_commit, newHead)).length > 0);
    }
  }
  const owned = observed("owned.json");
  const ownedRuns = attempts("owned.json");
  const ownedFirst = pullRequest(record(owned.owned_first).pull_request);
  const firstObservation = record(owned.owned_first);
  const firstRecord = evidenceRecord(firstObservation.record);
  const historical = record(firstObservation.base_ref);
  const historicalSha = historical.oid;
  const ownedLive = typeof ids.OWNED_PR === "number" ? livePulls.get(ids.OWNED_PR) : undefined;
  const currentBase = record(ownedLive?.base).sha;
  const strictB = record(observed("strict.json").strict_b);
  const strictFinal = pullRequest(strictB.final_pull_request);
  const strictLive = typeof ids.STRICT_B_PR === "number" ? livePulls.get(ids.STRICT_B_PR) : undefined;
  const strictRecord = evidenceRecord(strictB.record);
  const strictMergedAt = captureTimestamp(strictFinal.mergedAt);
  const strictAttempt = attempts("strict.json")[3];
  const ownedAcceptedAt = acceptedAt(captures("owned.json")[0]);
  const proposal = fullSha(firstRecord.resultingHead) ? record(ghMaybe(["api", `repos/tailrocks/velnor-lab/commits/${str(firstRecord.resultingHead)}`])) : {};
  const comparison = fullSha(historicalSha) && fullSha(currentBase) && historicalSha !== currentBase ?
    record(ghMaybe(["api", `repos/tailrocks/velnor-lab/compare/${str(historicalSha)}...${str(currentBase)}`])) : {};
  const historicalBase = passed("strict.json") && historical.__typename === "Commit" && fullSha(historicalSha) &&
    (ownedFirst.baseRefOid === undefined || ownedFirst.baseRefOid === historicalSha) &&
    firstRecord.pullRequestNumber === ids.OWNED_PR && firstRecord.resultingHead === ownedFirst.headRefOid &&
    proposal.sha === firstRecord.resultingHead && list(proposal.parents).length === 1 && record(list(proposal.parents)[0]).sha === historicalSha &&
    strictAttempt !== undefined && strictAttempt.capture.id === strictB.run_id && strictAttempt.capture.id === ids.STRICT_B_RUN &&
    strictRecord.pullRequestNumber === ids.STRICT_B_PR && strictRecord.resultingHead === ids.STRICT_B_HEAD_NEW &&
    matchesPullSnapshot(strictFinal, ids.STRICT_B_PR, strictRecord.resultingHead) && strictFinal.state === "MERGED" &&
    record(strictFinal.mergeCommit).oid === historicalSha && strictMergedAt !== undefined && ownedAcceptedAt !== undefined && strictMergedAt < ownedAcceptedAt &&
    strictLive !== undefined && strictLive.number === ids.STRICT_B_PR && record(strictLive.base).ref === "tap-experiment" &&
    strictLive.merge_commit_sha === historicalSha && captureTimestamp(strictLive.merged_at) === strictMergedAt &&
    appMerger(strictFinal, strictLive) && comparison.status === "ahead" && record(comparison.base_commit).sha === historicalSha &&
    record(comparison.merge_base_commit).sha === historicalSha;
  const witness: OwnedBaseWitness | undefined = historicalBase && typeof ids.OWNED_PR === "number" && typeof firstRecord.resultingHead === "string" && typeof historicalSha === "string" ?
    { number: ids.OWNED_PR, head: firstRecord.resultingHead, base: historicalSha } : undefined;
  for (const [index, key] of ["owned_first", "owned_approved", "owned_stale"].entries()) {
    const observation = record(owned[key]);
    if (Object.keys(observation).length === 0) continue;
    const snapshot = pullRequest(observation.pull_request);
    const head = key === "owned_stale" ? evidenceRecord(observation.record).resultingHead : ownedFirst.headRefOid;
    const lastAt = acceptedAt(captures("owned.json")[index + 1]) ?? endedByNext("owned.json");
    verifyPull({ snapshot, number: ids.OWNED_PR, head, start: start(ownedRuns[index]), end: lastAt, final: key === "owned_stale" && passed("owned.json"), witness: key === "owned_stale" ? undefined : witness });
    verifyRecord(observation.record, ids.OWNED_PR, head);
    const checksStart = key === "owned_approved" ? start(ownedRuns[0]) : start(ownedRuns[index]);
    const checksEnd = key === "owned_approved" ? acceptedAt(captures("owned.json")[1]) ?? 0 : lastAt;
    if (key === "owned_approved" && observation.check_runs !== undefined) {
      const original = checkRunsOf(record(owned.owned_first).check_runs);
      const reused = checkRunsOf(observation.check_runs);
      check("unchanged owned head reuses its original required checks", requiredChecks.every(({ name, app }) => {
        const before = original.filter((item) => item.name === name && record(item.app).id === app);
        const after = reused.filter((item) => item.name === name && record(item.app).id === app);
        return before.length === 1 && after.length === 1 && before[0]?.id === after[0]?.id &&
          before[0]?.head_sha === after[0]?.head_sha && before[0]?.completed_at === after[0]?.completed_at;
      }));
    }
    checkChecksReadback(observation, head, ids.OWNED_PR, { start: checksStart, end: checksEnd }, key === "owned_first" && passed("owned.json"), key === "owned_first" && passed("owned.json"));
    if (key === "owned_first") {
      checkOwnedWait(observation, { number: ids.OWNED_PR, head, start: start(ownedRuns[index]), end: lastAt }, passed("owned.json"));
      if (passed("owned.json")) {
        const live = typeof ids.OWNED_PR === "number" ? livePulls.get(ids.OWNED_PR) : undefined;
        check("owned proposal uses the effective immutable-base CODEOWNERS blob", effectiveOwnedCodeowners(snapshot, observation.base_ref, live, historicalBase));
      }
    }
  }
  const negative = record(owned.negative_control);
  let negativeProof: NegativeProof = {};
  if (Object.keys(negative).length > 0) {
    const first = pullRequest(negative.pull_request);
    const final = pullRequest(negative.final_pull_request);
    const firstAt = ownedRuns.at(-1)?.capture.terminalAt ?? Number.POSITIVE_INFINITY;
    const lastAt = captureTimestamp(final.mergedAt) ?? endedByNext("owned.json");
    verifyPull({ snapshot: first, number: ids.NEG_PR, head: ids.NEG_HEAD, start: firstAt, end: lastAt });
    verifyPull({ snapshot: final, number: ids.NEG_PR, head: ids.NEG_HEAD, start: firstAt, end: endedByNext("owned.json"), final: passed("owned.json") });
    check("negative control observation records the measured head", negative.head_sha === ids.NEG_HEAD && fullSha(ids.NEG_HEAD));
    checkChecksReadback(negative, ids.NEG_HEAD, ids.NEG_PR, { start: firstAt, end: lastAt }, passed("owned.json"));
    negativeProof = checkNegativeReadbacks(negative, ids, { start: firstAt, end: lastAt }, passed("owned.json"));
  }
  checkOwnedReviews(owned, ids, ownedRuns, acceptedAt(captures("owned.json")[2]), endedByNext("owned.json"), passed("owned.json"));
  checkDirectReadbacks(observed("direct.json"), ids, attempts("direct.json")[0], now);
  return { held, strict: strictProof, negative: negativeProof };
}

function within(value: Json | undefined, start: number, end: number): boolean {
  const at = captureTimestamp(value);
  return at !== undefined && at >= start && at <= end;
}

function checkOwnedWait(
  owned: RecordJson,
  measured: { number: Json | undefined; head: Json | undefined; start: number; end: number },
  passed: boolean,
): void {
  if (!passed && owned.wait_started_at === undefined && owned.wait_ended_at === undefined && owned.samples === undefined) return;
  const start = captureTimestamp(owned.wait_started_at);
  const end = captureTimestamp(owned.wait_ended_at);
  const samples = list(owned.samples).map(record);
  const checkTimes = [
    ...checkWorkflowPaths.map((path, index) => selectedWorkflowCheck(owned.check_runs, owned.workflow_runs, path, requiredChecks[index]?.name ?? "", measured.head, measured.number)),
    ...checkRunsOf(owned.check_runs).filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === measured.head),
  ].map((item) => captureTimestamp(item?.completed_at) ?? 0);
  check("CODEOWNERS samples record the measured PR and an elapsed observation interval",
    start !== undefined && start >= Math.max(measured.start, ...checkTimes) && start <= measured.end &&
    (end === undefined ? !passed && owned.wait_ended_at === undefined : end >= start && end <= measured.end) &&
    (owned.samples === undefined || Array.isArray(owned.samples)) &&
    typeof measured.number === "number" && fullSha(measured.head) &&
    samples.every((sample, index) => {
      const previous = index === 0 ? start : captureTimestamp(samples[index - 1]?.observed_at);
      return previous !== undefined && within(sample.observed_at, previous, end ?? measured.end) &&
        sample.number === measured.number && sample.headRefOid === measured.head &&
        (sample.mergedAt === undefined || sample.mergedAt === null || within(sample.mergedAt, measured.start, captureTimestamp(sample.observed_at) ?? 0));
    }) &&
    (!passed || end !== undefined && end - start >= 600_000 && samples.length >= 2 &&
      captureTimestamp(samples[0]?.observed_at) === start && captureTimestamp(samples.at(-1)?.observed_at) === end &&
      samples.every((sample) => sample.reviewDecision === "REVIEW_REQUIRED" && sample.mergeStateStatus === "BLOCKED" && sample.mergedAt === null)));
}

function checkOwnedReviews(
  owned: RecordJson,
  ids: RecordJson,
  dispatches: CompletedDispatch[],
  staleAcceptedAt: number | undefined,
  stageEndedAt: number,
  passed: boolean,
): void {
  const approved = record(owned.owned_approved);
  const stale = record(owned.owned_stale);
  const head = pullRequest(approved.pull_request).headRefOid;
  const approvedAfter = dispatches[1]?.capture.terminalAt ?? Number.POSITIVE_INFINITY;
  const approvedBefore = staleAcceptedAt ?? stageEndedAt;
  const owner = (review: RecordJson): boolean => record(review.user).login === "donbeave" || record(review.author).login === "donbeave";
  const approvals = list(approved.reviews).map(record).filter((review) => review.state === "APPROVED" && owner(review));
  const dismissals = list(stale.reviews).map(record).filter((review) => review.state === "DISMISSED" && owner(review));
  if (approved.reviews === undefined && stale.reviews === undefined && !passed) return;
  if (typeof ids.OWNED_PR !== "number" || !fullSha(head)) {
    check("owned reviews identify the measured pull request and head", false);
    return;
  }
  const live = flattenPages(gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/pulls/${ids.OWNED_PR}/reviews?per_page=100`])).map(record);
  const attributable = (review: RecordJson): boolean => typeof review.id === "number" &&
    review.commit_id === head && within(review.submitted_at, approvedAfter, approvedBefore);
  const sameReview = (left: RecordJson, right: RecordJson): boolean => left.id === right.id && attributable(right) &&
    captureTimestamp(left.submitted_at) === captureTimestamp(right.submitted_at);
  check("owned review readbacks bind approval and dismissal to the measured head and interval",
    approvals.every((review) => attributable(review) && live.some((item) => sameReview(review, item) && owner(item))) &&
    dismissals.every((review) => attributable(review) && approvals.some((item) => sameReview(review, item)) &&
      live.some((item) => item.state === "DISMISSED" && sameReview(review, item) && owner(item))) &&
    (!passed || approvals.length > 0 && dismissals.length > 0));
}

function checkNegativeReadbacks(negative: RecordJson, ids: RecordJson, window: { start: number; end: number }, needsGreen: boolean): NegativeProof {
  const head = str(ids.NEG_HEAD);
  const number = ids.NEG_PR;
  const liveRunPages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${head}&per_page=100`]);
  const liveRuns = workflowRunPages(liveRunPages);
  const recordedRuns = list(negative.workflow_runs).map(record);
  const latest = (runs: RecordJson[], path: string): RecordJson | undefined => runs.filter((run) =>
    str(run.path).split("@")[0] === path && run.head_sha === head && run.event === "pull_request" &&
    list(run.pull_requests).map(record).some((pr) => pr.number === number)).sort((a, b) =>
      (captureTimestamp(b.created_at) ?? 0) - (captureTimestamp(a.created_at) ?? 0) || (num(b.id) ?? 0) - (num(a.id) ?? 0))[0];
  const liveCheckPages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${head}/check-runs?filter=all&per_page=100`]);
  const liveChecks = checkRunsOf(liveCheckPages);
  const recordedChecks = checkRunsOf(negative.check_runs);
  const liveRunPagesValid = validWorkflowRunPages(liveRunPages);
  const liveCheckPagesValid = validCheckRunPages(liveCheckPages);
  check("live negative control workflow pages have the expected shape", liveRunPagesValid);
  check("live negative control filter-all check pages have the expected shape", liveCheckPagesValid);
  check("negative control workflow and check evidence records complete typed listings",
    Array.isArray(negative.workflow_runs) && Array.isArray(negative.jobs_by_run) &&
    Number.isSafeInteger(record(negative.check_runs).total_count) &&
    num(record(negative.check_runs).total_count) === recordedChecks.length &&
    validItems([{ total_count: recordedRuns.length, workflow_runs: negative.workflow_runs }], "workflow_runs") &&
    recordedRuns.every((run) => Number.isSafeInteger(run.id) && str(run.path) !== "" && fullSha(run.head_sha) && str(run.event) !== "" && str(run.status) !== ""));
  const recordedRunsValid = Array.isArray(negative.workflow_runs) && negative.workflow_runs.every((item) =>
    typeof item === "object" && item !== null && !Array.isArray(item) && Number.isSafeInteger(record(item).id) &&
    str(record(item).path) !== "" && fullSha(record(item).head_sha) && str(record(item).event) !== "" && str(record(item).status) !== "");
  const recordedChecksValid = Array.isArray(record(negative.check_runs).check_runs) && recordedChecks.every((item) =>
    Number.isSafeInteger(item.id) && str(item.name) !== "" && fullSha(item.head_sha) &&
    Number.isSafeInteger(record(item.app).id) && str(item.status) !== "");
  check("negative control workflow and check evidence is complete",
    recordedRunsValid && recordedChecksValid && liveRunPagesValid && liveCheckPagesValid &&
    recordedRuns.length === liveRuns.length && recordedRuns.every((item) => liveRuns.some((live) => live.id === item.id)) &&
    recordedChecks.length === liveChecks.length && recordedChecks.every((item) => liveChecks.some((live) => live.id === item.id)));
  if (!needsGreen && recordedRuns.length === 0 && recordedChecks.length === 0) {
    check("empty negative control activity is corroborated", recordedRunsValid && recordedChecksValid &&
      num(record(list(liveRunPages)[0]).total_count) === 0 && num(record(list(liveCheckPages)[0]).total_count) === 0 &&
      liveRuns.length === 0 && liveChecks.length === 0);
  }
  const setupAt = captureTimestamp(record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${ids.SETUP_PR}`])).merged_at);
  const livePull = record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${number}`]));
  const firstActivity = [
    ...[...recordedRuns, ...liveRuns].filter((run) => checkWorkflowPaths.some((path) => str(run.path).split("@")[0] === path) &&
      run.head_sha === head && run.event === "pull_request" && list(run.pull_requests).map(record).some((pr) => pr.number === number))
      .flatMap((run) => [captureTimestamp(run.created_at), captureTimestamp(run.run_started_at)]),
    ...[...recordedChecks, ...liveChecks].filter((item) => requiredChecks.some(({ name, app }) => item.name === name && record(item.app).id === app) && item.head_sha === head)
      .flatMap((item) => [captureTimestamp(item.started_at), captureTimestamp(item.completed_at)]),
  ].filter((time): time is number => time !== undefined).sort((left, right) => left - right)[0];
  const recordedCreation = captureTimestamp(livePull.created_at);
  const exactMerge = captureTimestamp(pullRequest(negative.final_pull_request).mergedAt);
  const observedPull = pullRequest(negative.pull_request);
  const ownerAuthor = str(record(observedPull.author).login);
  const liveOwner = str(record(livePull.user).login);
  const claimedMerge = needsGreen || pullRequest(negative.final_pull_request).state === "MERGED" ||
    pullRequest(negative.final_pull_request).mergedAt !== null && pullRequest(negative.final_pull_request).mergedAt !== undefined ||
    livePull.merged_at !== null && livePull.merged_at !== undefined;
  check("negative control creation follows setup and precedes required activity and its exact merge",
    ownerAuthor === "donbeave" && liveOwner === "donbeave" &&
      setupAt !== undefined && recordedCreation !== undefined && recordedCreation >= setupAt &&
      recordedCreation >= window.start && recordedCreation <= window.end && (!needsGreen || firstActivity !== undefined) &&
      (firstActivity === undefined || recordedCreation <= firstActivity) &&
      (!claimedMerge || exactMerge !== undefined && recordedCreation <= exactMerge));
  if (claimedMerge) {
    const finalPull = pullRequest(negative.final_pull_request);
    check("negative control merger matches the observed Owner action",
      finalPull.state === "MERGED" && captureTimestamp(finalPull.mergedAt) !== undefined &&
      str(record(finalPull.mergedBy).login) === "donbeave" && str(record(livePull.merged_by).login) === "donbeave");
  }
  const jobGroups = list(negative.jobs_by_run).map(record);
  const selectedIds = new Set<Json>();
  const checkJobs = (runId: number, runAttempt: Json | undefined, capture: RecordJson | undefined, requiresJobs: boolean, requiresMarker: boolean): void => {
    const jobs = list(capture?.jobs).map(record);
    const liveJobPages = gh(["api", "--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs/${runId}/jobs?per_page=100`]);
    const liveJobs = jobsOf(liveJobPages);
    const liveJobPagesValid = validJobPages(liveJobPages);
    check("negative control live jobs listing has an exhaustive typed envelope", liveJobPagesValid);
    check("negative control selected job group completeness matches the live run",
      liveJobPagesValid && (!requiresJobs || capture !== undefined && jobs.length > 0) &&
      (capture === undefined ? liveJobs.length === 0 :
        Array.isArray(capture.jobs) && validJobPages([{ total_count: jobs.length, jobs: capture.jobs }]) &&
        jobs.length === liveJobs.length && new Set(jobs.map((job) => job.id)).size === jobs.length));
    if (capture === undefined) return;
    const isBound = (job: RecordJson): boolean => job.run_id === runId && job.head_sha === head &&
      (job.run_attempt === undefined || job.run_attempt === runAttempt) &&
      within(job.started_at, window.start, window.end) &&
      (job.completed_at === null || within(job.completed_at, captureTimestamp(job.started_at) ?? window.start, window.end));
    const markerRan = (entries: RecordJson[]): boolean => entries.some((job) => isBound(job) && list(job.steps).map(record).some((step) =>
      step.name === "Negative control verifier ran" && step.conclusion === "success" &&
      within(step.completed_at ?? job.completed_at, window.start, window.end)));
    check("negative control recorded jobs are attributable to the measured run",
      jobs.every((job) => isBound(job) && liveJobs.some((item) =>
        typeof job.id === "number" && item.id === job.id && isBound(item) &&
        item.status === job.status && item.conclusion === job.conclusion && captureTimestamp(item.started_at) === captureTimestamp(job.started_at) &&
        captureTimestamp(item.completed_at) === captureTimestamp(job.completed_at))) &&
      (!requiresMarker || markerRan(jobs) && markerRan(liveJobs)));
  };
  const selected: NegativeProof = {};
  for (const [index, path] of checkWorkflowPaths.entries()) {
    const recorded = latest(recordedRuns, path);
    const live = latest(liveRuns, path);
    if (recorded === undefined && !needsGreen) continue;
    const runId = num(recorded?.id);
    if (runId === undefined || live?.id !== runId) {
      check("negative control readback identifies the latest measured workflow run", false);
      continue;
    }
    const corroborated = recorded !== undefined && Number.isSafeInteger(recorded.run_attempt) && (num(recorded.run_attempt) ?? 0) > 0 &&
      recorded.run_attempt === live.run_attempt && recorded.path === live.path && recorded.head_sha === live.head_sha &&
      recorded.check_suite_id === live.check_suite_id && Number.isSafeInteger(recorded.check_suite_id) && (num(recorded.check_suite_id) ?? 0) > 0 &&
      recorded.status === live.status && recorded.conclusion === live.conclusion && liveRunPagesValid && liveCheckPagesValid;
    check("negative control selected run identity and attempt match live evidence", corroborated);
    if (!corroborated || recorded === undefined) continue;
    if (index === 0) {
      selected.formula = recorded;
      const formulaCheck = recordedChecks.filter((item) => item.name === "Formula checks" && record(item.app).id === 15368 &&
        item.head_sha === head && record(item.check_suite).id === recorded.check_suite_id && liveChecks.some((liveCheck) => liveCheck.id === item.id && liveCheck.name === item.name && record(liveCheck.app).id === 15368 && liveCheck.head_sha === head && record(liveCheck.check_suite).id === recorded.check_suite_id));
      const source = immutableWorkflowContent(recorded, path, null);
      check("negative control Formula run uses the immutable planned replacement workflow", formulaCheck.length === 1 && source !== undefined && negativeFormulaSemantics(source));
    } else selected.other = recorded;
    selectedIds.add(runId);
    checkJobs(runId, live.run_attempt, jobGroups.find((entry) => entry.run_id === runId), needsGreen, needsGreen && index === 0);
    if (needsGreen) {
      const wanted = requiredChecks[index];
      const current = (item: RecordJson): boolean => item.name === wanted?.name && record(item.app).id === wanted?.app &&
        typeof live.check_suite_id === "number" && record(item.check_suite).id === live.check_suite_id &&
        item.head_sha === head && item.status === "completed" && item.conclusion === "success" &&
        within(item.completed_at, window.start, window.end);
      check("negative control latest run and associated check succeeded",
        live.status === "completed" && live.conclusion === "success" && within(live.created_at, window.start, window.end) &&
        recordedChecks.some((item) => current(item) && liveChecks.some((liveCheck) => current(liveCheck) && liveCheck.id === item.id)));
    }
    if (index === 1) {
      check("negative control selected Other run uses its immutable original workflow",
        immutableWorkflowRevision(live, path));
    }
  }
  const jobGroupIds = jobGroups.map((entry) => entry.run_id);
  check("negative control job groups use unique measured workflow runs",
    (negative.jobs_by_run === undefined || Array.isArray(negative.jobs_by_run)) &&
    new Set(jobGroupIds).size === jobGroupIds.length && jobGroupIds.every((id) => recordedRuns.some((run) => run.id === id) && liveRuns.some((run) => run.id === id)));
  for (const capture of jobGroups) {
    if (selectedIds.has(capture.run_id)) continue;
    const runId = num(capture.run_id);
    const live = liveRuns.find((run) => run.id === runId);
    if (runId !== undefined && live !== undefined && recordedRuns.some((run) => run.id === runId)) {
      checkJobs(runId, live.run_attempt, capture, false, false);
    }
  }
  if (needsGreen) {
    const dco = (items: RecordJson[]): RecordJson | undefined => {
      const checks = items.filter((item) => item.name === "DCO" && record(item.app).id === 974774 && item.head_sha === head);
      const latestId = Math.max(...checks.map((item) => num(item.id) ?? Number.NaN));
      const matches = checks.filter((item) => item.id === latestId);
      return matches.length === 1 ? matches[0] : undefined;
    };
    const latestDco = dco(liveChecks);
    check("negative control latest DCO result matches the measured check",
      latestDco !== undefined && typeof latestDco.id === "number" && latestDco.id === dco(recordedChecks)?.id &&
      latestDco.status === "completed" && latestDco.conclusion === "success" && within(latestDco.completed_at, window.start, window.end));
  }
  if (needsGreen || negative.pr_checks !== undefined) {
    const capture = record(negative.pr_checks);
    const checks = str(capture.stdout).split(/\r?\n/).filter((line) => line.length > 0).map((line) => line.split("\t"));
    check("negative control captured current checks for the measured pull request",
      capture.pull_request_number === number && typeof capture.stdout === "string" && typeof capture.stderr === "string" &&
      equal(capture.argv ?? null, ["gh", "pr", "checks", String(number), "--repo", "tailrocks/velnor-lab"]) &&
      checks.length > 0 && checks.every((item) => item.length >= 4) &&
      (!needsGreen || capture.exit_code === 0 && requiredChecks.every(({ name }) => {
        const matching = checks.filter((item) => item[0] === name);
        return matching.length > 0 && matching.every((item) => item[1] === "pass");
      })));
  }
  return selected;
}

function checkDirectReadbacks(direct: RecordJson, ids: RecordJson, attempt: CompletedDispatch | undefined, now: number): void {
  const app = evidenceRecord(direct.record);
  if (direct.record !== undefined) {
    check("direct push observation matches the measured run's record",
      attempt !== undefined && direct.run_id === attempt.capture.id && app.ref === "refs/heads/tap-experiment" &&
      app.attemptedSha === direct.app_attempted_sha && app.beforeSha === direct.app_base_before &&
      app.afterSha === direct.app_base_after && app.pushExitCode === direct.app_push_exit_code);
  }
  const actors = ["app", "owner"].filter((actor) => direct[`${actor}_rule_suite_detail`] !== undefined);
  if (actors.length === 0) return;
  const seen = new Set<number>();
  const actorIds = new Map<string, number>();
  for (const actor of actors) {
    const captured = record(direct[`${actor}_rule_suite_detail`]);
    const id = num(captured.id);
    const compare = (item: RecordJson): boolean => item.id === id && item.ref === "refs/heads/tap-experiment" &&
      item.before_sha === direct[`${actor}_base_before`] && item.after_sha === direct[`${actor}_attempted_sha`];
    if (id === undefined || !Number.isSafeInteger(id) || id <= 0 || seen.has(id)) {
      check("direct push rule suite has a unique measured ID", false);
      continue;
    }
    seen.add(id);
    const live = record(gh(["api", `repos/tailrocks/velnor-lab/rulesets/rule-suites/${id}`]));
    const capturedList = flattenPages(direct[`${actor}_rule_suite_listing`] ?? null).map(record);
    const recordedItem = capturedList.find(compare);
    const at = captureTimestamp(live.pushed_at);
    const lower = attempt?.run.startedAt ?? attempt?.run.createdAt ?? Number.POSITIVE_INFINITY;
    const upper = actor === "app" ? attempt?.capture.terminalAt ?? 0 : now;
    const relevant = (detail: RecordJson): Json => list(detail.rule_evaluations).map(record).filter((entry) =>
      entry.rule_type === "pull_request" && record(entry.rule_source).id === ids.RULESET_ID).map((entry) => entry.result ?? null);
    check("direct push rule suite records the measured ref, commits and push time",
      compare(captured) && compare(live) && recordedItem !== undefined && at !== undefined && at >= lower && at <= upper &&
      [captured, live, recordedItem].every((item) => captureTimestamp(item.pushed_at) === at) &&
      [captured, recordedItem].every((item) =>
        ["actor_id", "actor_name", "repository_id"].every((key) => item[key] === live[key])) &&
      captured.result === live.result && equal(relevant(captured), relevant(live)));
    const actorId = num(live.actor_id);
    const expectedName = actor === "app" ? "tailrocks-lab-tap-bot[bot]" : "donbeave";
    const actorValid = actorId !== undefined && Number.isSafeInteger(actorId) && actorId > 0 && live.actor_name === expectedName;
    check("direct push suite identifies the expected actor", actorValid);
    if (actorValid) actorIds.set(actor, actorId);
  }
  if (actors.length === 2) check("direct push controls have distinct actors", actorIds.has("app") && actorIds.has("owner") && actorIds.get("app") !== actorIds.get("owner"));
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

function rulesetInventory(value: Json | undefined): RecordJson | undefined {
  if (!Array.isArray(value)) return undefined;
  const inventory: RecordJson = {};
  const ids = new Set<number>();
  for (const entry of value) {
    const { name, id } = record(entry);
    if (typeof name !== "string" || name === "" || typeof id !== "number" ||
      !Number.isSafeInteger(id) || id <= 0 || Object.hasOwn(inventory, name) || ids.has(id)) return undefined;
    inventory[name] = id;
    ids.add(id);
  }
  return inventory;
}

function normalizedPolicy(value: Json | undefined): Json | undefined {
  const policy = record(value);
  if (typeof policy.name !== "string" || typeof policy.target !== "string" || typeof policy.enforcement !== "string" ||
    policy.conditions === null || typeof policy.conditions !== "object" || Array.isArray(policy.conditions) ||
    !Array.isArray(policy.rules) || !Array.isArray(policy.bypass_actors) ||
    !policy.rules.every((rule) => typeof record(rule).type === "string") ||
    !policy.bypass_actors.every((actor) => {
      const item = record(actor);
      if (typeof item.actor_type !== "string" || typeof item.bypass_mode !== "string") return false;
      if (["Integration", "RepositoryRole", "Team", "User"].includes(item.actor_type)) return typeof item.actor_id === "number" && Number.isSafeInteger(item.actor_id) && item.actor_id > 0;
      if (item.actor_type === "DeployKey") return item.actor_id === null;
      if (item.actor_type === "OrganizationAdmin") return item.actor_id === undefined || item.actor_id === null || typeof item.actor_id === "number" && Number.isSafeInteger(item.actor_id);
      return false;
    })) return undefined;
  const actors = policy.bypass_actors.map((actor) => {
    const item = record(actor);
    if (item.actor_type === "OrganizationAdmin") {
      const { actor_id: _ignored, ...rest } = item;
      return rest;
    }
    if (item.actor_type === "DeployKey") return { ...item, actor_id: null };
    return item;
  });
  const normalize = (item: Json): Json => {
    if (Array.isArray(item)) return item.map(normalize).sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    if (item !== null && typeof item === "object") return Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b)).map(([key, child]) => [key, normalize(child)]));
    return item;
  };
  return normalize({ name: policy.name, target: policy.target, enforcement: policy.enforcement, conditions: policy.conditions, rules: policy.rules, bypass_actors: actors });
}

function rulesetNames(value: Json | undefined): Json[] {
  return list(value).map((entry) => typeof entry === "string" ? entry : record(entry).name ?? null);
}

function capturedRulesetInventories(snapshot: RecordJson): Json[] {
  return [
    ...(snapshot.ruleset_inventory === undefined ? [] : [snapshot.ruleset_inventory]),
    ...(snapshot.rulesets !== undefined && list(snapshot.rulesets).some((entry) => typeof entry !== "string") ? [snapshot.rulesets] : []),
  ];
}

async function isFrozenCapture(paths: string[]): Promise<boolean> {
  const hashes: Record<string, string> = {
    "cleanup.json": "ee9340306db00b57fb1a2643ac785eaeadfff6b043e9b44356e4c368f70d5b82",
    "direct.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "dispatch.json": "f4fb943761cb59401d9d2bb6d237c3beae650d4d65131084446f5c9470b49f7f",
    "fresh.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "ids.env": "71096abdbe4c27adb86a1fc4bc0b0d219776a6d0ea36705cd4caea1f83982352",
    "lab-after.json": "c053af7f6a76656a57aa3bc477c51632c32c6c0051a7319ff6e02cbca77ea913",
    "lab-before.json": "d533ad7e8325e11eec886d785693a9b6c7d0dd06bb726856a906ccf2d3d5f184",
    "owned.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "preflight.json": "333498ec13d638bcded53d818793dceaecc8384b9ef023c9eca5b51088c98efa",
    "rerun.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
    "ruleset.json": "95c418aa41c786b41e6b744e994d2f955e7035084bc63346db0624b7d07d9966",
    "setup.json": "637ce99189664868c3ddab125a7d84e476976f5812eb5a141e45e678b0361ede",
    "strict.json": "5fdc9a1351db4ef7132b6b6cbf26f5076563d41a6a11ac5ba1fca3e864bb7d2c",
  };
  if (!equal([...paths].sort(), Object.keys(hashes).sort())) return false;
  for (const path of paths) {
    const bytes = await Bun.file(join(rawPath, path)).arrayBuffer();
    if (createHash("sha256").update(new Uint8Array(bytes)).digest("hex") !== hashes[path]) return false;
  }
  const result = await Bun.file(new URL("result.md", root)).arrayBuffer();
  return createHash("sha256").update(new Uint8Array(result)).digest("hex") === "6ca27ff765e8bab35c40a8123b7b255cca3af5ff972235484c4104ca4846bebb";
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
  for (const name of required) {
    try {
      files[name] = record(parseArchivedJson(await Bun.file(new URL(name, rawDir)).text()));
    } catch {
      throw new Error("Archived evidence could not be parsed");
    }
  }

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
  if (setupStatus === "pass") {
    const setupSha = "5225112d5038a4b896c9d3d20deca59fd3c4fa20";
    const ownersSha = "48af9e9870beea1a74e55865af15df8cb836c15b";
    const expected = {
      ".github/workflows/tap-experiment.yml": "c7b0dce52b6ec54b4144e17e5ffe231c4be390f0",
      ".github/workflows/tap-experiment-check.yml": "843325810b33e2cd0609f6f0b3766386f820f734",
      ".github/workflows/tap-experiment-other.yml": "dbe603f161899faf4ab3269b5e360b53efa1dcfc",
    };
    const tree = record(gh(["api", `repos/tailrocks/velnor-lab/git/trees/${setupSha}?recursive=1`]));
    const entries = list(tree.tree).map(record);
    const ownersCommit = record(gh(["api", `repos/tailrocks/velnor-lab/commits/${ownersSha}`]));
    const owners = record(gh(["api", `repos/tailrocks/velnor-lab/contents/.github/CODEOWNERS?ref=${ownersSha}`]));
    check("immutable setup workflows and branch-only CODEOWNERS match the plan",
      tree.sha === setupSha && tree.truncated === false && Object.entries(expected).every(([path, sha]) =>
        entries.some((entry) => entry.path === path && entry.type === "blob" && entry.sha === sha)) &&
      Object.entries(expected).filter(([path]) => path !== ".github/workflows/tap-experiment.yml").every(([path, sha]) => setupWorkflowFiles[path] === sha) &&
      setupObserved.codeowners_commit === ownersSha && ownersCommit.sha === ownersSha && list(ownersCommit.parents).length === 1 && record(list(ownersCommit.parents)[0]).sha === setupSha &&
      setupObserved.codeowners_blob === "a99189f09e77f34503d6a3f81cb14f4da1cfaf97" && owners.path === ".github/CODEOWNERS" && owners.sha === setupObserved.codeowners_blob && owners.encoding === "base64" && str(owners.content).replace(/\s/g, "") === "Ly5naXRodWIvIEBkb25iZWF2ZQovQ09ERU9XTkVSUyBAZG9uYmVhdmUK");
  }
  const beforeSettings = record(files["lab-before.json"].settings);
  const beforeActions = record(beforeSettings.actions);
  const expectedRulesets = ["lab-zigbuild-tags", "protect-main", "protect-tags", "release-tags-probe"];
  const preflightAborted = files["preflight.json"].status === "fail";
  const initialRuleNames = rulesetNames(files["lab-before.json"].rulesets);
  const usualRuleNames = preflightAborted ? initialRuleNames.filter((name) => name !== "tap-experiment") : initialRuleNames;
  check("passed initial lab-state measurement matches expected baseline", str(files["lab-before.json"].status) !== "pass" || beforeSettings.allow_auto_merge === false && beforeSettings.default_branch === "main" && beforeSettings.delete_branch_on_merge === true && beforeSettings.visibility === "public" && beforeActions.enabled === true && beforeActions.allowed_actions === "all" && beforeActions.sha_pinning_required === false && equal(usualRuleNames, expectedRulesets));
  checkRulesetCapture(files["ruleset.json"], ids.RULESET_ID);
  const firstDispatch = record(files["dispatch.json"].observed);

  const allRawPaths = [...new Bun.Glob("**/*").scanSync({ cwd: rawPath, dot: true, onlyFiles: true })];
  const frozenCapture = await isFrozenCapture(allRawPaths);
  let rawClean = true;
  let allJsonHaveStatus = true;
  let allRecordsHaveObserved = true;
  const secretLike = /(gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|Bearer\s+[A-Za-z0-9._~+/-]{20,}|(?:access[_-]?token|private[_-]?key|client[_-]?secret)\s*[:=]\s*["']?[A-Za-z0-9._~+/-]{16,})/i;
  for (const path of allRawPaths) {
    const text = await Bun.file(join(rawPath, path)).text();
    rawClean &&= !secretLike.test(text);
    if (path.endsWith(".json")) {
      const value = record(parseArchivedJson(text));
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
  const recordedDispatches = dispatchStatus === "not_run" ? [] : readDispatches(firstDispatch, ids.FIRST_RUN, now);
  const lastDispatch = recordedDispatches?.at(-1);
  const consistentDispatch = dispatchStatus === "not_run" ?
    ids.FIRST_RUN === undefined && Object.keys(firstDispatch).length === 0 :
    dispatchMeasurementMatches(lastDispatch?.capture, dispatchStatus, str(files["dispatch.json"].reason));
  check("dispatch capture supports its recorded outcome", consistentDispatch);
  if (!consistentDispatch || recordedDispatches === undefined) {
    reportChecks(verdict);
    return;
  }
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
  const laterDispatchFailed = dispatchStatus === "fail" && recordedDispatches.length > 1 && lastDispatch !== undefined;
  const firstFailedOrder = Math.min(...failures.map((name) => orderByFile[laterDispatchFailed && name === "dispatch.json" ? lastDispatch.slot.file : name] ?? Number.POSITIVE_INFINITY));
  const snapshotFiles = preflightAborted ? ["lab-before.json", "lab-after.json", "cleanup.json"] : ["lab-after.json", "cleanup.json"];
  check("no later measurement passes after a failure", !Number.isFinite(firstFailedOrder) || !required.some((name) => !snapshotFiles.includes(name) && status(name) === "pass" && (orderByFile[name] ?? 0) > firstFailedOrder));
  const measurementFiles = new Set(dispatchPlan.map((slot) => slot.file));
  for (const file of measurementFiles) {
    const attempts = recordedDispatches.filter(({ slot }) => slot.file === file);
    if (attempts.length > 0) check("dispatches follow the preceding completed measurements",
      [...measurementFiles].filter((prior) => orderByFile[prior] < orderByFile[file]).every((prior) => status(prior) === "pass"));
    if (status(file) === "pass") check("passed measurement has all planned bounded dispatches",
      attempts.length === dispatchPlan.filter((slot) => slot.file === file).length && attempts.every(({ capture }) => timely(capture)));
    if (attempts.some(({ capture }) => timely(capture)) && status(file) === "not_run") check("dispatch-only evidence stops at its failed wait",
      laterDispatchFailed && file === lastDispatch.slot.file);
  }
  if (laterDispatchFailed) check("later dispatch failure stops its measurement",
    (status(lastDispatch.slot.file) === "not_run" || status(lastDispatch.slot.file) === "fail" &&
      dispatchMeasurementMatches(lastDispatch.capture, "fail", str(files[lastDispatch.slot.file]?.reason))) &&
    recordedDispatches.every(({ slot }) => slot.file === lastDispatch.slot.file || status(slot.file) === "pass"));
  check("failed records name the failed predicate", failures.every((name) => str(files[name]?.reason).length > 0) && (failures.length === 0 || failedStages.some((stage) => new RegExp(`Failed predicate: measurement ${stage}`, "i").test(result)) || /Failed predicate: cleanup/i.test(result)));

  const before = record(files["lab-before.json"]);
  const after = record(files["lab-after.json"]);
  const projection = (value: RecordJson): Json => ({ settings: value.settings ?? null, rulesets: rulesetNames(value.rulesets) });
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
  const preflightRuleNames = rulesetNames(initialRulesets);
  const collisions = preflight.collisions;
  const hasCollision = Object.keys(initialBranches ?? {}).length > 0 || Object.keys(initialPulls ?? {}).length > 0 ||
    Object.keys(initialRuns ?? {}).length > 0 || preflightRuleNames.includes("tap-experiment");
  const noCreatedResources = created.ruleset === null && createdBranches.length === 0 && createdPrs.length === 0 && createdRuns.length === 0;
  check("preflight evidence identifies the baseline and its outcome",
    initialBranches !== undefined && initialPulls !== undefined && initialRuns !== undefined &&
    Array.isArray(collisions) && Array.isArray(initialRulesets) && equal(preflightRuleNames, initialRuleNames) &&
    equal(list(preflight.branches), plannedBranches) &&
    (preflight.ruleset_named_tap_experiment_absent === undefined ||
      preflight.ruleset_named_tap_experiment_absent === !preflightRuleNames.includes("tap-experiment")) &&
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
  const afterRuleNames = rulesetNames(after.rulesets);
  const liveRulesetInventory = rulesetInventory(liveRulesets);
  const recordedRulesets = [preflight, before, record(before.observed), after, record(after.observed)].flatMap(capturedRulesetInventories);
  const initialRecordedRulesets = [preflight, before, record(before.observed)].flatMap(capturedRulesetInventories);
  const beforeInventory = rulesetInventory(before.ruleset_inventory);
  const afterInventory = rulesetInventory(after.ruleset_inventory);
  const identityReadbacksMatch = frozenCapture || beforeInventory !== undefined && Object.entries(beforeInventory).every(([name, id]) => {
    const readback = record(ghMaybe(["api", `repos/tailrocks/velnor-lab/rulesets/${String(id)}`]));
    const original = list(before.ruleset_inventory).map(record).find((entry) => entry.id === id && entry.name === name);
    const restored = list(after.ruleset_inventory).map(record).find((entry) => entry.id === id && entry.name === name);
    const policy = normalizedPolicy(original);
    return readback.id === id && readback.name === name && policy !== undefined && equal(policy, normalizedPolicy(restored) ?? null) && equal(policy, normalizedPolicy(readback) ?? null);
  });
  check("created ruleset is absent and the baseline rulesets are retained",
    Array.isArray(liveRulePages) && liveRulePages.length > 0 && liveRulePages.every(Array.isArray) &&
    liveRulesetInventory !== undefined &&
    (frozenCapture || identityReadbacksMatch && beforeInventory !== undefined && afterInventory !== undefined &&
      equal(beforeInventory, afterInventory) && equal(beforeInventory, liveRulesetInventory) &&
      equal(Object.keys(beforeInventory).sort(), initialRuleNames.slice().sort())) &&
    !Object.values(liveRulesetInventory).includes(ids.RULESET_ID ?? null) &&
    equal(initialRuleNames, afterRuleNames) && equal(afterRuleNames, rulesetNames(liveRulesets)) &&
    (!preflightRuleNames.includes("tap-experiment") || initialRecordedRulesets.some((value) => {
      const inventory = rulesetInventory(value);
      return inventory !== undefined && inventory["tap-experiment"] === liveRulesetInventory["tap-experiment"];
    })) &&
    recordedRulesets.every((value) => {
      const inventory = rulesetInventory(value);
      return inventory !== undefined && Object.entries(inventory).every(([name, id]) =>
        initialRuleNames.includes(name) && liveRulesetInventory[name] === id);
    }));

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
  const closedPulls = new Map<number, RecordJson>();
  const setupTime = captureTimestamp(record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${ids.SETUP_PR}`])).merged_at);
  const directCapture = recordedDispatches.find(({ slot }) => slot.probe === "direct-control")?.capture;
  const experimentEnd = directCapture === undefined || directCapture.kind === "rejected" ? now : directCapture.acceptedAt;
  for (const number of createdPrs) {
    const pull = record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${number}`]));
    const branchesById: [string, string][] = [["FRESH_PR", "fresh"], ["RERUN_PR", "rerun"], ["STRICT_A_PR", "strict-a"], ["STRICT_B_PR", "strict-b"], ["OWNED_PR", "owned"], ["NEG_PR", "negative-control"]];
    const branch = branchesById.find(([key]) => ids[key] === number)?.[1];
    const expectedRef = `velnor/formula/${branch}`;
    const attributed = branch === "negative-control" ? ids.NEG_HEAD === record(pull.head).sha &&
      setupTime !== undefined && within(pull.created_at, setupTime, experimentEnd) &&
      pullRequest(record(record(files["owned.json"].observed).negative_control).pull_request).headRefOid === ids.NEG_HEAD :
      recordedDispatches.some(({ evidence }) => evidenceRecord(evidence.record_line).pullRequestNumber === number);
    recordedPullsClosed &&= pull.number === number && pull.state === "closed" && branch !== undefined &&
      attributed && record(pull.head).ref === expectedRef && record(pull.base).ref === "tap-experiment" && createdBranches.includes(expectedRef);
    if (pull.number === number && pull.state === "closed") closedPulls.set(number, pull);
  }
  check("every recorded pull request is closed", recordedPullsClosed && equal(list(files["cleanup.json"].prs_closed).map(Number) as Json, createdPrs.slice().sort((a, b) => a - b) as Json));

  const runsCancelled = list(files["cleanup.json"].runs_cancelled).map(Number);
  const cleanupOkay = files["cleanup.json"].ruleset_deleted === true && files["cleanup.json"].preexisting_untouched === true && files["cleanup.json"].runs_terminal === true && exactBranchesLeft === 0 && branchesRestored && createdPrs.length === list(files["cleanup.json"].prs_closed).length;
  check("cleanup predicates are true", cleanupOkay && (status("cleanup.json") === "pass" || verdict === "Verdict: FAIL"));
  check("verdict matches recorded failure state", verdict === "Verdict: PASS" ? failures.length === 0 && notRun.length === 0 && cleanupOkay : failures.length > 0 || !cleanupOkay);

  const plan = record(gh(["api", `repos/tailrocks/velnor-new/pulls/${ids.PLAN_PR}`]));
  const setup = record(gh(["api", `repos/tailrocks/velnor-lab/pulls/${ids.SETUP_PR}`]));
  const planMergedAt = captureTimestamp(plan.merged_at);
  const setupMergedAt = captureTimestamp(setup.merged_at);
  check("preregistration and setup merged in order", plan.number === ids.PLAN_PR && setup.number === ids.SETUP_PR &&
    planMergedAt !== undefined && setupMergedAt !== undefined && planMergedAt < setupMergedAt && setupMergedAt <= now &&
    setup.merge_commit_sha === ids.SETUP_SHA);
  const workflowPages = gh(["api", "--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100"]);
  const workflowRuns = workflowRunPages(workflowPages);
  check("experiment workflow runs were listed successfully", validWorkflowRunPages(workflowPages));
  let completedDispatches: CompletedDispatch[] = [];
  if (recordedDispatches.some(({ capture }) => capture.kind !== "rejected")) {
    completedDispatches = checkDispatchReadbacks(recordedDispatches, workflowRuns, createdRuns, setupMergedAt, now, runsCancelled);
  } else {
    const liveRuns = runInventory(workflowRuns, now);
    check("workflow runs match the baseline when none were accepted", verdict !== "Verdict: PASS" &&
      liveRuns !== undefined && initialRuns !== undefined && equal(liveRuns, initialRuns) && createdRuns.length === 0 &&
      runsCancelled.length === 0 && (dispatchStatus === "fail" || dispatchStatus === "not_run"));
  }

  checkDispatchObservations(files, ids, recordedDispatches, completedDispatches, secretLike);
  const proof = checkMeasurementReadbacks(files, ids, closedPulls, recordedDispatches, completedDispatches, now);
  checkPassEvidence(files, ids, closedPulls, proof.held, proof.strict, proof.negative);
  if (verdict === "Verdict: PASS") {
    check("all measurements pass", required.every((name) => status(name) === "pass"));
    const passIds = ["RULESET_ID", "FIRST_RUN", "FRESH_RUN", "FRESH_PR", "FRESH_HEAD", "FRESH_MERGE", "RERUN_PR", "RERUN_RUN_C", "STRICT_A_PR", "STRICT_A_RUN", "STRICT_A_MERGE", "STRICT_B_PR", "STRICT_B_RUN", "STRICT_B_HEAD_NEW", "OWNED_PR", "OWNED_RUN_STALE", "NEG_PR", "NEG_HEAD", "DIRECT_RUN"];
    check("PASS has every plan-required resource ID", passIds.every((key) => ids[key] !== undefined));
  } else {
    check("FAIL has a named failed predicate", failures.length > 0 && (failedStages.some((stage) => new RegExp(`Failed predicate: measurement ${stage}`, "i").test(result)) || /Failed predicate: cleanup/i.test(result)));
  }

  reportChecks(verdict);
}

await main();
