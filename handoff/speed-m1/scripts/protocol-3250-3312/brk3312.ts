const [which, root] = [process.argv[2]!, process.argv[3]!];
async function sub(file: string, old: string, add: string) {
  const path = `${root}/${file}`;
  const text = await Bun.file(path).text();
  if (text.split(old).length - 1 !== 1) throw new Error(`${file}: ${old.slice(0, 60)}`);
  await Bun.write(path, text.replace(old, add));
}
const ctl = "crates/velnor-runner-host/src/rust_runner/controller";
switch (which) {
  case "per-check":
    await sub(
      `${ctl}/batch/deferral.rs`,
      "                {\n                    batch.unreadable = true;\n                }",
      "                {\n                    batch.unreadable = true;\n                }\n                if let Some(live) = self.connections.get_mut(connection)\n                    && let Some(batch) = live.batch.as_ref()\n                {\n                    live.cursor.unreadable_delivered(batch.parsed.message_id);\n                }",
    );
    break;
  case "single-counter":
    await sub(
      `${ctl}/cursor.rs`,
      "        let deliveries = self.unreadable_deliveries.entry(message_id).or_default();",
      "        self.unreadable_deliveries.retain(|id, _| *id == message_id);\n        let deliveries = self.unreadable_deliveries.entry(message_id).or_default();",
    );
    break;
  case "outage-counted":
    await sub(
      "crates/velnor-runner-host/src/launch/execution_authorization/source/verifier/fault.rs",
      '                Self::Retryable("source_api_unavailable")\n',
      "                Self::Unreadable\n",
    );
    break;
  case "unbounded":
    await sub(`${ctl}/cursor.rs`, "*deliveries >= UNREADABLE_DELIVERIES", "*deliveries >= u32::MAX");
    break;
  default:
    throw new Error(which);
}
