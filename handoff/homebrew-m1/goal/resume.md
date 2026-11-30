# Resuming the Codex Homebrew M1 goal

The supervisor (Claude) follows this procedure each time `~/Projects/essential-mise-config/bin/codex-goal-watch.ts` (state dir: this folder) exits.

1. Read the reason line, then `last.txt`: the last 80 lines of the Codex tab. Read the full tab with `rex capture` only when those lines don't show the cause.
2. Find the cause in what Codex last said or ran. Classify it:
   - **Waiting on the owner.** Codex stopped at a taskrock stop state. Name the open Owner tasks it listed. A decision, or a web UI step it can do with computer use, is its own to do (goal file, "Owner tasks").
   - **Review limit, or a builder and reviewer disagreeing.** Codex handed a task back. Tell it to decide the Owner hand-off itself with the Recommended answer and file the successor.
   - **Tool, auth or rate-limit error.** Fix the blocker on this Mac when that's possible: a hook approval, a signed-out CLI, a missing tool. Then tell Codex what changed.
   - **1Password sign-in (NEEDS-USER).** Only this goes to the user. Ask them for exactly that one unlock, in one line.
   - **Dialog or approval prompt.** Answer it in the tab only when the goal file already authorizes the answer. Otherwise ask the user.
   - **Exited.** Run `codex2-yolo resume --last` in the tab first.
3. Resume it with `/goal resume`, then one message of at most 6 lines:
   - the cause, in one line;
   - the next concrete action, by issue or pull request link;
   - "Rebuild state from GitHub first: `taskrock ready <both links> --json --stacked`, your open pull requests and claimed tasks. Reattach to builders and reviewers still running, and never start a duplicate. Release only claims with no live worker.";
   - "Follow /Users/donbeave/Projects/tailrocks/.goals/homebrew-m1.md. Don't restate the objective, and never ask the user.".
4. Check that the status line shows `Pursuing goal` about 60 seconds later. Then restart `~/Projects/essential-mise-config/bin/codex-goal-watch.ts` (state dir: this folder) in the background.
5. Add one line to `watch.log`: `resumed: <cause> -> <action>`.
