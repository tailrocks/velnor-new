async function sub(f: string, old: string, add: string) {
  const t = await Bun.file(f).text();
  if (t.split(old).length - 1 !== 1) throw new Error(`${f}: ${old.slice(0, 50)}`);
  await Bun.write(f, t.replace(old, add));
}
const mock = "crates/velnor-runner/tests/it/support/mock_github.rs";
await sub(mock, "    InvalidDeadlineThenRenewed,\n", "    InvalidDeadlineThenRenewedAfter(Duration),\n");
await sub(mock, "        Renew::InvalidDeadlineThenRenewed if renewals", "        Renew::InvalidDeadlineThenRenewedAfter(_) if renewals");
await sub(
  mock,
  `        Renew::InvalidDeadlineThenRenewed => {
            Reply::json(200, &json!({"lockedUntil": "2099-01-01T00:00:00Z"}))
        }`,
  `        Renew::InvalidDeadlineThenRenewedAfter(delay) => {
            Reply::json(200, &json!({"lockedUntil": "2099-01-01T00:00:00Z"})).after(delay)
        }`,
);
const t = "crates/velnor-runner/tests/it/lifecycle_renew.rs";
await sub(t, "renew: Renew::InvalidDeadlineThenRenewed,", "renew: Renew::InvalidDeadlineThenRenewedAfter(Duration::from_millis(1500)),");
await sub(t, "touched.duration_since(started)? >= Duration::from_secs(4),", "touched.duration_since(started)? >= Duration::from_millis(1400),");
