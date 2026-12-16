// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { PINS, RENDERERS, sha256 } from "./helper-gates-rust";
import { REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";

setDefaultTimeout(60_000);

const ROOT = join(import.meta.dir, "..");
const MODEL = "crates/velnor-model/src";
const HEADER =
  "// SPDX-FileCopyrightText: 2026 Alexey Zhokhov\n// SPDX-License-Identifier: Apache-2.0\n// Generated from crates/velnor-gen/helper-gates.tsv by scripts/helper-gates-rust.ts. Do not edit; run: mise run generate-helper-gates\n";

const scratch: string[] = [];
afterAll(() => scratch.forEach((dir) => rmSync(dir, { recursive: true, force: true })));

const newest = () => {
  const latest = RENDERERS[RENDERERS.length - 1];
  if (latest === undefined) throw new Error("no renderer");
  return latest;
};

const registry = (text: string) => parseRegistry(text, "test.tsv");

describe("the renderer", () => {
  test("G1 the committed gate files are what the renderer writes, and the pinned files hold a pinned hash", () => {
    const rendered = newest().render(registry(readFileSync(join(ROOT, REGISTRY_PATH), "utf8")));
    expect([...rendered.keys()].sort()).toEqual([`${MODEL}/helper_gate/helper_gates.rs`, `${MODEL}/key_gates/release.rs`, `${MODEL}/key_gates/rust_ci.rs`]);
    for (const [path, text] of rendered) expect(readFileSync(join(ROOT, path), "utf8")).toBe(text);
    expect(Object.keys(PINS).sort()).toEqual(["crates/velnor-model/Cargo.toml", `${MODEL}/helper_gate.rs`, `${MODEL}/key_gates/mod.rs`, `${MODEL}/lib.rs`]);
    for (const [path, hashes] of Object.entries(PINS)) expect(hashes).toContain(sha256(readFileSync(join(ROOT, path))));
  });

  test("G2 every row kind renders to the exact text, deterministically", () => {
    const tsv = [
      "ALPHA_HELPER\t100\t-",
      "BRAVO_HELPER\t120\tabcdef1",
      "release:attest\t98\t29d96c9839",
      "release:binaries.platforms=macos-x64\t125\t-",
      "release:pr_only_checks+filled\t82\t41e7beb8c3",
      "rust-ci:budget\t92\t1605e9c34d",
      "rust-ci:lint.kind=generated-check\t110\tef61950555",
      "rust-ci:lint.tools@alint\t126\tf45d50ee6c",
      "rust-ci:odd=v+filled@s\t130\t-",
      "",
    ].join("\n");
    const expectedNamed = `${HEADER}
use super::HelperGate;

pub const ALPHA_HELPER: HelperGate = HelperGate::named("ALPHA_HELPER", 100);
pub const BRAVO_HELPER: HelperGate = HelperGate::named("BRAVO_HELPER", 120).via("abcdef1");

pub const ALL: &[HelperGate] = &[
    ALPHA_HELPER,
    BRAVO_HELPER,
];
`;
    const expectedRelease = `${HEADER}
use super::{ConfigFile::Release, KeyRow, gate, gate_filled, gate_value};

pub(super) const RELEASE: &[KeyRow] = &[
    gate(Release, "attest", 98).via("29d96c9839"),
    gate_value(Release, "binaries.platforms", "macos-x64", 125),
    gate_filled(Release, "pr_only_checks", 82).via("41e7beb8c3"),
];
`;
    const expectedRustCi = `${HEADER}
use super::{ConfigFile::RustCi, KeyRow, gate, gate_value, row};

pub const LINT_TOOLS_ALINT: KeyRow = gate(RustCi, "lint.tools", 126).via("f45d50ee6c").scoped("alint");
pub const ODD_S: KeyRow = row(RustCi, "odd", Some("v"), true, 130).scoped("s");

pub(super) const RUST_CI: &[KeyRow] = &[
    gate(RustCi, "budget", 92).via("1605e9c34d"),
    gate_value(RustCi, "lint.kind", "generated-check", 110).via("ef61950555"),
    LINT_TOOLS_ALINT,
    ODD_S,
];
`;
    const first = newest().render(registry(tsv));
    expect(first.get(`${MODEL}/helper_gate/helper_gates.rs`)).toBe(expectedNamed);
    expect(first.get(`${MODEL}/key_gates/release.rs`)).toBe(expectedRelease);
    expect(first.get(`${MODEL}/key_gates/rust_ci.rs`)).toBe(expectedRustCi);
    expect(newest().render(registry(tsv))).toEqual(first);
  });

  test("G2b a registry without config rows renders empty tables, and a reserved or unsafe name is refused", () => {
    const empty = newest().render(registry("ALPHA_HELPER\t100\t-\n"));
    expect(empty.get(`${MODEL}/key_gates/release.rs`)).toBe(`${HEADER}
use super::KeyRow;

pub(super) const RELEASE: &[KeyRow] = &[];
`);
    expect(() => newest().render(registry("ALL\t100\t-\n"))).toThrow("ALL");
    expect(() => registry("ALPHA_HELPER\t100x\t-\n")).toThrow("bad patch");
    expect(() => newest().render(registry("ALPHA_HELPER\t9007199254740993\t-\n"))).toThrow("ALPHA_HELPER");
  });

  test("G2c renderer versions are numbered ascending from 1 without a duplicate", () => {
    expect(RENDERERS.map((renderer) => renderer.version)).toEqual(RENDERERS.map((_, index) => index + 1));
  });
});

describe("the generator", () => {
  test("G3 writes the files once, rewrites a stale file, and leaves nothing half written", () => {
    const root = mkdtempSync(join(tmpdir(), "generate-gates-"));
    scratch.push(root);
    mkdirSync(join(root, dirname(REGISTRY_PATH)), { recursive: true });
    writeFileSync(join(root, REGISTRY_PATH), "ALPHA_HELPER\t100\t-\nrust-ci:budget\t92\t1605e9c34d\n");
    const generate = () => Bun.spawnSync(["bun", "--no-env-file", "--config=/dev/null", join(ROOT, "scripts/generate-helper-gates.ts"), "--root", root], { stdout: "pipe", stderr: "pipe" });
    const rendered = newest().render(registry(readFileSync(join(root, REGISTRY_PATH), "utf8")));

    const first = generate();
    expect(first.exitCode).toBe(0);
    for (const [path, text] of rendered) expect(readFileSync(join(root, path), "utf8")).toBe(text);
    const marks = new Map([...rendered.keys()].map((path) => [path, statSync(join(root, path)).mtimeMs]));

    const second = generate();
    expect(second.exitCode).toBe(0);
    expect(second.stdout.toString()).toContain("up to date");
    for (const [path, mark] of marks) expect(statSync(join(root, path)).mtimeMs).toBe(mark);

    const stale = [...rendered.keys()][0] ?? "";
    writeFileSync(join(root, stale), "stale\n");
    expect(generate().exitCode).toBe(0);
    expect(readFileSync(join(root, stale), "utf8")).toBe(rendered.get(stale) ?? "");

    const leftovers = readdirSync(join(root, MODEL), { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile() && !entry.name.endsWith(".rs"));
    expect(leftovers.map((entry) => entry.name)).toEqual([]);
    expect(existsSync(join(root, `${MODEL}/helper_gate.rs`))).toBe(false);
  });

  test("G3b refuses a root without a registry", () => {
    const root = mkdtempSync(join(tmpdir(), "generate-gates-"));
    scratch.push(root);
    const child = Bun.spawnSync(["bun", "--no-env-file", "--config=/dev/null", join(ROOT, "scripts/generate-helper-gates.ts"), "--root", root], { stdout: "pipe", stderr: "pipe" });
    expect(child.exitCode).toBe(1);
    expect(child.stderr.toString()).toContain(REGISTRY_PATH);
  });
});
