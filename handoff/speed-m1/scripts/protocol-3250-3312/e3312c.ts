async function sub(f: string, old: string, add: string) {
  const t = await Bun.file(f).text();
  if (t.split(old).length - 1 !== 1) throw new Error(`${f}: ${old.slice(0, 50)}`);
  await Bun.write(f, t.replace(old, add));
}
const b = "batch.rs";
await sub(b, "mod deferral;\n", "") .catch(() => {});
await sub(b, "use super::source::{LaunchGrant, Refusal};\nuse super::{Event, Run, blocking};", "use super::source::{LaunchGrant, Refusal};\nuse super::{Event, Run, blocking};");
await sub(b, "const CHECK_BUDGET", "mod deferral;\n\nconst CHECK_BUDGET");
await sub(b, "    offers: VecDeque<Offer>,\n    deferred: bool,\n}", "    offers: VecDeque<Offer>,\n    deferred: bool,\n    unreadable: bool,\n}");
await sub(b, "            offers,\n            deferred: false,\n        }", "            offers,\n            deferred: false,\n            unreadable: false,\n        }");
await sub(b, "    pub(super) const fn message_id(&self) -> i64 {\n        self.parsed.message_id\n    }\n\n", "");
await sub(
  b,
  `                let verdict = if refusal.is_unavailable() && self.source_may_defer(connection) {
                    self.defer(connection);
                    "deferred"
                } else {
                    "blocked"
                };
`,
  `                let verdict = self.refuse(connection, refusal);\n`,
);
await sub(
  b,
  "        let message_id = batch.parsed.message_id;\n        if batch.deferred",
  "        let message_id = batch.parsed.message_id;\n        if batch.unreadable {\n            live.cursor.unreadable_delivered(message_id);\n        }\n        if batch.deferred",
);
