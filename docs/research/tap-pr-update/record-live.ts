import { writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { collectExperimentReceipts, ghAbsent, ghMaybe, liveReads } from "./verify.ts";

const [evidence, output] = process.argv.slice(2);
if (evidence === undefined || output === undefined) throw new Error("usage: bun record-live.ts <evidence-dir> <output.json>");
const dir = resolve(evidence);
const answers: Record<string, unknown> = {};
const read = (args: string[]): ReturnType<typeof ghMaybe> => {
  const answer = ghMaybe(args);
  if (answer !== null) answers[JSON.stringify(args)] = answer;
  return answer;
};
for (const { args, absent } of liveReads(dir)) {
  if (absent) {
    if (!ghAbsent(args)) throw new Error(`gh ${args.join(" ")} did not answer HTTP 404`);
    answers[JSON.stringify(args)] = { http_status: 404 };
    continue;
  }
  if (read(args) === null) throw new Error(`gh ${args.join(" ")} failed`);
}
const problems = collectExperimentReceipts(dir, read);
if (problems.length > 0) throw new Error(problems.join("\n"));
writeFileSync(output, `${JSON.stringify(answers)}\n`);
