## Code review

Reviewer: tailrocks-code-reviewer on gpt-6.2-sol (high)

- **P2. Held timing can contradict the live run.** The reviewer changed only the live run's start to a time after the selected check completed. The verifier still reported PASS. Corroborate start and completion timestamps for the same selected run and check before deciding the sequence. [Readback](https://github.com/tailrocks/velnor-new/blob/df6bc94645a66bbb63074cde693e4ffa2cd60a99/docs/research/tap-pr-update/verify.ts#L1248)
- **P2. Strict-b enablement can select a run created after the recorded merge.** The workflow readback correctly excludes it from the historical window, while enablement selects it independently. Use the same measured and corroborated pair for both. [Selection](https://github.com/tailrocks/velnor-new/blob/df6bc94645a66bbb63074cde693e4ffa2cd60a99/docs/research/tap-pr-update/verify.ts#L394)
- **P2. Negative-control workflow evidence can be attributed to a different run attempt.** The archived selected Other run and the live run whose immutable revision was checked had different attempts. Require the recorded and live attempt to match before using the immutable proof. [Readback](https://github.com/tailrocks/velnor-new/blob/df6bc94645a66bbb63074cde693e4ffa2cd60a99/docs/research/tap-pr-update/verify.ts#L1632)
- **P2. The unchanged-head approval can reject its proven historical base.** With the first owned snapshot correctly anchored to the strict-b merge, the same historical base recorded on the unchanged-head approval fails against the later REST base. Use the corroborated historical base for that paired snapshot when it records the same commit. [Pull readback](https://github.com/tailrocks/velnor-new/blob/df6bc94645a66bbb63074cde693e4ffa2cd60a99/docs/research/tap-pr-update/verify.ts#L1417)

## Security review

Reviewer: tailrocks-security-reviewer on gpt-6.2-sol (high)

- **P2. Held PASS can skip the archived workflow half and immutable workflow verification.** Require an archived workflow and archived check associated with the same exact suite, and corroborate both together for a successful held measurement. [Selection](https://github.com/tailrocks/velnor-new/blob/df6bc94645a66bbb63074cde693e4ffa2cd60a99/docs/research/tap-pr-update/verify.ts#L409-L438)
- **P2. Valid partial FAIL can reject corroborated subsets.** One independent case retained both workflow runs and only the captured Formula check. Another retained only the captured Formula workflow. Validate what was captured and any conflicting live selected pair. Require the full held Other pair only when the measurement claims success. [Held readback](https://github.com/tailrocks/velnor-new/blob/df6bc94645a66bbb63074cde693e4ffa2cd60a99/docs/research/tap-pr-update/verify.ts#L1325-L1335)

The code reviewer reproduced the cases with benign local fixtures. Both reviewers confirmed the archived dispatch suite fix at the current head. The exact local full suite passed all 158 cases and both hosted workflows passed. The original archive still records HTTP 422, exit 1, and overall FAIL. [Suite-ID thread](https://github.com/tailrocks/velnor-new/pull/3361#discussion_r4733712152) · [CI](https://github.com/tailrocks/velnor-new/actions/runs/46334261912) · [Repository checks](https://github.com/tailrocks/velnor-new/actions/runs/46334261814)

VERDICT: FAIL head=df6bc94645a66bbb63074cde693e4ffa2cd60a99
