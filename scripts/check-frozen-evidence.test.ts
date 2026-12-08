// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { check, exemptPaths, write } from "./check-frozen-evidence";

const configText = "rules:\n" +
  "  - id: no-absolute-local-paths\n" +
  "    kind: file_content_forbidden\n" +
  "    paths:\n" +
  "      include: [\"**/*\"]\n" +
  "      exclude: [\".alint.yml\", \"docs/a.json\"]\n" +
  "  - id: no-local-temp-paths\n" +
  "    kind: file_content_forbidden\n" +
  "    paths:\n" +
  "      include: [\"**/*.md\"]\n" +
  "      exclude: [\".alint.yml\", \"docs/a.json\"]\n";

function within(body: (directory: string, config: string, manifest: string) => void): void {
  const directory = mkdtempSync(join(tmpdir(), "frozen-evidence-"));
  try {
    mkdirSync(join(directory, "docs"));
    writeFileSync(join(directory, "docs/a.json"), "{}");
    const config = join(directory, ".alint.yml");
    writeFileSync(config, configText);
    const manifest = join(directory, "manifest");
    write(directory, config, manifest);
    body(directory, config, manifest);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test("untouched evidence passes", () => within((directory, config, manifest) => {
  expect(check(directory, config, manifest)).toEqual([]);
}));

test("edited evidence is reported", () => within((directory, config, manifest) => {
  writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
  expect(check(directory, config, manifest)).toEqual(["changed: docs/a.json"]);
}));

test("deleted evidence is reported", () => within((directory, config, manifest) => {
  unlinkSync(join(directory, "docs/a.json"));
  expect(check(directory, config, manifest)).toEqual(["missing: docs/a.json"]);
}));

test("new exemption without pin is reported", () => within((directory, config, manifest) => {
  writeFileSync(config, configText.replaceAll('exclude: [".alint.yml", "docs/a.json"]', 'exclude: [".alint.yml", "docs/a.json", "docs/b.json"]'));
  expect(check(directory, config, manifest)).toEqual(["exempt but not pinned: docs/b.json"]);
}));

test("a symlink to pinned bytes is reported", () => within((directory, config, manifest) => {
  writeFileSync(join(directory, "docs/copy.json"), "{}");
  unlinkSync(join(directory, "docs/a.json"));
  symlinkSync("copy.json", join(directory, "docs/a.json"));
  expect(check(directory, config, manifest)).toEqual(["symlink: docs/a.json"]);
}));

test("pin without exemption is reported", () => within((directory, config, manifest) => {
  writeFileSync(config, configText.replaceAll('exclude: [".alint.yml", "docs/a.json"]', 'exclude: [".alint.yml"]'));
  expect(check(directory, config, manifest)).toEqual(["pinned but not exempt: docs/a.json"]);
}));

test("edited evidence remains rejected after regenerating the candidate manifest", () => within((directory, config, manifest) => {
  const baseManifest = readFileSync(manifest, "utf8");
  const baseConfig = readFileSync(config, "utf8");
  writeFileSync(join(directory, "docs/a.json"), JSON.stringify({ path: "/" + "home/" + "private" }));
  write(directory, config, manifest);
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual(["changed: docs/a.json"]);
}));

test("flow-style YAML exclusions are parsed and a removed protected lint fails closed", () => within((directory, config, manifest) => {
  const flowConfig = "rules:\n" +
    "  - id: no-absolute-local-paths\n" +
    "    kind: file_content_forbidden\n" +
    "    paths: { include: [\"**/*\"], exclude: [\".alint.yml\", \"docs/a.json\"] }\n" +
    "  - id: no-local-temp-paths\n" +
    "    kind: file_content_forbidden\n" +
    "    paths: { include: [\"**/*.md\"], exclude: [\".alint.yml\", \"docs/a.json\"] }\n";
  writeFileSync(config, flowConfig);
  expect([...exemptPaths(flowConfig)]).toEqual(["docs/a.json"]);
  const baseManifest = readFileSync(manifest, "utf8");
  const changedExclusions = flowConfig.replaceAll('exclude: [".alint.yml", "docs/a.json"]', 'exclude: [".alint.yml"]');
  writeFileSync(config, changedExclusions);
  expect(check(directory, config, manifest, flowConfig, baseManifest)).toEqual([
    "protected lint changed: no-absolute-local-paths",
    "protected lint changed: no-local-temp-paths",
  ]);
  const ignored = "ignore: [\"docs/**\"]\n" + flowConfig;
  writeFileSync(config, ignored);
  expect(check(directory, config, manifest, flowConfig, baseManifest)).toEqual(["global lint ignores changed"]);
  const removed = flowConfig.replace("  - id: no-local-temp-paths", "  - id: removed");
  writeFileSync(config, removed);
  expect(() => check(directory, config, manifest, flowConfig, baseManifest)).toThrow("missing protected lint rule: no-local-temp-paths");
}));
