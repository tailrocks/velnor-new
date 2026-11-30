const file = process.argv[2]!;
const text = await Bun.file(file).text();
const next = text.replace("            | WorkflowRunError::Malformed\n            | WorkflowRunError::ResponseTooLarge\n            | WorkflowRunError::HttpStatus(408 | 429)", "            | WorkflowRunError::HttpStatus(408 | 429)");
if (next === text) throw new Error("no change");
await Bun.write(file, next);
