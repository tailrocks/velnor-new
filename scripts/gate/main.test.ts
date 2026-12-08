import { describe, expect, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { join } from "node:path"
import { changedPaths, parseHostTriple, withRunnerTemp } from "./main.ts"

async function git(root: string, ...args: string[]): Promise<void> {
  const child = Bun.spawn(["git", ...args], { cwd: root, stdout: "ignore", stderr: "ignore" })
  if (await child.exited !== 0) throw new Error(`git ${args.join(" ")} failed`)
}

describe("local gate process inputs", () => {
  test("resolves the rustc host triple from verbose version output", () => {
    expect(parseHostTriple("rustc 1.90.0\nhost: aarch64-apple-darwin\nrelease: 1.90.0\n"))
      .toBe("aarch64-apple-darwin")
  })

  test("plans from committed, modified, and untracked paths", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-paths-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "committed.txt"), "before\n")
      await Bun.write(join(root, "modified.txt"), "before\n")
      await Bun.write(join(root, "unchanged.txt"), "same\n")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "base")
      await git(root, "branch", "base")
      await Bun.write(join(root, "committed.txt"), "after\n")
      await git(root, "add", "committed.txt")
      await git(root, "commit", "--quiet", "-m", "committed change")
      await Bun.write(join(root, "modified.txt"), "working tree change\n")
      await Bun.write(join(root, "untracked.txt"), "new\n")

      expect((await changedPaths("base", root)).sort()).toEqual([
        "committed.txt",
        "modified.txt",
        "untracked.txt",
      ])
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("creates and removes RUNNER_TEMP only when the child environment lacks it", async () => {
    let created = ""
    await withRunnerTemp({ PATH: process.env.PATH }, async (env) => {
      created = env.RUNNER_TEMP ?? ""
      expect(created.length).toBeGreaterThan(0)
      expect(await Bun.file(created).exists()).toBe(false)
      await Bun.write(join(created, "child-file"), "present")
    })
    expect(await Bun.file(created).exists()).toBe(false)

    await withRunnerTemp({ RUNNER_TEMP: "/provided/runner-temp" }, async (env) => {
      expect(env.RUNNER_TEMP).toBe("/provided/runner-temp")
    })
  })
})
