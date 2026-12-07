import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { performance } from "node:perf_hooks";

const usage = "usage: bun scripts/bench-plan-detect.ts [--runs N] [--help]";
const args = process.argv.slice(2);
let runs = 15;

for (let index = 0; index < args.length; index += 1) {
  if (args[index] === "--help") {
    process.stdout.write(`${usage}\n`);
    process.exit(0);
  }
  if (args[index] === "--runs" && args[index + 1] !== undefined) {
    runs = Number(args[index + 1]);
    index += 1;
    continue;
  }
  throw new Error(usage);
}

if (!Number.isSafeInteger(runs) || runs < 4) {
  throw new Error("--runs must be an integer of at least 4");
}

const root = resolve(import.meta.dirname, "..");
const build = spawnSync(
  "mise",
  ["exec", "--", "mbx", "cargo", "build", "--release", "-p", "velnor-ci"],
  {
    cwd: root,
    stdio: "inherit",
  },
);
if (build.status !== 0) {
  throw new Error(`release build failed with status ${build.status}`);
}

const binary = join(root, "target", "release", "velnor-ci");
const temporary = mkdtempSync(join(tmpdir(), "velnor-plan-detect-"));
const event = join(temporary, "event.json");
const output = join(temporary, "output");
writeFileSync(event, '{"repository":{"default_branch":"main"}}');

try {
  const samples: number[] = [];
  for (let index = 0; index < runs; index += 1) {
    const started = performance.now();
    const result = spawnSync(binary, ["plan", "--full"], {
      cwd: root,
      env: {
        ...process.env,
        GITHUB_EVENT_NAME: "schedule",
        GITHUB_EVENT_PATH: event,
        GITHUB_OUTPUT: output,
      },
      stdio: "ignore",
    });
    const elapsed = performance.now() - started;
    if (result.status !== 0) {
      throw new Error(`plan detection failed with status ${result.status}`);
    }
    if (index >= 3) samples.push(elapsed);
  }

  samples.sort((left, right) => left - right);
  const percentile = (fraction: number): number =>
    samples[Math.ceil(fraction * samples.length) - 1];
  process.stdout.write(`${JSON.stringify({
    command: "velnor-ci plan --full",
    runs,
    discarded: 3,
    measured: samples.length,
    unit: "ms",
    median: (samples[(samples.length - 1) >> 1] + samples[samples.length >> 1]) / 2,
    p90: percentile(0.9),
  }, null, 2)}\n`);
} finally {
  rmSync(temporary, { recursive: true, force: true });
}
