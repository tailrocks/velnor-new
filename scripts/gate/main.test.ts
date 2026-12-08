import { describe, expect, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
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

  test("disables checkout dotenv loading and filters dotenv aliases from gate children", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-dotenv-"))
    try {
      await Bun.write(join(root, ".env"), "MISE_DEPLOY_KEY=$GH_TOKEN\n")
      const module = new URL("./main.ts", import.meta.url).href
      const probe = join(root, "gate-probe.ts")
      await Bun.write(probe, `
        import { spawnSanitized } from ${JSON.stringify(module)}
        const child = spawnSanitized(["env"], { stdout: "pipe", stderr: "ignore" })
        const output = await new Response(child.stdout).text()
        console.log(JSON.stringify({ loaded: process.env.MISE_DEPLOY_KEY, output }))
        if (await child.exited !== 0) process.exitCode = 1
      `)
      const gate = Bun.spawn([process.execPath, "--no-env-file", probe], {
        cwd: root,
        env: { PATH: process.env.PATH, GH_TOKEN: "sentinel-gh" },
        stdout: "pipe",
        stderr: "ignore",
      })
      const result = await new Response(gate.stdout).text()
      expect(await gate.exited).toBe(0)
      const { loaded, output } = JSON.parse(result) as { loaded?: string; output: string }
      expect(loaded).toBeUndefined()
      expect(output).toContain(`PATH=${process.env.PATH}`)
      expect(output).not.toContain("MISE_DEPLOY_KEY=")
      expect(output).not.toContain("GH_TOKEN=")
      expect(output).not.toContain("sentinel-gh")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("refuses startup with Bun dotenv enabled before starting a workflow child", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-entry-dotenv-"))
    try {
      await git(root, "init", "--quiet")
      await Bun.write(join(root, ".env"), "LANG=$GH_TOKEN\n")
      const marker = join(root, "child.env")
      await writeProbeWorkflow(root, marker)
      const gate = Bun.spawn([process.execPath, fileURLToPath(new URL("./main.ts", import.meta.url))], {
        cwd: root,
        env: { PATH: process.env.PATH, GH_TOKEN: "sentinel-gh" },
        stdout: "pipe",
        stderr: "pipe",
      })
      const [stdout, stderr] = await Promise.all([
        new Response(gate.stdout).text(),
        new Response(gate.stderr).text(),
      ])
      expect(await gate.exited).not.toBe(0)
      expect(`${stdout}${stderr}`).toContain("Bun dotenv loading must be disabled for the local gate")
      expect(`${stdout}${stderr}`).toContain(".env")
      expect(await Bun.file(marker).exists()).toBe(false)
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("runs with Bun dotenv disabled and keeps caller credentials out of workflow children", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-entry-no-dotenv-"))
    try {
      await git(root, "init", "--quiet")
      await Bun.write(join(root, ".env"), "LANG=$GH_TOKEN\n")
      const marker = join(root, "child.env")
      await writeProbeWorkflow(root, marker)
      const gate = Bun.spawn([
        process.execPath,
        "--no-env-file",
        fileURLToPath(new URL("./main.ts", import.meta.url)),
      ], {
        cwd: root,
        env: { PATH: process.env.PATH, GH_TOKEN: "sentinel-gh" },
        stdout: "pipe",
        stderr: "pipe",
      })
      const [stdout, stderr] = await Promise.all([
        new Response(gate.stdout).text(),
        new Response(gate.stderr).text(),
      ])
      expect(await gate.exited).toBe(0)
      expect(`${stdout}${stderr}`).toContain("probe: printf")
      expect(await Bun.file(marker).text()).toBe("unset")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })
})

async function writeProbeWorkflow(root: string, marker: string): Promise<void> {
  await Bun.write(join(root, ".github/workflows/ci.yml"), `defaults:\n  run:\n    shell: bash\njobs:\n  probe:\n    steps:\n      - name: probe\n        run: printf '%s' "\${GH_TOKEN-unset}" > '${marker}'\n`)
  await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
}
