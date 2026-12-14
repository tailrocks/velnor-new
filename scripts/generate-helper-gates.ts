// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { REGISTRY_PATH, parseRegistry } from "./helper-gates-rules";
import { newestRenderer } from "./helper-gates-rust";

function rootOf(args: readonly string[]): string {
  const at = args.indexOf("--root");
  if (at === -1) return join(import.meta.dir, "..");
  const given = args[at + 1];
  if (given === undefined) throw new Error("--root needs a directory");
  return resolve(given);
}

function write(path: string, text: string): void {
  mkdirSync(dirname(path), { recursive: true });
  const temporary = `${path}.tmp-${process.pid}`;
  try {
    writeFileSync(temporary, text);
    renameSync(temporary, path);
  } finally {
    rmSync(temporary, { force: true });
  }
}

function generate(root: string): string[] {
  const source = join(root, REGISTRY_PATH);
  if (!existsSync(source)) throw new Error(`${REGISTRY_PATH} is missing under ${root}`);
  const rendered = newestRenderer().render(parseRegistry(readFileSync(source, "utf8"), REGISTRY_PATH));
  const changed: string[] = [];
  for (const [path, text] of rendered) {
    const target = join(root, path);
    if (existsSync(target) && readFileSync(target, "utf8") === text) continue;
    write(target, text);
    changed.push(path);
  }
  return changed;
}

try {
  const changed = generate(rootOf(process.argv.slice(2)));
  console.log(changed.length === 0 ? "helper gates: generated files are up to date" : `helper gates: wrote ${changed.join(", ")}`);
} catch (error) {
  console.error(`helper gates: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
}
