import { expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { selectRequiredPair } from "./required-pair.ts";

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type ObjectJson = { [key: string]: Json };

const source = dirname(fileURLToPath(import.meta.url));
const verifier = process.env.TAP_VERIFIER ?? join(source, "verify.ts");
const trial = join(source, "trial-6");
const liveAnswers = join(source, "live-trial-6.json");
const rulesets = [
  { name: "lab-zigbuild-tags", id: 28320755 },
  { name: "protect-main", id: 27119695 },
  { name: "protect-tags", id: 27119696 },
  { name: "release-tags-probe", id: 27278721 },
];
setDefaultTimeout(120_000);

function object(value: Json | undefined): ObjectJson {
  if (value === null || typeof value !== "object" || Array.isArray(value)) throw new Error("Expected an object");
  return value;
}

function key(...args: string[]): string {
  return JSON.stringify(["api", ...args]);
}

class Fixture {
  readonly dir = mkdtempSync(resolve(tmpdir(), "tap-verifier-"));
  readonly api: Record<string, Json> = {};

  constructor(evidence = source) {
    cpSync(join(evidence, "raw"), join(this.dir, "raw"), { recursive: true });
    cpSync(join(evidence, "result.md"), join(this.dir, "result.md"));
    mkdirSync(join(this.dir, "bin"));
    const shim = `#!${process.execPath}\nimport { readFileSync, appendFileSync } from "node:fs";\nconst args = process.argv.slice(2);\nappendFileSync(process.env.CALLS, JSON.stringify(args) + "\\n");\nconst query = args[1] === "graphql" && !args.some((arg) => arg.includes("mutation"));\nconst log = args[0] === "run" && args[1] === "view" && args[2] === "--repo" && args[3] === "tailrocks/velnor-lab" && args[4] === "--job" && /^\\d+$/.test(args[5]) && args[6] === "--log" && args.length === 7;\nif (!log && (args[0] !== "api" || args.includes("--method") || args.includes("-X") || args.includes("--input") || (!query && (args.includes("-f") || args.includes("-F"))))) process.exit(64);\nconst entries = JSON.parse(readFileSync(process.env.FIXTURE_API, "utf8"));\nconst key = JSON.stringify(args);\nconst paged = Object.entries(entries).find(([key, value]) => value !== null && typeof value === "object" && Array.isArray(value.pages) && JSON.stringify(JSON.parse(key).filter((arg) => arg !== "--paginate")) === JSON.stringify(args.filter((arg) => arg !== "--paginate")));\nif (paged !== undefined) {\n  const pages = args.includes("--paginate") ? paged[1].pages : paged[1].pages.slice(0, 1);\n  process.stdout.write(pages.flat().map((entry) => JSON.stringify(entry)).join("\\n"));\n  process.exit(0);\n}\nif (!Object.hasOwn(entries, key)) process.exit(65);\nif (entries[key] !== null && typeof entries[key] === "object" && typeof entries[key].http_status === "number") { process.stderr.write("gh: Not Found (HTTP " + entries[key].http_status + ")"); process.exit(1); }\nif (log) { const receipt=entries[key]; for (const [name,value] of Object.entries(receipt.inputs ?? {})) process.stdout.write("probe\\tValidate inputs\\t2026-12-10T14:10:29Z   " + name + ": " + value + "\\n"); process.stdout.write("probe\\tReconcile experiment proposal\\t2026-12-10T14:10:30Z RECORD " + JSON.stringify(receipt.record) + "\\n"); process.exit(0); }\nconst lines = args.includes("--paginate") && args.includes("--jq") && Array.isArray(entries[key]);\nprocess.stdout.write(lines ? entries[key].map((entry) => JSON.stringify(entry)).join("\\n") : JSON.stringify(entries[key]));\n`;
    writeFileSync(join(this.dir, "bin", "gh"), shim);
    chmodSync(join(this.dir, "bin", "gh"), 0o700);
    writeFileSync(join(this.dir, "bin", "touch"), `#!${process.execPath}\nimport { writeFileSync } from "node:fs";\nwriteFileSync(process.argv[2], "");\n`);
    chmodSync(join(this.dir, "bin", "touch"), 0o700);
    if (evidence !== source) {
      Object.assign(this.api, JSON.parse(readFileSync(liveAnswers, "utf8")));
      return;
    }
    this.api[key("--paginate", "--slurp", "repos/tailrocks/velnor-lab/rulesets?per_page=100")] = [rulesets];
    this.api[key("repos/tailrocks/velnor-lab")] = { allow_auto_merge: false, default_branch: "main", delete_branch_on_merge: true, visibility: "public" };
    this.api[key("repos/tailrocks/velnor-lab/actions/permissions")] = { enabled: true, allowed_actions: "all", sha_pinning_required: false };
    this.api[key("--paginate", "--slurp", "repos/tailrocks/velnor-lab/pulls?state=open&per_page=100")] = [[]];
    for (const branch of ["tap-experiment", "velnor/formula/fresh", "velnor/formula/rerun", "velnor/formula/strict-a", "velnor/formula/strict-b", "velnor/formula/owned", "velnor/formula/negative-control"]) {
      this.api[key(`repos/tailrocks/velnor-lab/git/matching-refs/heads/${branch}`)] = [];
    }
  }

  path(name: string): string { return join(this.dir, "raw", name); }
  read(name: string): ObjectJson { return object(JSON.parse(readFileSync(this.path(name), "utf8"))); }
  write(name: string, value: ObjectJson): void { writeFileSync(this.path(name), JSON.stringify(value)); }
  result(): string { return readFileSync(join(this.dir, "result.md"), "utf8"); }
  writeResult(value: string): void { writeFileSync(join(this.dir, "result.md"), value); }

  modern(): void {
    const inventory = rulesets.map((entry) => ({ ...entry, target: "branch", enforcement: "active", conditions: { ref_name: { include: ["~DEFAULT_BRANCH"], exclude: [] } }, rules: [{ type: "deletion" }], bypass_actors: [] }));
    for (const name of ["lab-before.json", "lab-after.json"]) {
      const snapshot = this.read(name);
      snapshot.ruleset_inventory = inventory;
      this.write(name, snapshot);
    }
    for (const entry of inventory) this.api[key(`repos/tailrocks/velnor-lab/rulesets/${entry.id}`)] = entry;
  }

  run(inPlace = false): { exit: number; stdout: string; stderr: string } {
    const api = join(this.dir, "api.json");
    writeFileSync(api, JSON.stringify(this.api));
    const result = Bun.spawnSync({ cmd: inPlace ? [process.execPath, verifier] : [process.execPath, verifier, this.dir], cwd: this.dir, env: { PATH: join(this.dir, "bin"), FIXTURE_API: api, CALLS: join(this.dir, "calls") }, stdout: "pipe", stderr: "pipe" });
    return { exit: result.exitCode, stdout: result.stdout.toString(), stderr: result.stderr.toString() };
  }

  dispose(): void { rmSync(this.dir, { recursive: true, force: true }); }
}

function withFixture(action: (fixture: Fixture) => void): void {
  const fixture = new Fixture();
  try { action(fixture); } finally { fixture.dispose(); }
}

function accepted(fixture: Fixture): void {
  const result = fixture.run();
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
}

function mutation(action: (fixture: Fixture) => void): void {
  withFixture((fixture) => {
    fixture.modern();
    accepted(fixture);
    action(fixture);
    expect(fixture.run().exit).not.toBe(0);
  });
}

function dispatch(fixture: Fixture, change: (observed: ObjectJson) => void): void {
  const file = fixture.read("dispatch.json");
  change(object(file.observed));
  fixture.write("dispatch.json", file);
}

test("A1 accepts the frozen FAIL archive", () => withFixture((fixture) => {
  const result = fixture.run(true);
  expect(result.exit).toBe(0);
  expect(result.stdout.trim()).toBe("evidence ok FAIL");
}));
test("accepts a complete modern FAIL capture", () => withFixture((fixture) => { fixture.modern(); accepted(fixture); }));
for (const name of ["fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json"]) {
  test(`rejects a modern FAIL capture missing ${name}`, () => withFixture((fixture) => {
    fixture.modern();
    rmSync(fixture.path(name));
    const result = fixture.run();
    expect(result.exit).toBe(1);
    expect(result.stdout).toBe("");
  }));
}
test("A2a rejects an unrelated successful dispatch and an unrelated argv", () => {
  for (const success of [true, false]) mutation((fixture) => dispatch(fixture, (observed) => {
    observed.argv = ["gh", "api", "repos/unrelated/project"];
    if (success) { observed.http_status = 200; observed.exit_code = 0; }
  }));
});
test("A2b rejects HTTP 200 with exit zero", () => mutation((fixture) => dispatch(fixture, (observed) => { observed.http_status = 200; observed.exit_code = 0; })));
test("A2c rejects missing HTTP status with exit zero", () => mutation((fixture) => dispatch(fixture, (observed) => { delete observed.http_status; observed.exit_code = 0; })));
test("A2d rejects a missing dispatch capture", () => mutation((fixture) => {
  const preflight = fixture.read("preflight.json");
  preflight.status = "fail";
  preflight.reason = "measurement 1 failed";
  fixture.write("preflight.json", preflight);
  for (const name of ["fresh.json", "rerun.json", "strict.json", "owned.json", "direct.json"]) {
    const file = fixture.read(name);
    file.reason = "measurement 1 failed";
    fixture.write(name, file);
  }
  fixture.writeResult(fixture.result().replace(/Failed predicate: measurement 2[^\n]*/i, "Failed predicate: measurement 1"));
  accepted(fixture);
  rmSync(fixture.path("dispatch.json"));
}));
test("A3a rejects a missing ruleset creation response", () => mutation((fixture) => { const file = fixture.read("ruleset.json"); delete file.created; fixture.write("ruleset.json", file); }));
test("A3b rejects a mismatched ruleset ID", () => mutation((fixture) => { const file = fixture.read("ruleset.json"); object(file.readback).id = 1; fixture.write("ruleset.json", file); }));
test("A4a accepts the frozen name-only cleanup", () => withFixture(accepted));
test("A4b rejects a one-byte change to the name-only capture", () => withFixture((fixture) => {
  accepted(fixture);
  const path = fixture.path("dispatch.json");
  const content = readFileSync(path, "utf8");
  const index = content.indexOf("\n");
  expect(index).toBeGreaterThanOrEqual(0);
  writeFileSync(path, `${content.slice(0, index)} ${content.slice(index + 1)}`);
  expect(fixture.run().exit).not.toBe(0);
}));
test("A4c rejects a new capture without an ID inventory", () => mutation((fixture) => { const file = fixture.read("lab-before.json"); delete file.ruleset_inventory; fixture.write("lab-before.json", file); }));
test("A5a rejects no verdict line", () => mutation((fixture) => fixture.writeResult(fixture.result().replace(/^Verdict:.*(?:\n|$)/gm, ""))));
test("A5b rejects two verdict lines", () => mutation((fixture) => fixture.writeResult(`${fixture.result()}\nVerdict: FAIL\n`)));
test("A6a rejects shell syntax without executing it", () => withFixture((fixture) => {
  fixture.modern(); accepted(fixture);
  const marker = "marker";
  const markerPath = join(fixture.dir, marker);
  const control = Bun.spawnSync({ cmd: [join(fixture.dir, "bin", "touch"), marker], cwd: fixture.dir, stdout: "pipe", stderr: "pipe" });
  expect(control.exitCode).toBe(0);
  expect(existsSync(markerPath)).toBe(true);
  rmSync(markerPath);
  writeFileSync(fixture.path("ids.env"), `${readFileSync(fixture.path("ids.env"), "utf8")}\nFIRST_RUN=$(touch ${marker})\n`);
  expect(fixture.run().exit).not.toBe(0);
  expect(existsSync(markerPath)).toBe(false);
}));
test("A6b rejects an unknown key", () => mutation((fixture) => { const path = fixture.path("ids.env"); writeFileSync(path, `${readFileSync(path, "utf8")}\nUNKNOWN=1\n`); }));
test("A6c rejects a duplicate key", () => mutation((fixture) => { const path = fixture.path("ids.env"); const text = readFileSync(path, "utf8"); writeFileSync(path, `${text}\n${text.split(/\r?\n/).find((line) => line.startsWith("RULESET_ID="))}\n`); }));
test("A6d rejects an invalid ID and SHA", () => {
  for (const [name, value] of [["RULESET_ID", "abc"], ["SETUP_SHA", "ABC"]]) mutation((fixture) => {
    const path = fixture.path("ids.env");
    writeFileSync(path, readFileSync(path, "utf8").replace(new RegExp(`^${name}=.*$`, "m"), `${name}=${value}`));
  });
});
for (const [name, credential] of [["A7a", `ghp_${"a".repeat(30)}`], ["A7b", "-----BEGIN PRIVATE KEY-----"]]) {
  test(`${name} rejects credentials without disclosing them`, () => withFixture((fixture) => {
    fixture.modern(); accepted(fixture);
    writeFileSync(fixture.path("secret.txt"), credential);
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stderr).not.toContain(credential);
    expect(result.stdout).not.toContain(credential);
  }));
}

function items(value: Json | undefined): Json[] {
  if (!Array.isArray(value)) throw new Error("Expected an array");
  return value;
}

function editCommand(fixture: Fixture, file: string, tag: string, change: (value: Json) => Json | void): void {
  const evidence = fixture.read(file);
  const command = items(object(evidence.observed).commands).map(object).filter((entry) => entry.tag === tag).at(-1);
  if (command === undefined || typeof command.stdout !== "string") throw new Error(`No command ${tag}`);
  const value = JSON.parse(command.stdout) as Json;
  command.stdout = JSON.stringify(change(value) ?? value);
  fixture.write(file, evidence);
}

function pages(value: Json, key: string): ObjectJson[] {
  return items(value).flatMap((page) => items(object(page)[key])).map(object);
}

function rejectsPass(action: (fixture: Fixture) => void, message: RegExp): void {
  const fixture = new Fixture(trial);
  try {
    expect(fixture.run().exit).toBe(0);
    action(fixture);
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stdout).toBe("");
    expect(result.stderr).toMatch(message);
  } finally { fixture.dispose(); }
}

const formulaPath = ".github/workflows/tap-experiment-check.yml";

function movePairRunAfterCheck(fixture: Fixture, file: string, tag: string): void {
  editCommand(fixture, file, tag, (value) => { for (const run of pages(value, "workflow_runs")) if (run.path === formulaPath) run.run_started_at = "2099-01-01T00:00:00Z"; });
}

function dropPairRun(fixture: Fixture, file: string, tag: string): void {
  editCommand(fixture, file, tag, (value) => { for (const page of items(value).map(object)) page.workflow_runs = items(page.workflow_runs).filter((run) => object(run).path !== formulaPath); });
}

test("B1 accepts a real PASS with live answers replayed", () => {
  const fixture = new Fixture(trial);
  try {
    const result = fixture.run();
    expect(result.stderr).toBe("");
    expect(result.exit).toBe(0);
    expect(result.stdout.trim()).toBe("evidence ok PASS");
    expect(readFileSync(join(fixture.dir, "calls"), "utf8").length).toBeGreaterThan(0);
  } finally { fixture.dispose(); }
});

function liveAnswer(fixture: Fixture, endpoint: string, projection = ""): Json | undefined {
  const answer = Object.keys(fixture.api).find((entry) => entry.includes(`"repos/tailrocks/velnor-lab${endpoint}"`) && entry.includes(projection));
  if (answer === undefined) throw new Error(`No live answer for ${endpoint}`);
  return fixture.api[answer];
}

test("PASS requires the live auto-merge setting to be restored", () => rejectsPass((fixture) => {
  object(liveAnswer(fixture, "")).allow_auto_merge = true;
}, /live restored lab repository settings differs from the recorded/));

test("PASS requires the owned pull request to be closed live", () => rejectsPass((fixture) => {
  object(liveAnswer(fixture, "/pulls/451", "state")).state = "open";
}, /live closed owned pull request after cleanup differs from the recorded/));

test("PASS requires the live experiment refs to be gone", () => rejectsPass((fixture) => {
  items(liveAnswer(fixture, "/git/matching-refs/heads/velnor/formula")).push("refs/heads/velnor/formula/owned");
}, /live remaining experiment refs under velnor\/formula differs from the recorded/));

test("PASS requires the live experiment pull request inventory to be empty", () => rejectsPass((fixture) => {
  items(liveAnswer(fixture, "/pulls?state=open&per_page=100")).push({ number: 453, "head.ref": "velnor/formula/extra", "base.ref": "main" });
}, /live open experiment pull requests after cleanup differs from the recorded/));

test("PASS requires every baseline ruleset to remain live", () => rejectsPass((fixture) => {
  items(liveAnswer(fixture, "/rulesets?per_page=100")).pop();
}, /live restored ruleset inventory differs from the recorded/));

test("PASS requires the live policy of each baseline ruleset to match the archive", () => rejectsPass((fixture) => {
  object(liveAnswer(fixture, "/rulesets/27119695", "bypass_actors")).enforcement = "disabled";
}, /live restored ruleset policy protect-main differs from the recorded/));

test("PASS requires successful replacement in the verified negative-control attempt", () => rejectsPass((fixture) => {
  const jobs = items(liveAnswer(fixture, "/actions/runs/48581660629/attempts/1/jobs?per_page=100"));
  object(jobs[0]).steps = [];
}, /live negative-control replacement step differs from the recorded/));

test("PASS requires the authenticated fresh auto-merge actor", () => rejectsPass((fixture) => {
  const events = items(liveAnswer(fixture, "/issues/447/events?per_page=100"));
  object(events[0])["actor.login"] = "other";
}, /live fresh auto-merge event actor differs from the recorded/));

test("PASS requires the authenticated fresh review history to be empty", () => rejectsPass((fixture) => {
  items(liveAnswer(fixture, "/pulls/447/reviews?per_page=100")).push({ id: 1 });
}, /live fresh pull request reviews differs from the recorded/));

test("PASS requires the authenticated fresh receipt to match the PR head", () => rejectsPass((fixture) => {
  const log = JSON.stringify(["run", "view", "--repo", "tailrocks/velnor-lab", "--job", "149213100062", "--log"]);
  object(object(fixture.api[log]).record).resultingHead = "0".repeat(40);
}, /live fresh dispatch RECORD disagrees with the recorded PR, head or actor/));

test("PASS requires the probe job to belong to the exact fresh dispatch attempt", () => rejectsPass((fixture) => {
  const jobs = items(liveAnswer(fixture, "/actions/runs/48563842074/attempts/1/jobs?per_page=100"));
  object(jobs[0]).run_attempt = 2;
}, /live fresh dispatch RECORD has no unique successful probe job/));

test("PASS requires the complete strict-b pull request head history", () => rejectsPass((fixture) => {
  const key = Object.keys(fixture.api).find((entry) => entry.includes("number=450") && entry.includes("timelineItems"));
  if (key === undefined) throw new Error("Missing the strict-b history fixture");
  items(fixture.api[key]).push("d".repeat(40));
}, /live head history of pull request 450 differs from the recorded/));

test("PASS requires the live GitHub bot identity on every strict-b head", () => rejectsPass((fixture) => {
  const entry = object(liveAnswer(fixture, "/commits/5baa2ea3adbbf1f5a840ee48f771dd1acd914eea", "author.id"));
  entry["author.id"] = 42;
}, /live commit identity in strict-b\.pr .* differs from the recorded/));

const strictBOpenHead = "6aa74f1fa8a71cef3a3c3cdb004e1c5935af53e4";

test("PASS requires strict-b opening check runs to succeed", () => rejectsPass((fixture) => {
  const check = items(liveAnswer(fixture, `/commits/${strictBOpenHead}/check-runs?per_page=100`)).map(object).find((entry) => entry.name === "Other required");
  if (check === undefined) throw new Error("Missing strict-b opening check run");
  check.conclusion = "failure";
}, /live strict-b opening check run \d+ \(Other required\) is not green before strict-a-merge/));

test("PASS requires strict-b opening check runs to complete before strict-a-merge dispatch", () => rejectsPass((fixture) => {
  const check = items(liveAnswer(fixture, `/commits/${strictBOpenHead}/check-runs?per_page=100`)).map(object).find((entry) => entry.name === "Formula checks");
  if (check === undefined) throw new Error("Missing strict-b opening check run");
  check.completed_at = "2026-12-10T14:40:00Z";
}, /live strict-b opening check run \d+ \(Formula checks\) is not green before strict-a-merge/));

test("PASS requires strict-b opening workflow runs to succeed", () => rejectsPass((fixture) => {
  const run = items(liveAnswer(fixture, `/actions/runs?event=pull_request&head_sha=${strictBOpenHead}&per_page=100`, "updated_at")).map(object).find((entry) => entry.id === 48569025504);
  if (run === undefined) throw new Error("Missing strict-b opening workflow run");
  run.conclusion = "failure";
}, /live strict-b opening workflow run 48569025504 .* is not green before strict-a-merge/));

test("PASS requires strict-b opening workflow runs to complete before strict-a-merge dispatch", () => rejectsPass((fixture) => {
  const run = items(liveAnswer(fixture, `/actions/runs?event=pull_request&head_sha=${strictBOpenHead}&per_page=100`, "updated_at")).map(object).find((entry) => entry.id === 48569025140);
  if (run === undefined) throw new Error("Missing strict-b opening workflow run");
  run.updated_at = "2026-12-10T14:40:00Z";
}, /live strict-b opening workflow run 48569025140 .* is not green before strict-a-merge/));

test("PASS requires strict-a to have no live automatic merge event", () => rejectsPass((fixture) => {
  items(liveAnswer(fixture, "/issues/449/events?per_page=100")).push({ event: "auto_squash_enabled" });
}, /live strict-a auto-merge events differs from the recorded/));

test("PASS requires an authenticated strict-a direct-merge receipt", () => rejectsPass((fixture) => {
  const key = JSON.stringify(["run", "view", "--repo", "tailrocks/velnor-lab", "--job", "149237014353", "--log"]);
  object(object(fixture.api[key]).record).path = "enabled";
}, /live strict-a direct dispatch RECORD disagrees with the recorded PR, head or actor/));

test("PASS requires a distinct run for each dispatch receipt", () => rejectsPass((fixture) => {
  dispatch(fixture, (observed) => {
    const entries = items(observed.dispatches).map(object);
    const rerunA = entries.find(({ label }) => label === "rerun-a");
    const rerunB = entries.find(({ label }) => label === "rerun-b");
    if (rerunA === undefined || rerunB === undefined || rerunA.run === undefined) throw new Error("Missing rerun receipts");
    rerunB.run = rerunA.run;
  });
}, /rerun-b dispatch RECORD reuses a recorded workflow ID/));

test("PASS requires distinct dispatch receipts to preserve plan order", () => rejectsPass((fixture) => {
  dispatch(fixture, (observed) => {
    const entries = items(observed.dispatches).map(object);
    const rerunA = entries.find(({ label }) => label === "rerun-a");
    const rerunB = entries.find(({ label }) => label === "rerun-b");
    if (rerunA?.run === undefined || rerunB?.run === undefined) throw new Error("Missing rerun receipts");
    [rerunA.run, rerunB.run] = [rerunB.run, rerunA.run];
  });
}, /rerun-b dispatch RECORD is outside the planned dispatch order/));

test("PASS requires authenticated inputs for each dispatch", () => rejectsPass((fixture) => {
  const key = JSON.stringify(["run", "view", "--repo", "tailrocks/velnor-lab", "--job", "149224481080", "--log"]);
  object(object(fixture.api[key]).inputs).PAYLOAD = "different";
}, /live rerun-b dispatch RECORD disagrees with the planned inputs/));

test("PASS requires the authenticated no-op dispatch receipt", () => rejectsPass((fixture) => {
  const key = JSON.stringify(["run", "view", "--repo", "tailrocks/velnor-lab", "--job", "149224481080", "--log"]);
  object(object(fixture.api[key]).record).leaseSha = "0".repeat(40);
}, /live rerun-b dispatch RECORD differs from the archived receipt/));

test("PASS requires the measurement to use the authenticated dispatch receipt", () => rejectsPass((fixture) => {
  const rerun = fixture.read("rerun.json");
  const log = items(object(rerun.observed).commands).map(object).find(({ tag }) => tag === "dispatch.rerun-b.log");
  if (typeof log?.stdout !== "string") throw new Error("Missing the rerun-b measurement receipt");
  const original = log.stdout;
  log.stdout = original.replace(/(Z RECORD .*"leaseSha":")[a-f0-9]{40}/, `$1${"0".repeat(40)}`);
  expect(log.stdout).not.toBe(original);
  fixture.write("rerun.json", rerun);
}, /live rerun-b dispatch RECORD differs from the measurement receipt/));

test("PASS requires a measurement log from the measured run", () => rejectsPass((fixture) => {
  const rerun = fixture.read("rerun.json");
  const log = items(object(rerun.observed).commands).map(object).find(({ tag }) => tag === "dispatch.rerun-b.log");
  items(log?.argv)[3] = "48566600216";
  fixture.write("rerun.json", rerun);
}, /live rerun-b dispatch RECORD differs from the measurement receipt/));

test("PASS requires terminal status for runs on superseded measurement heads", () => rejectsPass((fixture) => {
  const run = object(liveAnswer(fixture, "/actions/runs/48569025140", ".status"));
  run.status = "in_progress";
}, /live terminal cleanup run 48569025140 differs from the recorded/));

test("PASS requires one cleanup status for each run", () => rejectsPass((fixture) => {
  const cleanup = fixture.read("cleanup.json");
  const runs = items(object(cleanup.observed).runs);
  runs.push({ ...object(runs[0]), status: "in_progress" });
  fixture.write("cleanup.json", cleanup);
}, /cleanup has no complete inventory of experiment runs/));

test("PASS requires cleanup to include every run from authenticated experiment heads", () => rejectsPass((fixture) => {
  const cleanup = fixture.read("cleanup.json");
  const observed = object(cleanup.observed);
  const created = object(observed.created);
  created.runs = items(created.runs).filter((id) => id !== 48569025140);
  observed.runs = items(observed.runs).filter((run) => object(run).id !== 48569025140);
  fixture.write("cleanup.json", cleanup);
}, /live cleanup run 48569025140 is absent from cleanup or not terminal/));

for (const [slug, field] of [["tailrocks-lab-tap-bot", "permissions"], ["tailrocks-tap-bot", "suspension"]] as const) {
  test(`PASS verifies current ${slug} installation ${field}`, () => rejectsPass((fixture) => {
    const key = Object.keys(fixture.api).find((entry) => entry.includes("orgs/tailrocks/installations?per_page=100"));
    if (key === undefined) throw new Error("Missing live App installations");
    const installation = items(fixture.api[key]).map(object).find((entry) => entry.app_slug === slug);
    if (installation === undefined) throw new Error("Missing App installation");
    if (field === "permissions") object(installation.permissions).workflows = "write";
    else installation.suspended_at = "2026-12-10T14:01:00Z";
  }, /live active lab and production App installations differs from the recorded/));
}

for (const [id, label] of [[449, "strict-a"], [450, "strict-b"]] as const) {
  test(`PASS requires an empty live review history for ${label}`, () => rejectsPass((fixture) => {
    items(liveAnswer(fixture, `/pulls/${id}/reviews?per_page=100`)).push({ id: 1, state: "COMMENTED" });
  }, new RegExp(`live reviews of ${label}\\.pr differs from the recorded`)));
}

test("B2 measurement 1 rejects a ruleset readback that is not active", () => rejectsPass((fixture) => {
  const file = fixture.read("ruleset.json");
  object(object(file.observed).readback).enforcement = "evaluate";
  fixture.write("ruleset.json", file);
}, /ruleset\.json readback does not match/));
test("B3 measurement 2 rejects a dispatch run that is not terminal", () => rejectsPass((fixture) => {
  const file = fixture.read("dispatch.json");
  object(object(items(object(file.observed).dispatches)[3]).run).status = "queued";
  fixture.write("dispatch.json", file);
}, /live dispatch run \S+ differs from the recorded/));
test("B4 measurement 3 rejects a proposal authored by someone else", () => rejectsPass((fixture) => editCommand(fixture, "fresh.json", "fresh.pr", (value) => { object(object(value).user).login = "someone"; }), /fresh\.json predicate author recomputes false/));
test("B5 measurement 4 rejects a held check that did not fail", () => rejectsPass((fixture) => editCommand(fixture, "rerun.json", "rerun-a.check-runs", (value) => {
  for (const check of pages(value, "check_runs")) if (check.name === "Other required") check.conclusion = "success";
}), /rerun\.json predicate a_other_required_failed recomputes false/));
test("B6 measurement 5 rejects a rebuilt head that is not on the strict-a merge", () => rejectsPass((fixture) => editCommand(fixture, "strict.json", "strict-b.new-head-commit", (value) => { object(items(object(value).parents)[0]).sha = "0".repeat(40); }), /strict\.json predicate b_parent_is_a_merge recomputes false/));
test("B7 measurement 6 rejects a negative control that is not blocked", () => rejectsPass((fixture) => editCommand(fixture, "owned.json", "neg.graphql", (value) => {
  const text = JSON.stringify(value);
  expect(text).toContain("\"mergeStateStatus\":\"BLOCKED\"");
  return JSON.parse(text.replace("\"mergeStateStatus\":\"BLOCKED\"", "\"mergeStateStatus\":\"CLEAN\"")) as Json;
}), /owned\.json predicate neg_blocked_no_approval recomputes false/));
test("B8 measurement 7 rejects a rule suite that did not fail", () => rejectsPass((fixture) => editCommand(fixture, "direct.json", "direct.suite-app", (value) => { object(value).result = "pass"; }), /direct\.json predicate app_rule_suite_pull_request_fail recomputes false/));
test("B9a the held rerun takes its pair from selectRequiredPair", () => {
  rejectsPass((fixture) => movePairRunAfterCheck(fixture, "rerun.json", "rerun-a.runs"), /held rerun: run \d+ started after its check run \d+ completed/);
  rejectsPass((fixture) => dropPairRun(fixture, "rerun.json", "rerun-a.runs"), /held rerun: no required pair/);
});
test("B9b the strict-b enablement takes its pair from selectRequiredPair", () => {
  rejectsPass((fixture) => movePairRunAfterCheck(fixture, "strict.json", "strict-b.runs"), /strict-b enablement: run \d+ started after its check run \d+ completed/);
  rejectsPass((fixture) => dropPairRun(fixture, "strict.json", "strict-b.runs"), /strict-b enablement: no required pair/);
});
test("B9c the owned wait takes its pair from selectRequiredPair", () => {
  rejectsPass((fixture) => movePairRunAfterCheck(fixture, "owned.json", "owned-1.runs"), /owned wait for H1: run \d+ started after its check run \d+ completed/);
  rejectsPass((fixture) => dropPairRun(fixture, "owned.json", "owned-1.runs"), /owned wait for H1: no required pair/);
});
test("B10 rejects a PASS over evidence with a fail status", () => rejectsPass((fixture) => {
  const file = fixture.read("fresh.json");
  file.status = "fail";
  file.reason = "forced failure";
  fixture.write("fresh.json", file);
}, /fresh\.json has status fail/));

const experimentRuleset = 29199078;

function liveKey(fixture: Fixture, part: string): string {
  const found = Object.keys(fixture.api).find((entry) => entry.includes(part));
  if (found === undefined) throw new Error(`No live answer for ${part}`);
  return found;
}

function liveSuite(fixture: Fixture, suite: number, change: (answer: ObjectJson, evaluations: ObjectJson[]) => void): void {
  const answer = object(fixture.api[liveKey(fixture, `rule-suites/${suite}`)]);
  change(answer, items(answer.evaluations).map(object));
}

test("B18 rejects a live rule suite whose evaluations are enforced by a live ruleset", () => rejectsPass((fixture) => liveSuite(fixture, 5720912686, (_answer, evaluations) => { for (const entry of evaluations) entry.enforcement = "active"; }), /live rule suite of direct\.suite-app differs from the recorded/));
test("B18 rejects a live owner suite with one changed rule_type", () => rejectsPass((fixture) => liveSuite(fixture, 5720931740, (_answer, evaluations) => { object(evaluations[2]).rule_type = "required_signatures"; }), /live rule suite of direct\.suite-owner differs from the recorded/));
test("B18 rejects a live app suite with one changed details", () => rejectsPass((fixture) => liveSuite(fixture, 5720912686, (_answer, evaluations) => { object(evaluations[1]).details = "2 of 3 required status checks are expected."; }), /live rule suite of direct\.suite-app differs from the recorded/));
test("B18 rejects a live app suite with a dropped evaluation", () => rejectsPass((fixture) => liveSuite(fixture, 5720912686, (answer, evaluations) => { answer.evaluations = evaluations.slice(0, -1); }), /live rule suite of direct\.suite-app differs from the recorded/));
test("B18 requires the measured owner push to match the authenticated suite's SHAs", () => rejectsPass((fixture) => {
  const path = "direct.json";
  const evidence = fixture.read(path);
  const commands = items(object(evidence.observed).commands).map(object);
  const ownerCommit = commands.find((cmd) => cmd.tag === "direct.owner-commit");
  if (ownerCommit === undefined) throw new Error("Missing measured owner commit");
  const changedHead = "a".repeat(40);
  ownerCommit.stdout = changedHead + "\n";
  fixture.write(path, evidence);
  editCommand(fixture, path, "direct.suites-owner", (listings) => {
    const row = items(listings).flatMap(items).map(object).find((suite) => suite.id === 5720931740);
    if (row === undefined) throw new Error("Missing measured owner suite listing");
    row.after_sha = changedHead;
  });
}, /direct\.json predicate owner_rule_suite_pull_request_fail recomputes false/));
test("B18 rejects a recorded evaluation attributed to another ruleset", () => rejectsPass((fixture) => editCommand(fixture, "direct.json", "direct.suite-app", (value) => { for (const entry of items(object(value).rule_evaluations).map(object)) object(entry.rule_source).id = 1; }), new RegExp(`direct\\.json direct\\.suite-app attributes the pull_request evaluation to ruleset 1, not the experiment ruleset ${experimentRuleset}`)));
test("B18 rejects a live experiment ruleset that still exists", () => rejectsPass((fixture) => { fixture.api[liveKey(fixture, `rulesets/${experimentRuleset}`)] = { id: experimentRuleset, name: "tap-experiment" }; }, new RegExp(`live experiment ruleset ${experimentRuleset} \\(it must be deleted\\) was not found absent`)));
test("B18 rejects a live ruleset list that contains the experiment ruleset", () => rejectsPass((fixture) => {
  items(liveAnswer(fixture, "/rulesets?per_page=100")).push({ id: experimentRuleset, name: "tap-experiment" });
}, /live restored ruleset inventory has a different size from the recorded/));

function editChecks(fixture: Fixture, file: string, tag: string, change: (check: ObjectJson) => void, name = "Formula checks"): void {
  editCommand(fixture, file, tag, (value) => { for (const check of pages(value, "check_runs")) if (check.name === name) change(check); });
}

function editRuns(fixture: Fixture, file: string, tag: string, change: (run: ObjectJson) => void, name = "Tap experiment check"): void {
  editCommand(fixture, file, tag, (value) => { for (const run of pages(value, "workflow_runs")) if (run.name === name) change(run); });
}

const foreignHead = "f".repeat(40);

for (const [file, tag] of [["fresh.json", "fresh.check-runs"], ["rerun.json", "rerun-c.check-runs"], ["owned.json", "neg.check-runs"]]) {
  for (const name of ["Formula checks", "Other required", "DCO"]) {
    test(`B11 rejects ${name} recorded on a foreign head in ${tag}`, () => rejectsPass((fixture) => editChecks(fixture, file!, tag!, (check) => { check.head_sha = foreignHead; }, name), new RegExp(`${file} ${tag.replace(".", "\\.")} records check run \\d+ \\(${name}\\) on head ${foreignHead}, not the measured head [0-9a-f]{40}`)));
  }
}
test("B11 rejects a workflow run recorded on a foreign head", () => rejectsPass((fixture) => editRuns(fixture, "fresh.json", "fresh.runs", (run) => { run.head_sha = foreignHead; }), /fresh\.json fresh\.runs records workflow run \d+ \(Tap experiment check\) on head f{40}, not the measured head/));
test("B12 rejects a required check run that is not completed", () => rejectsPass((fixture) => editChecks(fixture, "rerun.json", "rerun-c.check-runs", (check) => { check.status = "in_progress"; }, "DCO"), /rerun\.json rerun-c\.check-runs records check run \d+ \(DCO\) with status in_progress, not completed/));
test("B12 rejects an experiment workflow run that is not completed", () => rejectsPass((fixture) => editRuns(fixture, "owned.json", "neg.runs", (run) => { run.status = "queued"; }, "Tap experiment other"), /owned\.json neg\.runs records workflow run \d+ \(Tap experiment other\) with status queued, not completed/));
for (const [what, change] of [
  ["conclusion", (check: ObjectJson) => { check.conclusion = "neutral"; }],
  ["completed_at", (check: ObjectJson) => { check.completed_at = "2099-01-01T00:00:00Z"; }],
  ["id", (check: ObjectJson) => { check.id = 1; }],
] as const) {
  test(`B13 corroborates the strict-a check runs: a changed ${what} is rejected`, () => rejectsPass((fixture) => editChecks(fixture, "strict.json", "strict-a.check-runs", change, "Other required"), /live check runs of strict-a\.check-runs differs from the recorded/));
}
test("B13 corroborates the strict-a workflow runs", () => rejectsPass((fixture) => editRuns(fixture, "strict.json", "strict-a.runs", (run) => { run.run_attempt = 9; }), /live workflow runs of strict-a\.runs differs from the recorded/));
test("B14 rejects an emptied recorded check run list", () => rejectsPass((fixture) => editCommand(fixture, "fresh.json", "fresh.check-runs", (value) => { for (const page of items(value).map(object)) page.check_runs = []; }), /live check runs of fresh\.check-runs differs from the recorded/));
test("B14 rejects an emptied recorded workflow run list", () => rejectsPass((fixture) => editCommand(fixture, "fresh.json", "fresh.runs", (value) => { for (const page of items(value).map(object)) page.workflow_runs = []; }), /live workflow runs of fresh\.runs differs from the recorded/));

function recordedRead(fixture: Fixture, file: string, tag: string): { head: string; at: number } {
  const commands = items(object(fixture.read(file).observed).commands).map(object);
  const pull = commands.filter((entry) => entry.tag === tag.replace(/\.(check-runs|runs)$/, ".pr")).at(-1);
  const read = commands.filter((entry) => entry.tag === tag).at(-1);
  if (pull === undefined || read === undefined || typeof pull.stdout !== "string" || typeof read.at !== "string") throw new Error(`No recorded read ${tag}`);
  return { head: String(object(object(JSON.parse(pull.stdout) as Json).head).sha), at: Date.parse(read.at) };
}

function addLiveExtra(fixture: Fixture, file: string, tag: string, kind: "check" | "run", offsetMs: number): void {
  const { head, at } = recordedRead(fixture, file, tag);
  const answer = items(fixture.api[liveKey(fixture, kind === "check" ? `commits/${head}/check-runs?per_page=100` : `head_sha=${head}&per_page=100`)]);
  const template = object(answer.find((entry) => object(entry).name === (kind === "check" ? "Formula checks" : "Tap experiment check")));
  const stamp = new Date(at + offsetMs).toISOString().replace(".000Z", "Z");
  answer.push({ ...template, id: 987654321, status: "completed", conclusion: "failure", ...(kind === "check" ? { started_at: stamp, completed_at: stamp } : { created_at: stamp, run_started_at: stamp }) });
}

const extras = [
  { kind: "check" as const, label: "check run", name: "Formula checks", file: "fresh.json", tag: "fresh.check-runs", what: "check runs of fresh\\.check-runs" },
  { kind: "check" as const, label: "check run", name: "Formula checks", file: "strict.json", tag: "strict-a.check-runs", what: "check runs of strict-a\\.check-runs" },
  { kind: "run" as const, label: "workflow run", name: "Tap experiment check", file: "fresh.json", tag: "fresh.runs", what: "workflow runs of fresh\\.runs" },
  { kind: "run" as const, label: "workflow run", name: "Tap experiment check", file: "strict.json", tag: "strict-a.runs", what: "workflow runs of strict-a\\.runs" },
];

function backdateRead(fixture: Fixture, file: string, tag: string, offsetMs: number): void {
  const evidence = fixture.read(file);
  const command = items(object(evidence.observed).commands).map(object).filter((entry) => entry.tag === tag).at(-1);
  if (command === undefined || typeof command.at !== "string") throw new Error(`No recorded read ${tag}`);
  command.at = new Date(Date.parse(command.at) + offsetMs).toISOString();
  fixture.write(file, evidence);
}

for (const extra of extras) {
  for (const [when, offsetMs] of [["before", -60_000], ["after", 60_000]] as const) {
    test(`B19 rejects a live ${extra.name} ${extra.label} created ${when} the recorded read of ${extra.tag}`, () => rejectsPass((fixture) => addLiveExtra(fixture, extra.file, extra.tag, extra.kind, offsetMs), new RegExp(`live ${extra.what} holds ${extra.label} 987654321 \\(${extra.name}\\) that the recorded read omits`)));
  }
}

test("B19 rejects a failed live pair that backdated read times would place after the recorded reads", () => {
  const fixture = new Fixture(trial);
  try {
    addLiveExtra(fixture, "fresh.json", "fresh.check-runs", "check", -60_000);
    addLiveExtra(fixture, "fresh.json", "fresh.runs", "run", -60_000);
    backdateRead(fixture, "fresh.json", "fresh.runs", -120_000);
    backdateRead(fixture, "fresh.json", "fresh.check-runs", -120_000);
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toMatch(/live check runs of fresh\.check-runs holds check run 987654321 \(Formula checks\) that the recorded read omits/);
    expect(result.stderr).toMatch(/live workflow runs of fresh\.runs holds workflow run 987654321 \(Tap experiment check\) that the recorded read omits/);
  } finally { fixture.dispose(); }
});

const substituteHead = "d".repeat(40);

function forgeHead(fixture: Fixture, file: string, from: string, to: string, live = true): void {
  writeFileSync(fixture.path(file), readFileSync(fixture.path(file), "utf8").replaceAll(from, to));
  if (live) {
    for (const [entry, answer] of Object.entries(fixture.api)) {
      if (entry.includes("graphql")) continue;
      delete fixture.api[entry];
      fixture.api[entry.replaceAll(from, to)] = JSON.parse(JSON.stringify(answer).replaceAll(from, to)) as Json;
    }
  }
}

const rerunAHead = "0135c225634c32cc4da146f57e9763af20868040";
const owned1Head = "813c352668786f428600fd3463390d6cb7f42df7";
const negativeHead = "50221cd0c1715db25e4a949fb10c75ce8d285b5b";
const owned3Head = "53452afe9b0cc646b54ee1b9def8758baaac597d";

test("B20 rejects a held-rerun head forged to another lab commit", () => rejectsPass((fixture) => forgeHead(fixture, "rerun.json", rerunAHead, substituteHead), /live head history of pull request 448 differs from the recorded/));
test("B20 rejects an owned-1 head forged to another lab commit", () => rejectsPass((fixture) => forgeHead(fixture, "owned.json", owned1Head, substituteHead), /live head history of pull request 451 differs from the recorded/));
test("B20 rejects an owned-3 head forged to another lab commit", () => rejectsPass((fixture) => forgeHead(fixture, "owned.json", owned3Head, substituteHead), /live head history of pull request 451 differs from the recorded/));
test("B20 corroborates the owned-3 head against the live pull request", () => rejectsPass((fixture) => forgeHead(fixture, "owned.json", owned3Head, substituteHead, false), /live pull request of owned-3\.pr differs from the recorded/));

test("PASS requires authenticated workflow runs to belong to the measured pull request", () => rejectsPass((fixture) => {
  const endpoint = `/actions/runs?event=pull_request&head_sha=${negativeHead}&per_page=100`;
  const runs = items(liveAnswer(fixture, endpoint)).map(object);
  const formula = runs.find((run) => run.path === formulaPath);
  if (formula === undefined) throw new Error("Missing the negative-control Formula run");
  formula.pull_numbers = [453];
}, /live workflow run 48581660629 cannot be attributed to measured pull request 452/));

test("PASS requires unique authenticated pull request history when a run has no live association", () => rejectsPass((fixture) => {
  const endpoint = "/pulls?state=all&head=tailrocks:velnor%2Fformula%2Fnegative-control&base=tap-experiment&per_page=100";
  const pulls = items(liveAnswer(fixture, endpoint));
  const pull = pulls.map(object).find((entry) => entry.number === 452);
  if (pull === undefined) throw new Error("Missing the negative-control pull request");
  pulls.push({ ...pull, number: 453 });
}, /live workflow run 48581660629 cannot be attributed to measured pull request 452/));

function addLiveEvent(fixture: Fixture, number: number, created: string, enabled: boolean): void {
  const answer = items(fixture.api[liveKey(fixture, `issues/${number}/events?per_page=100`)]);
  answer.push({ created_at: created, enabled });
}

test("B21 rejects an enable cited before a live disable that precedes the Other required completion", () => rejectsPass((fixture) => addLiveEvent(fixture, 448, "2026-12-10T14:22:00Z", false), /live auto-merge enablement of rerun-a\.after\.graphql holds a disable at 2026-12-10T14:22:00Z after the enable at 2026-12-10T14:21:11Z and before the selected Other required check completed/));
test("B21 rejects a strict-b enable cited before a live disable that precedes the Other required completion", () => rejectsPass((fixture) => addLiveEvent(fixture, 450, "2026-12-10T14:49:30Z", false), /live auto-merge enablement of strict-b\.graphql holds a disable at 2026-12-10T14:49:30Z after the enable at 2026-12-10T14:49:18Z and before the selected Other required check completed/));
test("B21 accepts a live disable that follows the Other required completion", () => {
  const fixture = new Fixture(trial);
  try {
    addLiveEvent(fixture, 448, "2026-12-10T14:25:37Z", false);
    expect(fixture.run().exit).toBe(0);
  } finally { fixture.dispose(); }
});

test("B22 selects the latest run and check of a workflow without any observation window", () => {
  const head = "a".repeat(40);
  const branch = "velnor/formula/example";
  const run = (id: number, path: string, suite: number, number = 450) => ({ id, head_sha: head, head_branch: branch, event: "pull_request", path, check_suite_id: suite, created_at: "2026-01-01T00:00:00Z", pull_requests: [{ number }] });
  const check = (id: number, name: string, suite: number) => ({ id, name, app: { id: 15368 }, head_sha: head, check_suite: { id: suite } });
  const pair = selectRequiredPair({
    head,
    branch,
    pullNumber: 450,
    runs: [run(101, ".github/workflows/tap-experiment-check.yml", 11), run(102, ".github/workflows/tap-experiment-other.yml", 12), run(103, ".github/workflows/tap-experiment-other.yml", 13), run(104, ".github/workflows/tap-experiment-other.yml", 14, 451)],
    checks: [check(201, "Formula checks", 11), check(202, "Other required", 12), check(203, "Other required", 13), check(204, "Other required", 14)],
  });
  expect(pair.kind).toBe("pair");
  if (pair.kind === "pair") {
    expect(pair.other.run.id).toBe(103);
    expect(pair.other.check.id).toBe(203);
  }
});
test("B22 does not change the result when the recorded read times are moved past the runs", () => {
  const fixture = new Fixture(trial);
  try {
    const file = fixture.read("rerun.json");
    for (const command of items(object(file.observed).commands).map(object)) if (command.tag === "dispatch.rerun-a") command.at = "2026-12-10T14:21:11.000Z";
    fixture.write("rerun.json", file);
    const result = fixture.run();
    expect(result.stderr).toBe("");
    expect(result.exit).toBe(0);
  } finally { fixture.dispose(); }
});

test("B23 judges complete live head history across pages", () => {
  const fixture = new Fixture(trial);
  try {
    const key = Object.keys(fixture.api).find((entry) => entry.includes("number=450") && entry.includes("timelineItems"));
    if (key === undefined) throw new Error("Missing strict-b timeline fixture");
    const recorded = [...new Set(items(fixture.api[key]))];
    expect(recorded).toHaveLength(2);
    const [first, second] = recorded;
    if (typeof first !== "string" || typeof second !== "string") throw new Error("Missing strict-b timeline heads");
    const firstPage = Array.from({ length: 100 }, () => first);
    fixture.api[key] = { pages: [firstPage, [second]] };
    expect(fixture.run().exit).toBe(0);
    fixture.api[key] = { pages: [firstPage, [second, "d".repeat(40)]] };
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stderr).toContain("live head history of pull request 450 differs from the recorded");
  } finally { fixture.dispose(); }
});

const nestedSecret = `ghp_${"a".repeat(30)}`;

test("B15 rejects a credential in a nested raw file without disclosing it", () => rejectsPass((fixture) => {
  mkdirSync(join(fixture.dir, "raw", "extra"));
  writeFileSync(join(fixture.dir, "raw", "extra", "secret.txt"), nestedSecret);
}, /extra\/secret\.txt contains a credential/));
test("B15 reports a nested credential without printing it", () => {
  const fixture = new Fixture(trial);
  try {
    mkdirSync(join(fixture.dir, "raw", "extra"));
    writeFileSync(join(fixture.dir, "raw", "extra", "secret.txt"), nestedSecret);
    const result = fixture.run();
    expect(result.exit).not.toBe(0);
    expect(result.stderr).not.toContain(nestedSecret);
    expect(result.stdout).toBe("");
  } finally { fixture.dispose(); }
});
test("B16 rejects a nested raw file that holds no credential", () => rejectsPass((fixture) => {
  mkdirSync(join(fixture.dir, "raw", "extra"));
  writeFileSync(join(fixture.dir, "raw", "extra", "note.txt"), "harmless");
}, /extra\/note\.txt is nested in a directory/));
test("B16 rejects an empty raw subdirectory", () => rejectsPass((fixture) => mkdirSync(join(fixture.dir, "raw", "extra")), /extra is not a regular file/));
test("B16 rejects a symlink in the raw tree", () => rejectsPass((fixture) => symlinkSync(join(fixture.dir, "result.md"), join(fixture.dir, "raw", "link.txt")), /link\.txt is not a regular file/));
test("B17 rejects a nested credential beside a FAIL verdict", () => withFixture((fixture) => {
  mkdirSync(join(fixture.dir, "raw", "extra"));
  writeFileSync(join(fixture.dir, "raw", "extra", "secret.txt"), nestedSecret);
  const result = fixture.run();
  expect(result.exit).not.toBe(0);
  expect(result.stderr).toMatch(/extra\/secret\.txt contains a credential/);
  expect(result.stderr).not.toContain(nestedSecret);
}));
