import { join } from "node:path"
import { sanitizedEnvironment } from "./main.ts"

export async function typecheck(project = import.meta.dir, toolchain = join(import.meta.dir, "../..")): Promise<void> {
  const tsc = join(toolchain, "node_modules/.bin/tsc")
  if (!(await Bun.file(tsc).exists())) {
    throw new Error(`${tsc} is missing; run mise run gate-typecheck to install the pinned toolchain`)
  }
  const child = Bun.spawn([tsc, "-p", project], {
    stdout: "inherit",
    stderr: "inherit",
    env: sanitizedEnvironment(process.env),
  })
  if (await child.exited !== 0) throw new Error("gate type check failed")
}

if (import.meta.main) {
  typecheck().catch((error: unknown) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exitCode = 1
  })
}
