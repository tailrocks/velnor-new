async function sub(f: string, old: string, add: string) {
  const t = await Bun.file(f).text();
  if (t.split(old).length - 1 !== 1) throw new Error(`${f}: ${old.slice(0, 50)}`);
  await Bun.write(f, t.replace(old, add));
}
const cur = "cursor.rs";
await sub(cur, "use std::time::Instant;", "use std::collections::HashMap;\nuse std::time::Instant;");
await sub(cur, "const SOURCE_DEFERRALS: u32 = 12;", "const UNREADABLE_DELIVERIES: u32 = 12;");
await sub(cur, "    source_deferrals: Option<(i64, u32)>,", "    unreadable_deliveries: HashMap<i64, u32>,");
await sub(
  cur,
  `    pub(super) fn source_may_defer(&mut self, message_id: i64) -> bool {
        let deferrals = match self.source_deferrals {
            Some((id, count)) if id == message_id => count,
            _ => 0,
        };
        if deferrals >= SOURCE_DEFERRALS {
            return false;
        }
        self.source_deferrals = Some((message_id, deferrals + 1));
        true
    }
`,
  `    pub(super) fn unreadable_exhausted(&self, message_id: i64) -> bool {
        self.unreadable_deliveries
            .get(&message_id)
            .is_some_and(|deliveries| *deliveries >= UNREADABLE_DELIVERIES)
    }

    pub(super) fn unreadable_delivered(&mut self, message_id: i64) {
        let deliveries = self.unreadable_deliveries.entry(message_id).or_default();
        *deliveries = deliveries.saturating_add(1);
    }
`,
);
await sub(cur, "        self.source_deferrals = None;\n", "        self.unreadable_deliveries.remove(&message_id);\n");
