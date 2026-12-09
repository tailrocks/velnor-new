// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { GENERATED, MODEL, PINS } from "./helper-gates-rust";

export type Entry = { readonly mode: string; readonly path: string };
export type Tree = { readonly entries: readonly Entry[]; readonly read: (path: string) => Uint8Array | null };

type Table = Record<string, unknown>;

const ROOT_SPEC = { version: "=0.0.0", path: "crates/velnor-model" };
const CI_SPEC = { version: "=0.0.0", path: "../velnor-model" };
const CRATE_SPEC = { workspace: true };
const SOURCE = /^crates\/[^/]+\/src\/.+\.rs$/;
const MANIFEST = /^(?:crates\/(?:.+\/)?)?Cargo\.toml$/;
const CARGO_CONFIG = /^(?:crates\/(?:.+\/)?)?\.cargo\/config(?:\.toml)?$/;
const MISE_CONFIG = /^(?:crates\/(?:.+\/)?)?\.?mise(?:\.local)?\.toml$/;
const OPAQUE = "(?:\\s|/\\*[\\s\\S]*?\\*/|//[^\\n]*)*";
const MODEL_SOURCE = /^crates\/velnor-model\/src\/.+\.rs$/;
const MODEL_RULES: readonly (readonly [string, RegExp])[] = [
  ["path attribute", new RegExp(`#\\s*!?${OPAQUE}\\[${OPAQUE}(?:r#)?path\\b`)],
  ["cfg_attr", /\bcfg_attr\b/],
  ["include!", new RegExp(`\\binclude${OPAQUE}!`)],
  ["include_str!", new RegExp(`\\binclude_str${OPAQUE}!`)],
  ["include_bytes!", new RegExp(`\\binclude_bytes${OPAQUE}!`)],
];
const ALIAS_RULES: readonly (readonly [string, RegExp])[] = [
  ["extern crate", /\bextern\s+crate\b/],
  ["as velnor_model", /\bas\s+velnor_model\b/],
  ["mod velnor_model", /\bmod\s+velnor_model\b/],
];
const SPECIAL = new Set(["crates", ".cargo"]);

const decode = (bytes: Uint8Array): string => new TextDecoder().decode(bytes);
const same = (left: unknown, right: unknown): boolean => JSON.stringify(canonical(left)) === JSON.stringify(canonical(right));
const normal = (name: string): string => name.toLowerCase().replaceAll("_", "-");

function canonical(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonical);
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(Object.entries(value as Table).sort(([a], [b]) => a.localeCompare(b)).map(([key, inner]) => [key, canonical(inner)]));
  }
  return value;
}

const isTable = (value: unknown): value is Table => value !== null && typeof value === "object" && !Array.isArray(value);

function modeErrors(tree: Tree): string[] {
  const exact = new Set<string>([...Object.keys(PINS), ...Object.values(GENERATED), "Cargo.toml"]);
  const errors: string[] = [];
  for (const { mode, path } of tree.entries) {
    const linked = mode === "120000" || mode === "160000";
    if (linked && (path.startsWith("crates/") || SPECIAL.has(path) || exact.has(path) || MISE_CONFIG.test(path))) {
      errors.push(`${path}: mode ${mode} is not allowed under crates; gate files are plain files`);
    } else if (mode !== "100644" && (exact.has(path) || MANIFEST.test(path) || SOURCE.test(path))) {
      errors.push(`${path}: mode ${mode} is not allowed; want 100644`);
    }
  }
  return errors;
}

function parse(tree: Tree, path: string, errors: string[]): Table | null {
  const bytes = tree.read(path);
  if (bytes === null) {
    errors.push(`${path}: missing`);
    return null;
  }
  try {
    return Bun.TOML.parse(decode(bytes)) as Table;
  } catch {
    errors.push(`${path}: cannot parse as TOML`);
    return null;
  }
}

function dependencyTables(doc: Table): { readonly table: Table; readonly workspace: boolean }[] {
  const found: { table: Table; workspace: boolean }[] = [];
  const kinds = ["dependencies", "dev-dependencies", "build-dependencies", "dev_dependencies", "build_dependencies"];
  const collect = (holder: unknown, workspace: boolean): void => {
    if (!isTable(holder)) return;
    for (const kind of kinds) {
      const table = holder[kind];
      if (isTable(table)) found.push({ table, workspace });
    }
  };
  collect(doc, false);
  const workspace = doc.workspace;
  if (isTable(workspace) && isTable(workspace.dependencies)) found.push({ table: workspace.dependencies, workspace: true });
  if (isTable(doc.target)) for (const platform of Object.values(doc.target)) collect(platform, false);
  return found;
}

function manifestErrors(tree: Tree): string[] {
  const errors: string[] = [];
  const paths = tree.entries.map((entry) => entry.path).filter((path) => MANIFEST.test(path));
  let rootSeen = false;
  for (const path of paths) {
    const doc = parse(tree, path, errors);
    if (doc === null) continue;
    for (const section of ["patch", "replace"]) {
      if (section in doc) errors.push(`${path}: [${section}] is not allowed; it redirects a dependency`);
    }
    const own = path === "Cargo.toml" ? ROOT_SPEC : path === "crates/velnor-ci/Cargo.toml" ? CI_SPEC : CRATE_SPEC;
    for (const { table, workspace } of dependencyTables(doc)) {
      for (const [key, value] of Object.entries(table)) {
        const package_ = isTable(value) && typeof value.package === "string" ? value.package : key;
        if (normal(key) !== "velnor-model" && normal(package_) !== "velnor-model") continue;
        const want = workspace ? ROOT_SPEC : own;
        if (key !== "velnor-model" || !same(value, want)) {
          errors.push(`${path}: dependency ${JSON.stringify(key)} names velnor-model and must be exactly velnor-model = ${JSON.stringify(want)}`);
        } else if (path === "Cargo.toml" && workspace) rootSeen = true;
      }
    }
  }
  if (!rootSeen) errors.push(`Cargo.toml: the workspace dependency velnor-model = ${JSON.stringify(ROOT_SPEC)} is missing`);
  return errors;
}

function sourceErrors(tree: Tree): string[] {
  const errors: string[] = [];
  for (const { path } of tree.entries) {
    if (!SOURCE.test(path)) continue;
    const bytes = tree.read(path);
    if (bytes === null) continue;
    const text = decode(bytes);
    const rules = MODEL_SOURCE.test(path) ? [...MODEL_RULES, ...ALIAS_RULES] : ALIAS_RULES;
    for (const [name, pattern] of rules) {
      const found = pattern.exec(text);
      if (found !== null) {
        const line = text.slice(0, found.index).split("\n").length;
        errors.push(`${path}:${line}: ${name} is not allowed in this source; it can redirect or hide a gate module`);
      }
    }
  }
  return errors;
}

function environmentErrors(tree: Tree): string[] {
  const errors: string[] = [];
  for (const { path } of tree.entries) {
    if (CARGO_CONFIG.test(path)) errors.push(`${path}: a Cargo config file is not allowed; its paths key redirects the build to other sources`);
    if (path === `${MODEL}/build.rs`) errors.push(`${path}: a build script is not allowed in velnor-model`);
    if (!MISE_CONFIG.test(path)) continue;
    const doc = parse(tree, path, errors);
    const env = doc !== null && isTable(doc.env) ? doc.env : {};
    for (const name of Object.keys(env)) {
      if (name.startsWith("CARGO_")) errors.push(`${path}: [env] sets ${name}; CARGO_* variables are not allowed`);
    }
  }
  return errors;
}

export function wiringErrors(tree: Tree): string[] {
  return [...modeErrors(tree), ...manifestErrors(tree), ...sourceErrors(tree), ...environmentErrors(tree)];
}
