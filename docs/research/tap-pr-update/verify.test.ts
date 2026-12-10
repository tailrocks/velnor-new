import { expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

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
    const shim = `#!${process.execPath}\nimport { readFileSync, appendFileSync } from "node:fs";\nconst args = process.argv.slice(2);\nappendFileSync(process.env.CALLS, "call\\n");\nif (args[0] !== "api" || args.includes("--method") || args.includes("-X") || args.includes("--input") || args.includes("-f") || args.includes("-F")) process.exit(64);\nconst entries = JSON.parse(readFileSync(process.env.FIXTURE_API, "utf8"));\nconst key = JSON.stringify(args);\nif (!Object.hasOwn(entries, key)) process.exit(65);\nprocess.stdout.write(JSON.stringify(entries[key]));\n`;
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
