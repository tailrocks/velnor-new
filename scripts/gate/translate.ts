// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

export type Step = { id?: string; name?: string; run?: string; uses?: string; if?: string; env?: Record<string, string> }
export type Job = { if?: string; steps?: Step[] }
export type Workflow = { defaults?: { run?: { shell?: string } }; jobs?: Record<string, Job> }
export type Guard = { kind: "any" | "none" | "nonempty"; tokens: string[] }
export type Entry = { job: string; step: string; command?: string; reason?: string; platforms?: string[]; guard?: Guard; needsMode?: true; shell: string; env?: Record<string, string> }

const runnerSetupCommands = [
  "prepare",
  "delta",
  "inputs restore-all",
  "restored",
  "inputs save",
  "cache",
  "report",
  "tools-verify",
  "tools-local",
  "crates-mirror",
  "mbx-store",
  "sources",
  "merge-queue-check",
  "merge-group-passed",
  "bench",
  "gate",
  "verdict carry",
]

const ciOnlyConditions = [
  /github\.event\.pull_request\.draft\s*==\s*true/,
  /contains\(needs\.\*\.result,\s*['"]failure['"]\)/,
  /steps\.[\w-]+\.outcome\s*==\s*'failure'/,
  /github\.ref\s*==\s*format\('refs\/heads\/\{0\}'/,
]

export const SKIPPED = [
  {
    reason: "CI-only label mutation",
    match: (step: Step, job: string) =>
      job === "ci-run-label" &&
      step.name === "Remove the ci:run label" &&
      /--request DELETE/.test(step.run ?? "") &&
      /\/labels\//.test(step.run ?? ""),
  },
  {
    reason: "workflow condition",
    match: (step: Step) =>
      /^(?:exit 1|echo (?:'[^']*'|"[^"]*"))$/.test(step.run?.trim() ?? "") &&
      ciOnlyConditions.some((condition) => condition.test(step.if ?? "")),
  },
  { reason: "action step", match: (step: Step) => step.uses !== undefined },
  {
    reason: "runner setup",
    match: (step: Step) => {
      const command = step.run?.trim() ?? ""
      const prefix = '. "$VELNOR_EXEC" '
      return (
        /^eval "\$VELNOR_HELPER_INSTALL_/.test(command) ||
        runnerSetupCommands.some((name) => command === prefix + name || command.startsWith(prefix + name + " "))
      )
    },
  },
  {
    reason: "local plan output",
    match: (step: Step) => /^\. "\$VELNOR_EXEC" plan(?: |$)/.test(step.run ?? ""),
  },
  {
    reason: "rustup tool installation",
    match: (step: Step) => /^rustup (?:component|target) add\b/.test(step.run ?? ""),
  },
  {
    reason: "workflow environment output",
    match: (step: Step) => /^(?:echo|printf)\b.*>>?\s*["']?\$GITHUB_(?:ENV|OUTPUT)/.test(step.run ?? ""),
  },
  {
    reason: "already complete history",
    match: (step: Step, _job: string, workflow: string, _platform: string, shallow: boolean) =>
      workflow === "repository-checks.yml" &&
      /git fetch --no-tags --unshallow/.test(step.run ?? "") &&
      !shallow,
  },
]

export function packageGuard(condition = "", testGuard?: Guard): Guard | undefined {
  if (!condition.includes("package_args")) return undefined
  if (condition.includes("steps.test.outputs.built == 'true'")) {
    if (testGuard) return testGuard
    throw new Error(`built guard without a guarded test step: ${condition}`)
  }
  const pattern = /contains\(format\(' \{0\} ', \([^)]*package_args\)\), ' ([^']+) '\)/g
  const tokens = [...condition.matchAll(pattern)].map((match) => match[1]!)
  if (tokens.length > 0) return { kind: condition.includes("!(contains(format(") ? "none" : "any", tokens }
  if (/package_args\)\s*!=\s*''/.test(condition)) return { kind: "nonempty", tokens: [] }
  throw new Error(`unparsed package_args guard: ${condition}`)
}

export function requiresMode(...conditions: Array<string | undefined>): boolean {
  return conditions.some((condition) => /rust_root_mode\)?\s*!=\s*'none'/.test(condition ?? ""))
}

export function packageGuardAllows(guard: Guard | undefined, packageArgs: string): boolean {
  if (guard === undefined) return true
  if (guard.kind === "nonempty") return packageArgs.trim() !== ""
  const padded = ` ${packageArgs} `
  const selected = guard.tokens.some((token) => padded.includes(` ${token} `))
  return guard.kind === "any" ? selected : !selected
}

export function translate(command: string, hostTriple = "host-tuple"): string {
  let result = command.trim()
  const launcher = /^\. "\$VELNOR_EXEC" run --\s*/
  const helper = /^\. "\$VELNOR_EXEC"\s+/
  if (launcher.test(result)) result = result.replace(launcher, "")
  else if (helper.test(result)) result = result.replace(helper, "target/debug/velnor-ci ")
  if (result.startsWith("velnor-ci")) result = result.replace(/^velnor-ci/, "target/debug/velnor-ci")
  result = result.replace(/(^| )cargo-nextest nextest /, "$1cargo nextest ")
  result = result.replace(/ --(?:message-format|cargo-message-format)=json-render-diagnostics/g, "")
  return result.replace(
    /^cargo run --locked --target host-tuple --package velnor-gen --bin velnor-gen --/,
    `target/${hostTriple}/debug/velnor-gen `,
  )
}

export function shellCommand(shell: string, command: string): string[] {
  const executable = shell.split(" ")[0]!
  if (executable === "bash" && shell.includes("-p")) {
    return [executable, "--noprofile", "--norc", "-p", "-eo", "pipefail", "-c", command]
  }
  return [executable, "-e", "-c", command]
}

export function entries(workflow: Workflow, file: string, platform: string, shallow: boolean, hostTriple = "host-tuple"): Entry[] {
  const shell = workflow.defaults?.run?.shell ?? "bash"
  return Object.entries(workflow.jobs ?? {}).flatMap(([job, definition]) => {
    const testStep = (definition.steps ?? []).find((step) => step.id === "test")
    const testGuard = testStep?.if?.includes("package_args") ? packageGuard(testStep.if) : undefined
    return (definition.steps ?? []).flatMap((step): Entry[] => {
      const skipped = SKIPPED.find((item) => item.match(step, job, file, platform, shallow))
      if (skipped) return [{ job, step: step.name ?? "unnamed", reason: skipped.reason, shell }]
      if (!step.run) return []
      const translated = translate(step.run, hostTriple)
      const platforms = file === "repository-checks.yml" && (
        (job === "secret-scan" && /scripts\/(?:test-install-secret-scanners|install-secret-scanners)\.sh/.test(step.run)) ||
        (job === "pinned-generator" && /velnor-gen-x86_64-unknown-linux-musl/.test(step.run))
      )
        ? ["linux"]
        : undefined
      const guard = packageGuard(step.if, testGuard)
      const needsMode = requiresMode(step.if, definition.if)
      return [
        {
          job,
          step: step.name ?? "unnamed",
          command: translated,
          ...(platforms ? { platforms } : {}),
          ...(guard ? { guard } : {}),
          ...(needsMode ? { needsMode: true as const } : {}),
          ...(step.env ? { env: step.env } : {}),
          shell,
        },
      ]
    })
  })
}
