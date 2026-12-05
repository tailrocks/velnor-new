import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";

const read = (name: string): string => readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const runSource = read("run.ts");
const decisionsSource = read("decisions.ts");
const MODULES = ["owned.ts", "dispatch.ts", "lab.ts", "measurements.ts", "controls.ts", "trial.ts"];
const moduleSource = (name: string): string => read(name);
const waitSources = MODULES.map(moduleSource).join("\n");

function waitSiteProblems(source: string): string[] {
  const lines = source.split("\n");
  const calls = (source.match(/\bwaitFor(?:<[^(]*?>)?\(/g) ?? []).length;
  const bodies: string[] = [];
  lines.forEach((line, index) => {
    if (!/\bprobe:\s/.test(line)) return;
    const indent = line.length - line.trimStart().length;
    if (!line.trimEnd().endsWith("{")) {
      bodies.push(line);
      return;
    }
    const body = [line];
    for (let next = index + 1; next < lines.length; next++) {
      body.push(lines[next]!);
      if (lines[next]!.startsWith(`${" ".repeat(indent)}}`)) break;
    }
    bodies.push(body.join("\n"));
  });
  const problems: string[] = [];
  if (calls !== bodies.length) problems.push(`found ${calls} waitFor calls and ${bodies.length} probes`);
  bodies.forEach((body, number) => {
    if (!/\b[a-z][A-Za-z]*Probe\(/.test(body)) problems.push(`probe ${number + 1} does not return a decision from decisions.ts: ${body.split("\n")[0]!.trim()}`);
  });
  return problems;
}

function earlyReturnProblems(source: string): string[] {
  const problems: string[] = [];
  for (const line of source.split("\n")) {
    if (!line.includes("conclude(") || line.includes("function conclude")) continue;
    const early = /^\s*if \(/.test(line);
    if (early && !/, log, "[^"]+"\);$/.test(line)) problems.push(`an early return does not name the step it stopped at: ${line.trim().slice(0, 90)}`);
    if (!early && !/, log, (null|[A-Za-z.?]+(?: \?\? null)?)\)[;,]$/.test(line)) problems.push(`a conclude call has no completion argument: ${line.trim().slice(0, 90)}`);
  }
  return problems;
}

describe("measurement completion", () => {
  test("every early return through conclude names the step it stopped at", () => {
    expect(earlyReturnProblems(read("measurements.ts"))).toEqual([]);
    expect(earlyReturnProblems(read("controls.ts"))).toEqual([]);
  });

  test("the re-proposal returns for a rejected observation b and c dispatch name their stop", () => {
    const lines = read("measurements.ts").split("\n");
    for (const marker of ["if (b.done === null)", "if (c.done === null)"]) {
      const line = lines.find((entry) => entry.includes(marker));
      expect(line).toBeDefined();
      expect(line).toMatch(/, log, "observation [bc] dispatch was not accepted"\);$/);
    }
  });

  test("an early return that omits its stop is detected", () => {
    const source = read("measurements.ts");
    const mutated = source.replace('{ a: d(a.done), b: b.post as Json }, log, "observation b dispatch was not accepted");', "{ a: d(a.done), b: b.post as Json }, log, null);");
    expect(mutated).not.toBe(source);
    expect(earlyReturnProblems(mutated).length).toBeGreaterThan(0);
  });
});

describe("waitFor call sites", () => {
  test("every waitFor probe returns a decision from decisions.ts", () => {
    expect(waitSiteProblems(waitSources)).toEqual([]);
  });

  test("every decision exported by decisions.ts is used by a module", () => {
    const names = [...decisionsSource.matchAll(/export (?:async )?function ([a-z][A-Za-z]*(?:Probe|WhenAllowed|Request|Inventory|Branch|Stop|Terminal|Workflow))\(/g)].map((match) => match[1]!);
    expect(names.length).toBeGreaterThan(12);
    for (const name of names) expect(waitSources).toContain(`${name}(`);
  });

  test("a merge wait that decides inline is detected", () => {
    const source = read("dispatch.ts");
    const mutated = source.replace(/return mergeProbe\([^\n]*\n/, "return { done: rest.merged === true, value: rest.merged === true };\n");
    expect(mutated).not.toBe(source);
    expect(waitSiteProblems(`${mutated}\n${waitSources.replace(source, "")}`).length).toBeGreaterThan(0);
  });

  test("a probe in owned.ts that decides inline is detected", () => {
    const source = read("owned.ts");
    const mutated = source.replace("probe: async () => disabledProbe(await io.readTimeline(pr), head1),", "probe: async () => ({ done: true, value: null }),");
    expect(mutated).not.toBe(source);
    expect(waitSiteProblems(waitSources.replace(source, mutated)).length).toBeGreaterThan(0);
  });

  test("a waitFor call without a probe is detected", () => {
    expect(waitSiteProblems(`${waitSources}\nawait waitFor({ name: "x" });\n`).length).toBeGreaterThan(0);
  });
});

describe("run.ts only builds real I/O and calls the modules", () => {
  const transpiler = new Bun.Transpiler({ loader: "ts" });
  const scan = transpiler.scan(runSource);
  const decisionModules = ["./decisions.ts", "./evaluate.ts", "./evaluate-controls.ts", "./evaluate-owned.ts", "./report.ts", "./owned.ts", "./dispatch.ts", "./lab.ts", "./measurements.ts", "./controls.ts"];
  const ioPrimitives = ["RAW", "STATE", "api", "appendRecord", "ghToken", "gitAuthEnv", "graphql", "list", "loadLedger", "readLog", "record", "requireEnv", "run", "saveLedger", "sleep", "startHeartbeat", "step", "useLog", "writeAtomic", "writeJson"];

  function importedNames(path: string): string[] {
    const match = new RegExp(`import (?:type )?\\{([^}]*)\\} from "${path.replace(/[./]/g, "\\$&")}"`).exec(runSource);
    return match === null ? [] : match[1]!.split(",").map((name) => name.trim()).filter((name) => name !== "");
  }

  test("it exports nothing and imports no decision module", () => {
    expect(scan.exports).toEqual([]);
    const paths = scan.imports.map((entry) => entry.path);
    for (const path of decisionModules) expect(paths).not.toContain(path);
    expect([...paths].sort()).toEqual(["./env.ts", "./lib.ts", "./trial.ts", "node:fs"]);
  });

  test("it takes only I/O primitives from lib.ts and only the trial entry from trial.ts", () => {
    expect(importedNames("./lib.ts").sort()).toEqual([...ioPrimitives].sort());
    expect(importedNames("./trial.ts")).toEqual(["makeTrial"]);
    expect(importedNames("./env.ts")).toEqual(["idRecorder"]);
  });

  test("the transpiled program has no branching, looping or boolean operators", () => {
    const program = transpiler.transformSync(runSource);
    expect(program).not.toMatch(/\b(?:if|for|while|switch|catch|do|try)\b/);
    expect(program).not.toMatch(/&&|\|\||\?\?|\?[^.]/);
  });

  test("a decision added to run.ts is detected", () => {
    const mutated = `${runSource}\nif (ledger.created.branches.length > 0) throw new Error("x");\n`;
    expect(transpiler.transformSync(mutated)).toMatch(/\bif\b/);
    const imported = `import { evalOwned } from "./evaluate-owned.ts";\n${runSource}`;
    expect(transpiler.scan(imported).imports.map((entry) => entry.path)).toContain("./evaluate-owned.ts");
  });
});
