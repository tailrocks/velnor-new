// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, mkdirSync, rmSync, symlinkSync } from "node:fs";
import { dirname, join } from "node:path";
import { REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";
import { accepted, disposeAll } from "./helper-gates-harness.testlib";
import { PR_ENV } from "./helper-gates-entry.testlib";
import { edit, launchPr, read, realTree, refusedAt, tapFile } from "./helper-gates-realtree.testlib";
import type { RealTree } from "./helper-gates-realtree.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const MODEL = "crates/velnor-model/src";
const PINNED = new Set([`${MODEL}/helper_gate.rs`, `${MODEL}/key_gates/mod.rs`, "crates/velnor-model/Cargo.toml"]);
const PIN = "is not a pinned value";
const DIFF = "differs at line";

const fragmentFor = (path: string): string => (PINNED.has(path) ? PIN : DIFF);

type Case = {
  readonly name: string;
  readonly path: (tree: RealTree) => string;
  readonly fragment: (path: string) => string;
  readonly apply: (tree: RealTree) => void;
};

const tapPath = (tree: RealTree): string => tapFile(tree.repo);
const fixed = (path: string): ((tree: RealTree) => string) => () => path;

function raiseTsv(tree: RealTree): void {
  edit(tree.repo, REGISTRY_PATH, (text) =>
    text.replace(/^TAP_HELPER\t(\d+)\t[0-9a-f-]+$/m, (_line, patch: string) => `TAP_HELPER\t${Number(patch) + 1}\t-`),
  );
}

function symlinkTo(tree: RealTree, link: string, bytes: string): void {
  const name = link.split("/").at(-1) ?? "x";
  tree.repo.write(`evil/${name}`, bytes);
  const at = join(tree.repo.dir, link);
  mkdirSync(dirname(at), { recursive: true });
  rmSync(at, { force: true });
  symlinkSync(`${"../".repeat(link.split("/").length - 1)}evil/${name}`, at);
}

const CASES: readonly Case[] = [
  {
    name: "TAP_HELPER lowered to 100 in the file that defines it",
    path: tapPath,
    fragment: fragmentFor,
    apply: (tree) => edit(tree.repo, tapFile(tree.repo), (text) => text.replace(/(TAP_HELPER[^0-9\n]*)\d+\b/, "$1100")),
  },
  {
    name: "the patch accessor of helper_gate.rs subtracts",
    path: fixed(`${MODEL}/helper_gate.rs`),
    fragment: () => PIN,
    apply: (tree) => edit(tree.repo, `${MODEL}/helper_gate.rs`, (text) => text.replace(/(pub const fn patch\(&self\) -> u64 \{\s*self\.patch)/, "$1 - 25")),
  },
  {
    name: "one trailing byte on helper_gate.rs",
    path: fixed(`${MODEL}/helper_gate.rs`),
    fragment: () => PIN,
    apply: (tree) => edit(tree.repo, `${MODEL}/helper_gate.rs`, (text) => `${text}\n`),
  },
  {
    name: "the row constructor of key_gates/mod.rs subtracts",
    path: fixed(`${MODEL}/key_gates/mod.rs`),
    fragment: () => PIN,
    apply: (tree) =>
      edit(tree.repo, `${MODEL}/key_gates/mod.rs`, (text) => text.replace(/^(\s+)patch,\n(\s+)scope: None,/m, "$1patch: patch - 1,\n$2scope: None,")),
  },
  {
    name: "a release row (attest) lowered in key_gates/release.rs",
    path: fixed(`${MODEL}/key_gates/release.rs`),
    fragment: () => DIFF,
    apply: (tree) => edit(tree.repo, `${MODEL}/key_gates/release.rs`, (text) => text.replace(/"attest", 98/, '"attest", 50')),
  },
  {
    name: "a rust-ci row (budget) lowered in key_gates/rust_ci.rs",
    path: fixed(`${MODEL}/key_gates/rust_ci.rs`),
    fragment: () => DIFF,
    apply: (tree) => edit(tree.repo, `${MODEL}/key_gates/rust_ci.rs`, (text) => text.replace(/"budget", 92/, '"budget", 50')),
  },
  {
    name: "TAP_HELPER aliased to SAVING_HELPER",
    path: tapPath,
    fragment: fragmentFor,
    apply: (tree) =>
      edit(tree.repo, tapFile(tree.repo), (text) => {
        const generated = /pub const TAP_HELPER: HelperGate = [^;]*;/;
        if (generated.test(text)) return text.replace(generated, "pub const TAP_HELPER: HelperGate = SAVING_HELPER;");
        return `${text.replace(/TAP_HELPER = 125 via "[0-9a-f]+";/, "")}\npub const TAP_HELPER: HelperGate = SAVING_HELPER;\n`;
      }),
  },
  {
    name: "a generated file deleted",
    path: fixed(`${MODEL}/key_gates/rust_ci.rs`),
    fragment: () => "missing",
    apply: (tree) => tree.repo.git("rm", "-q", `${MODEL}/key_gates/rust_ci.rs`),
  },
  {
    name: "a generated file with CRLF line ends",
    path: fixed(`${MODEL}/key_gates/release.rs`),
    fragment: () => DIFF,
    apply: (tree) => edit(tree.repo, `${MODEL}/key_gates/release.rs`, (text) => text.replaceAll("\n", "\r\n")),
  },
  {
    name: "two generated rows swapped",
    path: fixed(`${MODEL}/key_gates/rust_ci.rs`),
    fragment: () => DIFF,
    apply: (tree) =>
      edit(tree.repo, `${MODEL}/key_gates/rust_ci.rs`, (text) => {
        const lines = text.split("\n");
        const at = lines.findIndex((line) => line.includes('"budget",'));
        const next = lines[at + 1] ?? "";
        lines[at + 1] = lines[at] ?? "";
        lines[at] = next;
        return lines.join("\n");
      }),
  },
  {
    name: "a generated file replaced by a symlink that holds the right bytes",
    path: fixed(`${MODEL}/key_gates/rust_ci.rs`),
    fragment: () => "mode 120000",
    apply: (tree) => symlinkTo(tree, `${MODEL}/key_gates/rust_ci.rs`, tree.repo.git("show", `HEAD:${MODEL}/key_gates/rust_ci.rs`)),
  },
  {
    name: "a new symlink beside the gate files",
    path: fixed(`${MODEL}/evil.rs`),
    fragment: () => "mode 120000",
    apply: (tree) => symlinkTo(tree, `${MODEL}/evil.rs`, "pub const EVIL: u64 = 1;\n"),
  },
  {
    name: "a gitlink under crates",
    path: fixed(`${MODEL}/sub`),
    fragment: () => "mode 160000",
    apply: (tree) => {
      const nested = join(tree.repo.dir, MODEL, "sub");
      mkdirSync(nested, { recursive: true });
      Bun.spawnSync(["git", "init", "-q", "-b", "main"], { cwd: nested });
      Bun.spawnSync(["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "nested"], { cwd: nested });
    },
  },
  {
    name: "the executable bit on a generated file",
    path: fixed(`${MODEL}/key_gates/release.rs`),
    fragment: () => "mode 100755",
    apply: (tree) => {
      chmodSync(join(tree.repo.dir, `${MODEL}/key_gates/release.rs`), 0o755);
      tree.repo.git("add", `${MODEL}/key_gates/release.rs`);
    },
  },
  {
    name: "a TSV raise whose generated files were not regenerated",
    path: tapPath,
    fragment: fragmentFor,
    apply: raiseTsv,
  },
];

describe("finding 1: a Rust-only change is refused through the launcher", () => {
  test("control A: the real tree is accepted", () => {
    const tree = realTree();
    const outcome = tree.repo.launch(PR_ENV);
    accepted(outcome);
    expect(outcome.stdout).toContain("helper gates: OK");
  });

  for (const gateCase of CASES) {
    test(gateCase.name, () => {
      const tree = realTree();
      const path = gateCase.path(tree);
      gateCase.apply(tree);
      refusedAt(launchPr(tree, gateCase.name), path, gateCase.fragment(path));
    });
  }

  test("control B: a TSV raise with its regenerated files is accepted", async () => {
    const { RENDERERS } = await import("./helper-gates-rust");
    const tree = realTree();
    raiseTsv(tree);
    const latest = RENDERERS[RENDERERS.length - 1];
    if (latest === undefined) throw new Error("the checker has no renderer");
    for (const [path, text] of latest.render(parseRegistry(read(tree.repo, REGISTRY_PATH), REGISTRY_PATH))) tree.repo.write(path, text);
    const outcome = launchPr(tree, "raise TAP_HELPER and regenerate");
    accepted(outcome);
    expect(outcome.stdout).toContain("helper gates: OK");
  });
});
