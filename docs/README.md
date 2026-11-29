# Velnor technical documentation

Start with the [vision, promises and rules](goals.md). They name the rule book for each part of the code. The process for the roadmap is in [working on the roadmap](roadmap.md).

To adopt the Rust generator, read [how Velnor keeps Rust CI fast](rust-ci.md).

The old `velnor-actions` engine was deleted in #1459. Pages under `implemented/`, `proposed/`, `reviews/` and `research/` that describe it (`crates/velnor-actions-*`, `velnor-actions generate`) are historical records, kept for their evidence.

This documentation separates work by delivery state:

| State | Meaning | Document |
|---|---|---|
| Proposed specifications | Normative Velnor specifications and contracts for the workflow generator and runner. | [Proposed specifications](proposed/README.md) |
| Historical or deferred work | Historical roadmap clauses superseded by the macOS Scale Set runner spec. | [Deferred work](deferred/README.md) |
| Active runner specification | Native macOS Scale Set controller and generator routing. | [macOS Scale Set runner](proposed/macos-scaleset-runner.md) |
| Already implemented | Verified implementation records and acceptance criteria. | [Implemented index](implemented/README.md) |
| Research references | Primary documentation and tool references used by the specifications. | [References](references.md) |

Words **MUST**, **MUST NOT**, **SHOULD**, and **MAY** in proposed and deferred specifications define requirements. A recommendation marked **SHOULD** may be changed only by recording the reason and impact in the relevant decision record.

The former combined redesign plan has been replaced by these state-specific specifications. Do not use older conversation notes as an implementation source.
