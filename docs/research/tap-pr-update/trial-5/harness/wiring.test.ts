import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";

const runSource = readFileSync(new URL("./run.ts", import.meta.url), "utf8");
const decisionsSource = readFileSync(new URL("./decisions.ts", import.meta.url), "utf8");

function approvePathProblems(source: string): string[] {
  const lines = source.split("\n");
  const problems: string[] = [];
  const approveLines = lines.filter((line) => line.includes('"owned.approve"'));
  if (approveLines.length !== 1) problems.push(`expected one line that runs owned.approve, found ${approveLines.length}`);
  for (const line of approveLines) if (!line.includes("approveWhenAllowed(")) problems.push("owned.approve runs outside approveWhenAllowed");
  const requestLines = lines.filter((line) => line.includes("approvalRequest("));
  if (requestLines.length !== 1) problems.push(`expected one line that builds the approval request, found ${requestLines.length}`);
  for (const line of requestLines) if (!line.includes("approveWhenAllowed(")) problems.push("the approval request is built outside approveWhenAllowed");
  if (/gh["'],\s*["']pr["'],\s*["']review/.test(source)) problems.push("gh pr review is used");
  return problems;
}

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

describe("approval wiring in run.ts", () => {
  test("run.ts reaches the approval only through approveWhenAllowed", () => {
    expect(approvePathProblems(runSource)).toEqual([]);
  });

  test("an approval that bypasses the gate is detected", () => {
    const mutated = runSource.replace('await approveWhenAllowed(readLog(log), () => run("owned.approve", approvalRequest(pr, head1), { log }))', '{ approved: true as const, record: await run("owned.approve", approvalRequest(pr, head1), { log }) }');
    expect(mutated).not.toBe(runSource);
    expect(approvePathProblems(mutated)).toContain("owned.approve runs outside approveWhenAllowed");
  });

  test("an approval through gh pr review is detected", () => {
    const mutated = runSource.replace('approvalRequest(pr, head1)', '["gh", "pr", "review", String(pr), "--approve"]');
    expect(mutated).not.toBe(runSource);
    expect(approvePathProblems(mutated).length).toBeGreaterThan(0);
  });

  test("a second approval path is detected", () => {
    const mutated = `${runSource}\nawait run("owned.approve", approvalRequest(1, "x"), {});\n`;
    expect(approvePathProblems(mutated).length).toBeGreaterThan(0);
  });
});

function earlyReturnProblems(source: string): string[] {
  const problems: string[] = [];
  for (const line of source.split("\n")) {
    if (!line.includes("conclude(") || line.includes("function conclude")) continue;
    const early = /^\s*if \(/.test(line);
    if (early && !/, log, "[^"]+"\);$/.test(line)) problems.push(`an early return does not name the step it stopped at: ${line.trim().slice(0, 90)}`);
    if (!early && !/, log, (null|[A-Za-z.?]+(?: \?\? null)?)\);$/.test(line)) problems.push(`a conclude call has no completion argument: ${line.trim().slice(0, 90)}`);
  }
  return problems;
}

describe("measurement completion in run.ts", () => {
  test("every early return through conclude names the step it stopped at", () => {
    expect(earlyReturnProblems(runSource)).toEqual([]);
  });

  test("the re-proposal returns for a rejected observation b and c dispatch name their stop", () => {
    const lines = runSource.split("\n");
    for (const marker of ["if (b.done === null)", "if (c.done === null)"]) {
      const line = lines.find((entry) => entry.includes(marker));
      expect(line).toBeDefined();
      expect(line).toMatch(/, log, "observation [bc] dispatch was not accepted"\);$/);
    }
  });

  test("an early return that omits its stop is detected", () => {
    const mutated = runSource.replace('{ a: d(a.done), b: b.post as Json }, log, "observation b dispatch was not accepted");', "{ a: d(a.done), b: b.post as Json }, log, null);");
    expect(mutated).not.toBe(runSource);
    expect(earlyReturnProblems(mutated).length).toBeGreaterThan(0);
  });
});

describe("waitFor call sites in run.ts", () => {
  test("every waitFor probe returns a decision from decisions.ts", () => {
    expect(waitSiteProblems(runSource)).toEqual([]);
  });

  test("every decision exported by decisions.ts is used by run.ts", () => {
    const names = [...decisionsSource.matchAll(/export (?:async )?function ([a-z][A-Za-z]*(?:Probe|WhenAllowed|Request))\(/g)].map((match) => match[1]!);
    expect(names.length).toBeGreaterThan(8);
    for (const name of names) expect(runSource).toContain(`${name}(`);
  });

  test("a merge wait that decides inline is detected", () => {
    const mutated = runSource.replace(/return mergeProbe\([^\n]*\n/, "return { done: rest.merged === true, value: rest.merged === true };\n");
    expect(mutated).not.toBe(runSource);
    expect(waitSiteProblems(mutated).length).toBeGreaterThan(0);
  });

  test("a single-line probe that decides inline is detected", () => {
    const mutated = runSource.replace("probe: async () => disabledProbe((await readTimeline(pr)).pull, head1),", "probe: async () => ({ done: true, value: null }),");
    expect(mutated).not.toBe(runSource);
    expect(waitSiteProblems(mutated).length).toBeGreaterThan(0);
  });

  test("a waitFor call without a probe is detected", () => {
    expect(waitSiteProblems(`${runSource}\nawait waitFor({ name: "x" });\n`).length).toBeGreaterThan(0);
  });
});
