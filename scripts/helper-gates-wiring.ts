// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { dirname, posix } from "node:path";
import { REGISTRY_PATH } from "./helper-gates-rules";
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
const MISE_CONFIG = /^(?:crates\/(?:.+\/)?)?(?:\.config\/|\.velnor\/)?(?:\.?mise(?:\.[^/]+)?\.toml|\.?mise\/(?:conf\.d\/)?[^/]+\.toml)$/;
const ENV_FILE = /(?:^|\/)\.env[^/]*$/;
const ATTRIBUTES = /(?:^|\/)\.gitattributes$/;
const LOCK = "Cargo.lock";
const CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index";
const REGISTRY_ONLY_FORBIDDEN = ["path", "git", "branch", "tag", "rev", "registry", "registry-index"] as const;
const CARGO_ENV = /(?:^|[^A-Za-z0-9_])(CARGO_[A-Z0-9_]*)/;

export const reads = (path: string): boolean =>
  /^(?:Cargo\.(?:toml|lock)|crates\/.*\.(?:rs|toml))$/.test(path) || MISE_CONFIG.test(path) || ENV_FILE.test(path) || ATTRIBUTES.test(path);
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
    } else if (linked && (ENV_FILE.test(path) || ATTRIBUTES.test(path) || path === LOCK)) {
      errors.push(`${path}: mode ${mode} is not allowed; the checker reads this file by its content, so it must be a plain file`);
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
    for (const [name, pattern] of ALIAS_RULES) {
      const found = pattern.exec(text);
      if (found !== null) {
        const line = text.slice(0, found.index).split("\n").length;
        errors.push(`${path}:${line}: ${name} is not allowed in this source; it can redirect or hide a gate module`);
      }
    }
  }
  return errors;
}

function cargoNames(env: Table): string[] {
  return Object.keys(env).filter((name) => name.startsWith("CARGO_"));
}

function envFiles(env: Table): string[] {
  const holder = env._;
  if (!isTable(holder)) return [];
  const value = holder.file;
  const list = Array.isArray(value) ? value : value === undefined ? [] : [value];
  return list.flatMap((entry) => (typeof entry === "string" ? [entry] : isTable(entry) && typeof entry.path === "string" ? [entry.path] : [String(entry)]));
}

function miseErrors(tree: Tree, path: string, errors: string[]): void {
  const doc = parse(tree, path, errors);
  if (doc === null) return;
  const env = isTable(doc.env) ? doc.env : {};
  for (const name of cargoNames(env)) errors.push(`${path}: [env] sets ${name}; CARGO_* variables are not allowed`);
  const tasks = isTable(doc.tasks) ? doc.tasks : {};
  for (const [task, body] of Object.entries(tasks)) {
    const taskEnv = isTable(body) && isTable(body.env) ? body.env : {};
    for (const name of cargoNames(taskEnv)) errors.push(`${path}: [tasks.${task}] env sets ${name}; CARGO_* variables are not allowed`);
    for (const file of envFiles(taskEnv)) checkEnvFile(tree, path, `tasks.${task}`, file, errors);
  }
  for (const file of envFiles(env)) checkEnvFile(tree, path, "env", file, errors);
}

function checkEnvFile(tree: Tree, config: string, where: string, file: string, errors: string[]): void {
  const resolved = posix.normalize(posix.join(dirname(config), file));
  const bytes = !file.startsWith("/") && !resolved.startsWith("..") && ENV_FILE.test(resolved) ? tree.read(resolved) : null;
  if (bytes === null) {
    errors.push(`${config}: [${where}] _.file names ${file}, which the checker cannot read; only .env files in the tree are checked`);
    return;
  }
  const found = CARGO_ENV.exec(decode(bytes));
  if (found !== null) errors.push(`${config}: [${where}] _.file ${file} sets ${found[1]}; CARGO_* variables are not allowed`);
}

function environmentErrors(tree: Tree): string[] {
  const errors: string[] = [];
  for (const { path } of tree.entries) {
    if (CARGO_CONFIG.test(path)) errors.push(`${path}: a Cargo config file is not allowed; its paths key redirects the build to other sources`);
    if (path === `${MODEL}/build.rs`) errors.push(`${path}: a build script is not allowed in velnor-model`);
    if (MISE_CONFIG.test(path)) miseErrors(tree, path, errors);
  }
  return errors;
}

function plainRegistry(spec: unknown, key: string): boolean {
  if (typeof spec === "string") return true;
  if (!isTable(spec) || typeof spec.version !== "string") return false;
  if (REGISTRY_ONLY_FORBIDDEN.some((name) => name in spec)) return false;
  return !("package" in spec) || spec.package === key;
}

function packageOf(dependency: string, packages: readonly Table[]): Table[] {
  const [name = "", version, source] = dependency.split(" ");
  return packages.filter((candidate) => candidate.name === name && (version === undefined || candidate.version === version) && (source === undefined || `(${String(candidate.source)})` === source));
}

function lockErrors(tree: Tree): string[] {
  const bytes = tree.read(LOCK);
  if (bytes === null) return [`${LOCK}: missing`];
  const errors: string[] = [];
  const doc = parse(tree, LOCK, errors);
  if (doc === null) return errors;
  const packages = (Array.isArray(doc.package) ? doc.package : []).filter(isTable);
  const start = packages.filter((candidate) => candidate.name === "velnor-model");
  if (start.length === 0) return [`${LOCK}: has no package velnor-model`];
  const seen = new Set<Table>(start);
  const queue = [...start];
  for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
    const list = Array.isArray(next.dependencies) ? next.dependencies : [];
    for (const dependency of list) {
      for (const found of packageOf(String(dependency), packages)) {
        if (seen.has(found)) continue;
        seen.add(found);
        queue.push(found);
      }
    }
  }
  for (const found of seen) {
    if (start.includes(found)) continue;
    const label = `${String(found.name)} ${String(found.version)}`;
    if (found.source !== CRATES_IO) errors.push(`${LOCK}: ${label} is in the closure of velnor-model and is not from the crates.io registry`);
    else if (typeof found.checksum !== "string") errors.push(`${LOCK}: ${label} is in the closure of velnor-model and has no checksum`);
  }
  return errors;
}

function closureErrors(tree: Tree): string[] {
  const errors: string[] = [];
  const model = tree.read(`${MODEL}/Cargo.toml`);
  const root = tree.read("Cargo.toml");
  if (model !== null && root !== null) {
    const modelDoc = parse(tree, `${MODEL}/Cargo.toml`, errors);
    const rootDoc = parse(tree, "Cargo.toml", errors);
    const shared = rootDoc !== null && isTable(rootDoc.workspace) && isTable(rootDoc.workspace.dependencies) ? rootDoc.workspace.dependencies : {};
    if (modelDoc !== null) {
      for (const { table } of dependencyTables(modelDoc)) {
        for (const [key, value] of Object.entries(table)) {
          const inherited = isTable(value) && value.workspace === true;
          const spec = inherited ? shared[key] : value;
          const where = inherited ? "Cargo.toml" : `${MODEL}/Cargo.toml`;
          if (!plainRegistry(spec, key)) errors.push(`${where}: workspace dependency ${JSON.stringify(key)} is used by velnor-model and must be a plain registry dependency: a version with no path, git, registry or package key`);
        }
      }
    }
  }
  return [...errors, ...lockErrors(tree)];
}

function globMatches(pattern: string, subject: string): boolean {
  try {
    return new Bun.Glob(pattern).match(subject);
  } catch {
    return true;
  }
}

function reaches(pattern: string, directory: string, target: string): boolean {
  if (directory !== "." && !target.startsWith(`${directory}/`)) return false;
  const relative = directory === "." ? target : target.slice(directory.length + 1);
  const trimmed = pattern.replace(/\/+$/, "");
  const anchored = trimmed.replace(/^\//, "");
  if (pattern.endsWith("/")) return relative.startsWith(`${anchored}/`) || globMatches(`${anchored}/**`, relative);
  if (!trimmed.includes("/")) return globMatches(trimmed, posix.basename(relative));
  return globMatches(anchored, relative);
}

function attributeErrors(tree: Tree): string[] {
  const errors: string[] = [];
  const targets = tree.entries.map((entry) => entry.path).filter((path) => path.startsWith(`${MODEL}/`) || path === REGISTRY_PATH);
  for (const { path } of tree.entries) {
    if (!ATTRIBUTES.test(path)) continue;
    const bytes = tree.read(path);
    if (bytes === null) {
      errors.push(`${path}: cannot read the attributes file`);
      continue;
    }
    decode(bytes).split("\n").forEach((raw, index) => {
      const line = raw.trim();
      if (line === "" || line.startsWith("#")) return;
      if (line.startsWith("[attr]")) {
        errors.push(`${path}:${index + 1}: an attribute macro is not allowed; it can set attributes on velnor-model or the registry`);
        return;
      }
      const pattern = line.startsWith('"') ? line.slice(1, Math.max(line.indexOf('"', 1), 1)) : (line.split(/\s+/)[0] ?? "");
      if (line.startsWith('"') || targets.some((target) => reaches(pattern, dirname(path), target))) {
        errors.push(`${path}:${index + 1}: the attribute pattern ${line.split(/\s+/)[0]} can match velnor-model or ${REGISTRY_PATH}; the checker reads blobs and the build reads the checkout, so no attribute may reach them`);
      }
    });
  }
  return errors;
}

export function wiringErrors(tree: Tree): string[] {
  return [...modeErrors(tree), ...manifestErrors(tree), ...closureErrors(tree), ...sourceErrors(tree), ...environmentErrors(tree), ...attributeErrors(tree)];
}
