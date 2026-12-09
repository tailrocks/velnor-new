import { describe, expect, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { changedPaths, hasMergeBase, parseHostTriple, sanitizedEnvironment, withRunnerTemp } from "./main.ts"
import { typecheck } from "./typecheck.ts"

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

  test("reports renames as a deletion and an addition", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-renames-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "old-name.txt"), "content that is long enough to be detected as a rename\n".repeat(8))
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "base")
      await git(root, "branch", "base")
      await git(root, "mv", "old-name.txt", "new-name.txt")
      await git(root, "commit", "--quiet", "-m", "rename")
      expect((await changedPaths("base", root)).sort()).toEqual(["new-name.txt", "old-name.txt"])
      await git(root, "mv", "new-name.txt", "newer-name.txt")
      expect((await changedPaths("base", root)).sort()).toEqual(["new-name.txt", "newer-name.txt", "old-name.txt"])
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("detects a base with no merge base in a shallow checkout", async () => {
    const source = await mkdtemp(join(process.cwd(), ".gate-shallow-source-"))
    const clone = await mkdtemp(join(process.cwd(), ".gate-shallow-clone-"))
    try {
      await git(source, "init", "--quiet", "--initial-branch=main")
      await git(source, "config", "user.email", "gate@example.invalid")
      await git(source, "config", "user.name", "Gate Test")
      for (const name of ["one", "two", "three"]) {
        await Bun.write(join(source, name), name)
        await git(source, "add", ".")
        await git(source, "commit", "--quiet", "-m", name)
      }
      await git(source, "branch", "base", "HEAD~2")
      await git(clone, "init", "--quiet", "--initial-branch=work")
      await git(clone, "fetch", "--quiet", "--depth=1", "file://" + source, "main:main", "base:base")
      await git(clone, "checkout", "--quiet", "main")
      expect(await hasMergeBase("main", source)).toBe(true)
      expect(await hasMergeBase("base", clone)).toBe(false)
      expect(await hasMergeBase("main", clone)).toBe(true)
    } finally {
      await rm(source, { recursive: true, force: true })
      await rm(clone, { recursive: true, force: true })
    }
  })

  test("keeps the container-test Docker host in the child environment", () => {
    const environment = sanitizedEnvironment({ PATH: "/bin", VELNOR_TEST_DOCKER_HOST: "unix:///tmp/docker.sock", GH_TOKEN: "secret" })
    expect(environment.VELNOR_TEST_DOCKER_HOST).toBe("unix:///tmp/docker.sock")
    expect(environment.GH_TOKEN).toBeUndefined()
  })

  test("type checks the gate sources from a clean checkout", async () => {
    await typecheck()
  }, 120_000)

  test("runs the gate tests and type check from the maintenance helper task", async () => {
    const task = (await Bun.file("mise.toml").text()).split("[tasks.test-maintenance-helpers]")[1]!.split("\n[")[0]!
    expect(task).toContain("bun --no-env-file test ./scripts/gate")
    expect(task).toContain("bun --no-env-file scripts/gate/typecheck.ts")
  })

  test("skips a step whose package guard the plan does not select", async () => {
    for (const [packageArgs, ran] of [["-p velnor-archive-guard", false], ["-p velnor-local", true]] as const) {
      const root = await mkdtemp(join(process.cwd(), ".gate-package-guard-"))
      try {
        await git(root, "init", "--quiet")
        await git(root, "config", "user.email", "gate@example.invalid")
        await git(root, "config", "user.name", "Gate Test")
        await Bun.write(join(root, "file.txt"), "before\n")
        await git(root, "add", ".")
        await git(root, "commit", "--quiet", "-m", "base")
        await git(root, "branch", "base")
        await Bun.write(join(root, "file.txt"), "after\n")
        await git(root, "commit", "--quiet", "-am", "change")
        const guard = "contains(format(' {0} ', (steps.replan.outputs.rust_root_package_args || needs.plan.outputs.rust_root_package_args)), ' -p velnor-local ')"
        await Bun.write(join(root, ".github/workflows/ci.yml"), `defaults:\n  run:\n    shell: bash\njobs:\n  lane:\n    steps:\n      - name: probe\n        if: "${guard}"\n        run: touch ran-marker\n`)
        await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
        await Bun.write(join(root, "target/debug/velnor-ci"), `#!/bin/sh\nprintf 'rust_root_test_filter=all()\\nrust_root_package_args=${packageArgs}\\n' >> "$GITHUB_OUTPUT"\n`)
        await Bun.spawn(["chmod", "+x", join(root, "target/debug/velnor-ci")]).exited
        const gate = Bun.spawn([process.execPath, "--no-env-file", fileURLToPath(new URL("./main.ts", import.meta.url)), "--base", "base", "--full-history"], {
          cwd: root,
          env: { PATH: process.env.PATH },
          stdout: "pipe",
          stderr: "pipe",
        })
        const [stdout, stderr] = await Promise.all([new Response(gate.stdout).text(), new Response(gate.stderr).text()])
        expect(await gate.exited, stderr).toBe(0)
        expect(await Bun.file(join(root, "ran-marker")).exists()).toBe(ran)
        expect(stdout.includes(`skip lane: probe: plan selects ${packageArgs}`)).toBe(!ran)
      } finally {
        await rm(root, { recursive: true, force: true })
      }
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
