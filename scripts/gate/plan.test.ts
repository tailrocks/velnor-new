import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { copyFile, mkdir, mkdtemp, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"

const repository = process.cwd()
const gate = fileURLToPath(new URL("./main.ts", import.meta.url))
const lane = "rust-lane-local-mode"
const laneTest = "Test (features: local-mode)"
const laneSteps = [
  "Check that Docker answers",
  laneTest,
  "Test lane guard (features: local-mode)",
  "velnor-ci inputs audit --root .",
  "Record that the build can be saved",
]

async function run(command: string[], cwd: string, env: Record<string, string | undefined> = process.env): Promise<{ code: number; stdout: string }> {
  const child = Bun.spawn(command, { cwd, env, stdout: "pipe", stderr: "ignore" })
  const stdout = await new Response(child.stdout).text()
  return { code: await child.exited, stdout }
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
    const result = await run([process.execPath, "--no-env-file", gate, "--dry-run", "--job", lane, "--base", base, "--full-history"], fixture, { PATH: process.env.PATH, HOME: process.env.HOME })
    await git("reset", "--quiet", "--hard", base)
    expect(result.code).toBe(0)
    return result.stdout.split("\n")
  }

  beforeAll(async () => {
    const built = await run(["cargo", "build", "--locked", "-p", "velnor-ci", "--bin", "velnor-ci"], repository)
    expect(built.code).toBe(0)
    fixture = await mkdtemp(join(tmpdir(), "gate-plan-"))
    await run(["git", "clone", "--quiet", "--local", repository, fixture], tmpdir())
    await git("remote", "set-url", "origin", "https://github.com/tailrocks/velnor-new.git")
    await git("config", "user.email", "gate@example.invalid")
    await git("config", "user.name", "Gate Test")
    await mkdir(join(fixture, "target/debug"), { recursive: true })
    await copyFile(join(repository, "target/debug/velnor-ci"), join(fixture, "target/debug/velnor-ci"))
    base = await git("rev-parse", "HEAD")
  }, 600_000)

  afterAll(async () => {
    if (fixture) await rm(fixture, { recursive: true, force: true })
  })

  test("skips every lane step for a package outside the lane", async () => {
    const lines = await dryRun("crates/velnor-archive-guard/src/lib.rs")
    for (const step of laneSteps) {
      expect(lines.some((line) => line.startsWith(`skip ${lane}: ${step}: plan selects -p velnor-archive-guard`))).toBe(true)
    }
    expect(lines.some((line) => line.startsWith(`${lane}: target/debug/velnor-ci inputs build -- cargo-nextest`))).toBe(false)
  }, 300_000)

  test("runs the lane steps for a package inside the lane", async () => {
    const lines = await dryRun("crates/velnor-local/src/lib.rs")
    expect(lines.some((line) => line.startsWith(`${lane}: target/debug/velnor-ci inputs build -- cargo-nextest`))).toBe(true)
    expect(lines.some((line) => line.startsWith(`${lane}: target/debug/velnor-ci inputs audit --root .`))).toBe(true)
  }, 300_000)

  test("skips the lane when the plan selects no Rust package", async () => {
    const lines = await dryRun("docs/implemented/ci-maintenance/repo-verification.md")
    expect(lines).toContain(`skip ${lane}: ${laneTest}: plan selects no Rust packages`)
  }, 300_000)
})
