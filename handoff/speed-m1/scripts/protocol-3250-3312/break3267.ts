const file = process.argv[2]!;
const text = await Bun.file(file).text();
const next = text.replace("log_upload_failed(label, upload).await && counts_as_log", "log_upload_failed(label, upload).await && counts_as_log && false");
if (next === text) throw new Error("no change");
await Bun.write(file, next);
