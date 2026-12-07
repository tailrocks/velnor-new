import { describe, expect, test } from "bun:test"
import { entries, translate, type Workflow } from "./translate.ts"

describe("workflow translation", () => {
  test("applies each launcher rule and removes only JSON rendering flags", () => {
    expect(translate('. "$VELNOR_EXEC" run -- cargo fmt --all --check')).toBe("cargo fmt --all --check")
    const helperInput = '. "$VELNOR_EXEC" inputs build -- cargo check --message-format=json-render-diagnostics'
    expect(translate(helperInput)).toBe("target/debug/velnor-ci inputs build -- cargo check")
    const directHelper = "velnor-ci lane-guard --filter package(velnor-runner)"
    expect(translate(directHelper)).toBe("target/debug/velnor-ci lane-guard --filter package(velnor-runner)")
    const jsonFormat = "cargo check --cargo-message-format=json-render-diagnostics --locked"
    expect(translate(jsonFormat)).toBe("cargo check --locked")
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
      { job: "secret-scan", step: "scanner installer", reason: "Linux-only secret scanner installer", shell: "bash" },
      { job: "secret-scan", step: "history fetch", reason: "already complete history", shell: "bash" },
    ])
    expect(entries(workflow, "repository-checks.yml", "linux", true).filter((entry) => entry.command)).toEqual([
      {
        job: "secret-scan",
        step: "scanner installer",
        command: "bash scripts/install-secret-scanners.sh /tmp/scanners",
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

  test("checked-in workflows retain the expected local commands", async () => {
    const ci = Bun.YAML.parse(await Bun.file(".github/workflows/ci.yml").text()) as Workflow
    const checks = Bun.YAML.parse(await Bun.file(".github/workflows/repository-checks.yml").text()) as Workflow
    const local = [
      ...entries(ci, "ci.yml", "linux", false),
      ...entries(checks, "repository-checks.yml", "linux", false),
    ]
    expect(local.some((entry) => entry.job === "rust" && entry.command === "cargo-fmt --all --check")).toBe(true)
    expect(
      local.some(
        (entry) =>
          entry.job === "rust" &&
          entry.command?.startsWith("target/debug/velnor-ci inputs build -- cargo-clippy"),
      ),
    ).toBe(true)
    expect(local.some((entry) => entry.job === "rust" && entry.command?.includes("$TEST_FILTER"))).toBe(true)
    expect(
      local.some(
        (entry) => entry.job === "rust" && entry.command?.startsWith("target/debug/velnor-ci lane-guard"),
      ),
    ).toBe(true)

    const listing = Bun.spawn(["bun", "scripts/gate/main.ts", "--list"], {
      stdout: "pipe",
      stderr: "ignore",
    })
    const commands = await new Response(listing.stdout).text()
    expect(await listing.exited).toBe(0)
    expect(commands).not.toContain("VELNOR_EXEC")
    expect(commands).not.toContain("cargo run")
    expect(commands).toContain("rust: target/debug/velnor-ci lane-guard")
  })
})
