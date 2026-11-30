import { expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type ObjectJson = { [key: string]: Json };

const source = dirname(fileURLToPath(import.meta.url));
const verifier = process.env.TAP_VERIFIER ?? join(source, "verify.ts");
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

  constructor() {
    cpSync(join(source, "raw"), join(this.dir, "raw"), { recursive: true });
    cpSync(join(source, "result.md"), join(this.dir, "result.md"));
    cpSync(verifier, join(this.dir, "verify.ts"));
    mkdirSync(join(this.dir, "bin"));
    const shim = `#!${process.execPath}\nimport { readFileSync, appendFileSync } from "node:fs";\nconst args = process.argv.slice(2);\nappendFileSync(process.env.CALLS, "call\\n");\nif (args[0] !== "api" || args.includes("--method") || args.includes("-X") || args.includes("--input") || args.includes("-f") || args.includes("-F")) process.exit(64);\nconst entries = JSON.parse(readFileSync(process.env.FIXTURE_API, "utf8"));\nconst key = JSON.stringify(args);\nif (!Object.hasOwn(entries, key)) process.exit(65);\nprocess.stdout.write(JSON.stringify(entries[key]));\n`;
    writeFileSync(join(this.dir, "bin", "gh"), shim);
    chmodSync(join(this.dir, "bin", "gh"), 0o700);
    writeFileSync(join(this.dir, "bin", "touch"), `#!${process.execPath}\nimport { writeFileSync } from "node:fs";\nwriteFileSync(process.argv[2], "");\n`);
    chmodSync(join(this.dir, "bin", "touch"), 0o700);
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

  run(): { exit: number; stdout: string; stderr: string } {
    const api = join(this.dir, "api.json");
    writeFileSync(api, JSON.stringify(this.api));
    const result = Bun.spawnSync({ cmd: [process.execPath, join(this.dir, "verify.ts")], cwd: this.dir, env: { PATH: join(this.dir, "bin"), FIXTURE_API: api, CALLS: join(this.dir, "calls") }, stdout: "pipe", stderr: "pipe" });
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

test("A1 accepts the frozen FAIL archive", () => withFixture(accepted));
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
test("A8 rejects PASS before reading raw evidence or invoking gh", () => withFixture((fixture) => {
  fixture.writeResult("Verdict: PASS\n");
  rmSync(join(fixture.dir, "raw"), { recursive: true });
  const result = fixture.run();
  expect(result.exit).toBe(1);
  expect(result.stdout).toBe("");
  expect(result.stderr).toBe("PASS verification not implemented\n");
  expect(existsSync(join(fixture.dir, "calls"))).toBe(false);
}));
