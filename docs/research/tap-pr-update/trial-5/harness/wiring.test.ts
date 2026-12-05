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

describe("real-env.ts has the exact shape of an I/O adapter", () => {
  const source = read("real-env.ts");
  const transpiler = new Bun.Transpiler({ loader: "ts" });

  const EXPECTED_FUNCTION = [
    "export function buildRealEnv() {",
    "  requireEnv();",
    "  const ledger = loadLedger();",
    "  const save = () => saveLedger(ledger);",
    "  return {",
    "    api,",
    "    list,",
    "    graphql,",
    "    run,",
    "    git: async (gitStep) => run(gitStep.tag, gitStep.argv, { env: { ...gitAuthEnv(await ghToken()), ...gitStep.env } }),",
    "    useLog,",
    "    readLog,",
    "    appendRecord,",
    "    ledger,",
    "    loadLedger,",
    "    save,",
    "    step: (name, fn) => step(ledger, name, fn),",
    "    record: (kind, value) => record(ledger, kind, value),",
    "    setId: idRecorder(ledger, save),",
    "    clock: { now: () => Date.now(), sleep },",
    "    fs: { existsSync, mkdirSync: (path, options) => void mkdirSync(path, options), rmSync, writeFileSync, readFileSync },",
    "    paths: { state: STATE, raw: RAW },",
    "    writeJson,",
    "    writeAtomic,",
    "    startHeartbeat,",
    "    print: (text) => console.log(text)",
    "  };",
    "}",
  ].join("\n");

  function functionOf(text: string): string {
    return transpiler
      .transformSync(text)
      .split("\n")
      .filter((line) => !/^import\b/.test(line))
      .join("\n")
      .trim();
  }

  test("it imports only node:fs, env.ts and lib.ts", () => {
    expect(transpiler.scan(source).imports.map((entry) => entry.path).sort()).toEqual(["./env.ts", "./lib.ts", "node:fs"]);
  });

  test("everything after the imports is exactly buildRealEnv, which returns one object literal of primitive bindings", () => {
    expect(functionOf(source)).toBe(EXPECTED_FUNCTION);
  });

  test("it has no branching, looping, comparison, boolean operator or array-predicate call", () => {
    const program = functionOf(source);
    expect(program).not.toMatch(/\b(?:if|for|while|switch|catch|do|try)\b/);
    expect(program).not.toMatch(/&&|\|\||\?\?|\?[^.]|===|!==|==|!=|<=|>=|(?<![=-])[<>](?!=)/);
    expect(program).not.toMatch(/\.(?:some|every|filter|find|findIndex|map|flatMap|reduce|includes|indexOf|forEach|sort|slice|join|split|replace|test|match)\(/);
  });

  test("the reviewer's some() mutation is detected by the exact shape and by the operator checks", () => {
    const mutated = source.replace("print: (text) => console.log(text),", "print: (text) => [1].some((value) => value === 1) && console.log(text),");
    expect(mutated).not.toBe(source);
    const program = functionOf(mutated);
    expect(program).not.toBe(EXPECTED_FUNCTION);
    expect(program).toMatch(/\.some\(/);
    expect(program).toMatch(/===/);
  });

  test("a constant, a comparison and a ternary added to the object are each detected", () => {
    for (const change of ["print: (text) => console.log(text),|print: (text) => (text === \"\" ? 1 : console.log(text)),", "ledger,|ledger, extra: [1].filter(Boolean),", "save,|save, flag: 1 < 2,"]) {
      const [from, to] = change.split("|") as [string, string];
      const mutated = source.replace(from, to);
      expect(mutated).not.toBe(source);
      expect(functionOf(mutated)).not.toBe(EXPECTED_FUNCTION);
    }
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
