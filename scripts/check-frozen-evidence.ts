// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const manifestPath = resolve(dirname(fileURLToPath(import.meta.url)), "frozen-evidence.sha256");
const rules = new Set(["no-absolute-local-paths", "no-local-temp-paths"]);
const exemption = /^ {8}-\s+(?:"([^"]+)"|'([^']+)'|([^\s#'"][^#]*?))\s*(?:#.*)?$/;

export function exemptPaths(config: string): Set<string> {
  const paths = new Set<string>();
  let rule: string | undefined;
  for (const line of config.split(/\r?\n/)) {
    if (line.startsWith("  - id: ")) rule = line.slice("  - id: ".length).trim();
    const found = exemption.exec(line);
    if (found && rule !== undefined && rules.has(rule)) {
      const path = found[1] ?? found[2] ?? found[3];
      if (path !== undefined && path !== ".alint.yml") paths.add(path);
    }
  }
  return paths;
}

function digest(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

function load(manifest: string): Map<string, string> {
  const entries = new Map<string, string>();
  for (const line of readFileSync(manifest, "utf8").split(/\r?\n/)) {
    if (!line) continue;
    const separator = line.indexOf("  ");
    if (separator < 0) throw new Error(`Invalid manifest line: ${line}`);
    entries.set(line.slice(separator + 2), line.slice(0, separator));
  }
  return entries;
}

export function check(directory: string, config: string, manifest: string): string[] {
  const exempt = exemptPaths(readFileSync(config, "utf8"));
  const pinned = load(manifest);
  const problems: string[] = [];
  for (const path of [...exempt].sort()) if (!pinned.has(path)) problems.push(`exempt but not pinned: ${path}`);
  for (const path of [...pinned.keys()].sort()) if (!exempt.has(path)) problems.push(`pinned but not exempt: ${path}`);
  for (const path of [...exempt].filter((item) => pinned.has(item)).sort()) {
    const target = resolve(directory, path);
    try {
      const metadata = lstatSync(target, { throwIfNoEntry: false });
      if (metadata === undefined) {
        problems.push(`missing: ${path}`);
      } else {
        if (metadata.isSymbolicLink()) problems.push(`symlink: ${path}`);
        else if (!metadata.isFile()) problems.push(`missing: ${path}`);
        else if (digest(target) !== pinned.get(path)) problems.push(`changed: ${path}`);
      }
    } catch (error: unknown) {
      if (error instanceof Error && "code" in error && error.code === "ENOENT") problems.push(`missing: ${path}`);
      else throw error;
    }
  }
  return problems;
}

export function write(directory: string, config: string, manifest: string): void {
  const lines = [...exemptPaths(readFileSync(config, "utf8"))].sort().map((path) => `${digest(resolve(directory, path))}  ${path}`);
  writeFileSync(manifest, `${lines.join("\n")}\n`);
}

export function main(args: readonly string[]): number {
  const config = resolve(root, ".alint.yml");
  if (args.length === 1 && args[0] === "--write") {
    write(root, config, manifestPath);
    return 0;
  }
  const problems = check(root, config, manifestPath);
  for (const problem of problems) process.stdout.write(`${problem}\n`);
  if (problems.length > 0) {
    process.stdout.write(`${problems.length} frozen evidence problem(s): an exempt evidence file must stay byte-identical to scripts/${manifestPath.split("/").at(-1)}\n`);
    return 1;
  }
  return 0;
}

if (import.meta.main) process.exit(main(process.argv.slice(2)));
