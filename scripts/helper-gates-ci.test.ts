// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "..");
const read = (path: string): string => readFileSync(join(ROOT, path), "utf8");

type Step = { name?: string; run?: string; env?: Record<string, string> };
type Job = { name?: string; if?: string; "runs-on"?: unknown; needs?: string[]; steps: Step[]; env?: Record<string, string> };
type Workflow = { env?: Record<string, string>; jobs: Record<string, Job> };

const ci = Bun.YAML.parse(read(".github/workflows/ci.yml")) as Workflow;
const checks = Bun.YAML.parse(read(".github/workflows/repository-checks.yml")) as Workflow;
const doc = read("docs/implemented/ci-maintenance/repo-verification.md");

const gateSpec = (): string => {
  const step = ci.jobs.required?.steps.find((candidate) => candidate.env?.GATE_SPEC !== undefined);
  return step?.env?.GATE_SPEC ?? "";
};
const specOf = (job: string): string => new RegExp(`--job ${job}=(\\S+)`).exec(gateSpec())?.[1] ?? "";

describe("rule 5: the helper gates block Required", () => {
  test("T5-1 ci.yml isolates Bun and runs the base verdict before candidate suites", () => {
    const job = ci.jobs["lint-helper-gates"];
    expect(job?.name).toBe("Helper gates");
    const base = job?.steps.findIndex((step) => step.env?.VELNOR_HELPER_GATES_CI !== undefined) ?? -1;
    const tests = job?.steps.findIndex((step) => step.name === "Run the helper-gate regression suites") ?? -1;
    expect(base).toBeGreaterThanOrEqual(0);
    expect(tests).toBeGreaterThan(base);
    const install = job?.steps.findIndex((step) => step.name === "Install the Bun the base commit locks") ?? -1;
    expect(install).toBeGreaterThanOrEqual(0);
    expect(install).toBeLessThan(base);
    expect(job?.steps[install]?.env?.VELNOR_HELPER_GATES_BUN).toContain("MISE_LOCKED=1");
    const run = job?.steps[base]?.run ?? "";
    expect(run.startsWith('"$RUNNER_TEMP/helper-gates-bun/bun" --no-env-file --config=/dev/null')).toBe(true);
    expect(run).not.toContain("mise");
    expect(run).not.toContain("bun@1.");
    expect(job?.steps[tests]?.run?.startsWith('PATH="$RUNNER_TEMP/helper-gates-bun:$PATH" "$RUNNER_TEMP/helper-gates-bun/bun" --no-env-file --config=/dev/null')).toBe(true);
    expect(job?.steps[tests]?.run).toContain("test ./scripts/*helper-gates*.test.ts");
  });

  test("T5-2 Required needs the job and its gate condition has the form of the other always-on lints", () => {
    expect(ci.jobs.required?.needs).toContain("lint-helper-gates");
    expect(specOf("lint-helper-gates")).toBe(specOf("lint-alint"));
  });

  test("T5-3 repository-checks.yml has no helper-gates job and no two jobs share the check name", () => {
    expect(checks.jobs["helper-gates"]).toBeUndefined();
    const names = [...Object.values(ci.jobs), ...Object.values(checks.jobs)].map((job) => job.name).filter((name) => name === "Helper gates");
    expect(names).toEqual(["Helper gates"]);
  });

  test("T5-4 the job runs for every event the always-on lints run for, and on the same runners", () => {
    const job = ci.jobs["lint-helper-gates"];
    expect(job?.if).toBeDefined();
    expect(job?.if).toBe(ci.jobs["lint-alint"]?.if);
    expect(job?.["runs-on"]).toBe(ci.jobs["lint-alint"]?.["runs-on"]);
  });

  test("T5-5 the local task runs every suite, and no candidate-owned stanza or input list gates the job", () => {
    const mise = Bun.TOML.parse(read("mise.toml")) as { tools: Record<string, unknown>; tasks: Record<string, { run: string | string[] }> };
    const run = ([] as string[]).concat(mise.tasks["lint-helper-gates"]?.run ?? []).join("\n");
    expect(mise.tools.bun).toBeDefined();
    expect(run).toContain("git fetch --force --tags");
    const suites = readdirSync(join(ROOT, "scripts")).filter((file) => file.endsWith(".test.ts") && file.includes("helper-gates"));
    expect(suites.length).toBeGreaterThanOrEqual(9);
    const lines = run.split("\n");
    expect(lines.at(-2)?.startsWith("bun --no-env-file --config=/dev/null test ")).toBe(true);
    expect(lines.at(-2)?.split(" ").slice(4).sort()).toEqual(suites.map((suite) => `./scripts/${suite}`).sort());
    expect(lines.at(-1)).toBe("bun --no-env-file --config=/dev/null scripts/run-helper-gates.ts");
    expect(run).not.toContain("bun scripts/");
    expect(run).not.toContain("check-helper-gates.ts");
    const config = Bun.TOML.parse(read(".velnor/rust-ci.toml")) as { lint: Record<string, unknown>[] };
    expect(config.lint.find((lint) => lint.id === "helper-gates")).toBeUndefined();
  });

  test("T5-6 the documented local command remains the local task", () => {
    expect(doc).toContain("| `lint-helper-gates` | `mise run lint-helper-gates` |");
    expect(doc).not.toContain("`helper-gates` job in `repository-checks.yml`");
  });
});

describe("rule 8: the rationale names the boundary that holds", () => {
  test("T8-1 the doc names the approval policy, a read-only token and no persisted credentials, and no false claim", () => {
    expect(doc).toContain("fork-contributor approval policy");
    expect(doc).toContain("`contents: read`");
    expect(doc).toContain("`persist-credentials: false`");
    expect(doc).not.toContain("never runs a fork's code");
    expect(checks.env?.MISE_NO_CONFIG).toBe("1");
    expect(JSON.stringify(checks.jobs)).not.toContain("MISE_NO_CONFIG");
  });

  test("T8-2 the doc states the residual risks", () => {
    const section = (doc.split("### Residual risks of the Helper gates job")[1] ?? "").split("\n## ")[0] ?? "";
    expect(section).toContain("can edit `lint-helper-gates` out of `Required`");
    expect(section).toContain("(#3789)");
    expect(section).toContain("launcher and its import closure");
    expect(section).toContain("resolved base commit");
    expect(section).not.toContain("edit the mise task or the launcher");
    expect(section).not.toContain("can define a task named `lint-helper-gates`");
    expect(section).toContain("does not pin the Linux mise binary digest");
    expect(section).toContain("fork pull requests run this job on GitHub-hosted runners");
    expect(section).toContain("visibility");
    expect(section).toContain("#3770");
    expect(section).toContain("RUSTFLAGS");
    expect(section).toContain("rustc-wrapper");
    expect(section).toContain("typed launcher and checker");
    expect(section).toContain("previous three-file checker");
    expect(section).toContain("two steps");
    expect(section).toContain("PR-A");
    expect(section).toContain("PR-B");
    expect(section).toContain("mise run generate-helper-gates");
    expect(section).not.toMatch(/override/i);
  });

  test("T8-4 the doc states the guarantee exactly and names build-time code as one residual", () => {
    const section = (doc.split("### Residual risks of the Helper gates job")[1] ?? "").split("\n## ")[0] ?? "";
    expect(doc).toContain("The committed gate sources equal the TSV, and velnor-model's own module graph and manifest are fixed. How the build consumes those sources is review-protected.");
    expect(doc).not.toContain("What the checker bounds is the value that");
    expect(doc).not.toContain("The build environment is outside the checks");
    for (const text of ["Build-time code", "build scripts", "proc macros", "path and git dependencies", "`.cargo/config`", "rustc-wrapper", "RUSTFLAGS", "CARGO_*", "a gate change", "`--locked`", "velnor-shim"]) expect(section).toContain(text);
    expect(doc).toContain("`Cargo.lock`");
    expect(doc).toContain("`.gitattributes`");
  });

  test("T8-3 the doc names module-path redirection in the consumer crates as a residual and claims no more than the checker does", () => {
    const section = (doc.split("### Residual risks of the Helper gates job")[1] ?? "").split("\n## ")[0] ?? "";
    for (const text of ["module-path", "`#[path]`", "`cfg_attr`", "`include!`", "`[lib]`", "`[[bin]]`", "`build.rs`", "macros", "velnor-gen", "velnor-rust", "velnor-render", "a gate change"]) expect(section).toContain(text);
    for (const text of ["velnor-ci", "`build =`"]) expect(section).toContain(text);
    expect(doc).not.toContain("other crates use these freely");
    expect(doc).not.toContain("The wiring is checked exactly");
    expect(doc).toContain("`crates/velnor-model/src/lib.rs`, which fixes the module graph of velnor-model");
  });
});
