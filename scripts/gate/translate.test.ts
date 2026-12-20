// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

import { describe, expect, test } from "bun:test"
import { entries, type Guard, packageGuard, packageGuardAllows, shellCommand, translate, type Workflow } from "./translate.ts"
import { spawnSanitized, stepEnvironment } from "./main.ts"

const withoutHelperVersion = (value: unknown): unknown => JSON.parse(JSON.stringify(value).replace(/velnor-ci \d+\.\d+\.\d+/g, "velnor-ci"))

describe("workflow translation", () => {
  test("applies each launcher rule and removes only JSON rendering flags", () => {
    expect(translate('. "$VELNOR_EXEC" run -- cargo fmt --all --check')).toBe("cargo fmt --all --check")
    const helperInput = '. "$VELNOR_EXEC" inputs build -- cargo check --message-format=json-render-diagnostics'
    expect(translate(helperInput)).toBe("target/debug/velnor-ci inputs build -- cargo check")
    const directHelper = "velnor-ci lane-guard --filter package(velnor-runner)"
    expect(translate(directHelper)).toBe("target/debug/velnor-ci lane-guard --filter package(velnor-runner)")
    const directNextest = '. "$VELNOR_EXEC" run -- velnor-ci inputs build -- cargo-nextest nextest run --locked'
    expect(translate(directNextest)).toBe("target/debug/velnor-ci inputs build -- cargo nextest run --locked")
    const jsonFormat = "cargo check --cargo-message-format=json-render-diagnostics --locked"
    expect(translate(jsonFormat)).toBe("cargo check --locked")
    expect(translate("cargo run --locked --target host-tuple --package velnor-gen --bin velnor-gen -- generate", "aarch64-apple-darwin"))
      .toBe("target/aarch64-apple-darwin/debug/velnor-gen  generate")
  })

  test("preserves and executes the helper-gate payload", async () => {
    const marker = "helper-gate-payload-ran"
    const payload = `console.log("${marker}")`
    const workflow: Workflow = {
      jobs: {
        "lint-helper-gates": {
          steps: [{
            name: "base-owned helper gates",
            run: 'bun --no-env-file --config=/dev/null -e "$VELNOR_HELPER_GATES_CI"',
            env: { VELNOR_HELPER_GATES_CI: payload, UNLISTED_ENV: "discard" },
          }],
        },
      },
    }
    const entry = entries(workflow, "ci.yml", "linux", false)[0]!
    expect(entry.env?.VELNOR_HELPER_GATES_CI).toBe(payload)
    const environment = stepEnvironment({ PATH: process.env.PATH, ...entry.env }, entry.job)
    expect(environment.VELNOR_HELPER_GATES_CI).toBe(payload)
    expect(environment.UNLISTED_ENV).toBeUndefined()
    const child = spawnSanitized(shellCommand(entry.shell, entry.command!), { env: environment, stdout: "pipe", stderr: "pipe" })
    const stdout = await new Response(child.stdout).text()
    expect(await child.exited).toBe(0)
    expect(stdout).toContain(marker)
  })

  test("excludes every skipped step category and reports why", () => {
    const workflow: Workflow = {
      jobs: {
        sample: {
          steps: [
            { name: "action", uses: "actions/checkout@v4", run: "true" },
            { name: "restore", run: '. "$VELNOR_EXEC" inputs restore-all' },
            { name: "plan", run: '. "$VELNOR_EXEC" plan --explain' },
            { name: "launcher", run: 'eval "$VELNOR_HELPER_INSTALL_LAUNCHER"' },
            { name: "rustup", run: "rustup component add clippy" },
            { name: "environment", run: 'echo "KEY=value" >> "$GITHUB_ENV"' },
          ],
        },
        "secret-scan": {
          steps: [
            { name: "scanner installer", run: "bash scripts/install-secret-scanners.sh /tmp/scanners" },
            { name: "history fetch", run: "git fetch --no-tags --unshallow origin HEAD" },
          ],
        },
      },
    }
    expect(entries(workflow, "repository-checks.yml", "darwin", false)).toEqual([
      { job: "sample", step: "action", reason: "action step", shell: "bash" },
      { job: "sample", step: "restore", reason: "runner setup", shell: "bash" },
      { job: "sample", step: "plan", reason: "local plan output", shell: "bash" },
      { job: "sample", step: "launcher", reason: "runner setup", shell: "bash" },
      { job: "sample", step: "rustup", reason: "rustup tool installation", shell: "bash" },
      { job: "sample", step: "environment", reason: "workflow environment output", shell: "bash" },
      { job: "secret-scan", step: "scanner installer", command: "bash scripts/install-secret-scanners.sh /tmp/scanners", platforms: ["linux"], shell: "bash" },
      { job: "secret-scan", step: "history fetch", reason: "already complete history", shell: "bash" },
    ])
    expect(entries(workflow, "repository-checks.yml", "linux", true).filter((entry) => entry.command)).toEqual([
      {
        job: "secret-scan",
        step: "scanner installer",
        command: "bash scripts/install-secret-scanners.sh /tmp/scanners",
        platforms: ["linux"],
        shell: "bash",
      },
      {
        job: "secret-scan",
        step: "history fetch",
        command: "git fetch --no-tags --unshallow origin HEAD",
        shell: "bash",
      },
    ])
  })

  test("skips event and unsuccessful-outcome conditions while retaining normal success steps", () => {
    const workflow: Workflow = {
      jobs: {
        required: {
          steps: [
            { name: "draft gate", if: "github.event.pull_request.draft == true", run: "exit 1" },
            { name: "failed needs", if: "contains(needs.*.result, 'failure')", run: "exit 1" },
            { name: "failure function", if: "failure()", run: "exit 1" },
            { name: "cancelled function", if: "cancelled()", run: "exit 1" },
            { name: "uncancelled success", if: "!cancelled()", run: "cargo fmt --check" },
            { name: "uncancelled failure", if: "!failure()", run: "cargo clippy --workspace" },
            { name: "success function", if: "success()", run: "cargo check --workspace" },
            { name: "ordinary condition", if: "always()", run: "true" },
          ],
        },
      },
    }
    expect(entries(workflow, "ci.yml", "linux", false)).toEqual([
      { job: "required", step: "draft gate", reason: "workflow condition", shell: "bash" },
      { job: "required", step: "failed needs", reason: "workflow condition", shell: "bash" },
      { job: "required", step: "failure function", command: "exit 1", shell: "bash" },
      { job: "required", step: "cancelled function", command: "exit 1", shell: "bash" },
      { job: "required", step: "uncancelled success", command: "cargo fmt --check", shell: "bash" },
      { job: "required", step: "uncancelled failure", command: "cargo clippy --workspace", shell: "bash" },
      { job: "required", step: "success function", command: "cargo check --workspace", shell: "bash" },
      { job: "required", step: "ordinary condition", command: "true", shell: "bash" },
    ])
  })

  test("checked-in workflows retain guarded tests and exclude CI-only mutations", async () => {
    const ci = Bun.YAML.parse(await Bun.file(".github/workflows/ci.yml").text()) as Workflow
    const checks = Bun.YAML.parse(await Bun.file(".github/workflows/repository-checks.yml").text()) as Workflow
    const local = [
      ...entries(ci, "ci.yml", "linux", false),
      ...entries(checks, "repository-checks.yml", "linux", false),
    ]
    expect(local.find((entry) => entry.job === "rust" && entry.step === "Test")?.command)
      .toContain("inputs build -- cargo nextest run")
    expect(local.find((entry) => entry.job === "rust-lane-local-mode" && entry.step === "Test (features: local-mode)")?.command)
      .toContain("inputs build -- cargo nextest run")
    expect(local.filter((entry) => entry.job === "ci-run-label")).toEqual([
      expect.objectContaining({ job: "ci-run-label", step: "Remove the ci:run label", reason: "CI-only label mutation" }),
    ])
    expect(local.find((entry) => entry.job === "ci-run-label")?.command).toBeUndefined()
    expect(local.filter((entry) => entry.job === "rust-lane-local-mode" && entry.step === "Test lane guard (features: local-mode)")[0]?.command)
      .toContain("lane-guard")
    const listing = Bun.spawn([process.execPath, "--no-env-file", "scripts/gate/main.ts", "--json", "--platform", "darwin", "--full-history"], {
      stdout: "pipe",
      stderr: "ignore",
    })
    const golden = await new Response(listing.stdout).text()
    expect(await listing.exited).toBe(0)
    expect(withoutHelperVersion(JSON.parse(golden))).toEqual(withoutHelperVersion(await Bun.file("scripts/gate/workflows.expected.json").json()))
    for (const [job, step] of [["rust", "Test"], ["rust-lane-local-mode", "Test (features: local-mode)"]] as const) {
      const selected = Bun.spawn([process.execPath, "--no-env-file", "scripts/gate/main.ts", "--json", "--platform", "darwin", "--full-history", "--job", job], {
        stdout: "pipe",
        stderr: "ignore",
      })
      const selectedEntries = JSON.parse(await new Response(selected.stdout).text()) as Array<{ job: string; step: string; command?: string }>
      expect(await selected.exited).toBe(0)
      expect(selectedEntries.find((entry) => entry.job === job && entry.step === step)?.command)
        .toContain("inputs build -- cargo nextest run")
    }
  })

  test("linux and darwin snapshots match the platform-neutral checked-in workflows", async () => {
    const expected = withoutHelperVersion(await Bun.file("scripts/gate/workflows.expected.json").json())
    for (const platform of ["linux", "darwin"]) {
      const child = Bun.spawn([process.execPath, "--no-env-file", "scripts/gate/main.ts", "--json", "--platform", platform, "--full-history"], {
        stdout: "pipe",
        stderr: "ignore",
      })
      const value = await new Response(child.stdout).text()
      expect(await child.exited).toBe(0)
      expect(withoutHelperVersion(JSON.parse(value))).toEqual(expected)
    }
  })

  test("platform conditions preserve runtime scanner behavior", async () => {
    for (const [platform, hasInstaller] of [["linux", true], ["darwin", false]] as const) {
      const child = Bun.spawn([process.execPath, "--no-env-file", "scripts/gate/main.ts", "--list", "--platform", platform, "--full-history", "--job", "secret-scan"], {
        stdout: "pipe",
        stderr: "ignore",
      })
      const output = await new Response(child.stdout).text()
      expect(await child.exited).toBe(0)
      expect(output.includes("scripts/install-secret-scanners.sh")).toBe(hasInstaller)
    }
  })

  test("honours the package guard of a step", () => {
    const contains = (token: string) => `contains(format(' {0} ', (steps.replan.outputs.rust_root_package_args || needs.rust-plan.outputs.rust_root_package_args)), ' ${token} ')`
    const condition = `\${{ !cancelled() && (${["-p velnor-runner-host", "-p velnor-local", "--workspace"].map(contains).join(" || ")}) }}`
    const guard = packageGuard(condition)
    expect(guard).toEqual({ kind: "any", tokens: ["-p velnor-runner-host", "-p velnor-local", "--workspace"] })
    expect(packageGuardAllows(guard, "-p velnor-archive-guard")).toBe(false)
    expect(packageGuardAllows(guard, "-p velnor-archive-guard -p velnor-local")).toBe(true)
    expect(packageGuardAllows(guard, "--workspace")).toBe(true)
    expect(packageGuardAllows(undefined, "-p anything")).toBe(true)
    const negated = packageGuard(`!(${contains("-p velnor-local")})`)
    expect(negated).toEqual({ kind: "none", tokens: ["-p velnor-local"] })
    expect(packageGuardAllows(negated, "-p velnor-local")).toBe(false)
    expect(packageGuardAllows(negated, "-p velnor-ci")).toBe(true)
    const nonEmpty = packageGuard("(steps.replan.outputs.rust_root_package_args || needs.rust-plan.outputs.rust_root_package_args) != ''")
    expect(nonEmpty).toEqual({ kind: "nonempty", tokens: [] })
    expect(packageGuardAllows(nonEmpty, "")).toBe(false)
    expect(packageGuardAllows(nonEmpty, "-p velnor-ci")).toBe(true)
    const workflow: Workflow = { jobs: { lane: { steps: [{ name: "test", if: condition, run: "cargo nextest run" }] } } }
    expect(entries(workflow, "ci.yml", "linux", false)[0]?.guard).toEqual(guard!)
  })

  test("refuses a package_args condition it cannot interpret", () => {
    expect(() => packageGuard("startsWith(needs.rust-plan.outputs.rust_root_package_args, '-p')")).toThrow("unparsed package_args guard")
    expect(packageGuard("always()")).toBeUndefined()
  })

  test("steps that need the test step to have run inherit its package guard", () => {
    const contains = "contains(format(' {0} ', needs.rust-plan.outputs.rust_root_package_args), ' -p velnor-local ')"
    const built = `steps.test.outputs.built == 'true' || !(${contains})`
    const testGuard: Guard = { kind: "any", tokens: ["-p velnor-local"] }
    expect(packageGuard(built, testGuard)).toEqual(testGuard)
    expect(() => packageGuard(built)).toThrow("built guard without a guarded test step")
    const testIf = `(${["velnor-local"].map((name) => `contains(format(' {0} ', (steps.replan.outputs.rust_root_package_args || needs.rust-plan.outputs.rust_root_package_args)), ' -p ${name} ')`).join(" || ")})`
    const workflow: Workflow = {
      jobs: {
        lane: {
          steps: [
            { id: "test", name: "test", if: testIf, run: "cargo nextest run" },
            { name: "audit", if: `\${{ !cancelled() && (${built}) && (steps.test.outputs.built == 'true') }}`, run: "cargo audit" },
          ],
        },
      },
    }
    expect(entries(workflow, "ci.yml", "linux", false).map((entry) => entry.guard)).toEqual([testGuard, testGuard])
  })

  test("marks steps that need a Rust plan from their own or their job's condition", () => {
    const workflow: Workflow = {
      jobs: {
        lane: {
          if: "needs.rust-plan.outputs.rust_root_mode != 'none'",
          steps: [{ name: "check", run: "cargo check" }],
        },
        other: { steps: [{ name: "docs", if: "(steps.replan.outputs.rust_root_mode || needs.rust-plan.outputs.rust_root_mode) != 'none'", run: "cargo doc" }, { name: "plain", run: "true" }] },
      },
    }
    expect(entries(workflow, "ci.yml", "linux", false).map((entry) => entry.needsMode)).toEqual([true, true, undefined])
  })

  test("keeps lane guards in their workflow job", () => {
    const workflow: Workflow = {
      jobs: { "rust-lane-local-mode": { steps: [{ name: "guard", run: "velnor-ci lane-guard --filter all()" }] } },
    }
    expect(entries(workflow, "ci.yml", "linux", false)).toEqual([
      {
        job: "rust-lane-local-mode",
        step: "guard",
        command: "target/debug/velnor-ci lane-guard --filter all()",
        shell: "bash",
      },
    ])
  })

  test("runs bash -p steps with errexit and pipefail", async () => {
    const args = shellCommand("bash -p {0}", "false\ntrue")
    expect(args).toEqual(["bash", "--noprofile", "--norc", "-p", "-eo", "pipefail", "-c", "false\ntrue"])
    const child = Bun.spawn(args, { stdout: "ignore", stderr: "ignore" })
    expect(await child.exited).not.toBe(0)
  })

  test("does not pass credentials from the parent environment to children", async () => {
    const credentials = {
      GH_TOKEN: "sentinel-gh",
      GITHUB_TOKEN: "sentinel-github",
      NPM_TOKEN: "sentinel-npm",
      NODE_AUTH_TOKEN: "sentinel-node",
      MISE_GITHUB_TOKEN: "sentinel-mise",
      MISE_DEPLOY_KEY: "sentinel-deploy-key",
      CUSTOM_TOKEN: "sentinel-custom-token",
      CUSTOM_SECRET: "sentinel-custom-secret",
      AWS_ACCESS_KEY_ID: "sentinel-aws",
      DATABASE_CREDENTIAL: "sentinel-credential",
      USER_PASSWORD: "sentinel-password",
      SERVICE_API_KEY: "sentinel-api-key",
      DOCKER_AUTH_CONFIG: "sentinel-docker-auth",
    }
    const previous = Object.fromEntries([...Object.keys(credentials), "MISE_NO_CONFIG", "UNLISTED_ENV"].map((name) => [name, process.env[name]]))
    Object.assign(process.env, credentials, { MISE_NO_CONFIG: "1", UNLISTED_ENV: "not-allowlisted" })
    try {
      const child = spawnSanitized(["env"], { stdout: "pipe", stderr: "ignore" })
      const output = await new Response(child.stdout).text()
      expect(await child.exited).toBe(0)
      for (const name of [...Object.keys(credentials)]) {
        expect(output).not.toMatch(new RegExp(`^${name}=`, "m"))
      }
      expect(output).not.toContain("sentinel-")
      expect(output).toContain(`PATH=${process.env.PATH}`)
      expect(output).not.toContain("MISE_NO_CONFIG=")
      expect(output).not.toContain("UNLISTED_ENV=")
    } finally {
      for (const [name, value] of Object.entries(previous)) {
        if (value === undefined) delete process.env[name]
        else process.env[name] = value
      }
    }
  })
})
