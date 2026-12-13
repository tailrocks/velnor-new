# Tap pull-request experiment: second trial

The second trial used the preregistered plan after [lab fix #418](https://github.com/tailrocks/velnor-lab/pull/418) merged. The first dispatch returned HTTP 200 and created [run 46373711533](https://github.com/tailrocks/velnor-lab/actions/runs/46373711533). Its fresh proposal created [pull request 420](https://github.com/tailrocks/velnor-lab/pull/420) at head `2f8d70aa859386152553c8f40402f32b4992cb05`, but the run failed while GitHub reported the merge state as `UNKNOWN`. The workflow reported `path=none`; the preregistration requires `path=enabled` with an exact-head auto-merge request. The later rerun, strict queue, code-owner, and direct-push measurements were not run.

Cleanup cancelled the outstanding runs, closed the proposal, deleted the experiment ruleset and both created branches, and restored `allow_auto_merge`. All recorded runs are terminal, both exact refs are absent, and the before and after settings and ruleset projections match. See `raw/` for the sanitized evidence.

Verdict: FAIL
