// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

import { entries, packageGuardAllows, shellCommand, type Workflow } from "./translate.ts"
import { mkdtemp, readdir, rm } from "node:fs/promises"
import { delimiter, join } from "node:path"

type Options = { list: boolean; dryRun: boolean; json: boolean; base: string; jobs: string[]; platform?: string; shallow?: boolean }

function options(args: string[]): Options {
  const result: Options = { list: false, dryRun: false, json: false, base: "origin/main", jobs: [] }
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index]
    if (arg === "--list") result.list = true
    else if (arg === "--dry-run") result.list = result.dryRun = true
    else if (arg === "--json") result.json = true
    else if (arg === "--base" && args[index + 1]) result.base = args[++index]!
    else if (arg === "--job" && args[index + 1]) result.jobs.push(args[++index]!)
    else if (arg === "--platform" && ["linux", "darwin"].includes(args[index + 1] ?? "")) result.platform = args[++index]!
    else if (arg === "--full-history") result.shallow = false
    else throw new Error(`unknown or incomplete option: ${arg}`)
  }
  return result
}

const allowedEnvironmentReasons = {
  PATH: "locates the commands run by the gate",
  HOME: "provides the home directory used by Rust tools",
  MISE_TRUSTED_CONFIG_PATHS: "keeps the checkout trusted so mise puts the mbx cargo wrapper on PATH",
  TMPDIR: "provides the temporary directory used by subprocesses",
  LANG: "provides the locale used by subprocesses",
  CARGO_HOME: "locates Cargo configuration, registry data, and installed tools",
  RUSTUP_HOME: "locates installed Rust toolchains",
  GITHUB_WORKSPACE: "provides the checkout root expected by workflow commands",
  RUNNER_TEMP: "provides the temporary directory expected by workflow commands",
  GITHUB_JOB: "identifies the selected workflow job to helper commands",
  GITHUB_PATH: "lets a step add directories to the PATH of later steps as the runner does",
  GITHUB_OUTPUT: "lets the local planner write its workflow output",
  TEST_FILTER: "carries the planner test filter to workflow commands as CI does",
  VELNOR_TEST_JOB_HOOK_BINARY: "selects the job hook binary used by the Mac integration tests",
  VELNOR_TEST_JOB_HOOK_ROOTFS: "selects the root filesystem used by the Mac integration tests",
  VELNOR_TEST_DOCKER_HOST: "locates the Docker daemon used by container tests",
  DOCKER_HOST: "selects the Docker daemon socket for docker commands",
  DOCKER_CONTEXT: "selects the Docker context for docker commands",
  DOCKER_CONFIG: "locates the Docker context store",
  DOCKER_TLS_VERIFY: "requires TLS for the selected Docker daemon",
  DOCKER_CERT_PATH: "locates the TLS certificates of the selected Docker daemon",
  VELNOR_HELPER_GATES_CI: "carries the base-owned helper-gate validator to the local helper-gate step",
  VELNOR_HELPER_GATES_BASE: "carries the resolved comparison base to the local helper-gate step",
  VELNOR_HELPER_GATES_BUN: "carries the base-locked Bun installer to the local helper-gate step",
  VELNOR_HELPER_GATES_EVENT: "tells the Bun installer the local run has no workflow event",
  VELNOR_HELPER_GATES_BASE_REF: "carries the pull request base branch the installer reads, empty locally",
  VELNOR_HELPER_GATES_MERGE_BASE_REF: "carries the merge group base branch the installer reads, empty locally",
  VELNOR_HELPER_GATES_PUSH_BEFORE: "carries the push before commit the installer reads, empty locally",
} satisfies Record<string, string>

export function sanitizedEnvironment(source: NodeJS.ProcessEnv, additions: NodeJS.ProcessEnv = {}): NodeJS.ProcessEnv {
  const result: NodeJS.ProcessEnv = {}
  for (const [name, value] of Object.entries(source)) {
    if (name !== "VELNOR_HELPER_GATES_BASE" && value !== undefined && Object.hasOwn(allowedEnvironmentReasons, name)) result[name] = value
  }
  for (const [name, value] of Object.entries(additions)) {
    if (value !== undefined && Object.hasOwn(allowedEnvironmentReasons, name)) result[name] = value
  }
  return result
}

export function usesHelperBase(env: Record<string, string> | undefined): boolean {
  return env?.VELNOR_HELPER_GATES_CI !== undefined || env?.VELNOR_HELPER_GATES_BUN !== undefined
}

export function helperGateEnvironment(env: Record<string, string> | undefined, base: string): NodeJS.ProcessEnv {
  if (env?.VELNOR_HELPER_GATES_BUN !== undefined) {
    return {
      VELNOR_HELPER_GATES_BASE: base,
      VELNOR_HELPER_GATES_EVENT: "local",
      VELNOR_HELPER_GATES_BASE_REF: "",
      VELNOR_HELPER_GATES_MERGE_BASE_REF: "",
      VELNOR_HELPER_GATES_PUSH_BEFORE: "",
    }
  }
  return env?.VELNOR_HELPER_GATES_CI === undefined ? {} : { VELNOR_HELPER_GATES_BASE: base }
}

export function stepEnvironment(source: NodeJS.ProcessEnv, job: string, filter?: string): NodeJS.ProcessEnv {
  return sanitizedEnvironment(source, {
    GITHUB_WORKSPACE: process.cwd(),
    GITHUB_JOB: job,
    ...(filter === undefined ? {} : { TEST_FILTER: filter }),
  })
}

export function spawnSanitized<
  const In extends Bun.SpawnOptions.Writable = "ignore",
  const Out extends Bun.SpawnOptions.Readable = "pipe",
  const Err extends Bun.SpawnOptions.Readable = "inherit",
>(command: string[], options: Bun.SpawnOptions.OptionsObject<In, Out, Err> = {}) {
  return Bun.spawn(command, { ...options, env: sanitizedEnvironment(options.env ?? process.env) })
}

async function output(command: string, args: string[], cwd?: string): Promise<string> {
  const process = spawnSanitized([command, ...args], { stdout: "pipe", stderr: "inherit", cwd })
  const value = await new Response(process.stdout).text()
  if (await process.exited !== 0) throw new Error(`${command} failed`)
  return value.trim()
}

export async function changedPaths(base: string, cwd = process.cwd()): Promise<string[]> {
  const committed = await output("git", ["diff", "--no-renames", "--name-only", base + "...HEAD"], cwd)
  const working = await output("git", ["diff", "--no-renames", "--name-only", "HEAD"], cwd)
  const untracked = await output("git", ["ls-files", "--others", "--exclude-standard"], cwd)
  const paths = [committed, working, untracked].flatMap((value) => value ? value.split("\n") : [])
  return [...new Set(paths.filter((path) => path !== "target"))]
}

export async function withRunnerTemp<T>(env: NodeJS.ProcessEnv, run: (env: NodeJS.ProcessEnv) => Promise<T>): Promise<T> {
  if (env.RUNNER_TEMP) return run(env)
  const directory = await mkdtemp(join(process.cwd(), ".gate-runner-temp-"))
  try {
    return await run({ ...env, RUNNER_TEMP: directory })
  } finally {
    await rm(directory, { recursive: true, force: true })
  }
}

export async function pathAfterStep(path: string | undefined, githubPath: string): Promise<string | undefined> {
  const added = (await Bun.file(githubPath).text().catch(() => "")).split("\n").filter((line) => line !== "")
  await rm(githubPath, { force: true })
  return [...added.reverse(), ...(path ? [path] : [])].join(delimiter) || undefined
}

async function rustHostTriple(): Promise<string> {
  const details = await output("rustc", ["-vV"])
  return parseHostTriple(details)
}

export function parseHostTriple(details: string): string {
  const host = details.split("\n").find((line) => line.startsWith("host:"))?.slice("host:".length).trim()
  if (!host) throw new Error("rustc -vV did not report a host triple")
  return host
}

async function succeeds(command: string[], cwd: string): Promise<boolean> {
  return await spawnSanitized(command, { stdout: "ignore", stderr: "ignore", cwd }).exited === 0
}

export async function resolveBase(base: string, cwd = process.cwd()): Promise<string> {
  if (base.startsWith("-")) throw new Error(`invalid --base: ${base} must not start with -`)
  const child = spawnSanitized(["git", "rev-parse", "--verify", "--quiet", `${base}^{commit}`], { stdout: "pipe", stderr: "ignore", cwd })
  const sha = (await new Response(child.stdout).text()).trim()
  if (await child.exited !== 0 || !sha) throw new Error(`invalid --base: ${base} does not name a commit`)
  return sha
}

export async function hasMergeBase(base: string, cwd = process.cwd()): Promise<boolean> {
  base = await resolveBase(base, cwd)
  if (await succeeds(["git", "merge-base", base, "HEAD"], cwd)) return true
  if ((await output("git", ["rev-parse", "--is-shallow-repository"], cwd)) === "true") return false
  throw new Error(`invalid --base: ${base} shares no history with HEAD`)
}

export function shellQuote(value: string): string {
  return `'${value.replaceAll("'", `'\\''`)}'`
}

type Plan = { filter: string; packageArgs: string; mode: string }

async function plan(base: string, mergeBase: boolean): Promise<Plan> {
  if (!mergeBase) return { filter: "all()", packageArgs: "--workspace", mode: "all" }
  const paths = await changedPaths(base)
  const temp = await mkdtemp(process.cwd() + "/.gate-plan-")
  try {
    const args = ["plan", "--explain"]
    if (paths.length > 0) args.push("--changed", ...paths)
    const baseFiles = paths.filter((item) =>
      ["Cargo.lock", "Cargo.toml"].includes(item) ||
      /\.(?:toml|ya?ml|pkl)$/.test(item) ||
      [".velnor/", ".cargo/", ".config/"].some((prefix) => item.includes(prefix)),
    )
    for (const path of baseFiles) {
      const old = await output("git", ["show", base + ":" + path]).catch(() => "")
      const file = temp + "/" + crypto.randomUUID()
      await Bun.write(file, old)
      args.push("--base-file", path + "=" + file)
    }
    const planner = spawnSanitized(["target/debug/velnor-ci", ...args], {
      env: sanitizedEnvironment(process.env, { GITHUB_OUTPUT: temp + "/output" }),
      stdout: "inherit",
      stderr: "inherit",
    })
    if (await planner.exited !== 0) throw new Error("velnor-ci plan failed")
    const lines = (await Bun.file(temp + "/output").text()).split("\n")
    const read = (name: string) => lines.find((line) => line.startsWith(name + "="))?.slice(name.length + 1)
    return {
      filter: read("rust_root_test_filter") || "all()",
      packageArgs: read("rust_root_package_args") || "--workspace",
      mode: read("rust_root_mode") || "all",
    }
  } finally {
    await rm(temp, { recursive: true, force: true })
  }
}

export async function main(args = Bun.argv.slice(2)): Promise<void> {
  if (!process.execArgv.includes("--no-env-file")) {
    const names = [".env", ".env.local"]
    if (process.env.NODE_ENV) names.push(`.env.${process.env.NODE_ENV}`, `.env.${process.env.NODE_ENV}.local`)
    const found = await readdir(process.cwd()).then((entries) => entries.filter((name) => names.includes(name))).catch(() => [])
    const detail = found.length ? `; found ${found.join(", ")}` : ""
    throw new Error(`Bun dotenv loading must be disabled for the local gate; run bun --no-env-file scripts/gate/main.ts${detail}`)
  }
  const opts = options(args)
  const workflows = [".github/workflows/ci.yml", ".github/workflows/repository-checks.yml"]
  const isShallow = opts.shallow ?? (await output("git", ["rev-parse", "--is-shallow-repository"])) === "true"
  const parsed = await Promise.all(
    workflows.map(async (file) => ({
      file,
      workflow: Bun.YAML.parse(await Bun.file(file).text()) as Workflow,
    })),
  )
  const platform = opts.platform ?? (process.platform === "linux" ? "linux" : "darwin")
  const hasGenerator = parsed.some(({ workflow }) => Object.values(workflow.jobs ?? {}).some((job) =>
    (job.steps ?? []).some((step) => step.run?.includes("cargo run --locked --target host-tuple --package velnor-gen")),
  ))
  const hostTriple = hasGenerator && !opts.json ? await rustHostTriple() : "host-tuple"
  const all = parsed.flatMap(({ file, workflow }) =>
    entries(workflow, file.split("/").at(-1)!, platform, isShallow, hostTriple),
  )
  const chosen = opts.jobs.length ? all.filter((entry) => opts.jobs.includes(entry.job)) : all
  for (const requested of opts.jobs) {
    if (!all.some((entry) => entry.job === requested)) throw new Error(`unknown job: ${requested}`)
  }
  const placeholder = "origin/${BASE_REF#refs/heads/}"
  const needsPlan = chosen.some((entry) => entry.command?.includes("$TEST_FILTER") || entry.guard || entry.needsMode)
  const needsHelperBase = chosen.some((entry) => usesHelperBase(entry.env))
  const executing = !opts.json && (!opts.list || opts.dryRun)
  if (executing && (needsPlan || needsHelperBase || chosen.some((entry) => entry.command?.includes(placeholder)))) {
    opts.base = await resolveBase(opts.base)
  }
  const mergeBase = executing && needsPlan ? await hasMergeBase(opts.base) : true
  const selected = chosen.map((entry) => ({
    ...entry,
    command: entry.command?.replaceAll(`"${placeholder}"`, () => shellQuote(opts.base)).replaceAll(placeholder, () => opts.base),
  }))
  if (opts.json) {
    console.log(JSON.stringify(selected, null, 2))
    return
  }
  let planned: Plan | undefined
  const commands = selected.filter((entry) => entry.command)
  if (!opts.list) {
    const builds = [
      ...(needsPlan || commands.some((entry) => entry.command?.includes("target/debug/velnor-ci"))
        ? [["build", "--locked", "-p", "velnor-ci", "--bin", "velnor-ci"]]
        : []),
      ...(commands.some((entry) => entry.command?.includes(`target/${hostTriple}/debug/velnor-gen`))
        ? [["build", "--locked", "--target", "host-tuple", "-p", "velnor-gen", "--bin", "velnor-gen"]]
        : []),
    ]
    for (const args of builds) {
      const built = spawnSanitized(["cargo", ...args], { stdin: "inherit", stdout: "inherit", stderr: "inherit" })
      if (await built.exited !== 0) throw new Error(`build failed: ${args.join(" ")}`)
    }
  }
  if (executing && needsPlan) planned = await plan(opts.base, mergeBase)
  const execute = async (runnerEnv: NodeJS.ProcessEnv) => {
    const githubPath = join(runnerEnv.RUNNER_TEMP ?? process.cwd(), "github-path")
    let path = runnerEnv.PATH
    for (const entry of selected) {
      if (entry.reason || (entry.platforms && !entry.platforms.includes(platform))) {
        console.log(`skip ${entry.job}: ${entry.step}: ${entry.reason ?? `requires ${entry.platforms!.join(" or ")}`}`)
        continue
      }
      if (planned && entry.needsMode && planned.mode === "none") {
        console.log(`skip ${entry.job}: ${entry.step}: plan selects no Rust packages`)
        continue
      }
      if (planned && !packageGuardAllows(entry.guard, planned.packageArgs)) {
        console.log(`skip ${entry.job}: ${entry.step}: plan selects ${planned.packageArgs}`)
        continue
      }
      const command = entry.command!
      if (opts.list) console.log(`${entry.job}: ${command}`)
      else {
        console.log(`${entry.job}: ${command}`)
        const environment = stepEnvironment({ ...runnerEnv, ...entry.env, PATH: path, GITHUB_PATH: githubPath }, entry.job, planned?.filter)
        Object.assign(environment, helperGateEnvironment(entry.env, opts.base))
        const child = Bun.spawn(shellCommand(entry.shell, command), {
          stdin: "inherit",
          stdout: "inherit",
          stderr: "inherit",
          env: environment,
        })
        if (await child.exited !== 0) throw new Error(`gate command failed: ${entry.job}: ${entry.step}`)
        path = await pathAfterStep(path, githubPath)
      }
    }
  }
  if (opts.list) await execute(process.env)
  else await withRunnerTemp(process.env, execute)
}

if (import.meta.main) {
  main().catch((error: unknown) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exitCode = 1
  })
}
