// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { join } from "node:path";

interface Allowlist {
  readonly paths?: readonly string[];
  readonly regexes?: readonly string[];
  readonly targetRules?: readonly string[];
}

const root = join(import.meta.dir, "..");

async function keyAllowlists(config: string): Promise<Set<string>> {
  const parsed = Bun.TOML.parse(await Bun.file(join(root, config)).text()) as {
    allowlists?: readonly Allowlist[];
  };
  const entries = (parsed.allowlists ?? []).filter((entry) => entry.targetRules?.includes("private-key"));
  return new Set(entries.map((entry) => JSON.stringify([entry.paths ?? [], entry.regexes ?? []])));
}

test("gitleaks and betterleaks allow the same private-key fixtures, by path and by content", async () => {
  const gitleaks = await keyAllowlists(".gitleaks.toml");
  const betterleaks = await keyAllowlists(".betterleaks.toml");
  expect(gitleaks.size).toBeGreaterThan(0);
  expect([...gitleaks].filter((entry) => !betterleaks.has(entry))).toEqual([]);
  expect([...betterleaks].filter((entry) => !gitleaks.has(entry))).toEqual([]);
});
