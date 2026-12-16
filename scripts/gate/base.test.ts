// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { stepEnvironment } from "./main.ts"

async function git(root: string, ...args: string[]): Promise<void> {
  const child = Bun.spawn(["git", ...args], { cwd: root, stdout: "ignore", stderr: "ignore" })
  if (await child.exited !== 0) throw new Error(`git ${args.join(" ")} failed`)
}

describe("local gate base and environment handling", () => {
  test("passes the planner filter through the environment, never through shell text", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-filter-"))
    try {
      const hostile = `package(x)" ; touch ${join(root, "pwned")} ; echo "`
      const environment = stepEnvironment({ PATH: process.env.PATH }, "job", hostile)
      expect(environment.TEST_FILTER).toBe(hostile)
      const child = Bun.spawn(["sh", "-e", "-c", 'printf %s "($TEST_FILTER) and y"'], { env: environment, stdout: "pipe" })
      expect(await new Response(child.stdout).text()).toBe(`(${hostile}) and y`)
      expect(await Bun.file(join(root, "pwned")).exists()).toBe(false)
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("checks the merge base and builds the planner before planning", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-before-build-"))
    try {
      await git(root, "init", "--quiet", "--initial-branch=main")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "a"), "a")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "a")
      await git(root, "checkout", "--quiet", "--orphan", "other")
      await Bun.write(join(root, "b"), "b")
      await git(root, "add", "b")
      await git(root, "commit", "--quiet", "-m", "b")
      await git(root, "checkout", "--quiet", "main")
      await Bun.write(join(root, ".github/workflows/ci.yml"), "defaults:\n  run:\n    shell: bash\njobs:\n  probe:\n    steps:\n      - name: filter\n        run: printf '%s' \"$TEST_FILTER\"\n")
      await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
      const run = async (base: string) => {
        const gate = Bun.spawn([process.execPath, "--no-env-file", fileURLToPath(new URL("./main.ts", import.meta.url)), "--base", base, "--full-history"], {
          cwd: root,
          env: { PATH: process.env.PATH, CARGO_NET_OFFLINE: "true" },
          stdout: "pipe",
          stderr: "pipe",
        })
        const [stdout, stderr] = await Promise.all([new Response(gate.stdout).text(), new Response(gate.stderr).text()])
        return { code: await gate.exited, text: stdout + stderr }
      }
      const orphan = await run("other")
      expect(orphan.code).not.toBe(0)
      expect(orphan.text).toContain("shares no history")
      expect(orphan.text).not.toContain("build failed")
      const valid = await run("HEAD")
      expect(valid.code).not.toBe(0)
      expect(valid.text).toContain("build failed: build --locked -p velnor-ci")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  }, 120_000)

  test("passes only the resolved selected base to the embedded helper payload", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-helper-base-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "a"), "a")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "a")
      await Bun.write(join(root, ".github/workflows/ci.yml"), `defaults:
  run:
    shell: bash
jobs:
  lint-helper-gates:
    steps:
      - name: unrelated
        run: test -z "$VELNOR_HELPER_GATES_BASE"
      - name: helper
        run: bun --no-env-file --config=/dev/null -e "$VELNOR_HELPER_GATES_CI"
        env:
          VELNOR_HELPER_GATES_CI: console.log(process.env.VELNOR_HELPER_GATES_BASE)
`)
      await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
      const gate = Bun.spawn([process.execPath, "--no-env-file", fileURLToPath(new URL("./main.ts", import.meta.url)), "--job", "lint-helper-gates", "--base", "HEAD", "--full-history"], {
        cwd: root,
        env: { PATH: process.env.PATH, VELNOR_HELPER_GATES_BASE: "ambient-base-must-not-leak" },
        stdout: "pipe",
        stderr: "pipe",
      })
      const [stdout, stderr] = await Promise.all([new Response(gate.stdout).text(), new Response(gate.stderr).text()])
      expect(await gate.exited, stderr).toBe(0)
      const head = Bun.spawn(["git", "rev-parse", "HEAD"], { cwd: root, stdout: "pipe" })
      const sha = (await new Response(head.stdout).text()).trim()
      expect(await head.exited).toBe(0)
      expect(stdout).toContain(sha)
      expect(stdout).not.toContain("ambient-base-must-not-leak")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("runs the base-locked Bun installer locally with the resolved base and no workflow event", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-helper-bun-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "a"), "a")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "a")
      await Bun.write(join(root, ".github/workflows/ci.yml"), `defaults:
  run:
    shell: bash
jobs:
  lint-helper-gates:
    steps:
      - name: install bun
        run: bash --noprofile --norc -e -o pipefail -c "$VELNOR_HELPER_GATES_BUN"
        env:
          VELNOR_HELPER_GATES_BUN: echo "event=$VELNOR_HELPER_GATES_EVENT base=$VELNOR_HELPER_GATES_BASE pr=$VELNOR_HELPER_GATES_BASE_REF mg=$VELNOR_HELPER_GATES_MERGE_BASE_REF push=$VELNOR_HELPER_GATES_PUSH_BEFORE"
          VELNOR_HELPER_GATES_EVENT: \${{ github.event_name }}
          VELNOR_HELPER_GATES_BASE_REF: \${{ github.base_ref }}
          VELNOR_HELPER_GATES_MERGE_BASE_REF: \${{ github.event.merge_group.base_ref }}
          VELNOR_HELPER_GATES_PUSH_BEFORE: \${{ github.event.before }}
`)
      await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
      const gate = Bun.spawn([process.execPath, "--no-env-file", fileURLToPath(new URL("./main.ts", import.meta.url)), "--job", "lint-helper-gates", "--base", "HEAD", "--full-history"], {
        cwd: root,
        env: { PATH: process.env.PATH, VELNOR_HELPER_GATES_BASE: "ambient-base-must-not-leak" },
        stdout: "pipe",
        stderr: "pipe",
      })
      const [stdout, stderr] = await Promise.all([new Response(gate.stdout).text(), new Response(gate.stderr).text()])
      expect(await gate.exited, stderr).toBe(0)
      const head = Bun.spawn(["git", "rev-parse", "HEAD"], { cwd: root, stdout: "pipe" })
      const sha = (await new Response(head.stdout).text()).trim()
      expect(await head.exited).toBe(0)
      expect(stdout).toContain(`event=local base=${sha} pr= mg= push=\n`)
      expect(stdout).not.toContain("ambient-base-must-not-leak")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("reports an invalid base before any build and with a selected job", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-early-base-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "a"), "a")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "a")
      await Bun.write(join(root, ".github/workflows/ci.yml"), "defaults:\n  run:\n    shell: bash\njobs:\n  probe:\n    steps:\n      - name: helper\n        run: velnor-ci inputs audit\n      - name: gates\n        run: bash check.sh --base \"origin/${BASE_REF#refs/heads/}\"\n")
      await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
      for (const extra of [[], ["--job", "probe"]]) {
        const gate = Bun.spawn([process.execPath, "--no-env-file", fileURLToPath(new URL("./main.ts", import.meta.url)), "--base", "origin/mian", "--full-history", ...extra], {
          cwd: root,
          env: { PATH: process.env.PATH },
          stdout: "pipe",
          stderr: "pipe",
        })
        const stderr = await new Response(gate.stderr).text()
        expect(await gate.exited).not.toBe(0)
        expect(stderr).toContain("invalid --base: origin/mian does not name a commit")
      }
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })
})
