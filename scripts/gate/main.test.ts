import { describe, expect, test } from "bun:test"
import { mkdtemp, rm } from "node:fs/promises"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { changedPaths, hasMergeBase, parseHostTriple, sanitizedEnvironment, shellQuote, withRunnerTemp } from "./main.ts"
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

  test("typecheck runs the pinned local compiler and reports its failure without the network", async () => {
    const project = await mkdtemp(join(process.cwd(), ".gate-typecheck-"))
    try {
      await expect(typecheck(project)).rejects.toThrow("mise run gate-typecheck")
      const marker = join(project, "argv")
      const tsc = join(project, "node_modules/.bin/tsc")
      const install = async (code: number) => {
        await Bun.write(tsc, `#!/bin/sh\nprintf '%s' "$*" > '${marker}'\nexit ${code}\n`)
        await Bun.spawn(["chmod", "+x", tsc]).exited
      }
      await install(0)
      await typecheck(project)
      expect(await Bun.file(marker).text()).toBe(`-p ${project}`)
      await install(1)
      await expect(typecheck(project)).rejects.toThrow("gate type check failed")
    } finally {
      await rm(project, { recursive: true, force: true })
    }
  })

  test("pins the type check toolchain exactly with a frozen lockfile", async () => {
    const manifest = await Bun.file("scripts/gate/package.json").json() as { devDependencies: Record<string, string> }
    for (const version of Object.values(manifest.devDependencies)) expect(version).toMatch(/^\d+\.\d+\.\d+$/)
    expect(await Bun.file("scripts/gate/bun.lock").exists()).toBe(true)
    const mise = await Bun.file("mise.toml").text()
    expect(mise).toContain("bun install --frozen-lockfile --ignore-scripts --cwd scripts/gate")
    expect(await Bun.file("scripts/gate/typecheck.ts").text()).not.toContain("add")
  })

  test("runs the gate checks from mise run gate and the maintenance helper task", async () => {
    const mise = await Bun.file("mise.toml").text()
    const section = (name: string) => mise.split(`[tasks.${name}]`)[1]!.split("\n[")[0]!
    expect(section("gate")).toContain('depends = ["gate-check"]')
    expect(section("gate-check")).toContain("bun --no-env-file test ./scripts/gate")
    expect(section("gate-check")).toContain('depends = ["gate-typecheck"]')
    expect(section("test-maintenance-helpers")).toContain("mise run gate-check")
  })

  test("ignores an untracked link in the changed paths", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-link-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "file.txt"), "x\n")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "base")
      await git(root, "branch", "base")
      await Bun.spawn(["ln", "-s", "/tmp", join(root, "target")]).exited
      await Bun.write(join(root, "new.txt"), "n\n")
      expect((await changedPaths("base", root)).sort()).toEqual(["new.txt"])
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("rejects an invalid base and an unrelated base but tolerates only a shallow clone", async () => {
    const root = await mkdtemp(join(process.cwd(), ".gate-base-"))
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
      await expect(hasMergeBase("origin/mian", root)).rejects.toThrow("invalid --base")
      await expect(hasMergeBase("main", root)).rejects.toThrow("shares no history")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("quotes the base ref for the shell", async () => {
    const hostile = "origin/x'; touch pwned; '"
    expect(shellQuote("origin/main")).toBe("'origin/main'")
    const child = Bun.spawn(["sh", "-c", `printf %s ${shellQuote(hostile)}`], { stdout: "pipe" })
    expect(await new Response(child.stdout).text()).toBe(hostile)
  })

  test("skips a step whose package guard the plan does not select", async () => {
    for (const [packageArgs, mode, ran] of [["-p velnor-archive-guard", "some", false], ["-p velnor-local", "some", true], ["-p velnor-local", "none", false]] as const) {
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
        const guard = "contains(format(' {0} ', (steps.replan.outputs.rust_root_package_args || needs.plan.outputs.rust_root_package_args)), ' -p velnor-local ') && needs.plan.outputs.rust_root_mode != 'none'"
        await Bun.write(join(root, ".github/workflows/ci.yml"), `defaults:\n  run:\n    shell: bash\njobs:\n  lane:\n    steps:\n      - name: probe\n        if: "${guard}"\n        run: touch ran-marker\n`)
        await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
        await Bun.write(join(root, "target/debug/velnor-ci"), `#!/bin/sh\nprintf 'rust_root_test_filter=all()\\nrust_root_package_args=${packageArgs}\\nrust_root_mode=${mode}\\n' >> "$GITHUB_OUTPUT"\n`)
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
        expect(stdout.includes("skip lane: probe: plan selects")).toBe(!ran)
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
