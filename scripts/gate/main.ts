import { entries, type Workflow } from "./translate.ts"
import { mkdtemp, rm } from "node:fs/promises"

type Options = { list: boolean; base: string; jobs: string[] }

function options(args: string[]): Options {
  const result: Options = { list: false, base: "origin/main", jobs: [] }
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index]
    if (arg === "--list") result.list = true
    else if (arg === "--base" && args[index + 1]) result.base = args[++index]!
    else if (arg === "--job" && args[index + 1]) result.jobs.push(args[++index]!)
    else throw new Error(`unknown or incomplete option: ${arg}`)
  }
  return result
}

async function output(command: string, args: string[]): Promise<string> {
  const process = Bun.spawn([command, ...args], { stdout: "pipe", stderr: "inherit" })
  const value = await new Response(process.stdout).text()
  if (await process.exited !== 0) throw new Error(`${command} failed`)
  return value.trim()
}

async function testFilter(base: string): Promise<string> {
  const changed = await output("git", ["diff", "--name-only", base + "...HEAD"])
  const paths = changed ? changed.split("\n") : []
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
    const planner = Bun.spawn(["target/debug/velnor-ci", ...args], {
      env: { ...process.env, GITHUB_OUTPUT: temp + "/output" },
      stdout: "inherit",
      stderr: "inherit",
    })
    if (await planner.exited !== 0) throw new Error("velnor-ci plan failed")
    const value = (await Bun.file(temp + "/output").text())
      .split("\n")
      .find((line) => line.startsWith("rust_root_test_filter="))
    return value?.slice("rust_root_test_filter=".length) || "all()"
  } finally {
    await rm(temp, { recursive: true, force: true })
  }
}

async function main(): Promise<void> {
  const opts = options(Bun.argv.slice(2))
  const workflows = [".github/workflows/ci.yml", ".github/workflows/repository-checks.yml"]
  const isShallow = (await output("git", ["rev-parse", "--is-shallow-repository"])) === "true"
  const parsed = await Promise.all(
    workflows.map(async (file) => ({
      file,
      workflow: Bun.YAML.parse(await Bun.file(file).text()) as Workflow,
    })),
  )
  const platform = process.platform === "linux" ? "linux" : "darwin"
  const all = parsed.flatMap(({ file, workflow }) =>
    entries(workflow, file.split("/").at(-1)!, platform, isShallow),
  )
  const selected = (opts.jobs.length ? all.filter((entry) => opts.jobs.includes(entry.job)) : all).map((entry) => ({
    ...entry,
    command: entry.command?.replace('"origin/${BASE_REF#refs/heads/}"', opts.base),
  }))
  for (const requested of opts.jobs) {
    if (!all.some((entry) => entry.job === requested)) throw new Error(`unknown job: ${requested}`)
  }
  let filter: string | undefined
  const commands = selected.filter((entry) => entry.command)
  if (!opts.list) {
    const builds = [
      ...(commands.some((entry) => entry.command?.includes("target/debug/velnor-ci"))
        ? [["build", "--locked", "-p", "velnor-ci", "--bin", "velnor-ci"]]
        : []),
      ...(commands.some((entry) => entry.command?.includes("target/host-tuple/debug/velnor-gen"))
        ? [["build", "--locked", "--target", "host-tuple", "-p", "velnor-gen", "--bin", "velnor-gen"]]
        : []),
    ]
    for (const args of builds) {
      const built = Bun.spawn(["cargo", ...args], { stdin: "inherit", stdout: "inherit", stderr: "inherit" })
      if (await built.exited !== 0) throw new Error(`build failed: ${args.join(" ")}`)
    }
    if (commands.some((entry) => entry.command?.includes("$TEST_FILTER"))) filter = await testFilter(opts.base)
  }
  for (const entry of selected) {
    if (entry.reason) {
      console.log(`skip ${entry.job}: ${entry.step}: ${entry.reason}`)
      continue
    }
    const command = filter === undefined ? entry.command! : entry.command!.replaceAll("$TEST_FILTER", filter)
    if (opts.list) console.log(`${entry.job}: ${command}`)
    else {
      console.log(`${entry.job}: ${command}`)
      const shell = entry.shell.split(" ")[0]!
      const flag = shell === "bash" ? (entry.shell.includes("-p") ? "-p" : "-e") : "-e"
      const child = Bun.spawn([shell, flag, "-c", command], {
        stdin: "inherit",
        stdout: "inherit",
        stderr: "inherit",
        env: process.env,
      })
      if (await child.exited !== 0) throw new Error(`gate command failed: ${entry.job}: ${entry.step}`)
    }
  }
}

main().catch((error: unknown) => {
  console.error(error instanceof Error ? error.message : String(error))
  process.exitCode = 1
})
