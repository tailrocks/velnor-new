// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect } from "bun:test";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { REGISTRY_PATH } from "./helper-gates-rules";
import { Repo } from "./helper-gates-repo.testlib";
import type { Outcome } from "./helper-gates-repo.testlib";
import { track } from "./helper-gates-harness.testlib";
import { PR_ENV } from "./helper-gates-entry.testlib";

const ROOT = join(import.meta.dir, "..");
const MODEL = "crates/velnor-model";

export const GATE_SOURCES = [
  `${MODEL}/Cargo.toml`,
  `${MODEL}/src/lib.rs`,
  `${MODEL}/src/helper_gate.rs`,
  `${MODEL}/src/helper_gate/helper_gates.rs`,
  `${MODEL}/src/key_gates/mod.rs`,
  `${MODEL}/src/key_gates/rust_ci.rs`,
  `${MODEL}/src/key_gates/release.rs`,
] as const;

export const TWO_STEPS = "two steps";

const real = (path: string): string => readFileSync(join(ROOT, path), "utf8");

export type RealTree = { readonly repo: Repo; readonly base: string };

export function realTree(): RealTree {
  const repo = track(new Repo());
  repo.release(126, null);
  repo.release(127, null);
  repo.write("crates/velnor-ci/Cargo.toml", `[package]\nname = "velnor-ci"\nversion = "0.1.127"\n\n[dependencies]\nvelnor-model = { version = "=0.0.0", path = "../velnor-model" }\n`);
  for (const crate of readdirSync(join(ROOT, "crates"))) {
    const manifest = `crates/${crate}/Cargo.toml`;
    if (crate !== "velnor-ci" && existsSync(join(ROOT, manifest))) repo.writeRaw(manifest, real(manifest));
  }
  for (const path of [REGISTRY_PATH, "Cargo.toml", "Cargo.lock", ".gitattributes", "mise.toml", ...GATE_SOURCES]) {
    if (existsSync(join(ROOT, path))) repo.writeRaw(path, real(path));
  }
  repo.installProduction();
  const base = repo.commit("the real gate tree");
  repo.withOrigin(base);
  return { repo, base };
}

export function present(repo: Repo, path: string): boolean {
  return existsSync(join(repo.dir, path));
}

export function read(repo: Repo, path: string): string {
  return readFileSync(join(repo.dir, path), "utf8");
}

export function edit(repo: Repo, path: string, change: (text: string) => string): void {
  const before = read(repo, path);
  const after = change(before);
  if (after === before) throw new Error(`the edit of ${path} changed nothing`);
  repo.writeRaw(path, after);
}

export function launchPr(tree: RealTree, message: string): Outcome {
  tree.repo.commit(message);
  return tree.repo.launch(PR_ENV);
}

export function tapFile(repo: Repo): string {
  const found = GATE_SOURCES.find((path) => present(repo, path) && /TAP_HELPER[^0-9\n]*125\b/.test(read(repo, path)));
  if (found === undefined) throw new Error("no gate source defines TAP_HELPER at 125");
  return found;
}

export function refusedAt(outcome: Outcome, path: string, ...fragments: string[]): void {
  expect(outcome.code).toBe(1);
  expect(outcome.stderr).toContain(`${path}:`);
  const lines = outcome.stderr
    .split("\n")
    .filter((line) => line.startsWith(`${path}:`))
    .join("\n");
  for (const fragment of fragments) expect(lines).toContain(fragment);
}
