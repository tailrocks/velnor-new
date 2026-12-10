// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const manifestRelative = "scripts/frozen-evidence.sha256";
const gitEnvironment = { ...process.env, GIT_NO_REPLACE_OBJECTS: "1" };
const protectedRules = ["no-absolute-local-paths", "no-local-temp-paths"] as const;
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

function parseConfig(config: string): YamlObject {
  const parsed = Bun.YAML.parse(config) as YamlValue;
  if (!isObject(parsed)) throw new Error(".alint.yml is not a mapping");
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
    if (policy(candidateRules.get(id) as YamlObject) !== policy(trustedRules.get(id) as YamlObject)) problems.push("protected lint changed: " + id);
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

function render(config: string, read: (path: string) => Buffer): string {
  const lines = [...exemptPaths(config)].sort().map((path) => createHash("sha256").update(read(path)).digest("hex") + "  " + path);
  return lines.join("\n") + "\n";
}

export function write(directory: string, config: string, manifest: string): void {
  writeFileSync(manifest, render(readFileSync(config, "utf8"), (path) => readFileSync(resolve(directory, path))));
}

function toplevel(): string {
  return execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
}

function trustedBase(root: string, manifestPath: string): { config: string; manifest: string } {
  if (process.env.GITHUB_EVENT_NAME !== "pull_request") {
    return { config: readFileSync(resolve(root, ".alint.yml"), "utf8"), manifest: readFileSync(manifestPath, "utf8") };
  }
  const eventPath = process.env.GITHUB_EVENT_PATH;
  if (eventPath === undefined) throw new Error("GITHUB_EVENT_PATH is required for pull request verification");
  const event = JSON.parse(readFileSync(eventPath, "utf8")) as { pull_request?: { base?: { sha?: unknown } } };
  const sha = event.pull_request?.base?.sha;
  if (typeof sha !== "string" || !/^[a-f0-9]{40,64}$/i.test(sha)) throw new Error("invalid pull request base SHA");
  const show = (path: string) => execFileSync("git", ["show", sha + ":" + path], { cwd: root, env: gitEnvironment, maxBuffer: 1 << 30 });
  const config = show(".alint.yml").toString("utf8");
  const pinned = spawnSync("git", ["cat-file", "-e", sha + ":" + manifestRelative], { cwd: root, env: gitEnvironment });
  if (pinned.status === 0) return { config, manifest: show(manifestRelative).toString("utf8") };
  return { config, manifest: render(config, show) };
}

export function main(args: readonly string[]): number {
  const root = toplevel();
  const manifestPath = resolve(root, manifestRelative);
  const config = resolve(root, ".alint.yml");
  if (args.length === 1 && args[0] === "--write") {
    write(root, config, manifestPath);
    return 0;
  }
  try {
    const base = trustedBase(root, manifestPath);
    const problems = check(root, config, manifestPath, base.config, base.manifest);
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
