const f = "docs/proposed/github-actions-reference.md";
let t = await Bun.file(f).text();
const start = t.indexOf("A check that fails for a reason on GitHub's side leaves the message in the queue:");
const end = t.indexOf("Errors that the shared verifier (`verify_source_claim`) folds", start);
if (start < 0 || end < 0) throw new Error("anchors");
const next = "A check that fails for a reason on GitHub's side leaves the message in the queue: a transport failure, a timeout (the check budget is 60 s), `408`, `429` and `5xx` are deferred without a limit, and the offer is checked again when the message is redelivered. A run, pull request or repository response that cannot be read (not valid JSON, or over the size limit) is deferred too, but each delivery whose check found one counts once against its message, whatever the number of offers in it, and the delivery after the twelfth (about a minute at the 5 s redelivery cadence) refuses the message as final with the reason `source_response_unreadable` (a Velnor rule, not an upstream contract; the count is dropped when the message is acknowledged). Every other refusal is final and the message is acknowledged; the size and shape of a workflow file never defer, so an oversized workflow is refused at once. ";
await Bun.write(f, t.slice(0, start) + next + t.slice(end));
