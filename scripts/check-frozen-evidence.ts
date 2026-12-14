// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const manifestRelative = "scripts/frozen-evidence.sha256";
const gitEnvironment = {
  PATH: process.env.PATH ?? "",
  GIT_NO_REPLACE_OBJECTS: "1",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_CONFIG_GLOBAL: "/dev/null",
};
const protectedRules = ["no-absolute-local-paths", "no-local-temp-paths"] as const;
const approvedPatternUpgrades: Readonly<Record<(typeof protectedRules)[number], readonly [string, string]>> = {
  "no-absolute-local-paths": [
    "4f08069ed1cc219f0640b3f6b8f07bfa7dd8105b01ec7992d26602a3c13a1776",
    "a2a82371ddec529aaf55e8437e0ba25d9e03f7dc56e53b323a874a2cfaabbe31",
  ],
  "no-local-temp-paths": [
    "3926abdf1b70d67ddbce0e488e8874e11b0a25138089a0b42b1f79ab1802b059",
    "4527ad23749ca7a258376e91697a2704b5ea1c83a23bead0da72108c4f9579b7",
  ],
};
type YamlValue = null | boolean | number | string | YamlValue[] | { [key: string]: YamlValue };
type YamlObject = { [key: string]: YamlValue };

function isObject(value: YamlValue): value is YamlObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function canonical(value: YamlValue): string {
  if (Array.isArray(value)) return "[" + value.map(canonical).join(",") + "]";
  if (isObject(value)) return "{" + Object.keys(value).sort().map((key) => JSON.stringify(key) + ":" + canonical(value[key])).join(",") + "}";
  return JSON.stringify(value) ?? "null";
}

const keyPattern = /^("(?:[^"\\]|\\.)*"|'(?:[^']|'')*'|[A-Za-z0-9_.\/-]+)[ \t]*:(?:[ \t]|$)/;
const dashPattern = /^-(?: +|$)/;

function unsupported(line: number, why: string): Error {
  return new Error("unsupported YAML in a protected lint rule (line " + line + "): " + why);
}

function quotedEnd(text: string, at: number): number {
  const quote = text[at];
  for (let index = at + 1; index < text.length; index++) {
    if (quote === '"' && text[index] === "\\") {
      index++;
    } else if (text[index] === quote) {
      if (quote === "'" && text[index + 1] === "'") index++;
      else return index + 1;
    }
  }
  return -1;
}

function keyName(token: string): string {
  return token.startsWith('"') || token.startsWith("'") ? token.slice(1, -1) : token;
}

function trailing(text: string, line: number): void {
  const rest = text.trim();
  if (rest !== "" && !rest.startsWith("#")) throw unsupported(line, "text after a value");
}

function scanFlow(text: string, line: number): void {
  const frames: { brace: boolean; keys: Set<string>; entry: string }[] = [];
  const close = (frame: { brace: boolean; keys: Set<string>; entry: string }): void => {
    const entry = frame.entry.trim();
    frame.entry = "";
    if (!frame.brace || entry === "") return;
    const token = entry.startsWith('"') || entry.startsWith("'") ? entry.slice(0, quotedEnd(entry, 0)) : entry.split(":")[0].trim();
    const key = keyName(token);
    if (key === "<<") throw unsupported(line, "merge key");
    if (frame.keys.has(key)) throw unsupported(line, "duplicate key " + key);
    frame.keys.add(key);
  };
  for (let index = 0; index < text.length; index++) {
    const char = text[index];
    const frame = frames[frames.length - 1];
    if (char === '"' || char === "'") {
      const end = quotedEnd(text, index);
      if (end < 0) throw unsupported(line, "unterminated quote");
      if (frame !== undefined) frame.entry += text.slice(index, end);
      index = end - 1;
    } else if (char === "#" && (index === 0 || /\s/.test(text[index - 1]))) {
      if (frames.length > 0) throw unsupported(line, "multi-line flow collection");
      return;
    } else if (char === "{" || char === "[") {
      frames.push({ brace: char === "{", keys: new Set(), entry: "" });
    } else if (char === "}" || char === "]") {
      if (frame === undefined || frame.brace !== (char === "}")) throw unsupported(line, "unbalanced flow collection");
      close(frame);
      frames.pop();
      if (frames.length === 0) return trailing(text.slice(index + 1), line);
    } else if (char === ",") {
      if (frame === undefined) throw unsupported(line, "comma outside a flow collection");
      close(frame);
    } else if (frame !== undefined) {
      if ((char === "&" || char === "*" || char === "!") && /^\s*$/.test(frame.entry.split(":").pop() ?? "")) throw unsupported(line, "anchor, alias or tag");
      frame.entry += char;
    }
  }
  throw unsupported(line, "multi-line flow collection");
}

function scanValue(text: string, line: number): void {
  const value = text.trim();
  if (value === "" || value.startsWith("#")) return;
  if (value.startsWith("[") || value.startsWith("{")) return scanFlow(value, line);
  if (value.startsWith('"') || value.startsWith("'")) {
    const end = quotedEnd(value, 0);
    if (end < 0) throw unsupported(line, "multi-line quoted scalar");
    return trailing(value.slice(end), line);
  }
  if (/^[&*!|>@`%]/.test(value)) throw unsupported(line, "anchor, alias, tag or block scalar");
}

function scanProtectedItem(lines: readonly string[], first: number): void {
  const frames: { col: number; keys: Set<string> }[] = [];
  lines.forEach((raw, offset) => {
    const line = first + offset + 1;
    if (raw.trim() === "" || /^\s*#/.test(raw)) return;
    const indent = raw.length - raw.trimStart().length;
    if (/\t/.test(raw.slice(0, indent))) throw unsupported(line, "tab indentation");
    let rest = raw.slice(indent);
    let col = indent;
    let item = false;
    for (let dash = dashPattern.exec(rest); dash !== null; dash = dashPattern.exec(rest)) {
      item = true;
      col += dash[0].length;
      rest = rest.slice(dash[0].length);
    }
    const found = keyPattern.exec(rest);
    if (found === null) {
      if (!item || rest === "") throw unsupported(line, "not a key or a sequence item");
      while (frames.length > 0 && frames[frames.length - 1].col > col) frames.pop();
      return scanValue(rest, line);
    }
    const key = keyName(found[1]);
    if (key === "<<") throw unsupported(line, "merge key");
    while (frames.length > 0 && (frames[frames.length - 1].col > col || (item && frames[frames.length - 1].col === col))) frames.pop();
    if (frames.length === 0 || frames[frames.length - 1].col !== col) frames.push({ col, keys: new Set() });
    const keys = frames[frames.length - 1].keys;
    if (keys.has(key)) throw unsupported(line, "duplicate key " + key);
    keys.add(key);
    scanValue(rest.slice(found[0].length), line);
  });
}

function assertStrict(config: string, parsed: YamlObject): void {
  const lines = config.split(/\r?\n/);
  const top = new Set<string>();
  let rulesAt = -1;
  lines.forEach((raw, index) => {
    if (raw.trim() === "" || /^\s*#/.test(raw) || /^\s/.test(raw)) return;
    if (/^(---|\.\.\.)/.test(raw)) throw unsupported(index + 1, "document marker");
    const found = keyPattern.exec(raw);
    if (found === null) return;
    const key = keyName(found[1]);
    if (top.has(key)) throw unsupported(index + 1, "duplicate top-level key " + key);
    top.add(key);
    if (key === "rules") {
      rulesAt = index;
      if (raw.slice(found[0].length).trim().replace(/^#.*$/, "") !== "") throw unsupported(index + 1, "rules must be a block list");
    }
  });
  if (!Array.isArray(parsed.rules) || rulesAt < 0) throw new Error(".alint.yml has no rules list");
  const items: { first: number; lines: string[] }[] = [];
  let itemIndent = -1;
  for (let index = rulesAt + 1; index < lines.length; index++) {
    const raw = lines[index];
    if (raw.trim() === "" || /^\s*#/.test(raw)) {
      if (items.length > 0) items[items.length - 1].lines.push(raw);
      continue;
    }
    if (!/^\s/.test(raw) && !/^-/.test(raw)) break;
    const indent = raw.length - raw.trimStart().length;
    if (dashPattern.test(raw.slice(indent)) && (itemIndent < 0 || indent === itemIndent)) {
      itemIndent = indent;
      items.push({ first: index, lines: [raw] });
    } else if (items.length > 0) {
      items[items.length - 1].lines.push(raw);
    }
  }
  if (items.length !== parsed.rules.length) throw new Error(".alint.yml rules list has an unsupported layout");
  parsed.rules.forEach((rule, index) => {
    if (isObject(rule) && typeof rule.id === "string" && protectedRules.includes(rule.id as typeof protectedRules[number])) {
      scanProtectedItem(items[index].lines, items[index].first);
    }
  });
}

function parseConfig(config: string): YamlObject {
  const parsed = Bun.YAML.parse(config) as YamlValue;
  if (!isObject(parsed)) throw new Error(".alint.yml is not a mapping");
  assertStrict(config, parsed);
  return parsed;
}

function rulesById(config: YamlObject): Map<string, YamlObject> {
  if (!Array.isArray(config.rules)) throw new Error(".alint.yml has no rules list");
  const rules = new Map<string, YamlObject>();
  for (const value of config.rules) {
    if (!isObject(value) || typeof value.id !== "string" || !protectedRules.includes(value.id as typeof protectedRules[number])) continue;
    if (rules.has(value.id)) throw new Error("duplicate protected lint rule: " + value.id);
    if (!isObject(value.paths) || !Array.isArray(value.paths.exclude) || !value.paths.exclude.every((path) => typeof path === "string")) {
      throw new Error("protected lint rule has invalid paths.exclude: " + value.id);
    }
    rules.set(value.id, value);
  }
  for (const id of protectedRules) if (!rules.has(id)) throw new Error("missing protected lint rule: " + id);
  return rules;
}

function policy(rule: YamlObject): string {
  const { pattern: _pattern, message: _message, ...rest } = rule;
  return canonical(rest);
}

function sameProtectedPattern(id: (typeof protectedRules)[number], candidate: YamlValue | undefined, trusted: YamlValue | undefined): boolean {
  if (candidate === trusted) return candidate === undefined || typeof candidate === "string";
  if (typeof candidate !== "string" || typeof trusted !== "string") return false;
  const approved = approvedPatternUpgrades[id];
  const patternHash = (pattern: string): string => createHash("sha256").update(pattern).digest("hex");
  return patternHash(trusted) === approved[0] && patternHash(candidate) === approved[1];
}

export function exemptPaths(config: string): Set<string> {
  const rules = rulesById(parseConfig(config));
  const paths = new Set<string>();
  for (const id of protectedRules) {
    const rule = rules.get(id);
    if (rule === undefined || !isObject(rule.paths) || !Array.isArray(rule.paths.exclude)) throw new Error("invalid paths.exclude: " + id);
    for (const path of rule.paths.exclude) {
      if (typeof path !== "string") throw new Error("invalid exclusion path: " + id);
      if (path !== ".alint.yml") paths.add(path);
    }
  }
  return paths;
}

function digest(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

function load(manifest: string): Map<string, string> {
  const entries = new Map<string, string>();
  for (const line of manifest.split(/\r?\n/)) {
    if (!line) continue;
    const found = /^([a-f0-9]{64})  (.+)$/.exec(line);
    if (found === null || entries.has(found[2])) throw new Error("Invalid manifest line: " + line);
    entries.set(found[2], found[1]);
  }
  return entries;
}

export function check(directory: string, config: string, manifest: string, trustedConfig = readFileSync(config, "utf8"), trustedManifest = readFileSync(manifest, "utf8")): string[] {
  const candidateConfig = parseConfig(readFileSync(config, "utf8"));
  const baseConfig = parseConfig(trustedConfig);
  const candidateRules = rulesById(candidateConfig);
  const trustedRules = rulesById(baseConfig);
  const problems: string[] = [];
  const candidateIgnores = candidateConfig.ignore;
  const trustedIgnores = baseConfig.ignore;
  if ((candidateIgnores === undefined) !== (trustedIgnores === undefined) ||
    (candidateIgnores !== undefined && canonical(candidateIgnores) !== canonical(trustedIgnores as YamlValue))) {
    problems.push("global lint ignores changed");
  }
  for (const id of protectedRules) {
    const candidate = candidateRules.get(id);
    const trusted = trustedRules.get(id);
    if (candidate === undefined || trusted === undefined || policy(candidate) !== policy(trusted) ||
      !sameProtectedPattern(id, candidate.pattern, trusted.pattern)) problems.push("protected lint changed: " + id);
  }
  const exempt = exemptPaths(trustedConfig);
  const pinned = load(trustedManifest);
  if (canonical(Object.fromEntries(load(readFileSync(manifest, "utf8")))) !== canonical(Object.fromEntries(pinned))) {
    problems.push("frozen manifest differs from the base revision's pins");
  }
  for (const path of [...exempt].sort()) if (!pinned.has(path)) problems.push("exempt but not pinned: " + path);
  for (const path of [...pinned.keys()].sort()) if (!exempt.has(path)) problems.push("pinned but not exempt: " + path);
  for (const path of [...exempt].filter((item) => pinned.has(item)).sort()) {
    const target = resolve(directory, path);
    try {
      const metadata = lstatSync(target, { throwIfNoEntry: false });
      if (metadata === undefined) {
        problems.push("missing: " + path);
      } else if (metadata.isSymbolicLink()) {
        problems.push("symlink: " + path);
      } else if (!metadata.isFile()) {
        problems.push("missing: " + path);
      } else if (digest(target) !== pinned.get(path)) {
        problems.push("changed: " + path);
      }
    } catch (error: unknown) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") problems.push("missing: " + path);
      else throw error;
    }
  }
  return problems;
}

function committed(root: string, trustedConfig: string, trustedManifest: string, revision: string): string[] {
  const pinned = load(trustedManifest);
  const environment = { ...gitEnvironment, GIT_LITERAL_PATHSPECS: "1" };
  const problems: string[] = [];
  for (const path of [...exemptPaths(trustedConfig)].filter((item) => pinned.has(item)).sort()) {
    const entry = execFileSync("git", ["ls-tree", "-z", revision, "--", path], { cwd: root, env: environment, encoding: "utf8" });
    const found = /^(\d{6}) blob ([0-9a-f]+)\t(.*)\0$/s.exec(entry);
    if (found === null || found[3] !== path) problems.push("missing from HEAD: " + path);
    else if (found[1] === "120000") problems.push("symlink in HEAD: " + path);
    else if (createHash("sha256").update(execFileSync("git", ["cat-file", "blob", found[2]], { cwd: root, env: environment, maxBuffer: 1 << 30 })).digest("hex") !== pinned.get(path)) {
      problems.push("changed in HEAD: " + path);
    }
  }
  return problems;
}

function render(config: string, read: (path: string) => Buffer): string {
  const lines = [...exemptPaths(config)].sort().map((path) => createHash("sha256").update(read(path)).digest("hex") + "  " + path);
  return lines.join("\n") + "\n";
}

export function write(directory: string, config: string, manifest: string): void {
  writeFileSync(manifest, render(readFileSync(config, "utf8"), (path) => readFileSync(resolve(directory, path))));
}

function toplevel(): string {
  return execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8", env: gitEnvironment }).trim();
}

function trustedBase(root: string, manifestPath: string, headArgument: string | null): { config: string; manifest: string; head: string | null } {
  if (process.env.GITHUB_EVENT_NAME !== "pull_request") {
    return { config: readFileSync(resolve(root, ".alint.yml"), "utf8"), manifest: readFileSync(manifestPath, "utf8"), head: headArgument };
  }
  const eventPath = process.env.GITHUB_EVENT_PATH;
  if (eventPath === undefined) throw new Error("GITHUB_EVENT_PATH is required for pull request verification");
  const event = JSON.parse(readFileSync(eventPath, "utf8")) as { pull_request?: { base?: { sha?: unknown }; head?: { sha?: unknown } } };
  const sha = event.pull_request?.base?.sha;
  if (typeof sha !== "string" || !/^[a-f0-9]{40,64}$/i.test(sha)) throw new Error("invalid pull request base SHA");
  let head = headArgument;
  if (head === null) {
    const eventHead = event.pull_request?.head?.sha;
    if (typeof eventHead !== "string" || !/^[a-f0-9]{40,64}$/i.test(eventHead)) throw new Error("invalid pull request head SHA");
    head = eventHead;
  }
  const show = (path: string) => execFileSync("git", ["show", sha + ":" + path], { cwd: root, env: gitEnvironment, maxBuffer: 1 << 30 });
  const config = show(".alint.yml").toString("utf8");
  const pinned = spawnSync("git", ["cat-file", "-e", sha + ":" + manifestRelative], { cwd: root, env: gitEnvironment });
  if (pinned.status === 0) return { config, manifest: show(manifestRelative).toString("utf8"), head };
  return { config, manifest: render(config, show), head };
}

function parseArgs(args: readonly string[]): { write: boolean; head: string | null; root: string | null } {
  let write = false;
  let head: string | null = null;
  let root: string | null = null;
  for (let index = 0; index < args.length; index++) {
    const arg = args[index];
    if (arg === "--write") {
      write = true;
    } else if (arg === "--head") {
      const value = args[index + 1];
      if (value === undefined || !/^[a-f0-9]{40,64}$/i.test(value)) throw new Error("invalid pull request head SHA");
      head = value;
      index++;
    } else if (root !== null) {
      throw new Error("usage: check-frozen-evidence.ts [--write] [--head SHA] [repository root]");
    } else {
      root = arg;
    }
  }
  return { write, head, root };
}

export function main(args: readonly string[]): number {
  const parsed = parseArgs(args);
  const root = parsed.root === null ? toplevel() : resolve(parsed.root);
  const manifestPath = resolve(root, manifestRelative);
  const config = resolve(root, ".alint.yml");
  if (parsed.write) {
    write(root, config, manifestPath);
    return 0;
  }
  try {
    const base = trustedBase(root, manifestPath, parsed.head);
    if (process.env.GITHUB_EVENT_NAME === "pull_request" && base.head === null) throw new Error("invalid pull request head SHA");
    const problems = [...check(root, config, manifestPath, base.config, base.manifest), ...committed(root, base.config, base.manifest, base.head ?? "HEAD")];
    for (const problem of problems) process.stdout.write(problem + "\n");
    if (problems.length > 0) {
      process.stdout.write(problems.length + " frozen evidence problem(s): exempt evidence must match the base revision's frozen manifest and lint policy\n");
      return 1;
    }
    return 0;
  } catch (error: unknown) {
    process.stdout.write("frozen evidence verification failed closed: " + (error instanceof Error ? error.message : String(error)) + "\n");
    return 1;
  }
}

if (import.meta.main) process.exit(main(process.argv.slice(2)));
