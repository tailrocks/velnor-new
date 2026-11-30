## Summary

Publish the frozen first-trial archive. Its recorded result is FAIL at measurement 2 because GitHub rejected the first dispatch with HTTP 422. The verifier checks that evidence and independently reads the live cleanup state. It refuses PASS immediately with exit 1 and exactly `PASS verification not implemented` on stderr. The separate PASS verifier is tracked in [#3373](https://github.com/tailrocks/velnor-new/issues/3373).

The raw archive and result match signed source commit `df6bc94645a66bbb63074cde693e4ffa2cd60a99` byte-for-byte. The preregistered plan is unchanged.

## Verification

Bun 1.4.5 reported 19 passed and zero failed. The real CLI, using read-only GitHub calls, printed exactly `evidence ok FAIL`. An independent test reviewer observed the following targeted failures after changing one rule at a time in a scratch copy, then restored the exact tree and reran all 19 tests successfully.

| Case | Scratch change that made the case fail |
| --- | --- |
| A1 | Reject the valid frozen FAIL |
| A2a | Accept an unrelated dispatch invocation |
| A2b | Accept a successful HTTP response |
| A2c | Accept a missing status with a zero exit code |
| A2d | Accept a missing dispatch capture |
| A3a | Accept a missing ruleset creation response |
| A3b | Accept a mismatched ruleset ID |
| A4a | Refuse the valid frozen name-level evidence |
| A4b | Ignore a changed byte in the frozen archive |
| A4c | Accept a new capture missing its ID inventory |
| A5a | Accept a missing verdict |
| A5b | Accept multiple verdict lines |
| A6a | Accept a shell-shaped value without evaluating it |
| A6b | Accept an unknown plan key |
| A6c | Accept a duplicate plan key |
| A6d | Accept an invalid ID or SHA |
| A7a | Skip detection of the synthetic token pattern |
| A7b | Skip detection of the synthetic private-key header |
| A8 | Defer PASS rejection until after reading other evidence |

Strict TypeScript 5.9.3 and all applicable local repository gates passed on the same tree. The changed-path plan selected the generated-workflow check and no Rust workspace build. The generated release check, workflow lint, Alint, helper checks, and history and worktree scans passed.

Reviewer rule from #3177. Fail only for a listed case or a false accept or false reject on the committed fixtures. File other findings as follow-ups that do not block merge.

Closes #3177
