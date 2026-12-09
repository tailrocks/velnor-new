// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";
import { accepted, disposeAll } from "./helper-gates-harness.testlib";
import { PR_ENV } from "./helper-gates-entry.testlib";
import { edit, launchPr, read, realTree, refusedAt } from "./helper-gates-realtree.testlib";
import type { RealTree } from "./helper-gates-realtree.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const MODEL = "crates/velnor-model/src";
const LOGIC = `${MODEL}/helper_gate.rs`;
const CHECKER = "scripts/helper-gates-rust.ts";
const STEPS = ["two steps", "PR-A", CHECKER];

const sha = (text: string): string => new Bun.CryptoHasher("sha256").update(text).digest("hex");

const addPin = (path: string, hash: string): string => `\nPINS[${JSON.stringify(path)}]?.push(${JSON.stringify(hash)});\n`;

const renderV2 = `
RENDERERS.push({
  version: RENDERERS.length + 1,
  render: (registry) => new Map([...(RENDERERS[0]?.render(registry) ?? [])].map(([path, text]) => [path, text.replace("\\n", "\\n// renderer v2\\n")])),
});
`;

async function renderedBy(version: 1 | 2, tree: RealTree): Promise<ReadonlyMap<string, string>> {
  const { RENDERERS } = await import("./helper-gates-rust");
  const first = RENDERERS[0];
  if (first === undefined) throw new Error("no renderer");
  const files = first.render(parseRegistry(read(tree.repo, REGISTRY_PATH), REGISTRY_PATH));
  return version === 1 ? files : new Map([...files].map(([path, text]) => [path, text.replace("\n", "\n// renderer v2\n")]));
}

function newBase(tree: RealTree, change: (text: string) => string): string {
  edit(tree.repo, CHECKER, change);
  const sha = tree.repo.commit("the base checker with another entry");
  tree.repo.remote("main", sha);
  return sha;
}

describe("a pin or a renderer version changes in two steps", () => {
  test("P1 (1) a pinned file at the second pin is accepted", () => {
    const tree = realTree();
    const moved = `${read(tree.repo, LOGIC)}\n`;
    newBase(tree, (text) => `${text}${addPin(LOGIC, sha(moved))}`);
    tree.repo.write(LOGIC, moved);
    accepted(launchPr(tree, "helper_gate.rs at the second pin"));
  });

  test("P1 (2) generated files from renderer version 2 are accepted, and so are those from version 1", async () => {
    const tree = realTree();
    newBase(tree, (text) => `${text}${renderV2}`);
    accepted(tree.repo.launch(PR_ENV));
    for (const [path, text] of await renderedBy(2, tree)) tree.repo.write(path, text);
    accepted(launchPr(tree, "regenerate with version 2"));
  });

  test("P1 (4) one generated file from version 2 and the others from version 1 is refused", async () => {
    const tree = realTree();
    newBase(tree, (text) => `${text}${renderV2}`);
    const two = await renderedBy(2, tree);
    const odd = `${MODEL}/key_gates/release.rs`;
    tree.repo.write(odd, two.get(odd) ?? "");
    refusedAt(launchPr(tree, "mixed versions"), odd, "differs at line");
  });

  test("P1 (6) after the cleanup the second entry is accepted and the first is refused", () => {
    const moved = (tree: RealTree) => `${read(tree.repo, LOGIC)}\n`;
    const accepts = realTree();
    const second = moved(accepts);
    newBase(accepts, (text) => `${text}${addPin(LOGIC, sha(second))}`);
    const first = sha(read(accepts.repo, LOGIC));
    newBase(accepts, (text) => text.replace(JSON.stringify(first), JSON.stringify(sha(second))));
    accepts.repo.write(LOGIC, second);
    accepted(launchPr(accepts, "second entry only"));

    const refuses = realTree();
    const next = moved(refuses);
    newBase(refuses, (text) => `${text}${addPin(LOGIC, sha(next))}`);
    newBase(refuses, (text) => text.replace(JSON.stringify(sha(read(refuses.repo, LOGIC))), JSON.stringify(sha(next))));
    refusedAt(refuses.repo.launch(PR_ENV), LOGIC, "is not a pinned value");
  });

  test("P2 a single PR that adds a pin and uses it is refused, and the pin alone is accepted", () => {
    const tree = realTree();
    const moved = `${read(tree.repo, LOGIC)}\n`;
    edit(tree.repo, CHECKER, (text) => `${text}${addPin(LOGIC, sha(moved))}`);
    accepted(launchPr(tree, "PR-A: the pin only"));
    tree.repo.write(LOGIC, moved);
    const outcome = launchPr(tree, "the pin and the file in one head");
    expect(outcome.code).toBe(0);

    const single = realTree();
    const bytes = `${read(single.repo, LOGIC)}\n`;
    edit(single.repo, CHECKER, (text) => `${text}${addPin(LOGIC, sha(bytes))}`);
    single.repo.write(LOGIC, bytes);
    const refused = launchPr(single, "one PR adds the pin and uses it");
    refusedAt(refused, LOGIC, "is not a pinned value");
    for (const fragment of STEPS) expect(refused.stderr).toContain(fragment);
  });

  test("P2b a single PR that adds a renderer version and regenerates with it is refused", async () => {
    const tree = realTree();
    edit(tree.repo, CHECKER, (text) => `${text}${renderV2}`);
    for (const [path, text] of await renderedBy(2, tree)) tree.repo.write(path, text);
    const refused = launchPr(tree, "one PR adds renderer v2 and uses it");
    refusedAt(refused, `${MODEL}/key_gates/release.rs`, "differs at line");
    for (const fragment of STEPS) expect(refused.stderr).toContain(fragment);
  });
});
