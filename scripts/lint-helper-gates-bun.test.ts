// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Repo } from "./helper-gates-repo.testlib";
import { disposeAll, track } from "./helper-gates-harness.testlib";

setDefaultTimeout(180_000);
const temps: string[] = [];
afterAll(() => {
  disposeAll();
  for (const path of temps) rmSync(path, { recursive: true, force: true });
});

const ROOT = join(import.meta.dir, "..");
const SCRIPT = readFileSync(join(ROOT, "crates/velnor-render/src/helper_gates_bun.sh"), "utf8");
const REAL_LOCK = readFileSync(join(ROOT, "mise.lock"), "utf8");
const FAKE_MISE = '#!/usr/bin/env bash\n{\n  printf "cwd=%s\\n" "$PWD"\n  printf "args=%s\\n" "$*"\n  env | grep "^MISE_" | sort\n  printf "toml<<\\n%s\\n>>\\n" "$(cat mise.toml)"\n  printf "lock<<\\n%s\\n>>\\n" "$(cat mise.lock)"\n} >> "$TMPDIR/mise.log"\n[ ! -e "$TMPDIR/fake-mise-fails" ] || exit 1\nif [[ " $* " == *" where "* ]]; then\n  mkdir -p "$TMPDIR/fake-install/bin"\n  printf "#!/bin/sh\\n" > "$TMPDIR/fake-install/bin/bun"\n  chmod +x "$TMPDIR/fake-install/bin/bun"\n  printf "%s\\n" "$TMPDIR/fake-install"\nfi\n';

function lexists(path: string): boolean {
  try {
    lstatSync(path);
    return true;
  } catch {
    return false;
  }
}

function lock(version: string, checksum: string, platform = "linux-x64"): string {
  return `[[tools.bun]]\nversion = "${version}"\nbackend = "core:bun"\n\n[tools.bun."platforms.${platform}"]\nchecksum = "sha256:${checksum}"\nurl = "https://example.invalid/bun.zip"\n`;
}

const BASE_LOCK = lock("1.4.5", "a".repeat(64));
const CANDIDATE_LOCK = lock("9.9.9", "b".repeat(64));

type Setup = { readonly repo: Repo; readonly base: string; readonly temp: string; readonly bin: string; readonly log: string; readonly failing: string };

function setup(baseLock: string | null = BASE_LOCK): Setup {
  const repo = track(new Repo());
  repo.write("README.md", "base\n");
  if (baseLock !== null) repo.write("mise.lock", baseLock);
  const base = repo.commit("base");
  repo.withOrigin(base);
  repo.write("mise.lock", CANDIDATE_LOCK);
  repo.commit("candidate");
  const temp = mkdtempSync(join(realpathSync(tmpdir()), "helper-gates-bun-"));
  temps.push(temp);
  const bin = join(temp, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "mise"), FAKE_MISE);
  chmodSync(join(bin, "mise"), 0o755);
  return { repo, base, temp, bin, log: join(temp, "runner-temp", "mise.log"), failing: join(temp, "runner-temp", "fake-mise-fails") };
}

function run(s: Setup, env: Record<string, string>, real = false): { code: number; stdout: string; stderr: string; mise: string; linked: boolean } {
  const runnerTemp = join(s.temp, "runner-temp");
  mkdirSync(runnerTemp, { recursive: true });
  if (env.FAKE_MISE_FAILS === "1") writeFileSync(s.failing, "");
  const child = Bun.spawnSync(["bash", "--noprofile", "--norc", "-e", "-o", "pipefail", "-c", SCRIPT], {
    cwd: s.repo.dir,
    env: {
      PATH: real ? (process.env.PATH ?? "") : `${s.bin}:${process.env.PATH ?? ""}`,
      HOME: s.temp,
      RUNNER_TEMP: runnerTemp,
      VELNOR_HELPER_GATES_EVENT: "pull_request",
      VELNOR_HELPER_GATES_BASE_REF: "main",
      VELNOR_HELPER_GATES_MERGE_BASE_REF: "",
      VELNOR_HELPER_GATES_PUSH_BEFORE: "",
      ...Object.fromEntries(Object.entries(env).filter(([name]) => name !== "FAKE_MISE_FAILS")),
    },
    stdout: "pipe",
    stderr: "pipe",
  });
  return {
    code: child.exitCode,
    stdout: child.stdout.toString(),
    stderr: child.stderr.toString(),
    mise: existsSync(s.log) ? readFileSync(s.log, "utf8") : "",
    linked: lexists(join(runnerTemp, "helper-gates-bun", "bun")),
  };
}

function refused(outcome: ReturnType<typeof run>, message: string): void {
  expect(outcome.code).not.toBe(0);
  expect(outcome.stderr).toContain(message);
  expect(outcome.mise).toBe("");
  expect(outcome.linked).toBe(false);
}

describe("F1: the Bun the helper gates run is the one the base commit locks, with its checksums enforced", () => {
  test("B-1 mise installs from the base mise.lock, never the candidate one, in a config-free directory", () => {
    const s = setup();
    const outcome = run(s, {});
    expect(outcome.code).toBe(0);
    const runnerTemp = join(s.temp, "runner-temp", "helper-gates-bun");
    expect(outcome.mise).toContain(`cwd=${runnerTemp}`);
    expect(outcome.mise).toContain("args=--no-hooks install bun@1.4.5");
    expect(outcome.mise).toContain("toml<<\n[tools]\nbun = \"1.4.5\"\n>>");
    expect(outcome.mise).toContain(BASE_LOCK.trim());
    expect(outcome.mise).not.toContain("9.9.9");
    expect(outcome.mise).not.toContain("b".repeat(64));
    expect(outcome.mise).toContain("MISE_LOCKED=1");
    expect(outcome.mise).toContain(`MISE_CEILING_PATHS=${runnerTemp}`);
    expect(outcome.mise).toContain(`MISE_GLOBAL_CONFIG_FILE=${runnerTemp}/empty.toml`);
    expect(outcome.mise).toContain(`MISE_SYSTEM_CONFIG_FILE=${runnerTemp}/empty.toml`);
    expect(outcome.mise).not.toContain("MISE_NO_CONFIG");
    expect(outcome.mise).toContain("args=--no-hooks where bun@1.4.5");
    expect(realpathSync(join(runnerTemp, "bun"))).toBe(join(s.temp, "runner-temp", "fake-install", "bin", "bun"));
    expect(outcome.stdout).toContain(`Bun 1.4.5 from the mise.lock of ${s.base}`);
  });

  test("B-2 a tag named like the remote base branch does not shadow it", () => {
    const s = setup();
    s.repo.git("tag", "origin/main", "HEAD");
    const outcome = run(s, {});
    expect(outcome.code).toBe(0);
    expect(outcome.mise).toContain("bun@1.4.5");
    expect(outcome.mise).not.toContain("9.9.9");
  });

  test("B-3 a base lock without exactly one numeric Bun release installs nothing", () => {
    const cases: ReadonlyArray<readonly [string, string | null]> = [
      ["no Bun entry", '[[tools.node]]\nversion = "22.0.0"\nbackend = "core:node"\n'],
      ["two Bun entries", `${lock("1.4.5", "a".repeat(64))}\n${lock("1.4.6", "c".repeat(64))}`],
      ["a path spec", lock("path:/home/runner/work/payload", "a".repeat(64))],
      ["a prerelease", lock("1.4.5-canary", "a".repeat(64))],
      ["a partial version", lock("1.4", "a".repeat(64))],
      ["no lock file", null],
    ];
    for (const [label, text] of cases) {
      const s = setup(text);
      if (text === null) {
        s.repo.git("rm", "-q", "--cached", "mise.lock");
      }
      const outcome = run(s, {});
      expect(outcome.code, label).not.toBe(0);
      expect(outcome.stderr, label).toContain("helper gates:");
      expect(outcome.mise, label).toBe("");
      expect(outcome.linked, label).toBe(false);
    }
  });

  test("B-4 a failed install links no Bun", () => {
    const s = setup();
    const outcome = run(s, { FAKE_MISE_FAILS: "1" });
    expect(outcome.code).not.toBe(0);
    expect(outcome.stderr).toContain(`cannot install Bun 1.4.5 from the mise.lock of ${s.base}`);
    expect(outcome.linked).toBe(false);
  });

  test("B-5 every event names its base, and what it cannot name is refused", () => {
    const s = setup();
    const merged = run(s, { VELNOR_HELPER_GATES_EVENT: "merge_group", VELNOR_HELPER_GATES_MERGE_BASE_REF: "refs/heads/main", VELNOR_HELPER_GATES_BASE_REF: "" });
    expect(merged.code).toBe(0);
    expect(merged.stdout).toContain(s.base);
    refused(run(setup(), { VELNOR_HELPER_GATES_EVENT: "merge_group", VELNOR_HELPER_GATES_MERGE_BASE_REF: "main" }), "no base_ref");
    refused(run(setup(), { VELNOR_HELPER_GATES_EVENT: "pull_request", VELNOR_HELPER_GATES_BASE_REF: "" }), "names no base branch");
    refused(run(setup(), { VELNOR_HELPER_GATES_BASE_REF: "a..b" }), "not a valid ref");
    refused(run(setup(), { VELNOR_HELPER_GATES_EVENT: "pull_request_target" }), "unsupported event");
    refused(run(setup(), { VELNOR_HELPER_GATES_EVENT: "push", VELNOR_HELPER_GATES_PUSH_BEFORE: "not-a-sha" }), "no before commit");
    for (const event of ["schedule", "workflow_dispatch"]) {
      const head = setup();
      const outcome = run(head, { VELNOR_HELPER_GATES_EVENT: event });
      expect(outcome.code, event).toBe(0);
      expect(outcome.mise, event).toContain("bun@9.9.9");
    }
    const local = run(s, { VELNOR_HELPER_GATES_EVENT: "local", VELNOR_HELPER_GATES_BASE: s.base });
    expect(local.code, local.stderr).toBe(0);
    expect(local.mise).toContain("bun@1.4.5");
    expect(local.stdout).toContain(s.base);
    refused(run(setup(), { VELNOR_HELPER_GATES_EVENT: "local" }), "needs VELNOR_HELPER_GATES_BASE");
    const created = run(setup(), { VELNOR_HELPER_GATES_EVENT: "push", VELNOR_HELPER_GATES_PUSH_BEFORE: "0".repeat(40) });
    expect(created.code).toBe(0);
    expect(created.mise).toContain("bun@9.9.9");
    const pushed = setup();
    const before = pushed.base;
    const outcome = run(pushed, { VELNOR_HELPER_GATES_EVENT: "push", VELNOR_HELPER_GATES_PUSH_BEFORE: before });
    expect(outcome.code, outcome.stderr).toBe(0);
    expect(outcome.mise).toContain("bun@1.4.5");
  });
});

describe("F1 against the real mise in locked mode", () => {
  test("B-6 an install the base lock cannot verify for this platform is refused before any download", () => {
    const hasMise = Bun.spawnSync(["mise", "--version"], { stdout: "pipe", stderr: "pipe" }).exitCode === 0;
    expect(hasMise).toBe(true);
    const s = setup(lock("1.4.5", "a".repeat(64), "windows-x64"));
    const outcome = run(s, { HTTPS_PROXY: "http://127.0.0.1:9" }, true);
    expect(outcome.code).not.toBe(0);
    expect(outcome.stderr).toContain("cannot install Bun 1.4.5 from the mise.lock of");
    expect(outcome.stderr + outcome.stdout).toContain("No lockfile URL found for bun@1.4.5");
    expect(outcome.linked).toBe(false);
  });
});

const liveMise = test.skipIf(process.env.VELNOR_LIVE_MISE_TESTS !== "1");

describe("F1 against the real mise and the real Bun release", () => {
  liveMise("B-7 the pinned checksum installs Bun, and a tampered checksum fails the install and links nothing", () => {
    const good = setup(REAL_LOCK);
    const installed = run(good, {}, true);
    expect(installed.code, installed.stderr).toBe(0);
    const version = /Bun (\d+\.\d+\.\d+) from/.exec(installed.stdout)?.[1] ?? "";
    const ran = Bun.spawnSync([join(good.temp, "runner-temp", "helper-gates-bun", "bun"), "--version"], { stdout: "pipe", stderr: "pipe" });
    expect(ran.stdout.toString().trim()).toBe(version);

    const tampered = setup(REAL_LOCK.replace(/(checksum = "sha256:)[0-9a-f]{64}/g, "$1" + "0".repeat(64)));
    const refusedInstall = run(tampered, {}, true);
    expect(refusedInstall.code).not.toBe(0);
    expect(refusedInstall.linked).toBe(false);
    expect(refusedInstall.stderr + refusedInstall.stdout).toContain("Checksum mismatch");
  });
});
