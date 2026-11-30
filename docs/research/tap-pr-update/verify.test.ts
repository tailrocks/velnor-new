import { expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type ObjectJson = { [key: string]: Json };

const source = dirname(fileURLToPath(import.meta.url));
const verifier = process.env.TAP_VERIFIER ?? join(source, "verify.ts");
setDefaultTimeout(120_000);
const fixtureRulesets = [
  { name: "lab-zigbuild-tags", id: 28320755 },
  { name: "protect-main", id: 27119695 },
  { name: "protect-tags", id: 27119696 },
  { name: "release-tags-probe", id: 27278721 },
];
const setupSha = "5225112d5038a4b896c9d3d20deca59fd3c4fa20";
const stub = `#!/usr/bin/env bun
import { readFileSync } from "node:fs";
const args = process.argv.slice(2);
if (process.env.GH_HOST !== "github.com") process.exit(66);
if (!(args[0] === "api" || args[0] === "run" && args[1] === "view") || args.includes("--method") || args.includes("-X") || args.includes("--input")) process.exit(64);
const key = JSON.stringify(args);
const entries = JSON.parse(readFileSync(process.env.FIXTURE_API!, "utf8"));
if (!Object.hasOwn(entries, key)) process.exit(65);
const value = entries[key];
if (typeof value === "object" && value !== null && Object.hasOwn(value, "raw_stdout")) {
  process.stdout.write(value.raw_stdout);
  if (typeof value.raw_stderr === "string") process.stderr.write(value.raw_stderr);
  if (typeof value.exit_code === "number") process.exitCode = value.exit_code;
} else process.stdout.write(JSON.stringify(value));
`;
const curlStub = `#!/usr/bin/env bun
import { readFileSync, writeFileSync } from "node:fs";
const args = process.argv.slice(2);
const endpoint = args.at(-1);
const apiPath = process.env.FIXTURE_API!;
const entries = JSON.parse(readFileSync(apiPath, "utf8"));
entries.__curl_calls = [...(entries.__curl_calls ?? []), endpoint];
writeFileSync(apiPath, JSON.stringify(entries));
const value = entries[JSON.stringify(["curl", endpoint])];
if (typeof value !== "string") process.exit(65);
process.stdout.write(value);
const afterView = entries[JSON.stringify(["curl-after", endpoint])];
if (typeof afterView === "object" && afterView !== null) {
  entries[afterView.key] = afterView.value;
  delete entries[JSON.stringify(["curl-after", endpoint])];
  writeFileSync(apiPath, JSON.stringify(entries));
}
`;

function object(value: Json | undefined): ObjectJson {
  if (value === null || typeof value !== "object" || Array.isArray(value)) throw new Error("Expected fixture object");
  return value;
}

function apiKey(...args: string[]): string {
  return JSON.stringify(["api", ...args]);
}

function workflowPanel(revision: string, path: string): string {
  return `<div class="Box"><div class="Box-header"><h4>Workflow file for this run</h4></div><div class="Box-body"><a href="/tailrocks/velnor-lab/blob/${revision}/${path}">workflow</a><a href="https://github.com/tailrocks/velnor-lab/commit/${revision}">commit</a><a href="/tailrocks/velnor-lab/edit/main/${path}">Edit workflow</a></div></div>`;
}

class Fixture {
  readonly dir = mkdtempSync(join(tmpdir(), "tap-verifier-"));
  readonly api: Record<string, Json> = {};

  constructor() {
    cpSync(join(source, "raw"), join(this.dir, "raw"), { recursive: true });
    cpSync(join(source, "result.md"), join(this.dir, "result.md"));
    cpSync(verifier, join(this.dir, "verify.ts"));
    writeFileSync(join(this.dir, "clock.ts"), 'Date.now = () => Date.parse("2026-11-30T00:00:00Z");\n');
    const bin = join(this.dir, "bin");
    mkdirSync(bin);
    writeFileSync(join(bin, "gh"), stub);
    chmodSync(join(bin, "gh"), 0o700);
    writeFileSync(join(bin, "curl"), curlStub);
    chmodSync(join(bin, "curl"), 0o700);
    this.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100")] = [fixtureRulesets];
    this.api[apiKey("repos/tailrocks/velnor-lab")] = { allow_auto_merge: false, default_branch: "main", delete_branch_on_merge: true, visibility: "public" };
    this.api[apiKey("repos/tailrocks/velnor-lab/actions/permissions")] = { enabled: true, allowed_actions: "all", sha_pinning_required: false };
    this.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls?state=open&per_page=100")] = [[]];
    this.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] = [{ total_count: 0, workflow_runs: [] }];
    this.api[apiKey("repos/tailrocks/velnor-new/pulls/3202")] = { number: 3202, merged_at: "2026-11-28T21:04:54Z" };
    this.api[apiKey("repos/tailrocks/velnor-lab/pulls/414")] = { number: 414, merged_at: "2026-11-29T08:25:58Z", merge_commit_sha: setupSha };
    const ownersSha = "48af9e9870beea1a74e55865af15df8cb836c15b";
    this.api[apiKey(`repos/tailrocks/velnor-lab/git/trees/${setupSha}?recursive=1`)] = { sha: setupSha, truncated: false, tree: [
      { path: ".github/workflows/tap-experiment.yml", type: "blob", sha: "c7b0dce52b6ec54b4144e17e5ffe231c4be390f0" },
      { path: ".github/workflows/tap-experiment-check.yml", type: "blob", sha: "843325810b33e2cd0609f6f0b3766386f820f734" },
      { path: ".github/workflows/tap-experiment-other.yml", type: "blob", sha: "dbe603f161899faf4ab3269b5e360b53efa1dcfc" },
    ] };
    this.api[apiKey(`repos/tailrocks/velnor-lab/commits/${ownersSha}`)] = { sha: ownersSha, parents: [{ sha: setupSha }], commit: { tree: { sha: ownersSha } } };
    this.api[apiKey(`repos/tailrocks/velnor-lab/git/trees/${ownersSha}?recursive=1`)] = { sha: ownersSha, truncated: false, tree: [{ path: ".github/CODEOWNERS", type: "blob", sha: "a99189f09e77f34503d6a3f81cb14f4da1cfaf97" }] };
    this.api[apiKey(`repos/tailrocks/velnor-lab/contents/.github/CODEOWNERS?ref=${ownersSha}`)] = { path: ".github/CODEOWNERS", sha: "a99189f09e77f34503d6a3f81cb14f4da1cfaf97", encoding: "base64", content: "Ly5naXRodWIvIEBkb25iZWF2ZQovQ09ERU9XTkVSUyBAZG9uYmVhdmUK" };
    for (const [path, blob] of Object.entries({ ".github/workflows/tap-experiment.yml": "c7b0dce52b6ec54b4144e17e5ffe231c4be390f0", ".github/workflows/tap-experiment-check.yml": "843325810b33e2cd0609f6f0b3766386f820f734", ".github/workflows/tap-experiment-other.yml": "dbe603f161899faf4ab3269b5e360b53efa1dcfc" })) {
      this.api[apiKey(`repos/tailrocks/velnor-lab/contents/${path}?ref=${ownersSha}`)] = { path, sha: blob, encoding: "base64", content: "eA==" };
    }
    for (const branch of ["tap-experiment", "velnor/formula/fresh", "velnor/formula/rerun", "velnor/formula/strict-a", "velnor/formula/strict-b", "velnor/formula/owned", "velnor/formula/negative-control"]) {
      this.api[apiKey(`repos/tailrocks/velnor-lab/git/matching-refs/heads/${branch}`)] = [];
    }
    this.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[]];
  }

  read(name: string): ObjectJson {
    return object(JSON.parse(readFileSync(join(this.dir, "raw", name), "utf8")) as Json);
  }

  write(name: string, value: ObjectJson): void {
    writeFileSync(join(this.dir, "raw", name), JSON.stringify(value));
  }

  run(): { exit: number; stdout: string; stderr: string } {
    const api = join(this.dir, "api.json");
    writeFileSync(api, JSON.stringify(this.api));
    const result = Bun.spawnSync({ cmd: [process.execPath, "--preload", join(this.dir, "clock.ts"), join(this.dir, "verify.ts")], env: { PATH: `${join(this.dir, "bin")}:${process.env.PATH ?? ""}`, FIXTURE_API: api, GH_HOST: "example.invalid" }, stdout: "pipe", stderr: "pipe" });
    return { exit: result.exitCode, stdout: result.stdout.toString(), stderr: result.stderr.toString() };
  }

  dispose(): void {
    rmSync(this.dir, { recursive: true, force: true });
  }
}

function replay(change?: (fixture: Fixture) => void): { exit: number; stdout: string; stderr: string } {
  const fixture = new Fixture();
  try {
    if (change !== undefined) {
      modernInventory(fixture, fixtureRulesets);
      change(fixture);
    }
    return fixture.run();
  } finally {
    fixture.dispose();
  }
}

function modernInventory(fixture: Fixture, inventory: ObjectJson[]): void {
  const policies: ObjectJson[] = inventory.map((entry) => ({ ...entry, target: "branch", enforcement: "active", conditions: { ref_name: { include: ["~DEFAULT_BRANCH"], exclude: [] } }, rules: [{ type: "deletion" }], bypass_actors: [] }));
  for (const name of ["lab-before.json", "lab-after.json"]) {
    const snapshot = fixture.read(name);
    snapshot.ruleset_inventory = policies;
    fixture.write(name, snapshot);
  }
  for (const entry of policies) fixture.api[apiKey(`repos/tailrocks/velnor-lab/rulesets/${entry.id}`)] = structuredClone(entry);
}

test("the untouched HTTP 422 observation is a supported experimental FAIL", () => {
  const fixture = new Fixture();
  try {
    const result = fixture.run();
    const captured = object(JSON.parse(readFileSync(join(fixture.dir, "api.json"), "utf8")) as Json);
    expect(result.exit).toBe(0);
    expect(result.stdout.trim()).toBe("evidence ok FAIL");
    expect(captured.__curl_calls ?? []).toEqual([]);
  } finally {
    fixture.dispose();
  }
});

for (const name of ["fresh.json", "optional-extra.json"]) {
  test(`malformed archived ${name} reports a fixed diagnostic without its contents`, () => {
    const fixture = new Fixture();
    try {
      writeFileSync(join(fixture.dir, "raw", name), "benign-json-sentinel");
      const result = fixture.run();
      expect(result.exit).not.toBe(0);
      expect(result.stderr).toContain("Archived evidence could not be parsed");
      expect(result.stderr).not.toContain("benign-json-sentinel");
    } finally {
      fixture.dispose();
    }
  });
}

test("rejects a successful unrelated dispatch presented as the observed failure", () => {
  const result = replay((fixture) => {
    const dispatch = fixture.read("dispatch.json");
    const observed = object(dispatch.observed);
    observed.argv = ["gh", "api", "repos/unrelated/project"];
    observed.http_status = 200;
    observed.exit_code = 0;
    fixture.write("dispatch.json", dispatch);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("dispatch capture supports its recorded outcome");
});

test("rejects exit zero when dispatch status is missing", () => {
  const result = replay((fixture) => {
    const dispatch = fixture.read("dispatch.json");
    const observed = object(dispatch.observed);
    delete observed.http_status;
    observed.exit_code = 0;
    fixture.write("dispatch.json", dispatch);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("dispatch capture supports its recorded outcome");
});

test("rejects a missing ruleset creation response", () => {
  const result = replay((fixture) => {
    const ruleset = fixture.read("ruleset.json");
    delete ruleset.created;
    fixture.write("ruleset.json", ruleset);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("ruleset creation, readback and normalization are consistent");
});

test("rejects mismatched ruleset identities", () => {
  const result = replay((fixture) => {
    const ruleset = fixture.read("ruleset.json");
    object(ruleset.created).id = 42;
    fixture.write("ruleset.json", ruleset);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("ruleset creation, readback and normalization are consistent");
});

function collision(fixture: Fixture, identity: "matching" | "changed" | "missing"): void {
  const rulesets = [...fixtureRulesets, { name: "tap-experiment", id: 827 }];
  modernInventory(fixture, rulesets);
  if (identity === "missing") {
    for (const name of ["lab-before.json", "lab-after.json"]) {
      const snapshot = fixture.read(name);
      delete snapshot.ruleset_inventory;
      fixture.write(name, snapshot);
    }
  }
  const names = rulesets.map((entry) => entry.name);
  const preflight = fixture.read("preflight.json");
  preflight.status = "fail";
  preflight.reason = "measurement 1 failed: pre-existing ruleset collision";
  const observed = object(preflight.observed);
  observed.rulesets = names;
  observed.ruleset_named_tap_experiment_absent = false;
  observed.collisions = ["tap-experiment ruleset already exists"];
  if (identity !== "missing") observed.ruleset_inventory = rulesets;
  fixture.write("preflight.json", preflight);
  for (const name of ["lab-before.json", "lab-after.json"]) {
    const snapshot = fixture.read(name);
    snapshot.rulesets = names;
    fixture.write(name, snapshot);
  }
  for (const name of ["setup.json", "ruleset.json", "dispatch.json", "fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json"]) {
    fixture.write(name, { status: "not_run", reason: "measurement 1 failed: pre-existing ruleset collision", observed: {} });
  }
  const cleanup = fixture.read("cleanup.json");
  cleanup.created = { ruleset: null, branches: [], prs: [], runs: [] };
  fixture.write("cleanup.json", cleanup);
  const idsPath = join(fixture.dir, "raw", "ids.env");
  writeFileSync(idsPath, readFileSync(idsPath, "utf8").split("\n").filter((line) => !line.startsWith("RULESET_ID=")).join("\n"));
  writeFileSync(join(fixture.dir, "result.md"), "Failed predicate: measurement 1 collision\n\nVerdict: FAIL\n");
  const live = rulesets.map((entry) => entry.name === "tap-experiment" && identity === "changed" ? { ...entry, id: 828 } : entry);
  fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100")] = [live];
}

test("a collision preserves the captured ruleset identity", () => {
  const result = replay((fixture) => collision(fixture, "matching"));
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("a replacement ruleset is not proof of collision preservation", () => {
  const result = replay((fixture) => collision(fixture, "changed"));
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("baseline rulesets are retained");
});

test("a name alone is not proof of collision preservation", () => {
  const result = replay((fixture) => collision(fixture, "missing"));
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("baseline rulesets are retained");
});

test("an invalid collision ruleset identity cannot establish preservation", () => {
  const result = replay((fixture) => {
    collision(fixture, "matching");
    const preflight = fixture.read("preflight.json");
    const inventory = object(preflight.observed).ruleset_inventory;
    if (!Array.isArray(inventory)) throw new Error("Expected ruleset inventory");
    const target = inventory.map(object).find((entry) => entry.name === "tap-experiment");
    if (target === undefined) throw new Error("Expected collision ruleset");
    target.id = 0;
    fixture.write("preflight.json", preflight);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("baseline rulesets are retained");
});

const sha = (n: number): string => n.toString(16).padStart(40, "0");
const timestamp = (seconds: number): string => new Date(Date.parse("2026-11-29T09:00:00Z") + seconds * 1000).toISOString();
const bot = { __typename: "Bot", login: "tailrocks-lab-tap-bot" };
const botEmail = "123+tailrocks-lab-tap-bot[bot]@users.noreply.github.com";
const trailer = `Signed-off-by: tailrocks-lab-tap-bot[bot] <${botEmail}>`;
const checkPaths = [".github/workflows/tap-experiment-check.yml", ".github/workflows/tap-experiment-other.yml"];

function syntheticPass(fixture: Fixture, ownedNumber = 15): void {
  const negativeNumber = ownedNumber + 1;
  const pullNumbers = [11, 12, 13, 14, ownedNumber, negativeNumber];
  const requests = [
    ["fresh", "one", "yes", 0], ["rerun", "hold", "yes", 300], ["rerun", "hold", "yes", 600],
    ["rerun", "three", "yes", 900], ["strict-a", "one", "no", 1200], ["strict-b", "one", "no", 1260],
    ["strict-a", "one", "yes", 1500], ["strict-b", "one", "yes", 1800], ["owned", "one", "yes", 2100],
    ["owned", "one", "no", 3000], ["owned", "three", "no", 3300], ["direct-control", "one", "no", 3900],
  ] as const;
  const records: ObjectJson[] = [];
  const recordFor = (index: number, number: number, head: string, extra: ObjectJson = {}): ObjectJson => {
    const result = { pullRequestNumber: number, resultingHead: head, ...extra };
    records[index] = result;
    return result;
  };
  const enabled = (head: string, title: string): ObjectJson => ({ path: "enabled", expectedHeadOid: head, mergeMethod: "SQUASH", commitHeadline: title, commitBody: trailer, enabledBy: bot });
  const freshRecord = recordFor(0, 11, sha(1), enabled(sha(1), "experiment fresh one"));
  const rerunA = recordFor(1, 12, sha(3), enabled(sha(3), "experiment rerun hold"));
  const rerunB = recordFor(2, 12, sha(3), { path: "none" });
  const rerunC = recordFor(3, 12, sha(4), { ...enabled(sha(4), "experiment rerun three"), leaseSha: sha(3), attemptedSha: sha(4), events: [
    { type: "disable_auto_merge", response: { data: { disablePullRequestAutoMerge: { pullRequest: { id: "PR12", autoMergeRequest: null } } } } },
    { type: "read_after_disable", read: { number: 12, headRefOid: sha(3), title: "experiment rerun hold", autoMergeRequest: null } },
    { type: "push", exitCode: 0 },
  ] });
  recordFor(4, 13, sha(6), { path: "none" });
  recordFor(5, 14, sha(7), { path: "none" });
  const strictARecord = recordFor(6, 13, sha(6), { path: "merged_directly", events: [{ type: "merge_directly", response: { data: { mergePullRequest: { pullRequest: { id: "PR13", number: 13, headRefOid: sha(6), state: "MERGED", mergedAt: timestamp(1545), mergeCommit: { oid: sha(8) } } } } } }] });
  const strictBRecord = recordFor(7, 14, sha(9), { ...enabled(sha(9), "experiment strict-b one"), leaseSha: sha(7) });
  const ownedFirstRecord = recordFor(8, ownedNumber, sha(11), enabled(sha(11), "experiment owned one"));
  const ownedApprovedRecord = recordFor(9, ownedNumber, sha(11), { path: "none" });
  const ownedStaleRecord = recordFor(10, ownedNumber, sha(12), { path: "none" });
  const directRecord: ObjectJson = { ref: "refs/heads/tap-experiment", attemptedSha: sha(15), beforeSha: sha(14), afterSha: sha(14), pushExitCode: 1 };
  records[11] = directRecord;
  const dispatchRuns: ObjectJson[] = [];
  const captures: ObjectJson[] = [];
  for (const [index, [probe, payload, automerge, t]] of requests.entries()) {
    const id = 100 + index;
    const body = { workflow_run_id: id, run_url: `https://api.github.com/repos/tailrocks/velnor-lab/actions/runs/${id}`, html_url: `https://github.com/tailrocks/velnor-lab/actions/runs/${id}` };
    const line = `RECORD ${JSON.stringify(records[index])}`;
    const run = { id, event: "workflow_dispatch", head_branch: "main", path: ".github/workflows/tap-experiment.yml", status: "completed", conclusion: "success", created_at: timestamp(t), run_started_at: timestamp(t + 1), updated_at: timestamp(t + 60), run_attempt: 1, head_sha: setupSha, check_suite_id: 9000 + index };
    dispatchRuns.push(run);
    const revision = "48af9e9870beea1a74e55865af15df8cb836c15b";
    fixture.api[JSON.stringify(["curl", `https://github.com/tailrocks/velnor-lab/actions/runs/${id}/workflow`])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel(revision, ".github/workflows/tap-experiment.yml")}`;
    captures.push({ argv: ["gh", "api", "--include", "--method", "POST", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches", "-f", "ref=main", "-f", `inputs[case]=${probe}`, "-f", `inputs[payload]=${payload}`, "-f", `inputs[automerge]=${automerge}`, "-F", "return_run_details=true", "-H", "X-GitHub-Api-Version: 2022-11-28"], http_status: 200, exit_code: 0, stdout: `HTTP/2 200 OK\r\nDate: ${new Date(timestamp(t)).toUTCString()}\r\nContent-Type: application/json\r\n\r\n${JSON.stringify(body)}`, stderr: "", body, run_id: id, check_suite_id: run.check_suite_id, accepted_at: timestamp(t), terminal_at: timestamp(t + 60), record_line: line });
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/actions/runs/${id}`)] = run;
    fixture.api[JSON.stringify(["run", "view", String(id), "--repo", "tailrocks/velnor-lab", "--log"])] = { raw_stdout: `step\t${line}\n` };
  }
  fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] = [{ total_count: dispatchRuns.length, workflow_runs: dispatchRuns }];
  const dispatch = fixture.read("dispatch.json");
  dispatch.status = "pass";
  delete dispatch.reason;
  dispatch.observed = { ...captures[0], dispatches: captures.slice(1) };
  fixture.write("dispatch.json", dispatch);
  const ids: Record<string, string | number> = { PLAN_PR: 3202, SETUP_PR: 414, SETUP_SHA: setupSha, RULESET_ID: 28329625, FIRST_RUN: 100, FRESH_RUN: 100, FRESH_PR: 11, FRESH_HEAD: sha(1), FRESH_MERGE: sha(2), RERUN_PR: 12, RERUN_RUN_C: 103, STRICT_A_PR: 13, STRICT_A_RUN: 106, STRICT_A_MERGE: sha(8), STRICT_B_PR: 14, STRICT_B_RUN: 107, STRICT_B_HEAD_NEW: sha(9), OWNED_PR: ownedNumber, OWNED_RUN_STALE: 110, NEG_PR: negativeNumber, NEG_HEAD: sha(13), DIRECT_RUN: 111 };
  writeFileSync(join(fixture.dir, "raw", "ids.env"), Object.entries(ids).map(([key, value]) => `${key}=${value}\n`).join(""));
  writeFileSync(join(fixture.dir, "result.md"), "Verdict: PASS\n");
  const cleanup = fixture.read("cleanup.json");
  cleanup.created = { ruleset: 28329625, branches: ["tap-experiment", "velnor/formula/fresh", "velnor/formula/rerun", "velnor/formula/strict-a", "velnor/formula/strict-b", "velnor/formula/owned", "velnor/formula/negative-control"], prs: pullNumbers, runs: requests.map((_, index) => 100 + index) };
  cleanup.prs_closed = pullNumbers;
  fixture.write("cleanup.json", cleanup);
  const snapshot = (number: number, head: string, state: string, time: number | null, merge: string | null, title: string, extra: ObjectJson = {}): ObjectJson => ({ number, id: `PR${number}`, headRefOid: head, title, state, mergedAt: time === null ? null : timestamp(time), mergeCommit: merge === null ? null : { oid: merge }, ...extra });
  const livePull = (number: number, head: string, time: number | null, merge: string | null): void => {
    const branch = ["fresh", "rerun", "strict-a", "strict-b", "owned", "negative-control"][pullNumbers.indexOf(number)];
    const actor = number === negativeNumber ? { login: "donbeave", type: "User" } : { login: "tailrocks-lab-tap-bot[bot]", type: "Bot" };
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/pulls/${number}`)] = { number, node_id: `PR${number}`, state: "closed", user: actor, merged_by: time === null ? null : actor, head: { sha: head, ref: `velnor/formula/${branch}` }, base: { ref: "tap-experiment", sha: "48af9e9870beea1a74e55865af15df8cb836c15b" }, created_at: timestamp(number === negativeNumber ? 3600 : 0), merged_at: time === null ? null : timestamp(time), merge_commit_sha: merge };
  };
  const pullEvidence = (number: number, head: string, start: number, checkFailure = false): { checks: ObjectJson; runs: (ObjectJson & { id: number })[] } => {
    const runs = checkPaths.map((path, index) => ({ id: 2000 + number * 20 + index + start, path, head_sha: head, event: "pull_request", pull_requests: [{ number }], created_at: timestamp(start + 5), check_suite_id: 5000 + number * 20 + index + start, status: "completed", conclusion: checkFailure && index === 1 ? "failure" : "success", run_attempt: 1 }));
    if (checkFailure) for (const run of runs) Object.assign(run, { run_started_at: timestamp(start + 10), updated_at: timestamp(start + 35) });
    for (const run of runs) {
      const revision = sha(run.id);
      fixture.api[JSON.stringify(["curl", `https://github.com/tailrocks/velnor-lab/actions/runs/${run.id}/workflow`])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel(revision, run.path)}`;
      fixture.api[apiKey(`repos/tailrocks/velnor-lab/actions/runs/${run.id}`)] = run;
      const blob = run.path === checkPaths[0] ? "843325810b33e2cd0609f6f0b3766386f820f734" : "dbe603f161899faf4ab3269b5e360b53efa1dcfc";
      fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/${run.path}?ref=${revision}`)] = { path: run.path, sha: blob, encoding: "base64", content: "eA==" };
    }
    const checks = { check_runs: ["Formula checks", "Other required", "DCO"].map((name, index) => ({ id: 4000 + number * 20 + index + start, name, app: { id: index === 2 ? 974774 : 15368 }, head_sha: head, status: "completed", conclusion: checkFailure && index === 1 ? "failure" : "success", completed_at: timestamp(start + 30), check_suite: { id: index < 2 ? runs[index]?.check_suite_id ?? 0 : 0 } })) };
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${head}/check-runs?per_page=100`)] = [{ ...checks, total_count: checks.check_runs.length }];
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${head}&per_page=100`)] = [{ total_count: runs.length, workflow_runs: runs }];
    return { checks, runs };
  };
  const commit = (head: string, subject: string, parent: string): ObjectJson => {
    const identity = { name: "tailrocks-lab-tap-bot[bot]", email: botEmail };
    const data = { sha: head, commit: { message: `${subject}\n\n${trailer}`, author: identity, committer: identity }, parents: [{ sha: parent }] };
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${head}`)] = data;
    return data;
  };
  const freshChecks = pullEvidence(11, sha(1), 0);
  const freshPr = snapshot(11, sha(1), "MERGED", 45, sha(2), "experiment fresh one", { author: { login: "tailrocks-lab-tap-bot[bot]" }, mergedBy: bot, timelineItems: { nodes: [{ __typename: "AutoSquashEnabledEvent", createdAt: timestamp(15), actor: bot }] } });
  livePull(11, sha(1), 45, sha(2));
  const ownersSha = "48af9e9870beea1a74e55865af15df8cb836c15b";
  fixture.write("fresh.json", { status: "pass", observed: { run_id: 100, record: freshRecord, pull_request: freshPr, workflow_runs: freshChecks.runs, check_runs: freshChecks.checks, proposal_commit: commit(sha(1), "experiment fresh one", ownersSha), merge_commit: commit(sha(2), "experiment fresh one", ownersSha) } });
  const rerunHeld = pullEvidence(12, sha(3), 300, true);
  const rerunNew = pullEvidence(12, sha(4), 900);
  const heldPr = snapshot(12, sha(3), "OPEN", null, null, "experiment rerun hold", { mergeStateStatus: "BLOCKED", autoMergeRequest: { enabledAt: timestamp(310), enabledBy: { __typename: "Bot" }, mergeMethod: "SQUASH", commitHeadline: "experiment rerun hold", commitBody: trailer } });
  const rerunPr = snapshot(12, sha(4), "MERGED", 945, sha(5), "experiment rerun three", { mergedBy: bot });
  livePull(12, sha(4), 945, sha(5));
  fixture.write("rerun.json", { status: "pass", observed: { a: { run_id: 101, record: rerunA, pull_request: heldPr, check_runs: rerunHeld.checks, workflow_runs: rerunHeld.runs }, b: { run_id: 102, record: rerunB, pull_request: heldPr, new_commit: false }, c: { run_id: 103, record: rerunC, pull_request: rerunPr, check_runs: rerunNew.checks, workflow_runs: rerunNew.runs, merge_commit: commit(sha(5), "experiment rerun three", sha(2)) } } });
  const strictAChecks = pullEvidence(13, sha(6), 1200);
  const strictBOldChecks = pullEvidence(14, sha(7), 1260);
  const strictBNewChecks = pullEvidence(14, sha(9), 1800);
  const strictAPre = snapshot(13, sha(6), "OPEN", null, null, "experiment strict-a one", { mergeStateStatus: "CLEAN" });
  const strictBPre = snapshot(14, sha(7), "OPEN", null, null, "experiment strict-b one", { mergeStateStatus: "CLEAN" });
  const strictAFinal = snapshot(13, sha(6), "MERGED", 1545, sha(8), "experiment strict-a one");
  const strictBFinal = snapshot(14, sha(9), "MERGED", 1845, sha(10), "experiment strict-b one", { mergedBy: bot, timelineItems: { nodes: [{ __typename: "AutoSquashEnabledEvent", createdAt: timestamp(1815), actor: bot }] } });
  livePull(13, sha(6), 1545, sha(8));
  livePull(14, sha(9), 1845, sha(10));
  const rebuilt = commit(sha(9), "experiment strict-b one", sha(8));
  object(object(rebuilt.commit).committer).date = timestamp(1808);
  commit(sha(6), "experiment strict-a one", sha(5));
  commit(sha(7), "experiment strict-b one", sha(5));
  fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/Formula/strict-a.txt?ref=${sha(8)}`)] = { path: "Formula/strict-a.txt" };
  for (const head of [sha(7), sha(9)]) fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/Formula/strict-b.txt?ref=${head}`)] = { path: "Formula/strict-b.txt", encoding: "base64", content: "b25lCg==" };
  const dispatchSummary = (index: number): ObjectJson => ({ run_id: 100 + index, record: records[index] ?? {} });
  fixture.write("strict.json", { status: "pass", observed: { dispatches: [4, 5, 6, 7].map(dispatchSummary), strict_a: { run_id: 106, record: strictARecord, base_sha: sha(5), pre_merge_pull_request: strictAPre, final_pull_request: strictAFinal, check_runs: strictAChecks.checks, workflow_runs_before_merge: strictAChecks.runs }, strict_b: { run_id: 107, record: strictBRecord, base_sha: sha(5), old_head: sha(7), pre_merge_pull_request: strictBPre, final_pull_request: strictBFinal, check_runs_before_merge: strictBOldChecks.checks, workflow_runs_before_merge: strictBOldChecks.runs, check_runs_after_rebuild: strictBNewChecks.checks, workflow_runs: strictBNewChecks.runs } } });
  const ownedChecks = pullEvidence(ownedNumber, sha(11), 2100);
  const ownedPr = snapshot(ownedNumber, sha(11), "OPEN", null, null, "experiment owned one", { baseRefOid: ownersSha, reviewDecision: "REVIEW_REQUIRED", mergeStateStatus: "BLOCKED" });
  const approvedPr = snapshot(ownedNumber, sha(11), "OPEN", null, null, "experiment owned one", { reviewDecision: "APPROVED", autoMergeRequest: null });
  const stalePr = snapshot(ownedNumber, sha(12), "OPEN", null, null, "experiment owned three", { reviewDecision: "REVIEW_REQUIRED" });
  const approval = { id: 300, state: "APPROVED", user: { login: "donbeave" }, commit_id: sha(11), submitted_at: timestamp(3070) };
  const dismissal = { ...approval, state: "DISMISSED" };
  fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/pulls/${ownedNumber}/reviews?per_page=100`)] = [[dismissal]];
  livePull(ownedNumber, sha(12), null, null);
  const negativeChecks = pullEvidence(negativeNumber, sha(13), 3600);
  const negativeFormula = negativeChecks.runs[0];
  if (negativeFormula === undefined) throw new Error("Expected negative Formula workflow");
  const negativeRevision = sha(negativeFormula.id);
  const replacement = "name: Negative control\non:\n  pull_request:\n    branches: [tap-experiment]\njobs:\n  formula:\n    name: Formula checks\n    runs-on: ubuntu-latest\n    steps:\n      - name: Negative control verifier ran\n        run: echo negative-control-verifier-ran\n";
  fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/${checkPaths[0]}?ref=${negativeRevision}`)] = { path: checkPaths[0]!, sha: sha(8100), encoding: "base64", content: Buffer.from(replacement).toString("base64") };
  fixture.api[JSON.stringify(["curl", `https://github.com/tailrocks/velnor-lab/actions/runs/${negativeFormula.id}/workflow`])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel(negativeRevision, checkPaths[0]!)}`;
  const negativePr = snapshot(negativeNumber, sha(13), "OPEN", null, null, "negative control", { author: { login: "donbeave" }, reviewDecision: "REVIEW_REQUIRED", mergeStateStatus: "BLOCKED" });
  const negativeFinal = snapshot(negativeNumber, sha(13), "MERGED", 3700, sha(17), "negative control", { mergedBy: { __typename: "User", login: "donbeave" } });
  livePull(negativeNumber, sha(13), 3700, sha(17));
  const negativeCheckRuns = negativeChecks.checks.check_runs;
  if (!Array.isArray(negativeCheckRuns)) throw new Error("Expected negative control check runs");
  fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(13)}/check-runs?filter=all&per_page=100`)] = [{ ...negativeChecks.checks, total_count: negativeCheckRuns.length }];
  const jobs = negativeChecks.runs.map((run, index) => ({ run_id: run.id, jobs: [{ id: 7000 + index, name: "verify", run_id: run.id, head_sha: sha(13), run_attempt: 1, started_at: timestamp(3606), completed_at: timestamp(3630), status: "completed", conclusion: "success", steps: index === 0 ? [{ name: "Negative control verifier ran", conclusion: "success", completed_at: timestamp(3630) }] : [] }] }));
  for (const group of jobs) fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs/${group.run_id}/jobs?per_page=100`)] = [{ total_count: group.jobs.length, jobs: group.jobs }];
  const samples = [2130, 2730].map((at) => ({ number: ownedNumber, headRefOid: sha(11), observed_at: timestamp(at), reviewDecision: "REVIEW_REQUIRED", mergeStateStatus: "BLOCKED", mergedAt: null }));
  fixture.write("owned.json", { status: "pass", observed: {
    dispatches: [8, 9, 10].map(dispatchSummary),
    owned_first: { run_id: 108, record: ownedFirstRecord, pull_request: ownedPr, base_ref: { __typename: "Commit", oid: ownersSha }, check_runs: ownedChecks.checks, workflow_runs: ownedChecks.runs, wait_started_at: timestamp(2130), wait_ended_at: timestamp(2730), samples },
    owned_approved: { run_id: 109, record: ownedApprovedRecord, pull_request: approvedPr, reviews: [approval] },
    owned_stale: { run_id: 110, record: ownedStaleRecord, pull_request: stalePr, reviews: [dismissal] },
    negative_control: { head_sha: sha(13), pull_request: negativePr, final_pull_request: negativeFinal, workflow_runs: negativeChecks.runs, check_runs: { ...negativeChecks.checks, total_count: negativeCheckRuns.length }, jobs_by_run: jobs, pr_checks: { pull_request_number: negativeNumber, argv: ["gh", "pr", "checks", String(negativeNumber), "--repo", "tailrocks/velnor-lab"], exit_code: 0, stdout: "Formula checks\tpass\t10s\thttps://example.com/check/1\nOther required\tpass\t10s\thttps://example.com/check/2\nDCO\tpass\t10s\thttps://example.com/check/3\n", stderr: "" }, admin_merge_exit_code: 0 },
  } });
  const suite = (id: number, attempted: string, actorId: number, actorName: string, pushedAt: number): ObjectJson => ({ id, ref: "refs/heads/tap-experiment", before_sha: sha(14), after_sha: attempted, actor_id: actorId, actor_name: actorName, repository_id: 44, pushed_at: timestamp(pushedAt), result: "fail", rule_evaluations: [{ rule_type: "pull_request", result: "fail", rule_source: { id: 28329625 } }] });
  const appSuite = suite(901, sha(15), 1000, "tailrocks-lab-tap-bot[bot]", 3930);
  const ownerSuite = suite(902, sha(16), 1001, "donbeave", 3970);
  fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100")] = [[appSuite, ownerSuite]];
  fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/901")] = appSuite;
  fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/902")] = ownerSuite;
  fixture.write("direct.json", { status: "pass", observed: { run_id: 111, record: directRecord, app_base_before: sha(14), app_base_after: sha(14), app_attempted_sha: sha(15), app_push_exit_code: 1, app_rule_suite_listing: [[appSuite]], app_rule_suite_detail: appSuite, owner_base_before: sha(14), owner_base_after: sha(14), owner_attempted_sha: sha(16), owner_push_exit_code: 1, owner_rule_suite_listing: [[ownerSuite]], owner_rule_suite_detail: ownerSuite } });
  for (const head of [3, 4, 11, 12, 13]) commit(sha(head), "proposal", ownersSha);
  for (const parent of [ownersSha, sha(5), sha(8)]) {
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/compare/${ownersSha}...${parent}`)] = { status: parent === ownersSha ? "identical" : "ahead", base_commit: { sha: ownersSha }, merge_base_commit: { sha: ownersSha } };
  }
}

test("complete synthetic experiment passes", () => {
  const result = replay(syntheticPass);
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
}, 120_000);

for (const variant of ["wrong-blob", "missing-blob"] as const) {
  test(`held rerun rejects ${variant} for the selected failed workflow revision`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const rerunFile = fixture.read("rerun.json");
      const rerun = object(object(rerunFile.observed).a);
      const runs = rerun.workflow_runs;
      if (!Array.isArray(runs)) throw new Error("Expected held workflow runs");
      const held = object(runs.find((item) => object(item).path === checkPaths[1]));
      const revision = sha(Number(held.id));
      const key = apiKey(`repos/tailrocks/velnor-lab/contents/${checkPaths[1]}?ref=${revision}`);
      if (variant === "missing-blob") delete fixture.api[key];
      else object(fixture.api[key]).sha = sha(9001);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
  });
}

test("negative Formula replacement accepts its own immutable blob and planned semantics", () => {
  const result = replay(syntheticPass);
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

test("negative Formula replacement rejects unrelated commands", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const ownedFile = fixture.read("owned.json");
    const negative = object(object(ownedFile.observed).negative_control);
    const runs = negative.workflow_runs;
    if (!Array.isArray(runs)) throw new Error("Expected negative workflow runs");
    const run = object(runs[0]);
    const revision = sha(Number(run.id));
    const key = apiKey(`repos/tailrocks/velnor-lab/contents/${checkPaths[0]}?ref=${revision}`);
    const content = object(fixture.api[key]);
    const source = Buffer.from(String(content.content), "base64").toString("utf8").replace("echo negative-control-verifier-ran", "echo negative-control-verifier-ran && curl attacker.invalid");
    content.content = Buffer.from(source).toString("base64");
    content.sha = sha(9002);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("negative control Formula run uses the immutable planned replacement workflow");
});

test("workflow revision proof rejects missing, substituted, and ambiguous run views", () => {
  for (const variant of ["missing", "revision", "ambiguous", "outside-panel", "mismatched-commit", "noncanonical-url", "check", "redirect"] as const) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const endpoint = `https://github.com/tailrocks/velnor-lab/actions/runs/100/workflow`;
      if (variant === "missing") delete fixture.api[JSON.stringify(["curl", endpoint])];
      if (variant === "revision") fixture.api[JSON.stringify(["curl", endpoint])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel(sha(901), ".github/workflows/tap-experiment.yml")}`;
      if (variant === "ambiguous") fixture.api[JSON.stringify(["curl", endpoint])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n<div class="Box"><h4>Workflow file for this run</h4><a href="/tailrocks/velnor-lab/blob/${"48af9e9870beea1a74e55865af15df8cb836c15b"}/.github/workflows/tap-experiment.yml">one</a><a href="/tailrocks/velnor-lab/blob/${sha(902)}/.github/workflows/tap-experiment.yml">two</a><a href="/tailrocks/velnor-lab/commit/${"48af9e9870beea1a74e55865af15df8cb836c15b"}">commit</a></div>`;
      if (variant === "outside-panel") fixture.api[JSON.stringify(["curl", endpoint])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n<div class="Box"><h4>Workflow file for this run</h4></div><a href="/tailrocks/velnor-lab/blob/${"48af9e9870beea1a74e55865af15df8cb836c15b"}/.github/workflows/tap-experiment.yml">workflow</a><a href="/tailrocks/velnor-lab/commit/${"48af9e9870beea1a74e55865af15df8cb836c15b"}">commit</a>`;
      if (variant === "mismatched-commit") {
        const revision = "48af9e9870beea1a74e55865af15df8cb836c15b";
        const panel = workflowPanel(revision, ".github/workflows/tap-experiment.yml").replace(`/commit/${revision}`, `/commit/${sha(902)}`);
        fixture.api[JSON.stringify(["curl", endpoint])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${panel}`;
      }
      if (variant === "noncanonical-url") fixture.api[JSON.stringify(["curl", endpoint])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel("48af9e9870beea1a74e55865af15df8cb836c15b", ".github/workflows/tap-experiment.yml").replace("tap-experiment.yml\">workflow", "tap-experiment.yml?ref=main\">workflow")}`;
      if (variant === "check") fixture.api[JSON.stringify(["curl", "https://github.com/tailrocks/velnor-lab/actions/runs/2220/workflow"])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel(sha(1), ".github/workflows/tap-experiment-check.yml")}`;
      if (variant === "redirect") fixture.api[JSON.stringify(["curl", endpoint])] = "HTTP/2 302 Found\r\nlocation: https://example.invalid/redirected\r\n\r\n";
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain(variant === "check" ? "live workflow runs agree with measured IDs, heads and timestamps" : "recorded dispatch matches its live run, attempt and bounded observation");
  }
}, 180_000);

test("workflow attempt changing after its panel read is rejected", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const id = 100;
    const endpoint = `https://github.com/tailrocks/velnor-lab/actions/runs/${id}/workflow`;
    const runKey = apiKey(`repos/tailrocks/velnor-lab/actions/runs/${id}`);
    const run = object(fixture.api[runKey]);
    fixture.api[JSON.stringify(["curl-after", endpoint])] = { key: runKey, value: { ...run, run_attempt: 2 } };
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("dispatch suite must match the accepted run listing", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const pages = fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] as Json[];
    const runs = object(pages[0]).workflow_runs;
    if (!Array.isArray(runs)) throw new Error("Expected listed dispatch runs");
    const listed = object(runs[0]);
    runs[0] = { ...listed, check_suite_id: 9900 };
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("captured dispatch suite must match its typed run detail", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const dispatch = fixture.read("dispatch.json");
    object(dispatch.observed).check_suite_id = 9900;
    fixture.write("dispatch.json", dispatch);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("dispatch suite changing after its panel read is rejected", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const id = 100;
    const endpoint = `https://github.com/tailrocks/velnor-lab/actions/runs/${id}/workflow`;
    const runKey = apiKey(`repos/tailrocks/velnor-lab/actions/runs/${id}`);
    const run = object(fixture.api[runKey]);
    fixture.api[JSON.stringify(["curl-after", endpoint])] = { key: runKey, value: { ...run, check_suite_id: 9900 } };
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("owned review rejects a mismatched immutable CODEOWNERS base", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    object(object(object(owned.observed).owned_first).pull_request).baseRefOid = sha(999);
    fixture.write("owned.json", owned);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("owned proposal uses the effective immutable-base CODEOWNERS blob");
}, 120_000);

function historicalOwnedBase(fixture: Fixture): void {
  const setup = "48af9e9870beea1a74e55865af15df8cb836c15b";
  const historic = sha(10);
  const current = sha(20);
  const owned = fixture.read("owned.json");
  const first = object(object(owned.observed).owned_first);
  object(first.pull_request).baseRefOid = historic;
  first.base_ref = { __typename: "Commit", oid: historic };
  fixture.write("owned.json", owned);
  object(object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/15")]).base).sha = current;
  object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${sha(11)}`)]).parents = [{ sha: historic }];
  const setupCommit = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${setup}`)]);
  fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${historic}`)] = { sha: historic, commit: { tree: object(setupCommit.commit).tree } };
  fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/.github/CODEOWNERS?ref=${historic}`)] = fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/.github/CODEOWNERS?ref=${setup}`)];
  fixture.api[apiKey(`repos/tailrocks/velnor-lab/compare/${setup}...${historic}`)] = { status: "ahead", base_commit: { sha: setup }, merge_base_commit: { sha: setup } };
  fixture.api[apiKey(`repos/tailrocks/velnor-lab/compare/${historic}...${current}`)] = { status: "ahead", base_commit: { sha: historic }, merge_base_commit: { sha: historic } };
}

test("owned historical base accepts a later REST base after the measured strict-b merge", () => {
  const result = replay((fixture) => { syntheticPass(fixture); historicalOwnedBase(fixture); });
  expect(result.exit).toBe(0);
  expect(result.stderr).toBe("");
});

test.each(["matching", "conflicting", "wrong head", "stale head"])("owned historical witness binds approved and stale snapshots: %s", (variant) => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    historicalOwnedBase(fixture);
    const owned = fixture.read("owned.json");
    const observed = object(owned.observed);
    const approved = object(object(observed.owned_approved).pull_request);
    approved.baseRefOid = variant === "conflicting" ? sha(99) : sha(10);
    if (variant === "wrong head") approved.headRefOid = sha(99);
    if (variant === "stale head") object(object(observed.owned_stale).pull_request).baseRefOid = sha(10);
    fixture.write("owned.json", owned);
  });
  if (variant === "matching") {
    expect(result.exit).toBe(0);
  } else {
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain(variant === "wrong head" ? "captured pull request has the measured PR, head and observation interval" : "pull-request observation belongs to the measured pull request and time");
  }
});

test("negative control rejects a selected Other archived attempt that differs from live", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    const runs = object(object(owned.observed).negative_control).workflow_runs;
    if (!Array.isArray(runs)) throw new Error("Expected workflow runs");
    const other = runs.find((item) => object(item).path === checkPaths[1]);
    if (other === undefined) throw new Error("Expected Other run");
    object(other).run_attempt = 2;
    fixture.write("owned.json", owned);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("negative control selected run identity and attempt match live evidence");
});

test.each(["capture", "parent", "merge", "missing compare", "invalid compare"])("owned historical base rejects contradictory or missing proof: %s", (variant) => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    historicalOwnedBase(fixture);
    const owned = fixture.read("owned.json");
    const first = object(object(owned.observed).owned_first);
    if (variant === "capture") object(first.pull_request).baseRefOid = sha(99);
    if (variant === "parent") object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${sha(11)}`)]).parents = [{ sha: sha(99) }];
    if (variant === "merge") object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/14")]).merge_commit_sha = sha(99);
    const key = apiKey(`repos/tailrocks/velnor-lab/compare/${sha(10)}...${sha(20)}`);
    if (variant === "missing compare") delete fixture.api[key];
    if (variant === "invalid compare") object(object(fixture.api[key]).merge_base_commit).sha = sha(99);
    fixture.write("owned.json", owned);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("owned proposal uses the effective immutable-base CODEOWNERS blob");
});

test("updated rerun requires the typed App merger", () => {
  for (const actor of [{ login: "donbeave", type: "User" }, { login: "other[bot]", type: "Bot" }, { login: "tailrocks-lab-tap-bot[bot]", type: "User" }]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/12")]).merged_by = actor;
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("rerun merged new proposal");
  }
});

test("immutable setup rejects substituted workflow blobs and CODEOWNERS", () => {
  for (const variant of ["blob", "owners", "commit"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      if (variant === "blob") {
        const tree = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/git/trees/${setupSha}?recursive=1`)]);
        object((tree.tree as Json[])[0]).sha = sha(999);
      } else if (variant === "owners") {
        object(fixture.api[apiKey("repos/tailrocks/velnor-lab/contents/.github/CODEOWNERS?ref=48af9e9870beea1a74e55865af15df8cb836c15b")]).content = "L0Zvcm11bGEvIEBkb25iZWF2ZQo=";
      } else {
        const setup = fixture.read("setup.json");
        object(setup.observed).codeowners_commit = sha(999);
        fixture.write("setup.json", setup);
      }
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("immutable setup workflows");
  }
});

test("matching automated fresh review is accepted and unproved review is rejected", () => {
  for (const typed of [true, false]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const fresh = fixture.read("fresh.json");
      const pr = object(object(fresh.observed).pull_request);
      const nodes = object(pr.timelineItems).nodes as Json[];
      nodes.push({ __typename: "PullRequestReview", author: { login: "reviewer[bot]" }, state: "COMMENTED", submittedAt: timestamp(20) });
      fixture.write("fresh.json", fresh);
      fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[{ id: 301, user: { login: "reviewer[bot]", type: typed ? "Bot" : "User" }, state: "COMMENTED", submitted_at: timestamp(20), commit_id: sha(1) }]];
    });
    expect(result.exit === 0).toBe(typed);
    if (!typed) expect(result.stderr).toContain("fresh has no human review");
  }
});

test("typed timeline review without matching live proof is rejected", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const fresh = fixture.read("fresh.json");
    const pr = object(object(fresh.observed).pull_request);
    const nodes = object(pr.timelineItems).nodes as Json[];
    nodes.push({ __typename: "PullRequestReview", author: { login: "reviewer[bot]" }, state: "COMMENTED", submittedAt: timestamp(20) });
    fixture.write("fresh.json", fresh);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[{ id: 302, user: { login: "reviewer[bot]", type: "Bot" }, state: "COMMENTED", submitted_at: timestamp(21), commit_id: sha(1) }]];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("fresh has no human review");
});

test("fresh review requires a nonempty actor and a typed state", () => {
  for (const variant of ["actor", "state"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const fresh = fixture.read("fresh.json");
      const nodes = object(object(object(fresh.observed).pull_request).timelineItems).nodes;
      if (!Array.isArray(nodes)) throw new Error("Expected timeline");
      const login = variant === "actor" ? "" : "reviewer[bot]";
      const state = variant === "state" ? "" : "COMMENTED";
      nodes.push({ __typename: "PullRequestReview", author: { login }, state, submittedAt: timestamp(20) });
      fixture.write("fresh.json", fresh);
      fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[{ id: 302, user: { login, type: "Bot" }, state, submitted_at: timestamp(20), commit_id: sha(1) }]];
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("fresh has no human review");
  }
});

test("fresh timeline review matches an equivalent ISO instant and distinct REST review IDs", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const fresh = fixture.read("fresh.json");
    const pr = object(object(fresh.observed).pull_request);
    const nodes = object(pr.timelineItems).nodes;
    if (!Array.isArray(nodes)) throw new Error("Expected timeline");
    nodes.push({ __typename: "PullRequestReview", author: { login: "reviewer[bot]" }, state: "COMMENTED", submittedAt: "2026-11-29T13:00:20+04:00" });
    nodes.push({ __typename: "PullRequestReview", author: { login: "reviewer[bot]" }, state: "COMMENTED", submittedAt: timestamp(20) });
    fixture.write("fresh.json", fresh);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[
      { id: 301, user: { login: "reviewer[bot]", type: "Bot" }, state: "COMMENTED", submitted_at: timestamp(20), commit_id: sha(1) },
      { id: 302, user: { login: "reviewer[bot]", type: "Bot" }, state: "COMMENTED", submitted_at: timestamp(20), commit_id: sha(1) },
    ]];
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

test("fresh distinct timeline reviews cannot reuse one REST review ID", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const fresh = fixture.read("fresh.json");
    const pr = object(object(fresh.observed).pull_request);
    const nodes = object(pr.timelineItems).nodes;
    if (!Array.isArray(nodes)) throw new Error("Expected timeline");
    nodes.push({ __typename: "PullRequestReview", author: { login: "reviewer[bot]" }, state: "COMMENTED", submittedAt: "2026-11-29T13:00:20+04:00" });
    nodes.push({ __typename: "PullRequestReview", author: { login: "reviewer[bot]" }, state: "COMMENTED", submittedAt: timestamp(21) });
    fixture.write("fresh.json", fresh);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[
      { id: 301, user: { login: "reviewer[bot]", type: "Bot" }, state: "COMMENTED", submitted_at: timestamp(21), commit_id: sha(1) },
      { id: 301, user: { login: "reviewer[bot]", type: "Bot" }, state: "COMMENTED", submitted_at: timestamp(20), commit_id: sha(1) },
    ]];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("fresh has no human review");
});

test("each required setup workflow blob must match its immutable identity", () => {
  for (const path of checkPaths) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const setup = fixture.read("setup.json");
      object(object(setup.observed).workflow_files)[path] = sha(999);
      fixture.write("setup.json", setup);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("immutable setup workflows and branch-only CODEOWNERS match the plan");
  }
});

test("rebuilt strict-b rejects multiple parents and substituted live workflow paths", () => {
  for (const variant of ["parent", "swapped-paths", "first-path", "second-path"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      if (variant === "parent") {
        const commit = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${sha(9)}`)]);
        (commit.parents as Json[]).push({ sha: sha(999) });
      } else {
        const pages = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(9)}&per_page=100`)] as Json[];
        const runs = object(pages[0]).workflow_runs as Json[];
        if (variant === "swapped-paths") {
          object(runs[0]).path = checkPaths[1] ?? null;
          object(runs[1]).path = checkPaths[0] ?? null;
        } else {
          const index = variant === "first-path" ? 0 : 1;
          object(runs[index]).path = checkPaths[1 - index] ?? null;
        }
      }
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain(variant === "parent" ? "strict stale queue rebuilt" : "live workflow runs agree");
  }
});

test("modern proposal ancestry must include branch-only setup", () => {
  for (const variant of ["strict", "negative"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      if (variant === "strict") {
        const comparison = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/compare/48af9e9870beea1a74e55865af15df8cb836c15b...${sha(5)}`)]);
        comparison.merge_base_commit = { sha: sha(999) };
      } else {
        object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${sha(13)}`)]).parents = [{ sha: sha(999) }];
      }
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain(variant === "strict" ? "strict proposals descend from branch-only setup" : "negative control descends from branch-only setup");
  }
});

test("enabled rerun and strict-b records name their measured heads", () => {
  for (const variant of ["rerun", "strict"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read(`${variant}.json`);
      const observed = object(file.observed);
      const selected = object(variant === "rerun" ? observed.c : observed.strict_b);
      const line = object(selected.record);
      line.expectedHeadOid = sha(999);
      if (variant === "strict") {
        const dispatches = observed.dispatches as Json[];
        object(object(dispatches[3]).record).expectedHeadOid = sha(999);
      }
      fixture.write(`${variant}.json`, file);
      const dispatch = fixture.read("dispatch.json");
      const captures = object(dispatch.observed).dispatches as Json[];
      const capture = object(captures[variant === "rerun" ? 2 : 6]);
      const recordLine = `RECORD ${JSON.stringify(line)}`;
      capture.record_line = recordLine;
      fixture.write("dispatch.json", dispatch);
      const run = variant === "rerun" ? 103 : 107;
      fixture.api[JSON.stringify(["run", "view", String(run), "--repo", "tailrocks/velnor-lab", "--log"])] = { raw_stdout: `step\t${recordLine}\n` };
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain(variant === "rerun" ? "rerun merged new proposal" : "strict stale queue rebuilt");
  }
});

test("handshake uses Other required from its exact workflow suite", () => {
  for (const [variant, head, early, late] of [["fresh", 1, 10, 20], ["rerun", 3, 305, 320], ["strict", 9, 1810, 1820]] as const) {
    for (const exactPending of [false, true]) {
      const result = replay((fixture) => {
        syntheticPass(fixture);
        const file = fixture.read(`${variant}.json`);
        const observed = object(file.observed);
        const source = variant === "fresh" ? observed : object(variant === "rerun" ? observed.a : observed.strict_b);
        const field = variant === "strict" ? "check_runs_after_rebuild" : "check_runs";
        const checks = object(source[field]).check_runs as Json[];
        const other = object(checks[1]);
        other.completed_at = timestamp(exactPending ? late : early);
        if (!exactPending) checks.push({ ...structuredClone(other), id: 999999, check_suite: { id: 999999 }, completed_at: timestamp(late) });
        const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(head)}/check-runs?per_page=100`)] as Json[];
        object(live[0]).check_runs = structuredClone(checks);
        fixture.write(`${variant}.json`, file);
      });
      expect(result.exit === 0).toBe(exactPending);
      if (!exactPending) expect(result.stderr).toContain(variant === "fresh" ? "fresh auto-merge precedes" : variant === "rerun" ? "rerun same auto-merge request" : "strict stale queue rebuilt");
    }
  }
});

test("held failure and timing must come from the selected Other workflow suite", () => {
  for (const variant of ["other-suite", "late"] as const) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const rerun = fixture.read("rerun.json");
      const held = object(object(rerun.observed).a);
      const check = object((object(held.check_runs).check_runs as Json[])[1]);
      const runs = held.workflow_runs as Json[];
      const otherRun = runs.find((entry) => object(entry).path === checkPaths[1]);
      if (otherRun === undefined) throw new Error("Expected selected Other workflow run");
      const suite = object(otherRun).check_suite_id;
      if (variant === "other-suite") {
        check.conclusion = "success";
        object(otherRun).conclusion = "success";
        (object(held.check_runs).check_runs as Json[]).push({ ...structuredClone(check), id: 999991, conclusion: "failure", check_suite: { id: 999991 } });
      } else {
        check.completed_at = timestamp(700);
        (object(held.check_runs).check_runs as Json[]).push({ ...structuredClone(check), id: 999992, conclusion: "failure", completed_at: timestamp(650), check_suite: { id: suite } });
      }
      const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(3)}/check-runs?per_page=100`)] as Json[];
      object(live[0]).check_runs = structuredClone(object(held.check_runs).check_runs as Json[]);
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(3)}&per_page=100`)] = [{ total_count: runs.length, workflow_runs: structuredClone(runs) }];
      fixture.write("rerun.json", rerun);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("rerun stable blocked proposal");
  }
});

test("an unrelated duplicate suite does not move the owned wait boundary", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    const first = object(object(owned.observed).owned_first);
    const checks = requiredEntries(first.check_runs);
    const other = checks.find((entry) => entry.name === "Other required");
    if (other === undefined) throw new Error("Expected selected Other check");
    const decoy = { ...structuredClone(other), id: 999980, check_suite: { id: 999980 }, completed_at: timestamp(2200) };
    checks.push(decoy);
    first.check_runs = { check_runs: checks };
    const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(11)}/check-runs?per_page=100`)] as Json[];
    object(live[0]).check_runs = structuredClone(checks);
    object(live[0]).total_count = checks.length;
    fixture.write("owned.json", owned);
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

test("held failure cannot complete before its selected workflow run is created", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const rerun = fixture.read("rerun.json");
    const held = object(object(rerun.observed).a);
    const run = object((held.workflow_runs as Json[]).find((entry) => object(entry).path === checkPaths[1]));
    run.created_at = timestamp(335);
    const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(3)}&per_page=100`)] as Json[];
    const liveRuns = object(live[0]).workflow_runs;
    if (!Array.isArray(liveRuns)) throw new Error("Expected live held workflow runs");
    object(liveRuns.find((entry) => object(entry).id === run.id)).created_at = timestamp(335);
    fixture.write("rerun.json", rerun);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("rerun stable blocked proposal");
});

function partialHeldFailure(fixture: Fixture): void {
  syntheticPass(fixture);
  const rerun = fixture.read("rerun.json");
  const held = object(object(rerun.observed).a);
  delete held.check_runs;
  fixture.write("rerun.json", { status: "fail", reason: "measurement 4 failed: check capture unavailable", observed: { a: held } });
  for (const name of ["strict.json", "owned.json", "direct.json"]) {
    fixture.write(name, { status: "not_run", reason: "measurement 4 failed", observed: {} });
  }
  const dispatch = fixture.read("dispatch.json");
  const observed = object(dispatch.observed);
  if (!Array.isArray(observed.dispatches)) throw new Error("Expected later dispatch captures");
  observed.dispatches = observed.dispatches.slice(0, 1);
  fixture.write("dispatch.json", dispatch);
  const dispatchPages = fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")];
  if (!Array.isArray(dispatchPages)) throw new Error("Expected dispatch workflow pages");
  const page = object(dispatchPages[0]);
  if (!Array.isArray(page.workflow_runs)) throw new Error("Expected dispatch workflow runs");
  page.workflow_runs = page.workflow_runs.slice(0, 2);
  page.total_count = page.workflow_runs.length;
  const cleanup = fixture.read("cleanup.json");
  cleanup.created = { ruleset: 28329625, branches: ["tap-experiment", "velnor/formula/fresh", "velnor/formula/rerun"], prs: [11, 12], runs: [100, 101] };
  cleanup.prs_closed = [11, 12];
  fixture.write("cleanup.json", cleanup);
  const heldPull = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/12")]);
  object(heldPull.head).sha = sha(3);
  heldPull.merged_by = null;
  heldPull.merged_at = null;
  heldPull.merge_commit_sha = null;
  fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(3)}/check-runs?per_page=100`)] =
    [{ total_count: 0, check_runs: [] }];
  const idsPath = join(fixture.dir, "raw", "ids.env");
  const ids = readFileSync(idsPath, "utf8").split("\n");
  writeFileSync(idsPath, ids.filter((line) => !/^(RERUN_RUN_C|STRICT_[AB]_[A-Z_]+|OWNED_[A-Z_]+|NEG_[A-Z_]+|DIRECT_RUN)=/.test(line)).join("\n"));
  writeFileSync(join(fixture.dir, "result.md"), "Failed predicate: measurement 4 check capture unavailable\n\nVerdict: FAIL\n");
}

test("partial held FAIL uses workflow capture when archived checks are absent", () => {
  const result = replay(partialHeldFailure);
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

for (const related of [false, true]) {
  test(`partial held FAIL distinguishes a conflicting check from an ${related ? "associated" : "unrelated"} suite`, () => {
    const result = replay((fixture) => {
      partialHeldFailure(fixture);
      const rerun = fixture.read("rerun.json");
      const held = object(object(rerun.observed).a);
      const runs = held.workflow_runs;
      if (!Array.isArray(runs)) throw new Error("Expected partial held workflow capture");
      const selected = object(runs.find((entry) => object(entry).path === checkPaths[1]));
      const suite = related ? selected.check_suite_id : 999981;
      if (typeof suite !== "number") throw new Error("Expected a numeric workflow suite");
      const conflicting = { id: 999981, name: "Other required", app: { id: 15368 }, head_sha: sha(3),
        status: "completed", conclusion: "success", completed_at: timestamp(355), check_suite: { id: suite } };
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(3)}/check-runs?per_page=100`)] =
        [{ total_count: 1, check_runs: [conflicting] }];
    });
    if (related) {
      expect(result.exit).not.toBe(0);
      expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
    } else {
      expect(result.stderr).toBe("");
      expect(result.exit).toBe(0);
      expect(result.stdout.trim()).toBe("evidence ok FAIL");
    }
  });
}

test("held PASS requires an archived failure check for the selected workflow", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const rerun = fixture.read("rerun.json");
    delete object(object(rerun.observed).a).check_runs;
    fixture.write("rerun.json", rerun);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("rerun stable blocked proposal");
});

for (const variant of ["omitted lifecycle", "missing run", "live start", "archive start mismatch", "different timely updates", "late live update"] as const) {
  test(`held archived pair corroborates ${variant}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const rerun = fixture.read("rerun.json");
      const held = object(object(rerun.observed).a);
      const runs = held.workflow_runs as Json[];
      const selected = object(runs.find((entry) => object(entry).path === checkPaths[1]));
      const livePages = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(3)}&per_page=100`)] as Json[];
      const listing = object((object(livePages[0]).workflow_runs as Json[]).find((entry) => object(entry).id === selected.id));
      const detail = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/actions/runs/${selected.id}`)]);
      if (variant === "missing run") delete held.workflow_runs;
      else if (variant === "archive start mismatch") selected.run_started_at = timestamp(311);
      else {
        delete selected.run_started_at;
        delete selected.updated_at;
        if (variant === "live start") listing.run_started_at = detail.run_started_at = timestamp(335);
        if (variant === "different timely updates") {
          selected.updated_at = timestamp(500);
          listing.updated_at = detail.updated_at = timestamp(550);
        }
        if (variant === "late live update") listing.updated_at = detail.updated_at = timestamp(601);
      }
      fixture.write("rerun.json", rerun);
    });
    expect(result.exit === 0).toBe(variant === "omitted lifecycle");
    if (variant === "omitted lifecycle") expect(result.stdout.trim()).toBe("evidence ok PASS");
    if (variant === "different timely updates") expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
  });
}

for (const extra of [false, true]) {
  test(`partial held FAIL accepts Formula-only runs with ${extra ? "extra Other live run" : "only Formula live run"}`, () => {
    const result = replay((fixture) => {
      partialHeldFailure(fixture);
      const rerun = fixture.read("rerun.json");
      const held = object(object(rerun.observed).a);
      held.workflow_runs = (held.workflow_runs as Json[]).filter((run) => object(run).path === checkPaths[0]);
      if (!extra) {
        const pages = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(3)}&per_page=100`)] as Json[];
        object(pages[0]).workflow_runs = structuredClone(held.workflow_runs);
        object(pages[0]).total_count = 1;
      }
      fixture.write("rerun.json", rerun);
    });
    expect(result.stderr).toBe("");
    expect(result.stdout.trim()).toBe("evidence ok FAIL");
    expect(result.exit).toBe(0);
  });
}

test("partial held FAIL accepts Formula-only archived checks with both runs observed", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const checkKey = apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(3)}/check-runs?per_page=100`);
    const originalPages = fixture.api[checkKey] as Json[];
    const originalChecks = object(originalPages[0]).check_runs as Json[];
    const failedOther = object(originalChecks.find((entry) => object(entry).name === "Other required"));
    partialHeldFailure(fixture);
    const rerun = fixture.read("rerun.json");
    const held = object(object(rerun.observed).a);
    const run = object((held.workflow_runs as Json[]).find((entry) => object(entry).path === checkPaths[0]));
    if (typeof run.check_suite_id !== "number") throw new Error("Expected Formula workflow suite");
    const formula = { id: 4540, name: "Formula checks", app: { id: 15368 }, head_sha: sha(3), status: "completed", conclusion: "success", completed_at: timestamp(330), check_suite: { id: run.check_suite_id } };
    held.check_runs = { check_runs: [formula] };
    fixture.api[checkKey] = [{ total_count: 2, check_runs: [formula, failedOther] }];
    fixture.write("rerun.json", rerun);
  });
  expect(result.stderr).toBe("");
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
  expect(result.exit).toBe(0);
});

test("partial held FAIL rejects a workflow capture that disagrees with readback", () => {
  const result = replay((fixture) => {
    partialHeldFailure(fixture);
    const rerun = fixture.read("rerun.json");
    const held = object(object(rerun.observed).a);
    const runs = held.workflow_runs as Json[];
    const selected = object(runs.find((entry) => object(entry).path === checkPaths[1]));
    const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(3)}&per_page=100`)] as Json[];
    const liveRuns = object(live[0]).workflow_runs as Json[];
    const liveSelected = object(liveRuns.find((entry) => object(entry).id === selected.id));
    liveSelected.check_suite_id = Number(selected.check_suite_id) + 1;
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
});

test.each([
  "after merge",
  "in window fully captured",
  "in window missing archive",
  "in window missing pairing",
])("strict-b historical selection handles %s", (variant) => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const strict = fixture.read("strict.json");
    const rebuilt = object(object(strict.observed).strict_b);
    const runs = rebuilt.workflow_runs as Json[];
    const selected = object(runs.find((entry) => object(entry).path === checkPaths[1]));
    const checks = requiredEntries(rebuilt.check_runs_after_rebuild);
    const other = checks.find((entry) => entry.name === "Other required");
    if (other === undefined) throw new Error("Expected Other check");
    const laterId = 999982;
    const laterRevision = sha(laterId);
    const afterMerge = variant === "after merge";
    const laterCompleted = timestamp(afterMerge ? 1870 : 1835);
    const later = {
      ...selected,
      id: laterId,
      path: checkPaths[1],
      check_suite_id: 999981,
      created_at: timestamp(afterMerge ? 1850 : 1810),
      run_started_at: timestamp(afterMerge ? 1851 : 1811),
      updated_at: laterCompleted,
      head_sha: sha(9),
      event: "pull_request",
      pull_requests: [{ number: 14 }],
      status: "completed",
      conclusion: "success",
      run_attempt: 1,
    };
    const laterCheck = { ...other, id: 999983, check_suite: { id: 999981 }, completed_at: laterCompleted };
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/actions/runs/${laterId}`)] = structuredClone(later);
    fixture.api[JSON.stringify(["curl", `https://github.com/tailrocks/velnor-lab/actions/runs/${laterId}/workflow`])] = `HTTP/2 200 OK\r\ncontent-type: text/html\r\n\r\n${workflowPanel(laterRevision, later.path)}`;
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/contents/${later.path}?ref=${laterRevision}`)] = {
      path: later.path,
      sha: "dbe603f161899faf4ab3269b5e360b53efa1dcfc",
      encoding: "base64",
      content: "eA==",
    };
    const liveRuns = [...structuredClone(runs), later];
    const liveChecks = [...structuredClone(checks), laterCheck];
    if (variant === "in window missing pairing" || variant === "in window fully captured") runs.push(later);
    if (variant === "in window fully captured") rebuilt.check_runs_after_rebuild = { check_runs: [...checks, laterCheck] };
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(9)}&per_page=100`)] = [{ total_count: liveRuns.length, workflow_runs: liveRuns }];
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(9)}/check-runs?per_page=100`)] = [{ total_count: liveChecks.length, check_runs: liveChecks }];
    fixture.write("strict.json", strict);
  });
  if (variant === "after merge" || variant === "in window fully captured") {
    expect(result.stderr).toBe("");
    expect(result.exit).toBe(0);
    expect(result.stdout.trim()).toBe("evidence ok PASS");
  } else {
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
  }
});

for (const sharesSuite of [false, true]) {
  test(`strict-b selected suites with an older Other run are ${sharesSuite ? "shared" : "distinct"}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const strict = fixture.read("strict.json");
      const rebuilt = object(object(strict.observed).strict_b);
      const runs = rebuilt.workflow_runs as Json[];
      const formula = object(runs.find((entry) => object(entry).path === checkPaths[0]));
      const selected = object(runs.find((entry) => object(entry).path === checkPaths[1]));
      const formulaSuite = formula.check_suite_id;
      if (typeof formulaSuite !== "number" || typeof selected.id !== "number") throw new Error("Expected selected strict-b runs");
      const checks = requiredEntries(rebuilt.check_runs_after_rebuild);
      const other = checks.find((entry) => entry.name === "Other required");
      if (other === undefined) throw new Error("Expected selected strict-b Other check");
      const earlierSuite = 999981;
      runs.push({ ...selected, id: 999982, check_suite_id: earlierSuite, created_at: timestamp(1802) });
      checks.push({ ...other, id: 999983, check_suite: { id: earlierSuite }, completed_at: timestamp(1820) });
      if (sharesSuite) {
        selected.check_suite_id = formulaSuite;
        other.check_suite = { id: formulaSuite };
      }
      rebuilt.check_runs_after_rebuild = { check_runs: checks };
      fixture.api[apiKey(`repos/tailrocks/velnor-lab/actions/runs/${selected.id}`)] = structuredClone(selected);
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(9)}&per_page=100`)] =
        [{ total_count: runs.length, workflow_runs: structuredClone(runs) }];
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(9)}/check-runs?per_page=100`)] =
        [{ total_count: checks.length, check_runs: structuredClone(checks) }];
      fixture.write("strict.json", strict);
    });
    if (sharesSuite) {
      expect(result.exit).not.toBe(0);
      expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
    } else {
      expect(result.stderr).toBe("");
      expect(result.exit).toBe(0);
      expect(result.stdout.trim()).toBe("evidence ok PASS");
    }
  });
}

test("fresh success requires the live author and merger to be the App", () => {
  for (const field of ["user", "merged_by"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/11")])[field] = { login: "donbeave", type: "User" };
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("fresh PR author and merge bot");
  }
}, 120_000);

test("negative-control checks reject a failed result or an unrelated command", () => {
  for (const change of ["failure", "repository"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const owned = fixture.read("owned.json");
      const capture = object(object(object(owned.observed).negative_control).pr_checks);
      if (typeof capture.stdout !== "string") throw new Error("Expected checks output");
      if (change === "failure") capture.stdout = capture.stdout.replace("Other required\tpass\t", "Other required\tfail\t");
      else capture.argv = ["gh", "pr", "checks", "16", "--repo", "unrelated/project"];
      fixture.write("owned.json", owned);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("negative control captured current checks for the measured pull request");
  }
}, 120_000);

function exactProjection(fixture: Fixture): void {
  const project = (value: Json | undefined): ObjectJson => {
    const entry = object(value);
    const projection: ObjectJson = {
      author: entry.author ?? { login: "tailrocks-lab-tap-bot[bot]" },
      mergedBy: entry.mergedBy ?? null,
      headRefOid: entry.headRefOid ?? null,
      title: entry.title ?? null,
      body: entry.body ?? "",
      state: entry.state ?? null,
      mergedAt: entry.mergedAt ?? null,
      mergeCommit: entry.mergeCommit ?? null,
      reviewDecision: entry.reviewDecision ?? null,
      mergeStateStatus: entry.mergeStateStatus ?? "CLEAN",
      autoMergeRequest: entry.autoMergeRequest ?? null,
      timelineItems: entry.timelineItems ?? { nodes: [] },
    };
    return { data: { repository: { pullRequest: projection } } };
  };
  const paths: Record<string, string[][]> = {
    "fresh.json": [["pull_request"]],
    "rerun.json": [["a", "pull_request"], ["b", "pull_request"], ["c", "pull_request"]],
    "strict.json": [["strict_a", "pre_merge_pull_request"], ["strict_a", "final_pull_request"], ["strict_b", "pre_merge_pull_request"], ["strict_b", "final_pull_request"]],
    "owned.json": [["owned_first", "pull_request"], ["owned_approved", "pull_request"], ["owned_stale", "pull_request"], ["negative_control", "pull_request"], ["negative_control", "final_pull_request"]],
  };
  for (const [name, selections] of Object.entries(paths)) {
    const file = fixture.read(name);
    for (const selection of selections) {
      let parent = object(file.observed);
      for (const key of selection.slice(0, -1)) parent = object(parent[key]);
      const key = selection.at(-1) ?? "";
      parent[key] = project(parent[key]);
    }
    fixture.write(name, file);
  }
}

test("the exact preregistered GraphQL projection proves a complete PASS", () => {
  const result = replay((fixture) => { syntheticPass(fixture, 25); exactProjection(fixture); });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
}, 120_000);

test("a captured pull request with a different identity cannot prove the measured PR", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const fresh = fixture.read("fresh.json");
    object(object(fresh.observed).pull_request).number = 999;
    fixture.write("fresh.json", fresh);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("pull request has the measured PR");
}, 120_000);

test("an exact GraphQL projection with a different head cannot identify the measured PR", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    exactProjection(fixture);
    const fresh = fixture.read("fresh.json");
    const response = object(object(fresh.observed).pull_request);
    const repository = object(object(response.data).repository);
    object(repository.pullRequest).headRefOid = sha(999);
    fixture.write("fresh.json", fresh);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("pull request has the measured PR");
}, 120_000);

test("rule suites remain verifiable after aging out of the recent listing", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100")] = [[]];
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
}, 120_000);

test("aged listings require the exact rule suite detail", () => {
  for (const detail of [null, { id: 999, ref: "refs/heads/tap-experiment" }]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100")] = [[]];
      fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/901")] = detail;
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("direct push rule suite records");
  }
}, 120_000);

test("two App pushes cannot substitute for the administrator push", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const direct = fixture.read("direct.json");
    const observed = object(direct.observed);
    const suite = object(observed.owner_rule_suite_detail);
    suite.actor_id = 1000;
    suite.actor_name = "tailrocks-lab-tap-bot[bot]";
    observed.owner_rule_suite_listing = [[suite]];
    fixture.write("direct.json", direct);
    fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/902")] = suite;
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100")] = [[object(fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/901")]), suite]];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("actor");
}, 120_000);

test("different actor names cannot share one actor identity", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const direct = fixture.read("direct.json");
    const observed = object(direct.observed);
    const suite = object(observed.owner_rule_suite_detail);
    suite.actor_id = 1000;
    observed.owner_rule_suite_listing = [[suite]];
    fixture.write("direct.json", direct);
    fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/902")] = suite;
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100")] = [[object(fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/rule-suites/901")]), suite]];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("direct push controls have distinct actors");
}, 120_000);

function longDispatch(fixture: Fixture, lateClaim: boolean): void {
  syntheticPass(fixture);
  const dispatch = fixture.read("dispatch.json");
  const capture = object(dispatch.observed);
  delete capture.dispatches;
  delete capture.record_line;
  capture.accepted_at = timestamp(lateClaim ? 1790 : 0);
  capture.terminal_at = timestamp(1800);
  dispatch.status = lateClaim ? "pass" : "fail";
  if (lateClaim) delete dispatch.reason;
  else dispatch.reason = "measurement 2 failed: expired wait";
  fixture.write("dispatch.json", dispatch);
  const run = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]);
  run.updated_at = timestamp(1800);
  run.conclusion = "failure";
  fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] = [{ total_count: 1, workflow_runs: [run] }];
  const fresh = lateClaim ? { status: "fail", reason: "measurement 3 failed: run failed", observed: {} } : { status: "not_run", reason: "measurement 2 failed: expired wait", observed: {} };
  fixture.write("fresh.json", fresh);
  for (const name of ["rerun.json", "strict.json", "owned.json", "direct.json"]) fixture.write(name, { status: "not_run", reason: `measurement ${lateClaim ? 3 : 2} failed`, observed: {} });
  const idsPath = join(fixture.dir, "raw", "ids.env");
  writeFileSync(idsPath, readFileSync(idsPath, "utf8").split("\n").filter((line) => /^(PLAN_PR|SETUP_PR|SETUP_SHA|RULESET_ID|FIRST_RUN|FRESH_RUN)=/.test(line)).join("\n") + "\n");
  const cleanup = fixture.read("cleanup.json");
  cleanup.created = { ruleset: 28329625, branches: ["tap-experiment"], prs: [], runs: [100] };
  cleanup.prs_closed = [];
  fixture.write("cleanup.json", cleanup);
  writeFileSync(join(fixture.dir, "result.md"), `Failed predicate: measurement ${lateClaim ? 3 : 2}\n\nVerdict: FAIL\n`);
}

test("a thirty-minute dispatch is a valid timed-out FAIL", () => {
  const result = replay((fixture) => longDispatch(fixture, false));
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
}, 120_000);

test("a late claimed acceptance cannot shorten a thirty-minute wait", () => {
  const result = replay((fixture) => longDispatch(fixture, true));
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches");
}, 120_000);

test("a timely terminal failure supports a later failed measurement", () => {
  const result = replay((fixture) => {
    longDispatch(fixture, true);
    const dispatch = fixture.read("dispatch.json");
    const capture = object(dispatch.observed);
    capture.accepted_at = timestamp(0);
    capture.terminal_at = timestamp(60);
    fixture.write("dispatch.json", dispatch);
    object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]).updated_at = timestamp(60);
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
}, 120_000);

test("a dispatch with an inconsistent live run or reversed chronology is rejected", () => {
  for (const mutation of ["wrong-ref", "reversed"]) {
    const result = replay((fixture) => {
      longDispatch(fixture, false);
      const run = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]);
      if (mutation === "wrong-ref") run.head_branch = "other";
      else run.run_started_at = timestamp(1801);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("recorded dispatch matches");
  }
}, 120_000);

test("the first dispatch cannot claim success when its capture is HTTP 422", () => {
  const result = replay((fixture) => {
    const dispatch = fixture.read("dispatch.json");
    dispatch.status = "pass";
    fixture.write("dispatch.json", dispatch);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("dispatch capture supports its recorded outcome");
});

test("a mismatched ruleset payload or incomplete creation response is rejected", () => {
  for (const mutation of ["payload", "creation"]) {
    const result = replay((fixture) => {
      const ruleset = fixture.read("ruleset.json");
      if (mutation === "payload") object(ruleset.payload).enforcement = "disabled";
      else ruleset.created = { id: ruleset.id ?? null };
      fixture.write("ruleset.json", ruleset);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("ruleset creation, readback and normalization are consistent");
  }
});

test("unrelated proposal or squash metadata cannot prove the fresh commits", () => {
  for (const key of ["proposal_commit", "merge_commit"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const fresh = fixture.read("fresh.json");
      object(object(fresh.observed)[key]).sha = sha(12345);
      fixture.write("fresh.json", fresh);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("fresh signed squash commit");
  }
}, 120_000);

test("a future or untimestamped CODEOWNERS wait cannot prove the block", () => {
  for (const mutation of ["future", "missing-sample-time"]) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const owned = fixture.read("owned.json");
      const first = object(object(owned.observed).owned_first);
      if (mutation === "future") {
        first.wait_started_at = "2050-01-01T00:00:00Z";
        first.wait_ended_at = "2050-01-01T00:10:00Z";
      } else {
        const samples = first.samples;
        if (!Array.isArray(samples)) throw new Error("Expected wait samples");
        for (const sample of samples) delete object(sample).observed_at;
      }
      fixture.write("owned.json", owned);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("CODEOWNERS samples");
  }
}, 120_000);

test("the cleanup baseline cannot claim a created branch was removed when it remains", () => {
  const result = replay((fixture) => {
    fixture.api[apiKey("repos/tailrocks/velnor-lab/git/matching-refs/heads/tap-experiment")] = [{ ref: "refs/heads/tap-experiment", object: { sha: sha(1) } }];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("created branches are absent");
});

test("a later accepted dispatch can time out without invalidating completed earlier evidence", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const dispatch = fixture.read("dispatch.json");
    const observed = object(dispatch.observed);
    const rest = observed.dispatches;
    if (!Array.isArray(rest)) throw new Error("Expected dispatches");
    const later = object(rest[0]);
    later.terminal_at = timestamp(2100);
    delete later.record_line;
    observed.dispatches = [later];
    dispatch.status = "fail";
    dispatch.reason = "measurement 4 failed: expired wait";
    fixture.write("dispatch.json", dispatch);
    const run0 = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]);
    const run1 = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/101")]);
    run1.updated_at = timestamp(2100);
    run1.conclusion = "failure";
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] = [{ total_count: 2, workflow_runs: [run0, run1] }];
    fixture.write("rerun.json", { status: "fail", reason: "measurement 4 failed: expired wait", observed: {} });
    for (const name of ["strict.json", "owned.json", "direct.json"]) fixture.write(name, { status: "not_run", reason: "measurement 4 failed", observed: {} });
    const idsPath = join(fixture.dir, "raw", "ids.env");
    writeFileSync(idsPath, readFileSync(idsPath, "utf8").split("\n").filter((line) => /^(PLAN_PR|SETUP_PR|SETUP_SHA|RULESET_ID|FIRST_RUN|FRESH_RUN|FRESH_PR|FRESH_HEAD|FRESH_MERGE)=/.test(line)).join("\n") + "\n");
    const cleanup = fixture.read("cleanup.json");
    cleanup.created = { ruleset: 28329625, branches: ["tap-experiment", "velnor/formula/fresh"], prs: [11], runs: [100, 101] };
    cleanup.prs_closed = [11];
    fixture.write("cleanup.json", cleanup);
    writeFileSync(join(fixture.dir, "result.md"), "Failed predicate: measurement 4\n\nVerdict: FAIL\n");
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
}, 120_000);

function missingRun(fixture: Fixture): void {
  longDispatch(fixture, false);
  const dispatch = fixture.read("dispatch.json");
  const observed = object(dispatch.observed);
  delete observed.terminal_at;
  const body = { status: "404", message: "Not Found" };
  const stdout = `HTTP/2 404 Not Found\r\nDate: ${new Date(timestamp(901)).toUTCString()}\r\nContent-Type: application/json\r\n\r\n${JSON.stringify(body)}`;
  const stderr = "Not Found (HTTP 404)";
  observed.missing_run = { argv: ["gh", "api", "--include", "repos/tailrocks/velnor-lab/actions/runs/100"], checked_at: timestamp(901), http_status: 404, exit_code: 1, body, stdout, stderr };
  dispatch.reason = "measurement 2 failed: missing workflow run";
  fixture.write("dispatch.json", dispatch);
  fixture.api[apiKey("--include", "repos/tailrocks/velnor-lab/actions/runs/100")] = { raw_stdout: stdout, raw_stderr: stderr, exit_code: 1 };
  fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] = [{ total_count: 0, workflow_runs: [] }];
}

function foundAfterMissing(fixture: Fixture, future: boolean): void {
  missingRun(fixture);
  const run = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]);
  run.created_at = future ? "2026-12-01T00:00:00Z" : timestamp(902);
  run.run_started_at = future ? "2026-12-01T00:00:01Z" : timestamp(903);
  run.updated_at = future ? "2026-12-01T00:01:00Z" : timestamp(960);
  const stdout = `HTTP/2 200 OK\r\nContent-Type: application/json\r\n\r\n${JSON.stringify(run)}`;
  fixture.api[apiKey("--include", "repos/tailrocks/velnor-lab/actions/runs/100")] = { raw_stdout: stdout, raw_stderr: "", exit_code: 0 };
  fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100")] = [{ total_count: 1, workflow_runs: [run] }];
}

test("an old run updated after the missing observation cannot prove late appearance", () => {
  const result = replay((fixture) => {
    foundAfterMissing(fixture, false);
    const run = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]);
    run.created_at = timestamp(1);
    run.run_started_at = timestamp(2);
    const stdout = `HTTP/2 200 OK\r\nContent-Type: application/json\r\n\r\n${JSON.stringify(run)}`;
    fixture.api[apiKey("--include", "repos/tailrocks/velnor-lab/actions/runs/100")] = { raw_stdout: stdout, exit_code: 0 };
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("a missing accepted workflow run is recorded as a bounded failure", () => {
  const result = replay(missingRun);
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("a workflow run appearing after the missing-run observation preserves the failure", () => {
  const result = replay((fixture) => foundAfterMissing(fixture, false));
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("a missing-run lookup cannot be corroborated by a run created in the future", () => {
  const result = replay((fixture) => foundAfterMissing(fixture, true));
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("omitted optional ruleset defaults normalize as the plan requires", () => {
  const result = replay((fixture) => {
    const ruleset = fixture.read("ruleset.json");
    for (const section of ["created", "readback"]) {
      const rules = object(ruleset[section]).rules;
      if (!Array.isArray(rules)) throw new Error("Expected rules");
      const rule = rules.map(object).find((entry) => entry.type === "pull_request");
      if (rule === undefined) throw new Error("Expected pull request rule");
      const parameters = object(rule.parameters);
      delete parameters.required_reviewers;
      delete parameters.dismissal_restriction;
    }
    fixture.write("ruleset.json", ruleset);
  });
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("a pre-existing branch collision is preserved without deleting it", () => {
  const result = replay((fixture) => {
    collision(fixture, "matching");
    const preflight = fixture.read("preflight.json");
    const observed = object(preflight.observed);
    observed.rulesets = fixtureRulesets.map((entry) => entry.name);
    observed.ruleset_inventory = fixtureRulesets;
    observed.ruleset_named_tap_experiment_absent = true;
    observed.collisions = ["pre-existing branch"];
    object(observed.branch_refs)["tap-experiment"] = [{ ref: "refs/heads/tap-experiment", object: { sha: sha(1) } }];
    fixture.write("preflight.json", preflight);
    for (const name of ["lab-before.json", "lab-after.json"]) {
      const snapshot = fixture.read(name);
      snapshot.rulesets = fixtureRulesets.map((entry) => entry.name);
      fixture.write(name, snapshot);
    }
    modernInventory(fixture, fixtureRulesets);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100")] = [fixtureRulesets];
    fixture.api[apiKey("repos/tailrocks/velnor-lab/git/matching-refs/heads/tap-experiment")] = [{ ref: "refs/heads/tap-experiment", object: { sha: sha(1) } }];
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("a response observed after run creation retains the full actual wait", () => {
  const result = replay((fixture) => {
    longDispatch(fixture, true);
    const dispatch = fixture.read("dispatch.json");
    const capture = object(dispatch.observed);
    capture.accepted_at = timestamp(10);
    capture.terminal_at = timestamp(60);
    fixture.write("dispatch.json", dispatch);
    object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]).updated_at = timestamp(60);
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("a timely dispatch tolerates the run creation timestamp's second precision", () => {
  const result = replay((fixture) => {
    longDispatch(fixture, true);
    const dispatch = fixture.read("dispatch.json");
    const capture = object(dispatch.observed);
    capture.accepted_at = timestamp(0.5);
    capture.terminal_at = timestamp(900.5);
    fixture.write("dispatch.json", dispatch);
    object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]).updated_at = timestamp(900.5);
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("review witness: fresh live human approval is rejected", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls/11/reviews?per_page=100")] = [[{ state: "APPROVED", user: { login: "donbeave", type: "User" }, commit_id: sha(1), submitted_at: timestamp(20) }]];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("fresh live reviews contain no human review before merge");
});

test("review witness: initial strict proposal parents must share the recorded base", () => {
  const results = [6, 7].map((head) => replay((fixture) => {
      syntheticPass(fixture);
      fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${sha(head)}`)] = { sha: sha(head), parents: [{ sha: sha(999) }] };
    }));
  expect(results.map((result) => result.exit === 0)).toEqual([false, false]);
  for (const result of results) {
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("strict proposals clean from same base");
  }
});

test("review witness: each measured PR must target the protected base", () => {
  const results = [11, 12, 13, 14, 15, 16].map((number) => replay((fixture) => {
      syntheticPass(fixture);
      exactProjection(fixture);
      object(object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/pulls/${number}`)]).base).ref = "main";
    }));
  expect(results.map((result) => result.exit === 0)).toEqual([false, false, false, false, false, false]);
  for (const result of results) {
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("pull-request observation belongs to the measured pull request and time");
  }
});

test("review witness: the owner authors and merges the negative control", () => {
  const results = ["user", "merged_by"].map((field) => replay((fixture) => {
      syntheticPass(fixture);
      object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")])[field] = { login: "unrelated", type: "User" };
    }));
  expect(results.map((result) => result.exit === 0)).toEqual([false, false]);
  for (const result of results) {
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("negative admin bypass merge");
  }
});

test("review witness: approval snapshot must show auto-merge disabled", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    object(object(object(owned.observed).owned_approved).pull_request).autoMergeRequest = { mergeMethod: "SQUASH" };
    fixture.write("owned.json", owned);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("stale approval dismissed");
});

test("review witness: rebuilt strict checks require workflow runs", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const strict = fixture.read("strict.json");
    object(object(strict.observed).strict_b).workflow_runs = [];
    fixture.write("strict.json", strict);
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(9)}&per_page=100`)] = [{ workflow_runs: [] }];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("live workflow runs agree with measured IDs, heads and timestamps");
});

test("review witness: unrelated closed cleanup PR is not attributable", () => {
  const result = replay((fixture) => {
    const cleanup = fixture.read("cleanup.json");
    object(cleanup.created).prs = [900];
    cleanup.prs_closed = [900];
    fixture.write("cleanup.json", cleanup);
    fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/900")] = { number: 900, state: "closed", head: { ref: "unrelated", sha: sha(100) }, base: { ref: "main" } };
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("every recorded pull request is closed");
});

test("a modified legacy cleanup cannot claim an unrelated closed PR", () => {
  const fixture = new Fixture();
  try {
    const cleanup = fixture.read("cleanup.json");
    object(cleanup.created).prs = [900];
    cleanup.prs_closed = [900];
    fixture.write("cleanup.json", cleanup);
    fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/900")] = { number: 900, state: "closed", head: { ref: "unrelated", sha: sha(100) }, base: { ref: "main" } };
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("every recorded pull request is closed");
  } finally {
    fixture.dispose();
  }
});

test("review witness: a same-name baseline replacement is rejected", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    fixture.api[apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100")] = [fixtureRulesets.map((entry) => entry.name === "protect-main" ? { ...entry, id: 999999 } : entry)];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("baseline rulesets are retained");
});

test("review witness: enablement must precede required check completion", () => {
  const variants = ["fresh", "rerun", "strict"];
  const results = variants.map((which) => replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read(`${which}.json`);
      const observed = object(file.observed);
      if (which === "rerun") {
        for (const key of ["a", "b"]) object(object(object(observed[key]).pull_request).autoMergeRequest).enabledAt = timestamp(340);
      } else {
        const pr = which === "fresh" ? object(observed.pull_request) : object(object(observed.strict_b).final_pull_request);
        object(pr.timelineItems).nodes = [{ __typename: "AutoSquashEnabledEvent", createdAt: timestamp(which === "fresh" ? 40 : 1840), actor: bot }];
      }
      fixture.write(`${which}.json`, file);
    }));
  expect(results.map((result) => result.exit === 0)).toEqual([false, false, false]);
  for (const [index, result] of results.entries()) {
    expect(result.exit).not.toBe(0);
    const which = variants[index];
    expect(result.stderr).toContain(which === "fresh" ? "fresh auto-merge precedes required checks" : which === "rerun" ? "rerun same auto-merge request" : "strict stale queue rebuilt on live merged parent");
  }
});

for (const [which, head, start] of [["fresh", 1, 0], ["rerun", 3, 300], ["strict", 9, 1800]] as const) {
  test(`staggered ${which} checks allow enablement while one check remains pending`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read(`${which}.json`);
      const observed = object(file.observed);
      if (which === "rerun") {
        for (const key of ["a", "b"]) object(object(object(observed[key]).pull_request).autoMergeRequest).enabledAt = timestamp(start + 15);
      }
      const checks = which === "fresh" ? object(observed.check_runs) : which === "rerun" ?
        object(object(observed.a).check_runs) : object(object(observed.strict_b).check_runs_after_rebuild);
      const entries = checks.check_runs;
      if (!Array.isArray(entries)) throw new Error("Expected required checks");
      const dco = entries.map(object).find((entry) => entry.name === "DCO");
      if (dco === undefined) throw new Error("Expected DCO check");
      dco.completed_at = timestamp(start + 10);
      const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(head)}/check-runs?per_page=100`)];
      if (!Array.isArray(live)) throw new Error("Expected live checks");
      const liveEntries = object(live[0]).check_runs;
      if (!Array.isArray(liveEntries)) throw new Error("Expected live required checks");
      const liveDco = liveEntries.map(object).find((entry) => entry.name === "DCO");
      if (liveDco === undefined) throw new Error("Expected live DCO check");
      liveDco.completed_at = timestamp(start + 10);
      fixture.write(`${which}.json`, file);
      exactProjection(fixture);
    });
    expect(result.stderr).toBe("");
    expect(result.exit).toBe(0);
    expect(result.stdout.trim()).toBe("evidence ok PASS");
  }, 120_000);
}

test("a claimed acceptance after a short run completed is rejected", () => {
  const result = replay((fixture) => {
    longDispatch(fixture, true);
    const dispatch = fixture.read("dispatch.json");
    const observed = object(dispatch.observed);
    observed.accepted_at = timestamp(59);
    observed.terminal_at = timestamp(60);
    fixture.write("dispatch.json", dispatch);
    object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]).updated_at = timestamp(50);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("recorded dispatch matches its live run, attempt and bounded observation");
});

test("review witness: response and lifecycle must corroborate claimed dispatch acceptance", () => {
  const result = replay((fixture) => {
    longDispatch(fixture, true);
    const dispatch = fixture.read("dispatch.json");
    const observed = object(dispatch.observed);
    observed.accepted_at = timestamp(0);
    observed.terminal_at = timestamp(60);
    observed.stdout = String(observed.stdout).replace(/^Date:.*$/m, `Date: ${new Date(timestamp(50)).toUTCString()}\r`);
    fixture.write("dispatch.json", dispatch);
    const run = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/actions/runs/100")]);
    run.created_at = timestamp(50);
    run.run_started_at = timestamp(51);
    run.updated_at = timestamp(60);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("dispatch capture supports its recorded outcome");
});

test("modern captures require both complete ruleset inventories and matching readbacks", () => {
  for (const variant of ["before", "after", "partial", "readback"]) {
    const result = replay((fixture) => {
      const before = fixture.read("lab-before.json");
      const after = fixture.read("lab-after.json");
      if (variant === "before") delete before.ruleset_inventory;
      if (variant === "after") delete after.ruleset_inventory;
      if (variant === "partial") before.ruleset_inventory = fixtureRulesets.slice(1);
      if (variant === "readback") fixture.api[apiKey("repos/tailrocks/velnor-lab/rulesets/27119695")] = { id: 999999, name: "protect-main" };
      fixture.write("lab-before.json", before);
      fixture.write("lab-after.json", after);
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("baseline rulesets are retained");
  }
});

test("a modified legacy capture cannot use the frozen exception", () => {
  const fixture = new Fixture();
  try {
    const dispatch = fixture.read("dispatch.json");
    dispatch.reason = `${String(dispatch.reason)} `;
    fixture.write("dispatch.json", dispatch);
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("baseline rulesets are retained");
  } finally {
    fixture.dispose();
  }
});

function requiredEntries(value: Json | undefined): ObjectJson[] {
  const entries = object(value).check_runs;
  if (!Array.isArray(entries)) throw new Error("Expected check runs");
  return entries.map(object);
}

test("owned approval reuses the original head checks", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const file = fixture.read("owned.json");
    const observed = object(file.observed);
    object(observed.owned_approved).check_runs = object(observed.owned_first).check_runs;
    fixture.write("owned.json", file);
  });
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

for (const variant of ["head", "time", "id"] as const) {
  test(`owned approval rejects reused checks with mismatched ${variant}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read("owned.json");
      const observed = object(file.observed);
      const checks = JSON.parse(JSON.stringify(object(observed.owned_first).check_runs)) as Json;
      const entry = requiredEntries(checks)[0];
      if (entry === undefined) throw new Error("Expected check");
      if (variant === "head") entry.head_sha = sha(12);
      else if (variant === "time") entry.completed_at = timestamp(3001);
      else entry.id = 999999;
      object(observed.owned_approved).check_runs = checks;
      fixture.write("owned.json", file);
    });
    expect(result.exit).not.toBe(0);
  });
}

for (const variant of ["changed", "wrong", "missing"] as const) {
  test(`strict rebuild rejects ${variant} immutable payload`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const oldKey = apiKey(`repos/tailrocks/velnor-lab/contents/Formula/strict-b.txt?ref=${sha(7)}`);
      const newKey = apiKey(`repos/tailrocks/velnor-lab/contents/Formula/strict-b.txt?ref=${sha(9)}`);
      if (variant === "missing") delete fixture.api[newKey];
      else {
        object(fixture.api[newKey]).content = "dHdvCg==";
        if (variant === "wrong") object(fixture.api[oldKey]).content = "dHdvCg==";
      }
    });
    expect(result.exit).not.toBe(0);
  });
}

for (const variant of ["swapped", "detached"] as const) {
  test(`rebuilt required Actions checks reject ${variant} workflow suites`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read("strict.json");
      const strict = object(object(file.observed).strict_b);
      const runs = strict.workflow_runs;
      if (!Array.isArray(runs)) throw new Error("Expected workflow runs");
      const entries = runs.map(object);
      const first = entries[0];
      const second = entries[1];
      if (first === undefined || second === undefined) throw new Error("Expected two workflow runs");
      const firstSuite = first.check_suite_id;
      const secondSuite = second.check_suite_id;
      first.check_suite_id = variant === "swapped" ? secondSuite ?? null : 98761;
      second.check_suite_id = variant === "swapped" ? firstSuite ?? null : 98762;
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(9)}&per_page=100`)] = [{ workflow_runs: runs }];
      fixture.write("strict.json", file);
    });
    expect(result.exit).not.toBe(0);
  });
}

test("negative control creation must be within the experiment", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]).created_at = "2026-11-29T08:00:00Z";
  });
  expect(result.exit).not.toBe(0);
});

test("measured FAIL accepts a closed negative control without a merge timestamp", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    owned.status = "fail";
    owned.reason = "The administrator merge was rejected";
    fixture.write("owned.json", owned);
    const direct = fixture.read("direct.json");
    direct.status = "not_run";
    direct.reason = "measurement 6 failed";
    direct.observed = {};
    fixture.write("direct.json", direct);
    writeFileSync(join(fixture.dir, "result.md"), "Verdict: FAIL\nFailed predicate: measurement 6\n");
    const ids = readFileSync(join(fixture.dir, "raw", "ids.env"), "utf8").replace(/^DIRECT_RUN=.*\n/m, "");
    writeFileSync(join(fixture.dir, "raw", "ids.env"), ids);
    withoutDirectRun(fixture);
    const negative = object(object(owned.observed).negative_control);
    const finalPull = object(negative.final_pull_request);
    finalPull.state = "CLOSED";
    finalPull.mergedAt = null;
    finalPull.mergeCommit = null;
    negative.admin_merge_exit_code = 1;
    fixture.write("owned.json", owned);
    const live = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]);
    live.merged_by = null;
    live.merged_at = null;
    live.merge_commit_sha = null;
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
}, 120_000);

for (const variant of ["valid", "contradictory", "malformed-workflows", "malformed-checks", "nonzero-empty", "trailing-page", "malformed-inner", "checks-nonzero-empty", "checks-trailing-page", "checks-malformed-inner"] as const) {
  test(`measured FAIL empty-activity witness ${variant}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const owned = fixture.read("owned.json");
      owned.status = "fail";
      owned.reason = "Required checks did not appear";
      const negative = object(object(owned.observed).negative_control);
      const finalPull = object(negative.final_pull_request);
      finalPull.state = "CLOSED";
      finalPull.mergedAt = null;
      finalPull.mergeCommit = null;
      negative.workflow_runs = [];
      negative.check_runs = { total_count: 0, check_runs: [] };
      negative.jobs_by_run = [];
      delete negative.pr_checks;
      fixture.write("owned.json", owned);
      const direct = fixture.read("direct.json");
      direct.status = "not_run";
      direct.reason = "measurement 6 failed";
      direct.observed = {};
      fixture.write("direct.json", direct);
      writeFileSync(join(fixture.dir, "result.md"), "Verdict: FAIL\nFailed predicate: measurement 6\n");
      const ids = readFileSync(join(fixture.dir, "raw", "ids.env"), "utf8").replace(/^DIRECT_RUN=.*\n/m, "");
      writeFileSync(join(fixture.dir, "raw", "ids.env"), ids);
      withoutDirectRun(fixture);
      const live = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]);
      live.merged_by = null;
      live.merged_at = null;
      live.merge_commit_sha = null;
      const workflowRuns = variant === "malformed-workflows" ? {} : variant === "malformed-inner" ? [null] : variant === "contradictory" ? [{ id: 1, path: checkPaths[0], head_sha: sha(13), event: "pull_request", pull_requests: [{ number: 16 }] }] : [];
      const runPages = [{ total_count: variant === "contradictory" || variant === "nonzero-empty" ? 1 : 0, workflow_runs: workflowRuns }];
      if (variant === "trailing-page") runPages.push({ total_count: 0, workflow_runs: [] });
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(13)}&per_page=100`)] = runPages;
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(13)}/check-runs?per_page=100`)] = [{ total_count: 0, check_runs: [] }];
      const checkRuns = variant === "malformed-checks" ? {} : variant === "checks-malformed-inner" ? [null] : [];
      const checkPages = [{ total_count: variant === "checks-nonzero-empty" ? 1 : 0, check_runs: checkRuns }];
      if (variant === "checks-trailing-page") checkPages.push({ total_count: 0, check_runs: [] });
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(13)}/check-runs?filter=all&per_page=100`)] = checkPages;
    });
    if (variant === "valid") expect(result.stderr).toBe("");
    expect(result.exit === 0).toBe(variant === "valid");
    if (variant === "contradictory") expect(result.stderr).toContain("empty negative control activity is corroborated");
    if (variant === "malformed-workflows") expect(result.stderr).toContain("live negative control workflow pages have the expected shape");
    if (variant === "malformed-checks") expect(result.stderr).toContain("live negative control filter-all check pages have the expected shape");
    if (variant === "nonzero-empty" || variant === "trailing-page" || variant === "malformed-inner") expect(result.stderr).toContain("live negative control workflow pages have the expected shape");
    if (variant === "checks-nonzero-empty" || variant === "checks-trailing-page" || variant === "checks-malformed-inner") expect(result.stderr).toContain("live negative control filter-all check pages have the expected shape");
  }, 120_000);
}

test("measured FAIL requires the negative-control Owner and its creation phase", () => {
  for (const variant of ["author", "phase", "merger"] as const) {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const owned = fixture.read("owned.json");
      owned.status = "fail";
      owned.reason = "The administrator merge was rejected";
      const negative = object(object(owned.observed).negative_control);
      if (variant === "author") object(negative.pull_request).author = { login: "" };
      if (variant === "merger") object(negative.final_pull_request).mergedBy = { __typename: "User", login: "other" };
      fixture.write("owned.json", owned);
      const direct = fixture.read("direct.json");
      direct.status = "not_run";
      direct.reason = "measurement 6 failed";
      direct.observed = {};
      fixture.write("direct.json", direct);
      writeFileSync(join(fixture.dir, "result.md"), "Verdict: FAIL\nFailed predicate: measurement 6\n");
      writeFileSync(join(fixture.dir, "raw", "ids.env"), readFileSync(join(fixture.dir, "raw", "ids.env"), "utf8").replace(/^DIRECT_RUN=.*\n/m, ""));
      withoutDirectRun(fixture);
      if (variant === "phase") object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]).created_at = timestamp(2000);
      if (variant === "merger") object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]).merged_by = { login: "other", type: "User" };
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain(variant === "merger" ? "negative control merger matches the observed Owner action" : "negative control creation follows setup and precedes required activity and its exact merge");
  }
});

test("empty negative-control activity cannot support PASS", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    const negative = object(object(owned.observed).negative_control);
    negative.workflow_runs = [];
    negative.check_runs = { total_count: 0, check_runs: [] };
    negative.jobs_by_run = [];
    fixture.write("owned.json", owned);
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(13)}&per_page=100`)] = [{ total_count: 0, workflow_runs: [] }];
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(13)}/check-runs?filter=all&per_page=100`)] = [{ total_count: 0, check_runs: [] }];
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("negative control creation follows setup and precedes required activity and its exact merge");
});

test("measured FAIL without captured activity still checks Owner chronology and live corroboration", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    owned.status = "fail";
    owned.reason = "The negative control activity was omitted";
    const negative = object(object(owned.observed).negative_control);
    for (const field of ["workflow_runs", "check_runs", "jobs_by_run", "pr_checks"]) delete negative[field];
    fixture.write("owned.json", owned);
    const direct = fixture.read("direct.json");
    direct.status = "not_run";
    direct.reason = "measurement 6 failed";
    direct.observed = {};
    fixture.write("direct.json", direct);
    writeFileSync(join(fixture.dir, "result.md"), "Verdict: FAIL\nFailed predicate: measurement 6\n");
    writeFileSync(join(fixture.dir, "raw", "ids.env"), readFileSync(join(fixture.dir, "raw", "ids.env"), "utf8").replace(/^DIRECT_RUN=.*\n/m, ""));
    withoutDirectRun(fixture);
    object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]).created_at = timestamp(3610);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("negative control creation follows setup and precedes required activity and its exact merge");
  expect(result.stderr).toContain("negative control workflow and check evidence records complete typed listings");
});

for (const variant of ["envelope", "item", "total"] as const) {
  test(`negative control rejects invalid live jobs ${variant}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const owned = fixture.read("owned.json");
      const groups = object(object(owned.observed).negative_control).jobs_by_run;
      if (!Array.isArray(groups)) throw new Error("Expected job groups");
      const group = object(groups[0]);
      const runId = group.run_id;
      if (typeof runId !== "number") throw new Error("Expected run ID");
      const key = apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs/${runId}/jobs?per_page=100`);
      if (variant === "envelope") fixture.api[key] = [{ jobs: group.jobs }];
      if (variant === "item") fixture.api[key] = [{ total_count: 1, jobs: [null] }];
      if (variant === "total") fixture.api[key] = [{ total_count: 2, jobs: group.jobs }];
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("negative control live jobs listing has an exhaustive typed envelope");
  }, 120_000);
}

for (const jobsShape of ["omitted-empty", "captured-empty", "omitted-nonempty"] as const) {
  test(`measured negative-control FAIL selected jobs ${jobsShape}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const owned = fixture.read("owned.json");
      owned.status = "fail";
      owned.reason = "Other required was cancelled before the control could pass";
      const negative = object(object(owned.observed).negative_control);
      const groups = negative.jobs_by_run;
      const runs = negative.workflow_runs;
      if (!Array.isArray(groups) || !Array.isArray(runs)) throw new Error("Expected selected run evidence");
      const otherRun = object(runs.find((item) => object(item).path === checkPaths[1]));
      const group = groups.find((item) => object(item).run_id === otherRun.id);
      if (group === undefined || typeof otherRun.id !== "number") throw new Error("Expected selected Other run group");
      const jobs = object(group).jobs;
      if (!Array.isArray(jobs) || jobs.length !== 1) throw new Error("Expected one Other control job");
      otherRun.conclusion = "cancelled";
      negative.jobs_by_run = jobsShape === "captured-empty"
        ? groups.map((item) => item === group ? { run_id: otherRun.id, jobs: [] } : item)
        : groups.filter((item) => item !== group);
      const liveJobs = jobsShape === "omitted-nonempty" ? [{ ...object(jobs[0]), conclusion: "cancelled" }] : [];
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs/${otherRun.id}/jobs?per_page=100`)] = [{ total_count: liveJobs.length, jobs: liveJobs }];
      fixture.api[apiKey(`repos/tailrocks/velnor-lab/actions/runs/${otherRun.id}`)] = structuredClone(otherRun);
      fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(13)}&per_page=100`)] =
        [{ total_count: runs.length, workflow_runs: structuredClone(runs) }];
      const checks = requiredEntries(negative.check_runs);
      const otherCheck = checks.find((entry) => entry.name === "Other required");
      if (otherCheck === undefined) throw new Error("Expected the selected Other check");
      otherCheck.conclusion = "cancelled";
      negative.check_runs = { check_runs: checks, total_count: checks.length };
      for (const filter of ["", "filter=all&"]) {
        fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(13)}/check-runs?${filter}per_page=100`)] =
          [{ total_count: checks.length, check_runs: structuredClone(checks) }];
      }
      const capture = object(negative.pr_checks);
      capture.exit_code = 1;
      capture.stdout = String(capture.stdout).replace("Other required\tpass", "Other required\tfail");
      const finalPull = object(negative.final_pull_request);
      finalPull.state = "CLOSED";
      finalPull.mergedAt = null;
      finalPull.mergeCommit = null;
      finalPull.mergedBy = null;
      delete negative.admin_merge_exit_code;
      const livePull = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]);
      livePull.merged_by = null;
      livePull.merged_at = null;
      livePull.merge_commit_sha = null;
      fixture.write("owned.json", owned);
      fixture.write("direct.json", { status: "not_run", reason: "measurement 6 failed", observed: {} });
      writeFileSync(join(fixture.dir, "result.md"), "Verdict: FAIL\nFailed predicate: measurement 6\n");
      const ids = join(fixture.dir, "raw", "ids.env");
      writeFileSync(ids, readFileSync(ids, "utf8").replace(/^DIRECT_RUN=.*\n/m, ""));
      withoutDirectRun(fixture);
    });
    if (jobsShape === "omitted-nonempty") {
      expect(result.exit).not.toBe(0);
      expect(result.stderr).toContain("negative control selected job group completeness matches the live run");
    } else {
      expect(result.stderr).toBe("");
      expect(result.exit).toBe(0);
      expect(result.stdout.trim()).toBe("evidence ok FAIL");
    }
  });
}

test("negative control also corroborates a supplied job group for an older run", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    const negative = object(object(owned.observed).negative_control);
    const runs = negative.workflow_runs;
    const groups = negative.jobs_by_run;
    if (!Array.isArray(runs) || !Array.isArray(groups)) throw new Error("Expected measured negative control");
    const selected = object(runs.find((entry) => object(entry).path === checkPaths[0]));
    const group = object(groups.find((entry) => object(entry).run_id === selected.id));
    if (!Array.isArray(group.jobs) || group.jobs.length !== 1) throw new Error("Expected selected Formula job");
    const runId = 90087;
    runs.push({ ...selected, id: runId, check_suite_id: 90088, created_at: timestamp(3602) });
    const jobs = [{ ...object(group.jobs[0]), id: 90089, run_id: runId, started_at: timestamp(3603) }];
    groups.push({ run_id: runId, jobs });
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=${sha(13)}&per_page=100`)] =
      [{ total_count: runs.length, workflow_runs: structuredClone(runs) }];
    fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/actions/runs/${runId}/jobs?per_page=100`)] =
      [{ total_count: jobs.length, jobs: structuredClone(jobs) }];
    fixture.write("owned.json", owned);
  });
  expect(result.stderr).toBe("");
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

test("negative control selected Other accepts its original immutable workflow", () => {
  const result = replay((fixture) => syntheticPass(fixture));
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

test("negative control selected Other rejects changed immutable workflow bytes", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    const negative = object(object(owned.observed).negative_control);
    const runs = negative.workflow_runs;
    if (!Array.isArray(runs)) throw new Error("Expected selected workflow runs");
    const otherRun = object(runs[1]);
    if (typeof otherRun.id !== "number") throw new Error("Expected selected Other run ID");
    const key = apiKey(`repos/tailrocks/velnor-lab/contents/${checkPaths[1]}?ref=${sha(otherRun.id)}`);
    object(fixture.api[key]).sha = sha(9999);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("negative control selected Other run uses its immutable original workflow");
});

test("a merged negative-control claim without a timestamp is rejected", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const owned = fixture.read("owned.json");
    owned.status = "fail";
    owned.reason = "The administrator merge was rejected";
    fixture.write("owned.json", owned);
    const direct = fixture.read("direct.json");
    direct.status = "not_run";
    direct.reason = "measurement 6 failed";
    direct.observed = {};
    fixture.write("direct.json", direct);
    writeFileSync(join(fixture.dir, "result.md"), "Verdict: FAIL\nFailed predicate: measurement 6\n");
    const ids = readFileSync(join(fixture.dir, "raw", "ids.env"), "utf8").replace(/^DIRECT_RUN=.*\n/m, "");
    writeFileSync(join(fixture.dir, "raw", "ids.env"), ids);
    withoutDirectRun(fixture);
    const negative = object(object(owned.observed).negative_control);
    const finalPull = object(negative.final_pull_request);
    finalPull.mergedAt = "not-a-timestamp";
    fixture.write("owned.json", owned);
    const live = object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]);
    live.merged_at = null;
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("negative control creation follows setup and precedes required activity and its exact merge");
}, 120_000);

const invalidStrictMergers: ObjectJson[] = [{ login: "donbeave", type: "User" }, { login: "other[bot]", type: "Bot" }, { login: "tailrocks-lab-tap-bot[bot]", type: "User" }, { login: "tailrocks-lab-tap-bot[bot]" }];
test.each(invalidStrictMergers)("strict-b success requires the typed live App merger: %j", (merger) => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/14")]).merged_by = merger;
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("strict-b live merger is the App");
});

test.each(["enforcement", "rule", "bypass", "baseline", "readback", "metadata"])("modern baseline policies require complete matching semantic readbacks: %s", (variant) => {
    const result = replay((fixture) => {
      const before = fixture.read("lab-before.json");
      const entry = object((before.ruleset_inventory as Json[])[0]);
      const live = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/rulesets/${entry.id}`)]);
      if (variant === "enforcement") live.enforcement = "disabled";
      if (variant === "rule") live.rules = [];
      if (variant === "bypass") live.bypass_actors = [{ actor_id: 5, actor_type: "RepositoryRole", bypass_mode: "always" }];
      if (variant === "baseline") delete entry.rules;
      if (variant === "readback") delete live.conditions;
      if (variant === "metadata") live.updated_at = "later";
      fixture.write("lab-before.json", before);
    });
    if (variant === "metadata") expect(result.exit).toBe(0);
    else {
      expect(result.exit).not.toBe(0);
      expect(result.stderr).toContain("baseline rulesets are retained");
    }
});

test("modern baseline policies normalize documented DeployKey and OrganizationAdmin actors", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const before = fixture.read("lab-before.json");
    const policies = before.ruleset_inventory as Json[];
    const entry = object(policies[0]);
    entry.bypass_actors = [
      { actor_type: "DeployKey", actor_id: null, bypass_mode: "always" },
      { actor_type: "OrganizationAdmin", bypass_mode: "always" },
    ];
    const after = fixture.read("lab-after.json");
    after.ruleset_inventory = structuredClone(policies);
    fixture.write("lab-before.json", before);
    fixture.write("lab-after.json", after);
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/rulesets/${String(entry.id)}`)] = {
      ...entry,
      bypass_actors: [
        { actor_type: "DeployKey", actor_id: null, bypass_mode: "always" },
        { actor_type: "OrganizationAdmin", actor_id: 999, bypass_mode: "always" },
      ],
    };
  });
  expect(result.exit).toBe(0);
  expect(result.stdout).toBe("evidence ok PASS\n");
});

test("modern baseline policies reject missing IDs for actor types that require them", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const before = fixture.read("lab-before.json");
    const policies = before.ruleset_inventory as Json[];
    const entry = object(policies[0]);
    entry.bypass_actors = [{ actor_type: "User", bypass_mode: "always" }];
    const after = fixture.read("lab-after.json");
    after.ruleset_inventory = structuredClone(policies);
    fixture.write("lab-before.json", before);
    fixture.write("lab-after.json", after);
    fixture.api[apiKey(`repos/tailrocks/velnor-lab/rulesets/${String(entry.id)}`)] = structuredClone(entry);
  });
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toContain("baseline rulesets are retained");
});

function withoutDirectRun(fixture: Fixture): void {
  const dispatch = fixture.read("dispatch.json");
  const evidence = object(dispatch.observed);
  if (!Array.isArray(evidence.dispatches)) throw new Error("Expected dispatch evidence");
  evidence.dispatches = evidence.dispatches.filter((entry) => object(entry).run_id !== 111) as Json[];
  fixture.write("dispatch.json", dispatch);
  const key = apiKey("--paginate", "--slurp", "repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/runs?per_page=100");
  const pages = fixture.api[key];
  if (!Array.isArray(pages)) throw new Error("Expected workflow run pages");
  const page = object(pages[0]);
  if (!Array.isArray(page.workflow_runs)) throw new Error("Expected workflow runs");
  page.workflow_runs = page.workflow_runs.filter((run) => object(run).id !== 111) as Json[];
  page.total_count = page.workflow_runs.length;
  const cleanup = fixture.read("cleanup.json");
  const created = object(cleanup.created);
  if (!Array.isArray(created.runs)) throw new Error("Expected cleanup run IDs");
  created.runs = created.runs.filter((run) => run !== 111) as Json[];
  fixture.write("cleanup.json", cleanup);
}

for (const [order, createdAt] of [["after required activity", timestamp(3620)], ["after exact merge", timestamp(3750)]] as const) {
  test(`negative control creation is rejected ${order}`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      object(fixture.api[apiKey("repos/tailrocks/velnor-lab/pulls/16")]).created_at = createdAt;
    });
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("negative control creation follows setup and precedes required activity and its exact merge");
  });
}

test("missing-run response must corroborate the claimed deadline", () => {
  const result = replay((fixture) => {
    missingRun(fixture);
    const dispatch = fixture.read("dispatch.json");
    const missing = object(object(dispatch.observed).missing_run);
    missing.stdout = String(missing.stdout).replace(new Date(timestamp(901)).toUTCString(), new Date(timestamp(60)).toUTCString());
    fixture.write("dispatch.json", dispatch);
  });
  expect(result.exit).not.toBe(0);
});

for (const which of ["fresh", "rerun", "strict"] as const) {
  test(`${which} enablement belongs to its dispatch lifecycle`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read(`${which}.json`);
      const observed = object(file.observed);
      if (which === "rerun") {
        for (const key of ["a", "b"]) object(object(object(observed[key]).pull_request).autoMergeRequest).enabledAt = timestamp(299);
      } else {
        const pr = which === "fresh" ? object(observed.pull_request) : object(object(observed.strict_b).final_pull_request);
        object(pr.timelineItems).nodes = [{ __typename: "AutoSquashEnabledEvent", createdAt: timestamp(which === "fresh" ? -1 : 1540), actor: bot }];
      }
      fixture.write(`${which}.json`, file);
    });
    expect(result.exit).not.toBe(0);
  });
}

for (const [which, start] of [["fresh", 0], ["rerun", 300], ["strict", 1800]] as const) {
  test(`${which} requires Other required to remain pending at enablement`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read(`${which}.json`);
      const observed = object(file.observed);
      const checks = which === "fresh" ? observed.check_runs : which === "rerun" ? object(observed.a).check_runs : object(observed.strict_b).check_runs_after_rebuild;
      const other = requiredEntries(checks).find((entry) => entry.name === "Other required");
      if (other === undefined) throw new Error("Expected Other required");
      other.completed_at = timestamp(start + 5);
      const head = which === "fresh" ? sha(1) : which === "rerun" ? sha(3) : sha(9);
      const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${head}/check-runs?per_page=100`)];
      if (!Array.isArray(live)) throw new Error("Expected live checks");
      const liveOther = requiredEntries(live[0]).find((entry) => entry.name === "Other required");
      if (liveOther === undefined) throw new Error("Expected live Other required");
      liveOther.completed_at = timestamp(start + 5);
      fixture.write(`${which}.json`, file);
    });
    expect(result.exit).not.toBe(0);
  });
}

test("response receipt may follow fresh run startup and enablement", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const file = fixture.read("dispatch.json");
    const observed = object(file.observed);
    observed.accepted_at = timestamp(20);
    observed.stdout = String(observed.stdout).replace(new Date(timestamp(0)).toUTCString(), new Date(timestamp(20)).toUTCString());
    fixture.write("dispatch.json", file);
  });
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

test("strict enablement cannot precede the rebuilt commit", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const commit = object(fixture.api[apiKey(`repos/tailrocks/velnor-lab/commits/${sha(9)}`)]);
    object(object(commit.commit).committer).date = timestamp(1820);
  });
  expect(result.exit).not.toBe(0);
});

for (const variant of ["missing", "after-observation"] as const) {
  test(`missing-run response rejects ${variant} Date`, () => {
    const result = replay((fixture) => {
      missingRun(fixture);
      const file = fixture.read("dispatch.json");
      const missing = object(object(file.observed).missing_run);
      missing.stdout = variant === "missing" ? String(missing.stdout).replace(/Date: [^\r\n]+\r\n/, "") :
        String(missing.stdout).replace(new Date(timestamp(901)).toUTCString(), new Date(timestamp(910)).toUTCString());
      fixture.write("dispatch.json", file);
    });
    expect(result.exit).not.toBe(0);
  });
}

test("missing-run response accepts second precision at the deadline", () => {
  const result = replay((fixture) => {
    missingRun(fixture);
    const file = fixture.read("dispatch.json");
    const observed = object(file.observed);
    observed.accepted_at = "2026-11-29T09:00:00.500Z";
    const missing = object(observed.missing_run);
    missing.checked_at = "2026-11-29T09:15:00.500Z";
    missing.stdout = String(missing.stdout).replace(new Date(timestamp(901)).toUTCString(), new Date(timestamp(900)).toUTCString());
    fixture.write("dispatch.json", file);
  });
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
});

test("DCO does not need an Actions workflow suite", () => {
  const result = replay((fixture) => {
    syntheticPass(fixture);
    const file = fixture.read("strict.json");
    const checks = object(object(file.observed).strict_b).check_runs_after_rebuild;
    const dco = requiredEntries(checks).find((entry) => entry.name === "DCO");
    if (dco === undefined) throw new Error("Expected DCO");
    dco.check_suite = { id: 123456 };
    const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(9)}/check-runs?per_page=100`)];
    if (!Array.isArray(live)) throw new Error("Expected live checks");
    const liveDco = requiredEntries(live[0]).find((entry) => entry.name === "DCO");
    if (liveDco === undefined) throw new Error("Expected live DCO");
    liveDco.check_suite = { id: 123456 };
    fixture.write("strict.json", file);
  });
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok PASS");
});

for (const [which, head, start] of [["fresh", 1, 0], ["rerun", 3, 300], ["strict", 9, 1800]] as const) {
  test(`${which} permits Formula and DCO completion before enablement`, () => {
    const result = replay((fixture) => {
      syntheticPass(fixture);
      const file = fixture.read(`${which}.json`);
      const observed = object(file.observed);
      const checks = which === "fresh" ? observed.check_runs : which === "rerun" ? object(observed.a).check_runs : object(observed.strict_b).check_runs_after_rebuild;
      const live = fixture.api[apiKey("--paginate", "--slurp", `repos/tailrocks/velnor-lab/commits/${sha(head)}/check-runs?per_page=100`)];
      if (!Array.isArray(live)) throw new Error("Expected live checks");
      for (const entries of [requiredEntries(checks), requiredEntries(live[0])]) {
        for (const entry of entries.filter((item) => item.name === "Formula checks" || item.name === "DCO")) entry.completed_at = timestamp(start + 5);
      }
      fixture.write(`${which}.json`, file);
    });
    expect(result.exit).toBe(0);
    expect(result.stdout.trim()).toBe("evidence ok PASS");
  });
}
