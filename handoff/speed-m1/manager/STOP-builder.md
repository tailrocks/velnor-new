STOP ALL TASK WORK NOW. The owner has ordered a handoff. Your only remaining job is to checkpoint your work so a successor can resume it from the remote, then report back. Do no further implementation, tests or fixes.
1. **Stop.** Stop every watcher and monitor you own. Kill ONLY your own heavy.sh waiters and batch processes, by the PIDs you started: never pkill, never another agent's PID. Remove only your own ticket files in $HOME/.cache/velnor-heavy-lock.q. If one of your batches is mid-run and holds the heavy lock, kill it. Then restore any file a break or mutation step edited, with `git checkout -- <file>` on just that file, so the tree holds your real work only.
2. **Inventory** each worktree you own. Record:
   - the path, HEAD sha, branch, the PR branch and its remote head sha;
   - staged changes, unstaged changes and untracked files;
   - any merge or rebase in progress;
   - unpushed commits.
3. **Checkpoint.** Do this for each worktree that has unpushed commits, or uncommitted work that belongs to the task.
   - Never use git stash. Never reset, rebase or abort an in-progress merge.
   - If a merge is in progress and resolved, commit it as-is. If it has unresolved conflicts, do not commit. Report the conflicted files, the two parent SHAs, and the merge command, so it can be reconstructed.
   - Otherwise commit everything that belongs to the task as a checkpoint: run `git checkout -- mise.lock` first, stage the explicit paths, review `git diff --cached`, then `git commit -s -m "WIP checkpoint: <what> (handoff 2026-11-30)"`. Check that the committer is Alexey Zhokhov <alexey@zhokhov.com>.
   - Push to a NEW branch, never to the PR branch: `git -c url.https://github.com/.insteadOf=git@github.com: push --no-tags https://github.com/tailrocks/velnor-new.git HEAD:refs/heads/checkpoint/<pr-number-or-task>-20261130`. This is a normal push: no force.
   - Verify it: `git ls-remote https://github.com/tailrocks/velnor-new.git refs/heads/checkpoint/<name>` must print your full HEAD sha.
   - Before you push, make sure nothing secret is in it: no tokens, no keychain or host-state files.
4. **Leave everything else in place.** Do NOT remove worktrees, branches or anything else. Do not run mbx clean.
5. **Report**, as a short list per worktree:
   - path;
   - the PR number and PR branch, with its remote head sha;
   - the base sha;
   - the checkpoint ref and the full verified sha, or "nothing unpushed";
   - what the checkpoint contains and whether it is verified (which gates passed or failed, or none ran);
   - any unresolved merge with its reconstruction inputs;
   - the exact next step a successor should take.
