// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { copyFile, mkdir, mkdtemp } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"

const repository = join(import.meta.dir, "../..")
const gate = fileURLToPath(new URL("./main.ts", import.meta.url))
const lane = "rust-lane-local-mode"
const laneTest = "Test (features: local-mode)"
const laneSteps = [
  "Check that Docker answers",
  laneTest,
  "Test lane guard (features: local-mode)",
  "velnor-ci inputs audit --root .",
]
const fixturePaths = [".gitignore", ".github", ".velnor", ".config", "Cargo.toml", "Cargo.lock", "mise.toml", "mise.lock", "crates", "scripts"]

async function run(command: string[], cwd: string, env: Record<string, string | undefined> = process.env): Promise<{ code: number; stdout: string; stderr: string }> {
  const child = Bun.spawn(command, { cwd, env, stdout: "pipe", stderr: "pipe" })
  const [stdout, stderr] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()])
  return { code: await child.exited, stdout, stderr }
}

describe("package guards against the real velnor-ci planner", () => {
  let fixture = ""
  let base = ""

  async function git(...args: string[]): Promise<string> {
    const result = await run(["git", ...args], fixture)
    if (result.code !== 0) throw new Error(`git ${args.join(" ")} failed`)
    return result.stdout.trim()
  }

  async function dryRun(path: string): Promise<string[]> {
    await Bun.write(join(fixture, path), `${await Bun.file(join(fixture, path)).text()}\n`)
    await git("commit", "--quiet", "--all", "-m", "change")
    const result = await run([process.execPath, "--no-env-file", gate, "--dry-run", "--job", lane, "--base", base, "--full-history"], fixture, { PATH: process.env.PATH, HOME: process.env.HOME, MISE_TRUSTED_CONFIG_PATHS: process.env.MISE_TRUSTED_CONFIG_PATHS })
    await git("reset", "--quiet", "--hard", base)
    expect(result.code, result.stderr).toBe(0)
    return result.stdout.split("\n")
  }

  let scratch = ""

  beforeAll(async () => {
    scratch = await mkdtemp(join(tmpdir(), "gate-plan-"))
    fixture = join(scratch, "fixture")
    await mkdir(fixture)
    let binary = process.env.VELNOR_CI_BINARY
    if (!binary) {
      const built = await run(["cargo", "build", "--locked", "-p", "velnor-ci", "--bin", "velnor-ci", "--message-format=json"], repository, {
        ...process.env,
        CARGO_NET_OFFLINE: "true",
      })
      expect(built.code, built.stderr).toBe(0)
      binary = built.stdout
        .split("\n")
        .filter((line) => line.startsWith("{"))
        .map((line) => JSON.parse(line) as { reason: string; executable?: string | null; target?: { name: string } })
        .find((message) => message.reason === "compiler-artifact" && message.target?.name === "velnor-ci" && message.executable)?.executable ?? undefined
      if (!binary) throw new Error("cargo build reported no velnor-ci executable")
    }
    const extracted = await run(["sh", "-c", 'r=$1; d=$2; shift 2; git -C "$r" archive HEAD -- "$@" | tar -x -C "$d"', "sh", repository, fixture, ...fixturePaths], tmpdir())
    expect(extracted.code).toBe(0)
    await git("init", "--quiet")
    await git("remote", "add", "origin", "https://github.com/tailrocks/velnor-new.git")
    await git("config", "user.email", "gate@example.invalid")
    await git("config", "user.name", "Gate Test")
    await git("add", "--all")
    await git("commit", "--quiet", "-m", "base")
    await mkdir(join(fixture, "target/debug"), { recursive: true })
    await copyFile(binary, join(fixture, "target/debug/velnor-ci"))
    base = await git("rev-parse", "HEAD")
  }, 900_000)

  afterAll(async () => {
    if (scratch) await Bun.spawn(["rm", "-rf", scratch]).exited
  }, 300_000)

  test("skips every lane step for a package outside the lane", async () => {
    const lines = await dryRun("crates/velnor-archive-guard/src/lib.rs")
    for (const step of laneSteps) {
      expect(lines.some((line) => line.startsWith(`skip ${lane}: ${step}: plan selects -p velnor-archive-guard`))).toBe(true)
    }
    expect(lines.some((line) => line.startsWith(`${lane}: target/debug/velnor-ci inputs build -- cargo nextest`))).toBe(false)
  }, 300_000)

  test("runs the lane steps for a package inside the lane", async () => {
    const lines = await dryRun("crates/velnor-local/src/lib.rs")
    expect(lines.some((line) => line.startsWith(`${lane}: target/debug/velnor-ci inputs build -- cargo nextest`))).toBe(true)
    expect(lines.some((line) => line.startsWith(`${lane}: target/debug/velnor-ci inputs audit --root .`))).toBe(true)
  }, 300_000)
})
