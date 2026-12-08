// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { check, write } from "./check-frozen-evidence";

const configText = `rules:
  - id: no-absolute-local-paths
    paths:
      exclude:
        - ".alint.yml"
        - "docs/a.json"
  - id: other
    paths:
      exclude:
        - "docs/ignored.json"
`;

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
  writeFileSync(config, configText.replace('        - "docs/a.json"\n', '        - "docs/a.json"\n        - "docs/b.json"\n'));
  expect(check(directory, config, manifest)).toEqual(["exempt but not pinned: docs/b.json"]);
}));

test("unquoted and single quoted exemptions are read", () => within((directory, config, manifest) => {
  writeFileSync(config, configText.replace('        - "docs/a.json"\n', "        - docs/a.json\n        - 'docs/b.json'\n        - docs/c.json # note\n"));
  expect(check(directory, config, manifest)).toEqual([
    "exempt but not pinned: docs/b.json",
    "exempt but not pinned: docs/c.json",
  ]);
}));

test("a symlink to pinned bytes is reported", () => within((directory, config, manifest) => {
  writeFileSync(join(directory, "docs/copy.json"), "{}");
  unlinkSync(join(directory, "docs/a.json"));
  symlinkSync("copy.json", join(directory, "docs/a.json"));
  expect(check(directory, config, manifest)).toEqual(["symlink: docs/a.json"]);
}));

test("pin without exemption is reported", () => within((directory, config, manifest) => {
  writeFileSync(config, configText.replace('        - "docs/a.json"\n', ""));
  expect(check(directory, config, manifest)).toEqual(["pinned but not exempt: docs/a.json"]);
}));
