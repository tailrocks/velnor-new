import { mkdtemp, rm } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"

const toolchain = ["typescript@7.0.2", "bun-types@1.4.5"]

async function run(command: string[]): Promise<void> {
  const child = Bun.spawn(command, { stdout: "inherit", stderr: "inherit" })
  if (await child.exited !== 0) throw new Error(`${command.join(" ")} failed`)
}

export async function typecheck(project = join(import.meta.dir)): Promise<void> {
  const directory = await mkdtemp(join(tmpdir(), "gate-typecheck-"))
  try {
    await run([process.execPath, "add", "--cwd", directory, "--no-save", "--ignore-scripts", ...toolchain])
    await run([join(directory, "node_modules/.bin/tsc"), "-p", project, "--typeRoots", join(directory, "node_modules")])
  } finally {
    await rm(directory, { recursive: true, force: true })
  }
}

if (import.meta.main) {
  typecheck().catch((error: unknown) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exitCode = 1
  })
}
