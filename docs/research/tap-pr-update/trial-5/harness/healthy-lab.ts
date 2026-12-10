import { endpointIs, route, tagIs } from "./fake-env.ts";
import type { Call, Reply, Responder } from "./fake-env.ts";
import { SETUP_SHA } from "./lib.ts";

const WORKFLOW = "name: Tap experiment\njobs:\n  a:\n    runs-on: ubuntu-26.04\n";
export const MAIN_SHA = "e".repeat(40);

export const dispatchWorkflow = [
  "settle_pr_read() { :; }",
  "read_pr_settled",
  "read_rest_settled",
  "jq 'try fromjson catch {}'",
  "if [ attempt < 7 ]; then :; fi",
  "NEGATIVE_BRANCH=velnor/formula/negative-control",
].join("\n");

// The reply of `gh api --include user`: the status line, the headers GitHub sends for a token, a blank line and the body.
export const ownerScopesReply = (scopes: string): Reply => ({ stdout: `HTTP/2.0 200 OK\r\nContent-Type: application/json\r\nX-Oauth-Scopes: ${scopes}\r\n\r\n{"login":"donbeave"}` });

export function healthyLab(overrides: Array<[(call: Call) => boolean, Reply | ((call: Call) => Reply)]> = []): Responder {
  const content = Buffer.from(WORKFLOW).toString("base64");
  return route(
    ...overrides,
    [endpointIs(/git\/ref\/heads\/main$/), { stdout: { object: { sha: MAIN_SHA } } }],
    [endpointIs(/pulls\/(414|426|428|446)$/), { stdout: { merged: true, merged_at: "2026-12-05T00:00:00Z", merge_commit_sha: "c".repeat(40), title: "t" } }],
    [endpointIs(/issues\/(425|427)$/), { stdout: { state: "closed", closed_at: "2026-12-05T00:00:00Z" } }],
    [endpointIs(/compare\/.*\.\.\.main$/), { stdout: { status: "ahead" } }],
    [tagIs(/^preflight\.workflow-tap-experiment$/), { stdout: dispatchWorkflow }],
    [tagIs(/^preflight\.blob-main\./), { stdout: { sha: "b".repeat(40), content } }],
    [tagIs(/^preflight\.blob-setup\./), { stdout: { sha: "a".repeat(40), content } }],
    [tagIs(/^preflight\.blob-fix$/), { stdout: { sha: "b".repeat(40), content } }],
    [tagIs(/^preflight\.owner-scopes$/), ownerScopesReply("admin:org, delete_repo, gist, project, repo, workflow, write:packages")],
    [endpointIs(/^user$/), { stdout: { id: 139017, login: "donbeave", type: "User" } }],
    [(call) => call.kind === "list" && /^orgs\/tailrocks\/installations\?/.test(call.endpoint), { stdout: [{ total_count: 3, installations: [{ app_slug: "dco-2", suspended_at: null, permissions: { pull_requests: "write" } }, { app_slug: "tailrocks-lab-tap-bot", suspended_at: null, repository_selection: "selected", permissions: { contents: "write", metadata: "read", pull_requests: "write" } }, { app_slug: "tailrocks-tap-bot", suspended_at: null, repository_selection: "all", permissions: { contents: "write", metadata: "read", pull_requests: "write" } }] }] }],
    [endpointIs(/users\/tailrocks-lab-tap-bot/), { stdout: { id: 362544673, login: "tailrocks-lab-tap-bot[bot]", type: "Bot" } }],
    [endpointIs(/actions\/secrets$/), { stdout: { secrets: [{ name: "TAP_BOT_APP_ID" }, { name: "TAP_BOT_APP_PRIVATE_KEY" }] } }],
    [endpointIs(/actions\/workflows\/tap-experiment\.yml\/runs/), { stdout: { total_count: 0 } }],
    [endpointIs(/actions\/permissions$/), { stdout: { enabled: true, allowed_actions: "all", sha_pinning_required: false } }],
    [(call) => call.kind === "list" && /rulesets\?per_page=100$/.test(call.endpoint), { stdout: [[]] }],
    [(call) => call.kind === "list" && /pulls\?state=open/.test(call.endpoint), { stdout: [[]] }],
    [endpointIs(/git\/matching-refs\/heads\//), { stdout: [] }],
    [endpointIs(/^repos\/tailrocks\/velnor-lab$/), { stdout: { permissions: { admin: true }, allow_auto_merge: false, default_branch: "main", delete_branch_on_merge: true, visibility: "private", allow_squash_merge: true, allow_merge_commit: false, allow_rebase_merge: false } }],
  );
}

export const SETUP = SETUP_SHA;
