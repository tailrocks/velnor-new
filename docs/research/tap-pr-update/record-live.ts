import { writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { ghAbsent, liveReads } from "./verify.ts";

const [evidence, output] = process.argv.slice(2);
if (evidence === undefined || output === undefined) throw new Error("usage: bun record-live.ts <evidence-dir> <output.json>");
const answers: Record<string, unknown> = {};
for (const { args, absent } of liveReads(resolve(evidence))) {
  if (absent) {
    if (!ghAbsent(args)) throw new Error(`gh ${args.join(" ")} did not answer HTTP 404`);
    answers[JSON.stringify(args)] = { http_status: 404 };
    continue;
  }
  const result = Bun.spawnSync({ cmd: ["gh", ...args], env: { ...process.env, GH_HOST: "github.com" }, stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) throw new Error(`gh ${args.join(" ")} failed`);
  answers[JSON.stringify(args)] = JSON.parse(result.stdout.toString());
}
writeFileSync(output, `${JSON.stringify(answers)}\n`);
