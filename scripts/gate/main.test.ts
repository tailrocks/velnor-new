// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, test } from "bun:test"
import { chmod, mkdtemp, realpath, rm, stat } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join, relative } from "node:path"
import { fileURLToPath } from "node:url"
import { changedPaths, hasMergeBase, parseHostTriple, resolveBase, sanitizedEnvironment, shellQuote, spawnSanitized, withRunnerTemp } from "./main.ts"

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
    const root = await mkdtemp(join(tmpdir(), "gate-paths-"))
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
    const root = await mkdtemp(join(tmpdir(), "gate-renames-"))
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
    const source = await mkdtemp(join(tmpdir(), "gate-shallow-source-"))
    const clone = await mkdtemp(join(tmpdir(), "gate-shallow-clone-"))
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

  test("forwards mise trust and the Docker settings to a child and drops credentials", async () => {
    const forwarded = {
      MISE_TRUSTED_CONFIG_PATHS: "/checkout",
      VELNOR_TEST_DOCKER_HOST: "unix:///tmp/test.sock",
      DOCKER_HOST: "unix:///tmp/docker.sock",
      DOCKER_CONTEXT: "desktop-linux",
      DOCKER_CONFIG: "/docker-config",
      DOCKER_TLS_VERIFY: "1",
      DOCKER_CERT_PATH: "/certs",
    }
    const child = spawnSanitized(["env"], { env: { PATH: process.env.PATH, GH_TOKEN: "sentinel-gh", ...forwarded } })
    const lines = (await new Response(child.stdout).text()).split("\n")
    expect(await child.exited).toBe(0)
    for (const [name, value] of Object.entries(forwarded)) expect(lines).toContain(`${name}=${value}`)
    expect(lines.filter((line) => line.startsWith("GH_TOKEN="))).toEqual([])
  })

  test("mise run gate runs the gate checks first, except when it only lists", async () => {
    const info = async (name: string) => {
      const child = Bun.spawn(["mise", "tasks", "info", name, "--json"], { stdout: "pipe", stderr: "ignore" })
      const text = await new Response(child.stdout).text()
      expect(await child.exited).toBe(0)
      return JSON.parse(text) as { depends: string[]; run: string[] }
    }
    const gate = await info("gate")
    expect(gate.depends).toEqual([])
    expect((await info("gate-check")).depends).toEqual(["gate-typecheck"])
    expect((await info("gate-check")).run.join("\n")).toContain("bun --no-env-file test ./scripts/gate")
    expect((await info("test-maintenance-helpers")).run.join("\n")).toContain("mise run gate-check")

    const root = await mkdtemp(join(tmpdir(), "gate-task-"))
    try {
      const log = join(root, "calls")
      for (const tool of ["mise", "bun"]) {
        await Bun.write(join(root, tool), `#!/bin/sh\nprintf '%s\\n' "${tool} $*" >> '${log}'\n`)
        await chmod(join(root, tool), 0o755)
      }
      const calls = async (args: string) => {
        await rm(log, { force: true })
        const child = Bun.spawn(["/bin/sh", "-c", gate.run.join("\n")], {
          env: { PATH: `${root}:/usr/bin:/bin`, usage_args: args },
          stdout: "ignore",
          stderr: "inherit",
        })
        expect(await child.exited).toBe(0)
        return (await Bun.file(log).text()).trimEnd().split("\n")
      }
      const run = (args: string) => `bun --no-env-file scripts/gate/main.ts${args && ` ${args}`}`
      for (const args of ["", "--job rust", "--base origin/main"]) {
        expect(await calls(args)).toEqual(["mise run gate-check", run(args)])
      }
      for (const args of ["--list", "--json", "--dry-run", "--job rust --list"]) {
        expect(await calls(args)).toEqual([run(args)])
      }
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("drops the untracked root target link but keeps other untracked links", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-link-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "lib.rs"), "x\n")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "base")
      await git(root, "branch", "base")
      await Bun.spawn(["ln", "-s", tmpdir(), join(root, "target")]).exited
      await Bun.spawn(["ln", "-s", "lib.rs", join(root, "alias_probe.rs")]).exited
      expect((await changedPaths("base", root)).sort()).toEqual(["alias_probe.rs"])
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("resolves the base once and refuses option-like values", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-resolve-"))
    try {
      await git(root, "init", "--quiet")
      await git(root, "config", "user.email", "gate@example.invalid")
      await git(root, "config", "user.name", "Gate Test")
      await Bun.write(join(root, "a"), "a")
      await git(root, "add", ".")
      await git(root, "commit", "--quiet", "-m", "a")
      expect(await resolveBase("HEAD", root)).toMatch(/^[0-9a-f]{40}$/)
      const sink = join(root, "written")
      await expect(resolveBase(`--output=${sink}`, root)).rejects.toThrow("must not start with -")
      expect(await Bun.file(sink).exists()).toBe(false)
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("forwards the Mac integration-test runtime overrides", () => {
    const environment = sanitizedEnvironment({
      PATH: "/bin",
      VELNOR_TEST_JOB_HOOK_BINARY: "/opt/hook",
      VELNOR_TEST_JOB_HOOK_ROOTFS: "/opt/rootfs",
      VELNOR_TEST_UNLISTED: "x",
    })
    expect(environment.VELNOR_TEST_JOB_HOOK_BINARY).toBe("/opt/hook")
    expect(environment.VELNOR_TEST_JOB_HOOK_ROOTFS).toBe("/opt/rootfs")
    expect(environment.VELNOR_TEST_UNLISTED).toBeUndefined()
  })


  test("rejects an invalid base and an unrelated base but tolerates only a shallow clone", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-base-"))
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

  test("keeps a tool a step installs usable by the later steps of its job only", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-job-path-"))
    try {
      await git(root, "init", "--quiet")
      const preinstalled = join(root, "preinstalled")
      await Bun.write(join(preinstalled, "probe-scanner"), "#!/bin/sh\necho preinstalled\n")
      await chmod(join(preinstalled, "probe-scanner"), 0o755)
      await Bun.write(join(root, ".github/workflows/ci.yml"), `jobs:
  scan:
    steps:
      - name: install
        run: |
          mkdir -p "$RUNNER_TEMP/tools/bin"
          printf '#!/bin/sh\\necho installed\\n' > "$RUNNER_TEMP/tools/bin/probe-scanner"
          chmod +x "$RUNNER_TEMP/tools/bin/probe-scanner"
          echo "$RUNNER_TEMP/tools/bin" >> "$GITHUB_PATH"
      - name: use
        run: |
          probe-scanner > same-job
          printf '%s' "$RUNNER_TEMP" > runner-temp
  other:
    steps:
      - name: use
        run: probe-scanner > other-job
`)
      await Bun.write(join(root, ".github/workflows/repository-checks.yml"), "jobs: {}\n")
      const gate = Bun.spawn([process.execPath, "--no-env-file", fileURLToPath(new URL("./main.ts", import.meta.url))], {
        cwd: root,
        env: { PATH: `${preinstalled}:${process.env.PATH}` },
        stdout: "ignore",
        stderr: "inherit",
      })
      expect(await gate.exited).toBe(0)
      expect(await Bun.file(join(root, "same-job")).text()).toBe("installed\n")
      expect(await Bun.file(join(root, "other-job")).text()).toBe("preinstalled\n")
      const runnerTemp = await Bun.file(join(root, "runner-temp")).text()
      expect(relative(await realpath(root), runnerTemp).startsWith("..")).toBe(true)
      await expect(stat(runnerTemp)).rejects.toThrow("ENOENT")
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  test("disables checkout dotenv loading and filters dotenv aliases from gate children", async () => {
    const root = await mkdtemp(join(tmpdir(), "gate-dotenv-"))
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
    const root = await mkdtemp(join(tmpdir(), "gate-entry-dotenv-"))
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
    const root = await mkdtemp(join(tmpdir(), "gate-entry-no-dotenv-"))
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
