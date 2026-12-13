import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { adapterShapeProblems } from "./shape.ts";

const source = readFileSync(new URL("./real-env.ts", import.meta.url), "utf8");

function mutate(from: string | RegExp, to: string): string {
  const mutated = source.replace(from, to);
  expect(mutated).not.toBe(source);
  return mutated;
}

describe("the structural shape of an I/O adapter", () => {
  test("real-env.ts returns one object literal whose values are primitives or arrows that only forward to one", () => {
    expect(adapterShapeProblems(source)).toEqual([]);
  });

  test("renaming parameters, locals and the function itself still passes", () => {
    const renamed = source
      .replace(/\bgitStep\b/g, "spawnRequest")
      .replace(/\bname\b/g, "ledgerStepName")
      .replace(/\bfn\b/g, "work")
      .replace(/\bkind\b/g, "bucket")
      .replace(/\bvalue\b/g, "item")
      .replace(/\bpath\b/g, "target")
      .replace(/\boptions\b/g, "flags")
      .replace(/\btext\b/g, "message")
      .replace(/\bledger\b/g, "lab")
      .replace(/\bsave\b/g, "persist")
      .replace(/\bprimitives\b/g, "io")
      .replace(/\bfs\b/g, "disk")
      .replace(/\bbuildRealEnv\b/g, "assembleEnv");
    expect(renamed).not.toBe(source);
    expect(adapterShapeProblems(renamed)).toEqual([]);
  });

  test("the reviewer's [1].some(...) mutation fails", () => {
    expect(adapterShapeProblems(mutate("print: (text) => console.log(text),", "print: (text) => [1].some((value) => value === 1) && console.log(text),")).length).toBeGreaterThan(0);
  });

  test("a some() call on a parameter or a local fails, however it is spelled", () => {
    expect(adapterShapeProblems(mutate("print: (text) => console.log(text),", "print: (text) => text.some(Boolean),")).join()).toContain("some");
    expect(adapterShapeProblems(mutate("save,\n", "save, extra: ledger.created.some(Boolean),\n")).length).toBeGreaterThan(0);
    expect(adapterShapeProblems(mutate("print: (text) => console.log(text),", "print: (text) => primitives.api.filter(text),")).join()).toContain("filter");
  });

  test("a comparison, a logical operator, a conditional, a loop and a second statement each fail", () => {
    const cases: Array<[string | RegExp, string]> = [
      ["print: (text) => console.log(text),", "print: (text) => text === \"\" && console.log(text),"],
      ["print: (text) => console.log(text),", "print: (text) => text || console.log(text),"],
      ["print: (text) => console.log(text),", "print: (text) => (text ? console.log(text) : undefined),"],
      ["print: (text) => console.log(text),", "print: (text) => text < 1,"],
      ["  const save =", "  for (const item of [1]) primitives.run(item);\n  const save ="],
      ["  const save =", "  if (ledger) primitives.requireEnv();\n  const save ="],
    ];
    for (const [from, to] of cases) expect(adapterShapeProblems(mutate(from, to)).length).toBeGreaterThan(0);
  });

  test("an arrow that does more than forward to one call fails", () => {
    expect(adapterShapeProblems(mutate("step: (name, fn) => primitives.step(ledger, name, fn),", "step: (name, fn) => { primitives.step(ledger, name, fn); },")).length).toBeGreaterThan(0);
    expect(adapterShapeProblems(mutate("record: (kind, value) => primitives.record(ledger, kind, value),", "record: (kind, value) => value,")).length).toBeGreaterThan(0);
  });

  test("a call of something that is not a primitive fails", () => {
    expect(adapterShapeProblems(mutate("print: (text) => console.log(text),", "print: (text) => ledger.created.push(text),")).length).toBeGreaterThan(0);
    expect(adapterShapeProblems(mutate("print: (text) => console.log(text),", "print: (text) => decide(text),")).length).toBeGreaterThan(0);
  });

  test("a string or number literal in the object fails", () => {
    expect(adapterShapeProblems(mutate("save,\n", "save, label: \"x\",\n")).length).toBeGreaterThan(0);
    expect(adapterShapeProblems(mutate("save,\n", "save, count: 1,\n")).length).toBeGreaterThan(0);
  });

  test("a second top-level statement fails", () => {
    expect(adapterShapeProblems(`${source}\nconst bad = [1, 2].some((value) => value > 1);\n`).length).toBeGreaterThan(0);
  });
});
