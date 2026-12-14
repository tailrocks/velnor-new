// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { expect, test } from "bun:test";
import { execFileSync, spawnSync } from "node:child_process";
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
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual([
    "frozen manifest differs from the base revision's pins",
    "changed: docs/a.json",
  ]);
}));

test("an emptied or replaced candidate manifest is reported while the evidence is unchanged", () => within((directory, config, manifest) => {
  const baseManifest = readFileSync(manifest, "utf8");
  const baseConfig = readFileSync(config, "utf8");
  writeFileSync(manifest, "");
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual(["frozen manifest differs from the base revision's pins"]);
  writeFileSync(manifest, "0".repeat(64) + "  docs/a.json\n");
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual(["frozen manifest differs from the base revision's pins"]);
  unlinkSync(manifest);
  expect(() => check(directory, config, manifest, baseConfig, baseManifest)).toThrow();
}));

const checker = join(import.meta.dir, "check-frozen-evidence.ts");

function git(directory: string, ...args: string[]): string {
  return execFileSync("git", args, { cwd: directory, encoding: "utf8", env: { ...process.env, GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@example.invalid", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@example.invalid" } }).trim();
}

function pullRequest(withManifest: boolean, body: (directory: string) => string | void): { status: number | null; stdout: string } {
  const directory = mkdtempSync(join(tmpdir(), "frozen-evidence-pr-"));
  try {
    mkdirSync(join(directory, "docs"));
    mkdirSync(join(directory, "scripts"));
    writeFileSync(join(directory, "docs/a.json"), "{}");
    writeFileSync(join(directory, ".alint.yml"), configText);
    git(directory, "init", "-q");
    if (withManifest) write(directory, join(directory, ".alint.yml"), join(directory, "scripts/frozen-evidence.sha256"));
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "base");
    const base = git(directory, "rev-parse", "HEAD");
    const named = body(directory);
    const head = named ?? git(directory, "rev-parse", "HEAD");
    const event = join(directory, "..", "event-" + base + ".json");
    writeFileSync(event, JSON.stringify({ pull_request: { base: { sha: base }, head: { sha: head } } }));
    const result = spawnSync("bun", ["run", checker], { cwd: directory, encoding: "utf8", env: { ...process.env, GITHUB_EVENT_NAME: "pull_request", GITHUB_EVENT_PATH: event } });
    rmSync(event, { force: true });
    return { status: result.status, stdout: result.stdout };
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test("a base without the manifest pins the base evidence and rejects an edit with a regenerated manifest", () => {
  const regenerate = (directory: string) => write(directory, join(directory, ".alint.yml"), join(directory, "scripts/frozen-evidence.sha256"));
  expect(pullRequest(false, regenerate).status).toBe(0);
  const edited = pullRequest(false, (directory) => {
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    regenerate(directory);
  });
  expect(edited.status).toBe(1);
  expect(edited.stdout).toContain("changed: docs/a.json");
});

test("a base with the manifest rejects an edit with a regenerated manifest and a replace ref cannot hide it", () => {
  const edited = pullRequest(true, (directory) => {
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    write(directory, join(directory, ".alint.yml"), join(directory, "scripts/frozen-evidence.sha256"));
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "head");
    const base = git(directory, "rev-parse", "HEAD~1");
    git(directory, "replace", base, "HEAD");
  });
  expect(edited.status).toBe(1);
  expect(edited.stdout).toContain("changed: docs/a.json");
  expect(pullRequest(true, () => {}).status).toBe(0);
});

test("pinned evidence follows the event head sha when checkout HEAD has moved", () => {
  const hidden = pullRequest(true, (directory) => {
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "head");
    const head = git(directory, "rev-parse", "HEAD");
    git(directory, "checkout", "-q", "--detach", "HEAD~1");
    return head;
  });
  expect(hidden.status).toBe(1);
  expect(hidden.stdout).toContain("docs/a.json");
  const accepted = pullRequest(true, (directory) => {
    const head = git(directory, "rev-parse", "HEAD");
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "other");
    git(directory, "checkout", "-q", "HEAD~1", "--", "docs/a.json");
    return head;
  });
  expect(accepted.status).toBe(0);
});

test("committed edited evidence is rejected when the worktree is restored to the pinned bytes", () => {
  const restored = pullRequest(true, (directory) => {
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "head");
    writeFileSync(join(directory, "docs/a.json"), "{}");
  });
  expect(restored.status).toBe(1);
  expect(restored.stdout).toContain("changed in HEAD: docs/a.json");
  expect(restored.stdout).not.toContain("changed: docs/a.json");
});

function runPinned(body: (directory: string, base: string) => { head: string | null; args?: string[] }): { status: number | null; stdout: string } {
  const directory = mkdtempSync(join(tmpdir(), "frozen-evidence-pr-"));
  try {
    mkdirSync(join(directory, "docs"));
    mkdirSync(join(directory, "scripts"));
    writeFileSync(join(directory, "docs/a.json"), "{}");
    writeFileSync(join(directory, ".alint.yml"), configText);
    git(directory, "init", "-q");
    write(directory, join(directory, ".alint.yml"), join(directory, "scripts/frozen-evidence.sha256"));
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "base");
    const base = git(directory, "rev-parse", "HEAD");
    const planned = body(directory, base);
    const event = join(directory, "..", "event-" + base + ".json");
    const pull = planned.head === null
      ? { pull_request: { base: { sha: base } } }
      : { pull_request: { base: { sha: base }, head: { sha: planned.head } } };
    writeFileSync(event, JSON.stringify(pull));
    const result = spawnSync("bun", ["run", checker, ...(planned.args ?? [])], { cwd: directory, encoding: "utf8", env: { ...process.env, GITHUB_EVENT_NAME: "pull_request", GITHUB_EVENT_PATH: event } });
    rmSync(event, { force: true });
    return { status: result.status, stdout: result.stdout };
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test("an explicit head sha rejects a committed edit when the event names the base", () => {
  const forged = runPinned((directory, base) => {
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "head");
    const head = git(directory, "rev-parse", "HEAD");
    writeFileSync(join(directory, "docs/a.json"), "{}");
    return { head: base, args: ["--head", head] };
  });
  expect(forged.status).toBe(1);
  expect(forged.stdout).toContain("changed in HEAD: docs/a.json");
});

test("an explicit clean pin sha is accepted when the event names the edited commit", () => {
  const accepted = runPinned((directory, base) => {
    writeFileSync(join(directory, "docs/a.json"), '{"path": "edited"}');
    git(directory, "add", "-A");
    git(directory, "commit", "-q", "-m", "head");
    const edited = git(directory, "rev-parse", "HEAD");
    writeFileSync(join(directory, "docs/a.json"), "{}");
    return { head: edited, args: ["--head", base] };
  });
  expect(accepted.status).toBe(0);
});

test("a pull request without a head sha fails closed", () => {
  const closed = runPinned(() => ({ head: null }));
  expect(closed.status).toBe(1);
  expect(closed.stdout).not.toContain("changed");
  expect(closed.stdout).not.toContain("docs/a.json");
});

test("duplicate keys, merge keys, aliases and unsupported layouts in a protected rule fail closed", () => {
  const rule = (paths: string) => "rules:\n" +
    "  - id: no-absolute-local-paths\n" +
    "    kind: file_content_forbidden\n" +
    paths +
    "  - id: no-local-temp-paths\n" +
    "    kind: file_content_forbidden\n" +
    "    paths:\n      include: [\"**/*.md\"]\n      exclude: [\".alint.yml\"]\n";
  const block = "    paths:\n      include: [\"**/*\"]\n      exclude: [\".alint.yml\", \"docs/a.json\"]\n";
  expect([...exemptPaths(rule(block))]).toEqual(["docs/a.json"]);
  const refused: Record<string, [string, string]> = {
    "duplicate block key": [block + "      exclude: [\".alint.yml\"]\n", "duplicate key exclude"],
    "duplicate flow key": ["    paths: { include: [\"**/*\"], exclude: [\".alint.yml\", \"docs/a.json\"], exclude: [\".alint.yml\"] }\n", "duplicate key exclude"],
    "duplicate rule key": [block + "    kind: other\n", "duplicate key kind"],
    "merge key": ["    <<: { paths: { exclude: [\".alint.yml\"] } }\n", "not a key or a sequence item"],
    "quoted merge key": [block + "    \"<<\": {}\n", "merge key"],
    "alias": [block + "    other: *base\n", "Unresolved alias"],
    "anchor": [block + "    other: &base 1\n", "anchor, alias, tag or block scalar"],
    "block scalar": [block + "    other: |\n      text\n", "anchor, alias, tag or block scalar"],
    "multi-line flow": ["    paths:\n      include: [\"**/*\"]\n      exclude: [\".alint.yml\",\n        \"docs/a.json\"]\n", "multi-line flow collection"],
  };
  for (const [name, [paths, message]] of Object.entries(refused)) {
    expect(() => exemptPaths(rule(paths)), name).toThrow(message);
  }
  expect(() => exemptPaths(rule(block) + "rules:\n  - id: x\n")).toThrow("duplicate top-level key rules");
});

test("protected patterns and levels are fixed and rule messages may change", () => within((directory, config, manifest) => {
  const baseConfig = readFileSync(config, "utf8").replaceAll("kind: file_content_forbidden\n", "kind: file_content_forbidden\n    pattern: 'sample'\n    message: sample\n");
  const baseManifest = readFileSync(manifest, "utf8");
  writeFileSync(config, baseConfig.replaceAll("message: sample", "message: clarified"));
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual([]);
  writeFileSync(config, baseConfig.replaceAll("pattern: 'sample'", "pattern: 'changed'").replaceAll("message: sample", "message: clarified"));
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual([
    "protected lint changed: no-absolute-local-paths",
    "protected lint changed: no-local-temp-paths",
  ]);
  writeFileSync(config, baseConfig.replaceAll("message: sample", "message: sample\n    level: warning"));
  expect(check(directory, config, manifest, baseConfig, baseManifest)).toEqual([
    "protected lint changed: no-absolute-local-paths",
    "protected lint changed: no-local-temp-paths",
  ]);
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
