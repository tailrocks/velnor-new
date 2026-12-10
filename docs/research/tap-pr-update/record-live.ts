import { writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { ghAbsent, ghMaybe, liveReads } from "./verify.ts";

const [evidence, output] = process.argv.slice(2);
if (evidence === undefined || output === undefined) throw new Error("usage: bun record-live.ts <evidence-dir> <output.json>");
const answers: Record<string, unknown> = {};
for (const { args, absent } of liveReads(resolve(evidence))) {
  if (absent) {
    if (!ghAbsent(args)) throw new Error(`gh ${args.join(" ")} did not answer HTTP 404`);
    answers[JSON.stringify(args)] = { http_status: 404 };
    continue;
  }
  const answer = ghMaybe(args);
  if (answer === null) throw new Error(`gh ${args.join(" ")} failed`);
  answers[JSON.stringify(args)] = answer;
}
writeFileSync(output, `${JSON.stringify(answers)}\n`);
