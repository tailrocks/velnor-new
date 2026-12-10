import { join } from "node:path";
import { APP_LOGIN, evalBranchRules, expectedReadback, failedNames, listOf, normPolicy, keyedPagesOf, listed } from "./evaluate.ts";
import { confirmTerminal, createBaseBranch, deletableBranch, headOf, isOnlyCodeownersChange, refInventory, sameWorkflow } from "./decisions.ts";
import { completion, fail } from "./report.ts";
import type { MResult, MeasurementFile } from "./report.ts";
import { APP_PERMISSIONS, BASE_BRANCH, EXPERIMENT_WORKFLOW_PREFIX, NEG_BRANCH, OWNER_EMAIL, OWNER_LOGIN, OWNER_NAME, PLANNED_BRANCHES, PRODUCTION_APP_SLUG, REPO, RULESET_PAYLOAD, SETUP_SHA, WORKFLOW_FIX_PULL_REQUEST, WORKFLOW_SCOPE, arr, isSha, now, oauthScopes, obj, parse, same, str } from "./lib.ts";
import type { CommandRecord, Json, Obj, WaitRecord } from "./lib.ts";
import { commandsIn, refPath, repoPath } from "./env.ts";
import type { Env } from "./env.ts";
import { BRANCH_OF_DISPATCH_LABEL } from "./dispatch.ts";

export function cleanupOk(result: Obj): boolean {
  const waits = arr(result.waits).map(obj);
  return result.runs_terminal === true && result.prs_not_open === true && result.ruleset_deleted === true && arr(result.remaining_recorded_refs).length === 0 && arr(result.unreadable).length === 0 && waits.every((wait) => wait.outcome === "satisfied") && (result.projection_compared === false || result.projections_equal === true);
}

export function projectionOf(snapshot: Obj): Json {
  return { settings: snapshot.settings as Json, actions: snapshot.actions as Json, rulesets: snapshot.rulesets as Json, ruleset_inventory: snapshot.ruleset_inventory as Json, open_pull_requests: snapshot.open_pull_requests as Json, experiment_refs: snapshot.experiment_refs as Json };
}

function listItems(rec: CommandRecord, unreadable: string[]): Obj[] {
  return listed(listOf(rec), unreadable);
}

function runsOf(rec: CommandRecord, unreadable: string[]): Obj[] {
  return listed(keyedPagesOf(rec, "workflow_runs"), unreadable);
}

export function makeLab(env: Env) {
  const { api, list, useLog, readLog, step, record, setId, writeJson } = env;
  const L = env.ledger;
  const save = env.save;
  const STATE = env.paths.state;
  const commandsOf = (log: string): Json => commandsIn(env, log);

  async function capture(prefix: string): Promise<Obj> {
    const unreadable: string[] = [];
    const checked = (rec: CommandRecord): CommandRecord => {
      if (rec.exit_code !== 0) unreadable.push(`${rec.tag} exited ${rec.exit_code}`);
      return rec;
    };
    const repo = obj(parse(checked(await api(`${prefix}.repo`, `repos/${REPO}`))));
    const actions = obj(parse(checked(await api(`${prefix}.actions-permissions`, repoPath("actions/permissions")))));
    const rulesets = listItems(await list(`${prefix}.rulesets`, repoPath("rulesets?per_page=100")), unreadable);
    const inventory: Json[] = [];
    for (const entry of rulesets) {
      const detail = parse(checked(await api(`${prefix}.ruleset.${String(entry.id)}`, repoPath(`rulesets/${String(entry.id)}`))));
      inventory.push({ id: entry.id as Json, ...(normPolicy(detail) as Obj) });
    }
    const pulls = listItems(await list(`${prefix}.open-pulls`, repoPath("pulls?state=open&per_page=100")), unreadable);
    const refs: Obj = {};
    for (const branch of PLANNED_BRANCHES) {
      const found = refInventory(await api(`${prefix}.refs.${branch}`, refPath(branch)), branch);
      if (found.ok) refs[branch] = found.refs;
      else {
        unreadable.push(found.reason);
        refs[branch] = [];
      }
    }
    return {
      unreadable,
      settings: {
        allow_auto_merge: repo.allow_auto_merge as Json,
        default_branch: repo.default_branch as Json,
        delete_branch_on_merge: repo.delete_branch_on_merge as Json,
        visibility: repo.visibility as Json,
        allow_squash_merge: repo.allow_squash_merge as Json,
        allow_merge_commit: repo.allow_merge_commit as Json,
        allow_rebase_merge: repo.allow_rebase_merge as Json,
      },
      actions: { enabled: actions.enabled as Json, allowed_actions: actions.allowed_actions as Json, sha_pinning_required: actions.sha_pinning_required as Json },
      rulesets: rulesets.map((entry) => ({ id: entry.id as Json, name: entry.name as Json })).sort((a, b) => Number(a.id) - Number(b.id)),
      ruleset_inventory: inventory.sort((a, b) => Number(obj(a).id) - Number(obj(b).id)),
      open_pull_requests: pulls.map((pull) => ({ number: pull.number as Json, head: obj(pull.head).ref as Json, base: obj(pull.base).ref as Json })).sort((a, b) => Number(a.number) - Number(b.number)),
      experiment_refs: refs,
    };
  }

  async function readInflight(prefix: string): Promise<Obj> {
    const inflight: Obj = {};
    for (const status of ["queued", "in_progress", "waiting", "requested", "pending"]) {
      inflight[status] = obj(parse(await api(`${prefix}.inflight-${status}`, repoPath(`actions/workflows/tap-experiment.yml/runs?status=${status}&per_page=100`)))).total_count as Json;
    }
    return inflight;
  }

  function collisionReasons(snapshot: Obj, inflight: Obj): { reasons: string[]; experimentPulls: Obj[] } {
    const reasons: string[] = [];
    for (const reason of arr(snapshot.unreadable)) reasons.push(`the lab inventory could not be read, so no collision check passed: ${str(reason)}`);
    const experimentPulls = arr(snapshot.open_pull_requests).map(obj).filter((pull) => pull.base === BASE_BRANCH || pull.head === BASE_BRANCH || str(pull.head).startsWith("velnor/formula/"));
    if (arr(snapshot.rulesets).some((entry) => obj(entry).name === "tap-experiment")) reasons.push("collision: a ruleset named tap-experiment exists");
    for (const [branch, found] of Object.entries(obj(snapshot.experiment_refs))) if (arr(found).length > 0) reasons.push(`collision: branch ${branch} exists`);
    if (experimentPulls.length > 0) reasons.push("collision: an experiment pull request is open");
    for (const [status, count] of Object.entries(inflight)) if (count !== 0) reasons.push(`collision: ${String(count)} tap-experiment.yml run(s) are ${status}`);
    return { reasons, experimentPulls };
  }

  async function recheck(): Promise<{ status: "pass" | "fail"; reasons: string[]; observed: Obj }> {
    useLog("recheck");
    const inflight = await readInflight("recheck");
    const snapshot = await capture("recheck");
    const { reasons, experimentPulls } = collisionReasons(snapshot, inflight);
    const observed: Obj = { checked_at: now(), in_flight_tap_experiment_runs: inflight, rulesets: snapshot.rulesets as Json, branch_refs: snapshot.experiment_refs as Json, experiment_open_pull_requests: experimentPulls as unknown as Json, reasons, commands: commandsOf("recheck") };
    return { status: reasons.length === 0 ? "pass" : "fail", reasons, observed };
  }

  async function preflight(): Promise<{ status: "pass" | "fail"; reasons: string[]; observed: Obj; before: Obj }> {
    useLog("preflight");
    const reasons: string[] = [];
    const main = obj(parse(await api("preflight.main-ref", repoPath("git/ref/heads/main"))));
    const prs: Obj = {};
    for (const number of [414, 426, 428, WORKFLOW_FIX_PULL_REQUEST]) prs[String(number)] = obj(parse(await api(`preflight.pull-${number}`, repoPath(`pulls/${number}`))));
    const issues: Obj = {};
    for (const number of [425, 427]) issues[String(number)] = obj(parse(await api(`preflight.issue-${number}`, repoPath(`issues/${number}`))));
    const mergeShas = { fix_425: str(obj(prs["426"]).merge_commit_sha), fix_427: str(obj(prs["428"]).merge_commit_sha) };
    const compare: Obj = {};
    for (const [name, sha] of Object.entries(mergeShas)) compare[name] = obj(parse(await api(`preflight.compare-${name}`, repoPath(`compare/${sha}...main`)))).status as Json;
    const workflow = await api("preflight.workflow-tap-experiment", repoPath("contents/.github/workflows/tap-experiment.yml?ref=main"), ["-H", "Accept: application/vnd.github.raw"]);
    const text = workflow.stdout;
    const blobs: Obj = {};
    const mainContent: Obj = {};
    for (const name of ["tap-experiment", "tap-experiment-check", "tap-experiment-other"]) {
      const read = obj(parse(await api(`preflight.blob-main.${name}`, repoPath(`contents/.github/workflows/${name}.yml?ref=main`))));
      blobs[name] = read.sha as Json;
      mainContent[name] = read.content as Json;
    }
    const setupBlobs: Obj = {};
    const setupContent: Obj = {};
    for (const name of ["tap-experiment-check", "tap-experiment-other"]) {
      const read = obj(parse(await api(`preflight.blob-setup.${name}`, repoPath(`contents/.github/workflows/${name}.yml?ref=${SETUP_SHA}`))));
      setupBlobs[name] = read.sha as Json;
      setupContent[name] = read.content as Json;
    }
    const fixMerge = str(obj(prs[String(WORKFLOW_FIX_PULL_REQUEST)]).merge_commit_sha);
    const fixBlob = obj(parse(await api("preflight.blob-fix", repoPath(`contents/.github/workflows/tap-experiment.yml?ref=${fixMerge}`)))).sha;
    const markers = {
      settle_pr_read: text.includes("settle_pr_read()"),
      read_pr_settled: text.includes("read_pr_settled"),
      read_rest_settled: text.includes("read_rest_settled"),
      lagging_read_object: text.includes("try fromjson catch"),
      unknown_retry_seven_attempts: /attempt < 7/.test(text),
      negative_control_case: text.includes("NEGATIVE_BRANCH=velnor/formula/negative-control"),
      no_workflows_permission: !text.includes("permission-workflows"),
    };
    const bot = obj(parse(await api("preflight.bot", "users/tailrocks-lab-tap-bot%5Bbot%5D")));
    const secrets = obj(parse(await api("preflight.secrets", repoPath("actions/secrets"))));
    const repo = obj(parse(await api("preflight.repo-permissions", `repos/${REPO}`)));
    const setupSha = obj(parse(await api("preflight.setup-compare", repoPath(`compare/${SETUP_SHA}...main`)))).status;
    const user = obj(parse(await api("preflight.user", "user")));
    const scopes = oauthScopes((await api("preflight.owner-scopes", "user", ["--include"])).stdout);
    const installations = keyedPagesOf(await list("preflight.installations", `orgs/${REPO.split("/")[0]}/installations?per_page=100`), "installations");
    const installation = installations.ok ? installations.value.find((entry) => entry.app_slug === APP_LOGIN) : undefined;
    const permissions = obj(installation?.permissions);
    const production = installations.ok ? installations.value.find((entry) => entry.app_slug === PRODUCTION_APP_SLUG) : undefined;
    const productionPermissions = obj(production?.permissions);
    const level = (value: Json | undefined): string => (str(value) === "" ? "none" : str(value));
    const inflight = await readInflight("preflight");
    const before = await capture("before");
    const collision = collisionReasons(before, inflight);
    if (obj(prs["426"]).merged !== true || obj(issues["425"]).state !== "closed") reasons.push("velnor-lab pull request 426 (issue 425) is not merged and closed");
    if (obj(prs["428"]).merged !== true || obj(issues["427"]).state !== "closed") reasons.push("velnor-lab pull request 428 (issue 427) is not merged and closed");
    for (const [name, status] of Object.entries(compare)) if (status !== "identical" && status !== "ahead") reasons.push(`merge commit of ${name} is not an ancestor of lab main (${String(status)})`);
    if (!Object.values(markers).every(Boolean)) reasons.push("lab main tap-experiment.yml lacks a fix marker");
    for (const name of ["tap-experiment-check", "tap-experiment-other"]) if (!sameWorkflow(str(mainContent[name]), str(setupContent[name]))) reasons.push(`${name} workflow on main is not the setup commit's workflow on ubuntu-26.04`);
    if (bot.id !== 362544673 || bot.login !== "tailrocks-lab-tap-bot[bot]") reasons.push("bot identity differs from the plan");
    const secretNames = arr(secrets.secrets).map((entry) => str(obj(entry).name));
    if (!secretNames.includes("TAP_BOT_APP_ID") || !secretNames.includes("TAP_BOT_APP_PRIVATE_KEY")) reasons.push("App secrets are missing");
    if (obj(repo.permissions).admin !== true) reasons.push("the owner credential is not an administrator of the lab");
    if (user.login !== OWNER_LOGIN) reasons.push(`the owner credential is ${str(user.login) === "" ? "an unreadable user" : str(user.login)}, not ${OWNER_LOGIN}, so the administrator merge would not be the owner's`);
    if (scopes === null) reasons.push(`the owner credential's X-OAuth-Scopes could not be read, so the ${WORKFLOW_SCOPE} scope that its push of a workflow file needs is unverified`);
    else if (!scopes.includes(WORKFLOW_SCOPE)) reasons.push(`the owner credential lacks the ${WORKFLOW_SCOPE} OAuth scope (it has ${scopes.join(", ") || "none"}), so its push of .github/workflows/tap-experiment-check.yml would be refused`);
    if (!installations.ok) reasons.push(`the lab App installation could not be read: ${installations.reason}`);
    else if (installation === undefined) reasons.push(`no installation of ${APP_LOGIN} is visible to the owner credential`);
    else {
      if (installation.suspended_at !== null) reasons.push(`the installation of ${APP_LOGIN} is suspended`);
      for (const name of [...new Set([...Object.keys(APP_PERMISSIONS), ...Object.keys(permissions)])].sort()) {
        const expected = APP_PERMISSIONS[name];
        if (permissions[name] !== expected) reasons.push(`the installation of ${APP_LOGIN} is granted ${name} ${level(permissions[name])}, not ${expected ?? "absent"}, so its permissions differ from production's`);
      }
      if (production === undefined) reasons.push(`no installation of ${PRODUCTION_APP_SLUG} is visible to the owner credential, so the permissions of ${APP_LOGIN} cannot be compared with production's`);
      else {
        for (const name of [...new Set([...Object.keys(permissions), ...Object.keys(productionPermissions)])].sort()) {
          if (permissions[name] !== productionPermissions[name]) reasons.push(`the installation of ${APP_LOGIN} is granted ${name} ${level(permissions[name])}, but the installation of ${PRODUCTION_APP_SLUG} is granted ${name} ${level(productionPermissions[name])}`);
        }
      }
    }
    if (obj(prs[String(WORKFLOW_FIX_PULL_REQUEST)]).merged !== true) reasons.push(`velnor-lab pull request ${WORKFLOW_FIX_PULL_REQUEST} is not merged`);
    else if (!isSha(fixBlob) || fixBlob !== blobs["tap-experiment"]) reasons.push(`the installed tap-experiment.yml is not the file at the merge commit of velnor-lab pull request ${WORKFLOW_FIX_PULL_REQUEST}`);
    reasons.push(...collision.reasons);
    if (setupSha !== "identical" && setupSha !== "ahead") reasons.push("setup SHA is not reachable from lab main");
    const observed: Obj = {
      checked_at: now(),
      prerequisites: {
        lab_main_head: obj(main.object).sha as Json,
        pull_requests: Object.fromEntries(Object.entries(prs).map(([number, pull]) => [number, { merged: obj(pull).merged as Json, merged_at: obj(pull).merged_at as Json, merge_commit_sha: obj(pull).merge_commit_sha as Json, title: obj(pull).title as Json }])),
        issues: Object.fromEntries(Object.entries(issues).map(([number, issue]) => [number, { state: obj(issue).state as Json, closed_at: obj(issue).closed_at as Json }])),
        merge_commit_vs_main: compare,
        fix_markers_on_main: markers,
        workflow_blobs_on_main: blobs,
        workflow_blobs_at_setup: setupBlobs,
        setup_sha: SETUP_SHA,
        setup_sha_vs_main: setupSha as Json,
        secret_names: secretNames,
        bot: { id: bot.id as Json, login: bot.login as Json, type: bot.type as Json },
        owner_permissions: obj(repo.permissions) as Json,
        in_flight_tap_experiment_runs: inflight,
        owner_user: { login: user.login as Json, id: user.id as Json },
        owner_scopes: scopes,
        lab_app_installation: installation === undefined ? null : { app_slug: installation.app_slug as Json, suspended_at: installation.suspended_at as Json, repository_selection: installation.repository_selection as Json, permissions: permissions as Json },
        production_app_installation: production === undefined ? null : { app_slug: production.app_slug as Json, suspended_at: production.suspended_at as Json, repository_selection: production.repository_selection as Json, permissions: productionPermissions as Json },
        workflow_identity: { pull_request: WORKFLOW_FIX_PULL_REQUEST, merged: obj(prs[String(WORKFLOW_FIX_PULL_REQUEST)]).merged as Json, merge_commit_sha: fixMerge, installed_blob: blobs["tap-experiment"] as Json, merge_commit_blob: fixBlob as Json },
      },
      collision_check: {
        rulesets: before.rulesets as Json,
        branch_refs: before.experiment_refs as Json,
        experiment_open_pull_requests: collision.experimentPulls as unknown as Json,
      },
      reasons,
      commands: commandsOf("preflight"),
    };
    return { status: reasons.length === 0 ? "pass" : "fail", reasons, observed, before };
  }

  async function cleanup(logName: string): Promise<Obj> {
    useLog(logName);
    const ledger = env.loadLedger();
    const startedAt = now();
    const actions: Json[] = [];
    const unreadable: string[] = [];
    const cancelWaits: WaitRecord[] = [];
    const unconfirmed = arr(ledger.intents.unconfirmed_branches).map(obj);
    const recovered: string[] = [];
    for (const branch of [...new Set(unconfirmed.map((entry) => str(entry.branch)))]) {
      const found = refInventory(await api(`cleanup.unconfirmed.${branch}`, refPath(branch)), branch);
      if (!found.ok) {
        unreadable.push(found.reason);
        continue;
      }
      const pushedHeads = unconfirmed.filter((entry) => entry.branch === branch).map((entry) => str(entry.head));
      if (found.refs.length === 1 && pushedHeads.includes(str(obj(found.refs[0]!.object).sha))) recovered.push(branch);
    }
    const recordedBranches = new Set([...ledger.created.branches, ...recovered]);
    const runIds = new Set<number>(ledger.created.runs);
    for (const head of ledger.created.heads) {
      for (const entry of runsOf(await list(`cleanup.runs-for-head.${head.slice(0, 12)}`, repoPath(`actions/runs?head_sha=${head}&per_page=100`)), unreadable)) {
        if (str(entry.name).startsWith(EXPERIMENT_WORKFLOW_PREFIX) && recordedBranches.has(str(entry.head_branch))) runIds.add(Number(entry.id));
      }
    }
    const runStates: Json[] = [];
    for (const id of [...runIds].sort((a, b) => a - b)) {
      const confirmed = await confirmTerminal({
        id,
        clock: env.clock,
        read: async () => obj(parse(await api(`cleanup.run.${id}`, repoPath(`actions/runs/${id}`)))),
        cancel: async () => actions.push({ action: "cancel run", id, exit_code: (await api(`cleanup.cancel.${id}`, repoPath(`actions/runs/${id}/cancel`), ["--method", "POST"])).exit_code }),
        forceCancel: async () => actions.push({ action: "force-cancel run", id, exit_code: (await api(`cleanup.force-cancel.${id}`, repoPath(`actions/runs/${id}/force-cancel`), ["--method", "POST"])).exit_code }),
      });
      cancelWaits.push(...confirmed.waits);
      runStates.push({ id, status: confirmed.state.status as Json, conclusion: confirmed.state.conclusion as Json });
    }
    const prNumbers = new Set<number>(ledger.created.prs);
    const prStates: Json[] = [];
    for (const number of [...prNumbers].sort((a, b) => a - b)) {
      const before = obj(parse(await api(`cleanup.pr.${number}`, repoPath(`pulls/${number}`))));
      if (before.state === "open") {
        const closed = await api(`cleanup.close-pr.${number}`, repoPath(`pulls/${number}`), ["--method", "PATCH", "-F", "state=closed"]);
        actions.push({ action: "close pull request", number, exit_code: closed.exit_code });
      }
      const after = obj(parse(await api(`cleanup.pr-after.${number}`, repoPath(`pulls/${number}`))));
      prStates.push({ number, state: after.state as Json, merged: after.merged as Json, merged_at: after.merged_at as Json });
    }
    let rulesetId = ledger.created.ruleset;
    let rulesetLookupFailed = false;
    if (rulesetId === null && ledger.created.ruleset_intent) {
      const lookup = listOf(await list("cleanup.rulesets-by-name", repoPath("rulesets?per_page=100")));
      if (!lookup.ok) {
        unreadable.push(lookup.reason);
        rulesetLookupFailed = true;
      } else {
        const found = lookup.value.filter((entry) => entry.name === "tap-experiment");
        if (found.length === 1) rulesetId = Number(found[0]!.id);
        if (found.length > 1) {
          unreadable.push(`cleanup.rulesets-by-name matched ${found.length} rulesets named tap-experiment`);
          rulesetLookupFailed = true;
        }
      }
    }
    let rulesetDeleted = false;
    if (rulesetId !== null) {
      const present = await api(`cleanup.ruleset-read.${rulesetId}`, repoPath(`rulesets/${rulesetId}`));
      if (present.exit_code === 0) {
        const removed = await api(`cleanup.delete-ruleset.${rulesetId}`, repoPath(`rulesets/${rulesetId}`), ["--method", "DELETE"]);
        actions.push({ action: "delete ruleset", id: rulesetId, exit_code: removed.exit_code });
      }
      const afterList = listOf(await list("cleanup.rulesets-after", repoPath("rulesets?per_page=100")));
      if (!afterList.ok) unreadable.push(afterList.reason);
      rulesetDeleted = afterList.ok && !afterList.value.some((entry) => entry.id === rulesetId);
    } else {
      rulesetDeleted = !rulesetLookupFailed;
    }
    const orderedBranches = [...recordedBranches].sort((a, b) => Number(a === BASE_BRANCH) - Number(b === BASE_BRANCH));
    for (const branch of orderedBranches) {
      const found = refInventory(await api(`cleanup.refs.${branch}`, refPath(branch)), branch);
      if (!found.ok) {
        unreadable.push(found.reason);
        continue;
      }
      if (found.refs.length > 0) {
        const sha = str(obj(found.refs[0]!.object).sha);
        // The owner pushes the negative-control branch and enrolls its own commit; a dispatch RECORD only names what the run saw there, so it never decides which head is ours. Every other branch is the dispatch's own push.
        const ownerPushed = branch === NEG_BRANCH;
        const headSource = ownerPushed ? "the owner's pushed head" : "the confirmed dispatch RECORD resultingHead";
        const noHead = ownerPushed ? "no pushed head of the owner is recorded for this branch" : "no confirmed dispatch RECORD names a resultingHead for this branch";
        const confirmedHeads = ownerPushed
          ? [...arr(obj(ledger.intents.pushed_heads)[branch]), ...unconfirmed.filter((entry) => entry.branch === branch).map((entry) => entry.head)].map(str).filter(isSha)
          : Object.values(ledger.steps).map(obj).filter((entry) => BRANCH_OF_DISPATCH_LABEL[str(entry.label)] === branch).map((entry) => str(obj(entry.record).resultingHead)).filter(isSha);
        const confirmedHead = confirmedHeads.at(-1) ?? "";
        if (!deletableBranch(branch, sha, confirmedHead)) {
          actions.push({ action: "keep branch", branch, head: sha, reason: confirmedHead === "" ? noHead : `its current head ${sha} does not match ${headSource} ${confirmedHead}` });
          continue;
        }
        const removed = await api(`cleanup.delete-ref.${branch}`, repoPath(`git/refs/heads/${branch}`), ["--method", "DELETE"]);
        actions.push({ action: "delete branch", branch, exit_code: removed.exit_code });
      }
    }
    const remaining: Json[] = [];
    for (const branch of orderedBranches) {
      const found = refInventory(await api(`cleanup.refs-after.${branch}`, refPath(branch)), branch);
      if (found.ok) remaining.push(...found.refs);
      else unreadable.push(found.reason);
    }
    let restored: Json = null;
    if (ledger.created.auto_merge_intent && ledger.original.allow_auto_merge !== null) {
      const restore = await api("cleanup.restore-auto-merge", `repos/${REPO}`, ["--method", "PATCH", "-F", `allow_auto_merge=${String(ledger.original.allow_auto_merge)}`]);
      actions.push({ action: "restore allow_auto_merge", value: ledger.original.allow_auto_merge, exit_code: restore.exit_code });
      restored = obj(parse(await api("cleanup.repo-after-restore", `repos/${REPO}`))).allow_auto_merge as Json;
    }
    const after = await capture("cleanup.after");
    unreadable.push(...arr(after.unreadable).map(str));
    const compared = ledger.original.projection !== null;
    const projectionsEqual = compared ? same(ledger.original.projection, projectionOf(after)) : null;
    const stops = [...unreadable, ...cancelWaits.filter((wait) => wait.outcome !== "satisfied").map((wait) => wait.name)];
    return {
      predicates: { measurement_complete: completion(stops) } as unknown as Json,
      started_at: startedAt,
      finished_at: now(),
      cleanup_order: ["cancel outstanding runs", "close recorded pull requests", "delete ruleset", "delete recorded branches", "restore allow_auto_merge", "compare projections"],
      created: { ruleset: ledger.created.ruleset, branches: ledger.created.branches, prs: [...prNumbers].sort((a, b) => a - b), runs: [...runIds].sort((a, b) => a - b), heads: ledger.created.heads },
      actions,
      runs: runStates,
      waits: cancelWaits as unknown as Json,
      unreadable,
      runs_terminal: runStates.every((entry) => obj(entry).status === "completed"),
      pull_requests: prStates,
      prs_not_open: prStates.every((entry) => obj(entry).state === "closed"),
      ruleset_deleted: rulesetDeleted,
      deleted_ruleset_id: rulesetId,
      remaining_recorded_refs: remaining,
      original_allow_auto_merge: ledger.original.allow_auto_merge,
      restored_allow_auto_merge: restored,
      projection_after: projectionOf(after),
      projection_compared: compared,
      projections_equal: projectionsEqual,
      commands: commandsOf(logName),
    };
  }

  async function setup(before: Obj): Promise<{ ruleset: MResult; branchRules: MeasurementFile }> {
    useLog("setup");
    const startedAt = now();
    L.original.allow_auto_merge = obj(before.settings).allow_auto_merge as boolean;
    L.original.projection = projectionOf(before);
    save();
    const stopped = (reason: string): { ruleset: MResult; branchRules: MeasurementFile } => ({ ruleset: fail(reason, { commands: commandsOf("setup") }), branchRules: { status: "not_run", reason, observed: null } });
    const autoMerge = await step("setup:auto-merge", async () => {
      L.created.auto_merge_intent = true;
      save();
      const patched = await api("setup.allow-auto-merge", `repos/${REPO}`, ["--method", "PATCH", "-F", "allow_auto_merge=true"]);
      return { exit_code: patched.exit_code };
    });
    if (autoMerge.exit_code !== 0) return stopped("allow_auto_merge could not be enabled");
    const ref = await step("setup:ref", async () => {
      const created = await createBaseBranch(
        () => api("setup.create-ref", repoPath("git/refs"), ["--method", "POST", "-f", `ref=refs/heads/${BASE_BRANCH}`, "-f", `sha=${SETUP_SHA}`]),
        () => record("branches", BASE_BRANCH),
      );
      return { exit_code: created ? 0 : 1 };
    });
    if (ref.exit_code !== 0) return stopped(`the ${BASE_BRANCH} branch could not be created, so nothing about it is recorded for cleanup`);
    const createdHead = headOf(await api("setup.ref-after-create", repoPath(`git/ref/heads/${BASE_BRANCH}`)));
    if (createdHead !== SETUP_SHA) return stopped(`the ${BASE_BRANCH} branch head ${createdHead === "" ? "could not be read and" : createdHead} is not the setup commit ${SETUP_SHA}`);
    const owners = await step("setup:codeowners", async () => {
      const content = Buffer.from("/.github/ @donbeave\n/CODEOWNERS @donbeave\n").toString("base64");
      const put = await api("setup.codeowners", repoPath("contents/CODEOWNERS"), [
        "--method",
        "PUT",
        "-f",
        `message=chore: add experiment code owners\n\nSigned-off-by: ${OWNER_NAME} <${OWNER_EMAIL}>`,
        "-f",
        `content=${content}`,
        "-f",
        `branch=${BASE_BRANCH}`,
        "-f",
        `author[name]=${OWNER_NAME}`,
        "-f",
        `author[email]=${OWNER_EMAIL}`,
        "-f",
        `committer[name]=${OWNER_NAME}`,
        "-f",
        `committer[email]=${OWNER_EMAIL}`,
      ]);
      return { exit_code: put.exit_code, commit: str(obj(obj(parse(put)).commit).sha) };
    });
    if (owners.exit_code !== 0) return stopped("the CODEOWNERS file could not be added to the branch");
    const withOwners = headOf(await api("setup.ref-after-owners", repoPath(`git/ref/heads/${BASE_BRANCH}`)));
    if (!isSha(owners.commit) || withOwners !== owners.commit) return stopped(`the ${BASE_BRANCH} branch head ${withOwners === "" ? "could not be read and" : withOwners} is not the CODEOWNERS commit ${owners.commit}`);
    const rulesetStep = await step("setup:ruleset", async () => {
      L.created.ruleset_intent = true;
      save();
      const payloadPath = join(STATE, "ruleset-payload.json");
      writeJson(payloadPath, RULESET_PAYLOAD);
      const post = await api("setup.create-ruleset", repoPath("rulesets"), ["--method", "POST", "--input", payloadPath]);
      const body = obj(parse(post));
      if (typeof body.id === "number") {
        L.created.ruleset = body.id;
        save();
        setId("RULESET_ID", body.id);
      }
      return { exit_code: post.exit_code, id: (body.id ?? null) as Json };
    });
    const refRead = obj(parse(await api("setup.read-ref", repoPath(`git/ref/heads/${BASE_BRANCH}`))));
    const finalHead = str(obj(refRead.object).sha);
    const compareBase = obj(parse(await api("setup.compare-base", repoPath(`compare/${SETUP_SHA}...${finalHead === "" ? BASE_BRANCH : finalHead}`))));
    const codeowners = obj(parse(await api("setup.read-codeowners", repoPath(`contents/CODEOWNERS?ref=${BASE_BRANCH}`))));
    const id = rulesetStep.id as number | null;
    const readback = id === null ? {} : obj(parse(await api("setup.readback-ruleset", repoPath(`rulesets/${id}`))));
    const rules = arr(readback.rules).map(obj);
    const pullRule = obj(rules.find((rule) => rule.type === "pull_request")?.parameters);
    const tuple: Json = [pullRule.require_code_owner_review as Json, pullRule.dismiss_stale_reviews_on_push as Json, pullRule.required_approving_review_count as Json, pullRule.allowed_merge_methods as Json];
    const refName = obj(obj(readback.conditions).ref_name);
    const assertions = {
      active: readback.enforcement === "active",
      ref_exact: same(refName.include as Json, ["refs/heads/tap-experiment"]) && same(refName.exclude as Json, []),
      tuple_ok: same(tuple, [true, true, 0, ["squash"]]),
      norm_equal: id !== null && same(normPolicy(readback), normPolicy(expectedReadback(RULESET_PAYLOAD))),
      base_head_is_codeowners_commit: isSha(finalHead) && finalHead === owners.commit,
      base_change_is_codeowners_only: isOnlyCodeownersChange(compareBase),
    };
    const observed: Obj = {
      predicates: { measurement_complete: completion([]) } as unknown as Json,
      setup_sha: SETUP_SHA,
      setup_started_at: startedAt,
      tap_experiment_ref: obj(refRead.object).sha as Json,
      codeowners_blob: codeowners.sha as Json,
      codeowners_path: codeowners.path as Json,
      ruleset_id: id,
      assertions,
      pull_request_tuple: tuple,
      comparison: "NORM of the readback equals NORM of the payload completed with the pull_request server defaults of plan.md; NORM keeps every parameter and sorts keys and arrays",
      payload: RULESET_PAYLOAD,
      expected_readback: expectedReadback(RULESET_PAYLOAD),
      readback,
      commands: commandsOf("setup"),
    };
    const branchRules = await captureBranchRules(id);
    if (!Object.values(assertions).every(Boolean)) return { ruleset: { status: "fail", reason: `ruleset readback does not match the payload: ${Object.entries(assertions).filter(([, v]) => !v).map(([k]) => k).join(", ")}`, observed }, branchRules };
    return { ruleset: { status: "pass", observed }, branchRules };
  }

  async function captureBranchRules(rulesetId: number | null): Promise<MeasurementFile> {
    useLog("branch-rules");
    await api("branch-rules.rules", repoPath(`rules/branches/${BASE_BRANCH}`), [], { log: "branch-rules" });
    await api("branch-rules.protection", repoPath(`branches/${BASE_BRANCH}/protection`), ["--include"], { log: "branch-rules" });
    const commands = readLog("branch-rules");
    const predicates = evalBranchRules(commands, rulesetId);
    const failed = failedNames(predicates);
    const observed: Obj = { predicates: predicates as unknown as Json, evaluated_at: now(), commands: commands as unknown as Json };
    return failed.length === 0 ? { status: "pass", observed } : { status: "fail", reason: `branch rules predicate failed: ${failed.join(", ")}`, observed };
  }

  return { capture, preflight, recheck, cleanup, setup };
}
