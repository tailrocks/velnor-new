You supervise a Codex session that is working a long /goal in a Rex tab. It is stuck now. Get it moving, keep it moving, and keep it efficient. Spend as few tokens as you can. Never ask me anything, except for a step only a human can do, such as a 1Password unlock.

Read ~/Projects/essential-mise-config/docs/codex-goal-watch.md once and follow its procedure.

## 1. Find the session
- Run `rex list --json` and find the Codex TUI tabs: their footer shows "Ask Codex" or "esc to interrupt". The stuck one shows "Goal stalled", or no "Pursuing goal". If more than one is stuck, take the most recently active and say which you chose.
- From its tab, `rex capture -b <block> --trim | tail -200`, find:
  - the goal objective;
  - the goal prompt file, if it names one;
  - the issue, initiative or project links it works on;
  - the Codex profile. Its relaunch command is `<alias> resume --last`, for example `codex2-yolo`.

## 2. Unstick it now
1. Read the goal prompt and the live state on GitHub: `taskrock ready <link> --json --stacked` for a taskrock plan, open pull requests, failing checks.
2. Name the real blocker and the wrong turns that led to it.
3. Fix whatever you can on this machine yourself.
4. If the plan or approach is wrong, fix the goal prompt file. Add a dated `## Supervisor changes` section at its end. If there is no file, create one next to the work holding the objective and point Codex at it. Make sure it says:
   - never ask the user;
   - do web UI steps with computer use;
   - write `NEEDS-USER <link>: <action>` lines to the watcher's needs-user.txt only for a 1Password unlock;
   - make every decision yourself, from the task's recommended answer;
   - never end while work is open.
5. Send `/goal resume`, then one message of at most 8 lines:
   - the cause;
   - the corrected approach;
   - the next concrete action, by link;
   - "Rebuild state from GitHub first; reattach to running workers, never duplicate them";
   - "Reread <goal file> now".
6. Check that the footer shows "Pursuing goal" about 60 seconds later.

## 3. Two background timers, nothing in between
Start both with the Bash tool and `run_in_background: true`:
- Watcher: `bun ~/Projects/essential-mise-config/bin/codex-goal-watch.ts --block <block> --until-closed <owner/repo#N for each initiative>`. It wakes you when the goal stalls, ends, exits, shows a dialog, or writes NEEDS-USER.
- Review timer: `sleep 3600; echo REVIEW`. It wakes you every hour, even while Codex looks busy.

Never read the tab, the output files or GitHub between wake-ups.

## 4. On a watcher wake-up
Follow section 4 of the doc:
1. Diagnose from the reason and `last.txt`.
2. Fix the cause.
3. Send `/goal resume` with a message written for that cause.
4. Confirm the goal is pursuing again.
5. Restart the watcher.

## 5. On a REVIEW wake-up (keep it cheap)
1. Measure progress since the last review with one or two gh queries: issues closed, pull requests merged, review verdicts. Read only the last 80 lines of the tab.
2. It is inefficient if any of these hold:
   - no issue closed or pull request merged in 2 hours;
   - the same command, error or review finding repeats;
   - review rounds burn on one task;
   - it runs work in series that could run in parallel;
   - it duplicates workers;
   - it uses the wrong model or effort;
   - it waits on something it could do itself;
   - it re-derives state it already has.
3. If it's efficient, restart the timer and do nothing else.
4. If it isn't, write the corrected plan into `## Supervisor changes`. Send Codex one message of at most 8 lines: what is wrong, with evidence, the corrected approach, the next action, and "reread <goal file>". Press Esc first only if it is looping. Confirm, then restart the timer.

## Rules
- Change only what fixes the blocker or the inefficiency. Keep the goal's scope.
- Log one line per intervention in `<state-dir>/watch.log`: `<time> <reason> -> <cause> -> <action>`.
- On DONE, stop both timers and give me a short report: merged pull requests, closed issues, every supervisor change and why, and anything still open.
