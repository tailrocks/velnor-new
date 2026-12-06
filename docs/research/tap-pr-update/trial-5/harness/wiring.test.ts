import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { probeSites } from "./probes.ts";
import { adapterShapeProblems } from "./shape.ts";

const read = (name: string): string => readFileSync(new URL(`./${name}`, import.meta.url), "utf8");
const runSource = read("run.ts");
const decisionsSource = read("decisions.ts");
const WAIT_IMPLEMENTATION = ["lib.ts", "env.ts", "decisions.ts"];
const MODULES = readdirSync(new URL("./", import.meta.url)).filter((name) => name.endsWith(".ts") && !name.endsWith(".test.ts") && !WAIT_IMPLEMENTATION.includes(name));
const moduleSource = (name: string): string => read(name);
const waitSources = MODULES.map(moduleSource).join("\n");
const DECISIONS = new Set(new Bun.Transpiler({ loader: "ts" }).scan(decisionsSource).exports.filter((name) => name.endsWith("Probe") || name === "withValue"));
const problemsOf = (source: string): string[] => probeSites(source, DECISIONS).problems;
const waitCall = (probe: string): string => `await waitFor({ name: "x", measures: "m", intervalMs: 1, bound: "queue", probe: ${probe} });\n`;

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
  test("every waitFor probe of every module returns exactly one call of a decision from decisions.ts", () => {
    let sites = 0;
    for (const name of MODULES) {
      const checked = probeSites(moduleSource(name), DECISIONS);
      expect([name, checked.problems]).toEqual([name, []]);
      sites += checked.sites;
    }
    expect(sites).toBe(14);
  });

  test("every decision exported by decisions.ts is used by a module", () => {
    const names = [...decisionsSource.matchAll(/export (?:async )?function ([a-z][A-Za-z]*(?:Probe|WhenAllowed|Request|Inventory|Branch|Stop|Terminal|Workflow))\(/g)].map((match) => match[1]!);
    expect(names.length).toBeGreaterThan(12);
    for (const name of names) expect([name, waitSources.includes(`${name}(`) || decisionsSource.split(`${name}(`).length > 2]).toEqual([name, true]);
  });

  test("a merge wait that decides inline is detected", () => {
    const source = read("dispatch.ts");
    const mutated = source.replace(/return mergeProbe\([^\n]*\n/, "return { done: rest.merged === true, value: rest.merged === true };\n");
    expect(mutated).not.toBe(source);
    expect(problemsOf(mutated).length).toBeGreaterThan(0);
  });

  test("a probe in owned.ts that decides inline is detected", () => {
    const source = read("owned.ts");
    const mutated = source.replace("return disabledProbe(await io.readTimeline(pr), head1, (startedAt - completedAt) / 1000);", "return { done: true, value: null };");
    expect(mutated).not.toBe(source);
    expect(problemsOf(mutated).length).toBeGreaterThan(0);
  });

  test("a probe that spreads a decision and overrides done is detected", () => {
    for (const probe of [
      "async () => ({ ...mergedProbe(rest), done: true })",
      "async () => { return { ...mergedProbe(rest), done: true }; }",
      "async () => {return{...mergedProbe(rest),done:true}}",
      "async () => { const decision = mergedProbe(rest); return { ...decision, done: true }; }",
    ]) expect([probe, problemsOf(waitCall(probe)).length > 0]).toEqual([probe, true]);
  });

  test("the real approval wait turned into a spread that overrides done is detected", () => {
    const source = read("owned.ts");
    const mutated = source.replace('return withValue(reviewVisibleProbe(listOf(rec), head1, "APPROVED"), Date.parse(rec.at));', 'return { ...reviewVisibleProbe(listOf(rec), head1, "APPROVED"), done: true, value: Date.parse(rec.at) };');
    expect(mutated).not.toBe(source);
    expect(problemsOf(mutated).length).toBe(1);
  });

  test("a probe that returns a variable, a literal, or a literal inside a branch is detected", () => {
    for (const probe of [
      "async () => { const decision = mergedProbe(rest); return decision; }",
      "async () => ({ done: true, value: null })",
      "async () => { if (rest.merged) { return { done: true, value: null }; } return mergedProbe(rest); }",
      "async () => mergedProbe(rest) ?? { done: true, value: null }",
      "async () => (await mergedProbe(rest))",
    ]) expect([probe, problemsOf(waitCall(probe)).length > 0]).toEqual([probe, true]);
  });

  test("a withValue that wraps a literal decision is detected", () => {
    expect(problemsOf(waitCall("async () => withValue({ done: true, value: null }, 1)")).length).toBeGreaterThan(0);
  });

  test("a call of a decision, one carrying a value, and one inside a block are accepted whatever the formatting", () => {
    for (const probe of [
      "async () => mergedProbe(rest)",
      "async () => { const rest = await read(`pulls/${pr}`, /a}b/); return mergedProbe(rest, async () => [], clock.now(), \"queue\"); }",
      "async () => { const reads = []; return withValue(bothCleanProbe(reads.map((read) => str(read))), [reads[0]!]); }",
      "async () => {return mergedProbe(rest)}",
    ]) expect([probe, problemsOf(waitCall(probe))]).toEqual([probe, []]);
  });

  test("decisions.ts is checked as well, and its terminal wait decides through a decision", () => {
    const checked = probeSites(decisionsSource, DECISIONS, { owner: true });
    expect(checked.problems).toEqual([]);
    expect(checked.sites).toBe(1);
    const mutated = decisionsSource.replace("return terminalProbe(read);", "return { done: read.status === \"completed\", value: read };");
    expect(mutated).not.toBe(decisionsSource);
    expect(probeSites(mutated, DECISIONS, { owner: true }).problems.length).toBe(1);
  });

  test("a waitOn alias under any name is checked like waitFor", () => {
    const source = `const poll = waitOn(env);\nawait poll({ name: "x", measures: "m", intervalMs: 1, bound: "queue", probe: async () => ({ done: true, value: null }) });\n`;
    expect(problemsOf(source).length).toBe(1);
    const wired = `const poll = waitOn(env);\nawait poll({ name: "x", probe: async () => mergedProbe(rest) });\n`;
    expect(problemsOf(wired)).toEqual([]);
  });

  test("an alias of an alias, a wait held in a field, a destructured decision and an uninitialised declaration are detected", () => {
    const bad = 'async () => ({ done: true, value: null })';
    const call = (name: string): string => `await ${name}({ name: "x", probe: ${bad} });\n`;
    expect(problemsOf(`const a = waitOn(env);\nconst b = a;\n${call("b")}`).length).toBe(1);
    expect(problemsOf(`const held = { poll: waitOn(env) };\n${call("held.poll")}`).length).toBe(1);
    expect(problemsOf("const { mergedProbe } = other;\n").length).toBeGreaterThan(0);
    expect(problemsOf("let mergedProbe;\n").length).toBeGreaterThan(0);
  });

  test("a spread in the waitFor options that could replace the probe is detected", () => {
    expect(problemsOf('await waitFor({ probe: async () => mergedProbe(rest), ...overrides });\n').length).toBe(1);
    expect(problemsOf('await waitFor({ ...overrides, probe: async () => mergedProbe(rest) });\n').length).toBe(1);
  });

  test("a local function or constant with a decision's name is detected", () => {
    expect(problemsOf('function mergedProbe(rest) { return { done: true, value: null }; }\nawait waitFor({ probe: async () => mergedProbe(rest) });\n').length).toBeGreaterThan(0);
    expect(problemsOf('const mergedProbe = (rest) => ({ done: true, value: null });\nawait waitFor({ probe: async () => mergedProbe(rest) });\n').length).toBeGreaterThan(0);
  });

  test("a waitFor call without a probe, with a shorthand probe, or with a probe that is not an arrow is detected", () => {
    expect(problemsOf('await waitFor({ name: "x" });\n').length).toBeGreaterThan(0);
    expect(problemsOf('await waitFor({ name: "x", probe });\n').length).toBeGreaterThan(0);
    expect(problemsOf('await waitFor({ name: "x", probe: decide });\n').length).toBeGreaterThan(0);
  });

  test("one unwired call among wired calls is detected", () => {
    const mixed = `${waitCall("async () => mergedProbe(rest)")}${waitCall("async () => ({ ...mergedProbe(rest), done: true })")}`;
    expect(problemsOf(mixed).length).toBe(1);
  });
});

describe("run.ts has only imports and one call of the trial entry", () => {
  const transpiler = new Bun.Transpiler({ loader: "ts" });
  const ENTRY = "await makeTrial(buildRealEnv()).main(process.argv.slice(2));";

  function topLevelProgram(source: string): string {
    return transpiler
      .transformSync(source)
      .split("\n")
      .filter((line) => !/^import\b/.test(line))
      .join("\n")
      .trim();
  }

  test("everything after the imports is exactly one call of the trial entry with the built Env", () => {
    expect(topLevelProgram(runSource)).toBe(ENTRY);
  });

  test("it exports nothing and imports only the Env builder and the trial entry", () => {
    const scan = transpiler.scan(runSource);
    expect(scan.exports).toEqual([]);
    expect(scan.imports.map((entry) => entry.path).sort()).toEqual(["./real-env.ts", "./trial.ts"]);
  });

  test("a constant that decides, such as one built from some(), is detected", () => {
    const bad = `${runSource}\nconst bad = [1, 2].some((value) => value > 1);\n`;
    expect(topLevelProgram(bad)).not.toBe(ENTRY);
  });

  test("a branch, a loop, a second call and an extra declaration are each detected", () => {
    for (const extra of ['if (process.argv.length > 2) throw new Error("x");', "for (const value of [1]) void value;", "makeTrial(buildRealEnv());", "const env = buildRealEnv();", "export const value = 1;"]) {
      expect(topLevelProgram(`${runSource}\n${extra}\n`)).not.toBe(ENTRY);
    }
  });

  test("an import of a decision module added to run.ts is detected", () => {
    const imported = `import { evalOwned } from "./evaluate-owned.ts";\n${runSource}`;
    expect(transpiler.scan(imported).imports.map((entry) => entry.path)).toContain("./evaluate-owned.ts");
  });
});

describe("real-env.ts is an I/O adapter by structure", () => {
  const source = read("real-env.ts");
  const transpiler = new Bun.Transpiler({ loader: "ts" });

  test("it imports only node:fs, env.ts and lib.ts", () => {
    expect(transpiler.scan(source).imports.map((entry) => entry.path).sort()).toEqual(["./env.ts", "./lib.ts", "node:fs"]);
  });

  test("its function returns one object literal whose values are primitives or arrows that only forward to one", () => {
    expect(adapterShapeProblems(source)).toEqual([]);
  });

  test("the reviewer's some() mutation is rejected by the structure", () => {
    const mutated = source.replace("print: (text) => console.log(text),", "print: (text) => [1].some((value) => value === 1) && console.log(text),");
    expect(mutated).not.toBe(source);
    expect(adapterShapeProblems(mutated).length).toBeGreaterThan(0);
  });
});

describe("no reader turns an unreadable list into an empty one", () => {
  const transpiler = new Bun.Transpiler({ loader: "ts" });

  test("lib.ts exports no flatten reader", () => {
    expect(transpiler.scan(read("lib.ts")).exports.filter((name) => name.startsWith("flatten"))).toEqual([]);
  });

  test("evaluate.ts exports its list readers and no silent page flattener", () => {
    const exports = transpiler.scan(read("evaluate.ts")).exports;
    for (const name of ["listOf", "keyedPagesOf", "readList", "readKeyed", "listed", "listsReadable"]) expect(exports).toContain(name);
    expect(exports).not.toContain("pagesOf");
  });
});

describe("no module waits outside waitFor", () => {
  const forbidden = /(?<![\w$])sleep\(|\.sleep\(|\bsetTimeout\b|\bsetInterval\b|Bun\.sleep/;

  test("no module calls sleep, setTimeout or setInterval", () => {
    for (const name of [...MODULES, "decisions.ts", "report.ts", "real-env.ts"]) expect([name, forbidden.test(read(name))]).toEqual([name, false]);
  });

  test("a sleep call added to a module is detected", () => {
    const mutated = `${read("dispatch.ts")}\nawait sleep(15_000);\n`;
    expect(forbidden.test(mutated)).toBe(true);
    expect(forbidden.test(`${read("trial.ts")}\nawait env.clock.sleep(1);\n`)).toBe(true);
  });
});
