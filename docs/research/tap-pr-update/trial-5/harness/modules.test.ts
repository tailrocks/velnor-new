import { describe, expect, test } from "bun:test";
import { makeDispatch } from "./dispatch.ts";
import { expectedReadback, pred } from "./evaluate.ts";
import { emptyLedger, endpointIs, fakeEnv, route, tagIs } from "./fake-env.ts";
import type { Reply } from "./fake-env.ts";
import { dispatchWorkflow, healthyLab, ownerScopesReply } from "./healthy-lab.ts";
import { cleanupOk, makeLab } from "./lab.ts";
import { makeTrial } from "./trial.ts";
import { RULESET_PAYLOAD, SETUP_SHA as SETUP, obj } from "./lib.ts";
import type { Json, Obj, WaitRecord } from "./lib.ts";

const ref = (branch: string, sha = "a".repeat(40)): Obj => ({ ref: `refs/heads/${branch}`, object: { sha } });
const expiredWait = (name: string): WaitRecord => ({ name, measures: "m", started_at: "t", ended_at: "t", waited_seconds: 21601, outcome: "expired", bound: "queue", bound_seconds: 21600, polls: 3, ended_by: "bound of 21600 seconds reached" });

describe("preflight and the trial before the first write", () => {
  test("a healthy lab passes the preflight", async () => {
    const { env } = fakeEnv(healthyLab());
    const result = await makeLab(env).preflight();
    expect(result.reasons).toEqual([]);
    expect(result.status).toBe("pass");
  });

  test("a lab workflow that still requests the workflows permission fails the preflight", async () => {
    const { env } = fakeEnv(healthyLab([[tagIs(/^preflight\.workflow-tap-experiment$/), { stdout: `${dispatchWorkflow}\npermission-workflows: write` }]]));
    const result = await makeLab(env).preflight();
    expect(result.status).toBe("fail");
    expect(result.reasons).toContain("lab main tap-experiment.yml lacks a fix marker");
  });

  test("a lab workflow without the negative-control case fails the preflight", async () => {
    const stale = "settle_pr_read() { :; }\nread_pr_settled\nread_rest_settled\njq 'try fromjson catch {}'\nif [ attempt < 7 ]; then :; fi";
    const { env } = fakeEnv(healthyLab([[tagIs(/^preflight\.workflow-tap-experiment$/), { stdout: stale }]]));
    const result = await makeLab(env).preflight();
    expect(result.status).toBe("fail");
    expect(result.reasons).toContain("lab main tap-experiment.yml lacks a fix marker");
  });

  for (const [name, answer] of [
    ["a failed read", { exit_code: 1, stdout: { message: "Server Error" } }],
    ["an error object read with exit 0", { exit_code: 0, stdout: { message: "Not Found" } }],
    ["a read that is not JSON", { exit_code: 0, stdout: "upstream error" }],
  ] as const) {
    test(`${name} of the tap-experiment branch inventory fails the preflight and the trial makes no write`, async () => {
      const lab = fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), answer]]));
      const result = await makeLab(lab.env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons.some((reason) => reason.includes("could not be read") && reason.includes("tap-experiment"))).toBe(true);

      const trial = fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), answer]]));
      await makeTrial(trial.env).trial();
      expect(trial.writes()).toEqual([]);
      expect(trial.env.ledger.created.branches).toEqual([]);
      expect(trial.env.ledger.created.auto_merge_intent).toBe(false);
      const summary = JSON.parse(String(trial.files.get("/raw/summary.json"))) as { verdict: string; measurements: Record<string, { status: string }> };
      expect(summary.verdict).toBe("FAIL");
      expect(summary.measurements["1"]!.status).toBe("fail");
      expect(summary.measurements["3"]!.status).toBe("not_run");
    });
  }

  test("an unreadable ruleset list or open pull request list also fails the preflight", async () => {
    for (const pattern of [/rulesets\?per_page=100$/, /pulls\?state=open/]) {
      const lab = fakeEnv(healthyLab([[(call) => call.kind === "list" && pattern.test(call.endpoint), { exit_code: 1, stdout: { message: "Bad credentials" } }]]));
      const result = await makeLab(lab.env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons.some((reason) => reason.includes("could not be read"))).toBe(true);
    }
  });

  for (const [list, pattern] of [
    ["ruleset", /rulesets\?per_page=100$/],
    ["open pull request", /pulls\?state=open/],
  ] as const) {
    for (const [name, answer, reason] of [
      ["an object that is not a list", { exit_code: 0, stdout: { message: "not a list" } }, "did not return a list"],
      ["malformed JSON", { exit_code: 0, stdout: "{not json" }, "did not return JSON"],
    ] as const) {
      test(`a ${list} inventory that exits 0 with ${name} fails the preflight and the trial makes no write`, async () => {
        const responder = healthyLab([[(call) => call.kind === "list" && pattern.test(call.endpoint), answer]]);
        const result = await makeLab(fakeEnv(responder).env).preflight();
        expect(result.status).toBe("fail");
        expect(result.reasons.some((entry) => entry.includes("could not be read") && entry.includes(reason))).toBe(true);
        const trial = fakeEnv(healthyLab([[(call) => call.kind === "list" && pattern.test(call.endpoint), answer]]));
        await makeTrial(trial.env).trial();
        expect(trial.writes()).toEqual([]);
        expect(trial.env.ledger.created.auto_merge_intent).toBe(false);
      });
    }
  }

  test("an installed tap workflow on ubuntu-24.04 fails the preflight", async () => {
    const onMain24 = Buffer.from("name: Tap experiment\njobs:\n  a:\n    runs-on: ubuntu-24.04\n").toString("base64");
    const lab = fakeEnv(healthyLab([[tagIs(/^preflight\.blob-main\.tap-experiment-check$/), { stdout: { sha: "b".repeat(40), content: onMain24 } }]]));
    const result = await makeLab(lab.env).preflight();
    expect(result.status).toBe("fail");
    expect(result.reasons).toEqual(["tap-experiment-check workflow on main is not the setup commit's workflow on ubuntu-26.04"]);
  });

  test("an existing tap-experiment branch is a collision", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), { stdout: [ref("tap-experiment")] }]]));
    const result = await makeLab(lab.env).preflight();
    expect(result.reasons).toContain("collision: branch tap-experiment exists");
  });

  describe("the owner identity", () => {
    test("a healthy preflight records the user that the administrator merge runs as", async () => {
      const result = await makeLab(fakeEnv(healthyLab()).env).preflight();
      expect(obj(obj(result.observed.prerequisites).owner_user)).toEqual({ login: "donbeave", id: 139017 });
    });

    test("a credential of another user fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.user$/), { stdout: { id: 1, login: "someone-else" } }]])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toEqual(["the owner credential is someone-else, not donbeave, so the administrator merge would not be the owner's"]);
    });

    test("an unreadable user fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.user$/), { exit_code: 1, stdout: { message: "Bad credentials" } }]])).env).preflight();
      expect(result.reasons).toEqual(["the owner credential is an unreadable user, not donbeave, so the administrator merge would not be the owner's"]);
    });
  });

  describe("the OAuth scopes of the owner credential", () => {
    test("the recorded receipts carry only the identity fields and the scopes header", async () => {
      const profile = { login: "donbeave", id: 139017, email: "e@example.com", bio: "b", company: "c", blog: "w", location: "l", name: "n", type: "User" };
      const lab = fakeEnv(healthyLab([[tagIs(/^preflight\.user$/), { stdout: profile }]]));
      await makeLab(lab.env).preflight();
      const records = lab.env.readLog("preflight");
      const user = records.find((entry) => entry.tag === "preflight.user")!;
      expect(Object.keys(JSON.parse(user.stdout) as Obj).sort()).toEqual(["id", "login"]);
      const scopes = records.find((entry) => entry.tag === "preflight.owner-scopes")!;
      expect(scopes.stdout.split("\r\n")).toEqual(["HTTP/2.0 200 OK", "X-Oauth-Scopes: admin:org, delete_repo, gist, project, repo, workflow, write:packages", "", ""]);
    });

    test("a credential with the workflow scope passes and its scopes are recorded", async () => {
      const lab = fakeEnv(healthyLab());
      const result = await makeLab(lab.env).preflight();
      expect(result.status).toBe("pass");
      expect(obj(result.observed.prerequisites).owner_scopes).toEqual(["admin:org", "delete_repo", "gist", "project", "repo", "workflow", "write:packages"]);
      expect(lab.calls.find((call) => call.tag === "preflight.owner-scopes")!.argv).toEqual(["--include"]);
      expect(lab.writes()).toEqual([]);
    });

    test("a credential without the workflow scope fails the preflight before any write", async () => {
      const lab = fakeEnv(healthyLab([[tagIs(/^preflight\.owner-scopes$/), ownerScopesReply("admin:org, repo")]]));
      const result = await makeLab(lab.env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toEqual(["the owner credential lacks the workflow OAuth scope (it has admin:org, repo), so its push of .github/workflows/tap-experiment-check.yml would be refused"]);
      expect(lab.writes()).toEqual([]);
    });

    test("a scope that only contains the word workflow is not the workflow scope", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.owner-scopes$/), ownerScopesReply("repo, read:workflow-runs")]])).env).preflight();
      expect(result.reasons.length).toBe(1);
      expect(result.reasons[0]).toContain("lacks the workflow OAuth scope");
    });

    test("a response without an X-OAuth-Scopes header leaves the scope unverified and fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.owner-scopes$/), { stdout: "HTTP/2.0 200 OK\r\n\r\n{}" }]])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toEqual(["the owner credential's X-OAuth-Scopes could not be read, so the workflow scope that its push of a workflow file needs is unverified"]);
    });

    test("a failed read of the scopes fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.owner-scopes$/), { exit_code: 1, stdout: "gh: Bad credentials (HTTP 401)" }]])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons.length).toBe(1);
      expect(result.reasons[0]).toContain("could not be read");
    });
  });

  describe("the permissions the lab App installation was granted", () => {
    const write: Record<string, string> = { contents: "write", metadata: "read", pull_requests: "write" };
    const installation = (permissions: Obj, extra: Obj = {}, production: Obj | null = write) => [(call: { kind: string; endpoint: string }) => call.kind === "list" && /^orgs\/tailrocks\/installations\?/.test(call.endpoint), { stdout: [{ total_count: 2, installations: [{ app_slug: "tailrocks-lab-tap-bot", suspended_at: null, permissions, ...extra }, ...(production === null ? [] : [{ app_slug: "tailrocks-tap-bot", suspended_at: null, permissions: production }])] }] }] as NonNullable<Parameters<typeof healthyLab>[0]>[number];

    test("exactly contents write, metadata read and pull_requests write pass and are recorded", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation(write, { repository_selection: "selected" })])).env).preflight();
      expect(result.status).toBe("pass");
      expect(obj(obj(result.observed.prerequisites).lab_app_installation)).toEqual({ app_slug: "tailrocks-lab-tap-bot", suspended_at: null, repository_selection: "selected", permissions: write });
    });

    for (const name of ["contents", "pull_requests"]) {
      test(`${name} granted read only fails the preflight`, async () => {
        const result = await makeLab(fakeEnv(healthyLab([installation({ ...write, [name]: "read" })])).env).preflight();
        expect(result.status).toBe("fail");
        expect(result.reasons).toEqual([`the installation of tailrocks-lab-tap-bot is granted ${name} read, not write, so its permissions differ from production's`, `the installation of tailrocks-lab-tap-bot is granted ${name} read, but the installation of tailrocks-tap-bot is granted ${name} write`]);
      });

      test(`${name} not granted at all fails the preflight`, async () => {
        const { [name]: _removed, ...rest } = write;
        const result = await makeLab(fakeEnv(healthyLab([installation(rest)])).env).preflight();
        expect(result.reasons).toEqual([`the installation of tailrocks-lab-tap-bot is granted ${name} none, not write, so its permissions differ from production's`, `the installation of tailrocks-lab-tap-bot is granted ${name} none, but the installation of tailrocks-tap-bot is granted ${name} write`]);
      });
    }

    for (const level of ["write", "read"]) {
      test(`an installation that grants workflows ${level} fails the preflight, because production's App lacks the permission`, async () => {
        const result = await makeLab(fakeEnv(healthyLab([installation({ ...write, workflows: level })])).env).preflight();
        expect(result.status).toBe("fail");
        expect(result.reasons).toEqual([`the installation of tailrocks-lab-tap-bot is granted workflows ${level}, not absent, so its permissions differ from production's`, `the installation of tailrocks-lab-tap-bot is granted workflows ${level}, but the installation of tailrocks-tap-bot is granted workflows none`]);
      });
    }

    test("any other permission beyond production's fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation({ ...write, actions: "write" })])).env).preflight();
      expect(result.reasons).toEqual(["the installation of tailrocks-lab-tap-bot is granted actions write, not absent, so its permissions differ from production's", "the installation of tailrocks-lab-tap-bot is granted actions write, but the installation of tailrocks-tap-bot is granted actions none"]);
    });

    test("the production installation is read from the same listing and recorded", async () => {
      const result = await makeLab(fakeEnv(healthyLab()).env).preflight();
      expect(obj(obj(result.observed.prerequisites).production_app_installation)).toEqual({ app_slug: "tailrocks-tap-bot", suspended_at: null, repository_selection: "all", permissions: write });
    });

    test("a lab App that matches the exact set while production is granted more fails the equality, not the exact set", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation(write, {}, { ...write, issues: "write" })])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toEqual(["the installation of tailrocks-lab-tap-bot is granted issues none, but the installation of tailrocks-tap-bot is granted issues write"]);
    });

    test("a lab App granted less than production fails the equality as well as the exact set", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation(write, {}, { ...write, contents: "read" })])).env).preflight();
      expect(result.reasons).toEqual(["the installation of tailrocks-lab-tap-bot is granted contents write, but the installation of tailrocks-tap-bot is granted contents read"]);
    });

    test("a lab App and production that both gain the same permission still fail the exact set", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation({ ...write, workflows: "write" }, {}, { ...write, workflows: "write" })])).env).preflight();
      expect(result.reasons).toEqual(["the installation of tailrocks-lab-tap-bot is granted workflows write, not absent, so its permissions differ from production's"]);
    });

    test("a listing without the production installation cannot compare and fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation(write, {}, null)])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toEqual(["no installation of tailrocks-tap-bot is visible to the owner credential, so the permissions of tailrocks-lab-tap-bot cannot be compared with production's"]);
    });

    test("a permission that only the workflow text declares is not a grant", async () => {
      const declared = healthyLab([installation({ metadata: "read", pull_requests: "write" })]);
      const result = await makeLab(fakeEnv(declared).env).preflight();
      expect(result.reasons.some((reason) => reason.includes("contents none"))).toBe(true);
    });

    test("a suspended installation fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([installation(write, { suspended_at: "2026-12-01T00:00:00Z" })])).env).preflight();
      expect(result.reasons).toEqual(["the installation of tailrocks-lab-tap-bot is suspended"]);
    });

    test("an installation list without the lab App fails the preflight", async () => {
      const none = [(call: { kind: string; endpoint: string }) => call.kind === "list" && /^orgs\/tailrocks\/installations\?/.test(call.endpoint), { stdout: [{ total_count: 0, installations: [] }] }] as NonNullable<Parameters<typeof healthyLab>[0]>[number];
      const result = await makeLab(fakeEnv(healthyLab([none])).env).preflight();
      expect(result.reasons).toEqual(["no installation of tailrocks-lab-tap-bot is visible to the owner credential"]);
    });

    test("an installation list that cannot be read is never a grant", async () => {
      const broken = [(call: { kind: string; endpoint: string }) => call.kind === "list" && /^orgs\/tailrocks\/installations\?/.test(call.endpoint), { exit_code: 1, stdout: { message: "Forbidden" } }] as NonNullable<Parameters<typeof healthyLab>[0]>[number];
      const result = await makeLab(fakeEnv(healthyLab([broken])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons.some((reason) => reason.startsWith("the lab App installation could not be read"))).toBe(true);
    });
  });

  describe("the installed workflow is the audited one", () => {
    test("a healthy preflight records the pull request, its merge commit and both blobs", async () => {
      const result = await makeLab(fakeEnv(healthyLab()).env).preflight();
      expect(obj(obj(result.observed.prerequisites).workflow_identity)).toEqual({ pull_request: 446, merged: true, merge_commit_sha: "c".repeat(40), installed_blob: "b".repeat(40), merge_commit_blob: "b".repeat(40) });
    });

    test("lab pull request 446 that is not merged fails the preflight", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[endpointIs(/pulls\/446$/), { stdout: { merged: false, merge_commit_sha: null } }]])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toContain("velnor-lab pull request 446 is not merged");
    });

    test("an installed tap-experiment.yml that differs from the file at the merge commit fails the preflight", async () => {
      const content = Buffer.from("name: Tap experiment\n").toString("base64");
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.blob-fix$/), { stdout: { sha: "d".repeat(40), content } }]])).env).preflight();
      expect(result.status).toBe("fail");
      expect(result.reasons).toEqual(["the installed tap-experiment.yml is not the file at the merge commit of velnor-lab pull request 446"]);
    });

    test("a merge commit file that cannot be read is never equal to the installed file", async () => {
      const result = await makeLab(fakeEnv(healthyLab([[tagIs(/^preflight\.blob-fix$/), { exit_code: 1, stdout: { message: "Not Found" } }]])).env).preflight();
      expect(result.reasons).toEqual(["the installed tap-experiment.yml is not the file at the merge commit of velnor-lab pull request 446"]);
    });
  });
});

describe("the collision check repeated right before the first write", () => {
  const armedLab = (overrides: Parameters<typeof healthyLab>[0] = []) => {
    const lab = fakeEnv(healthyLab(overrides));
    lab.env.fs.writeFileSync("/state/watchdog.hb", new Date(Date.parse("2026-12-06T00:00:00Z")).toISOString());
    return lab;
  };
  const read = (lab: ReturnType<typeof fakeEnv>, name: string) => JSON.parse(String(lab.files.get(`/raw/${name}`))) as { status: string; reason?: string; observed: Obj };

  test("a lab that is still free lets setup start and records a passing recheck before the first write", async () => {
    const lab = armedLab();
    await makeTrial(lab.env).trial();
    expect(read(lab, "collision-recheck.json").status).toBe("pass");
    const tags = lab.calls.map((call) => call.tag);
    expect(tags.lastIndexOf("recheck.refs.velnor/formula/negative-control")).toBeLessThan(lab.calls.findIndex((call) => call.method !== "GET" && call.kind !== "graphql"));
    expect(lab.env.ledger.created.auto_merge_intent).toBe(true);
  });

  test("a branch that appeared after the preflight stops the trial before any write", async () => {
    const lab = armedLab([[tagIs(/^recheck\.refs\.velnor\/formula\/negative-control$/), { stdout: [ref("velnor/formula/negative-control")] }]]);
    await makeTrial(lab.env).trial();
    expect(lab.writes()).toEqual([]);
    expect(lab.env.ledger.created.auto_merge_intent).toBe(false);
    expect(read(lab, "collision-recheck.json").status).toBe("fail");
    const summary = JSON.parse(String(lab.files.get("/raw/summary.json"))) as { measurements: Record<string, { status: string; reason: string | null }> };
    expect(summary.measurements["1"]!.status).toBe("fail");
    expect(summary.measurements["1"]!.reason).toContain("collision: branch velnor/formula/negative-control exists");
    expect(summary.measurements["3"]!.status).toBe("not_run");
  });

  test("a tap-experiment.yml run that started after the preflight stops the trial before any write", async () => {
    const lab = armedLab([[tagIs(/^recheck\.inflight-queued$/), { stdout: { total_count: 1 } }]]);
    await makeTrial(lab.env).trial();
    expect(lab.writes()).toEqual([]);
    expect(read(lab, "collision-recheck.json").reason).toContain("1 tap-experiment.yml run(s) are queued");
  });

  test("a ruleset or an open pull request that appeared after the preflight stops the trial before any write", async () => {
    for (const override of [
      [(call: { tag: string; kind: string }) => /^recheck\.rulesets$/.test(call.tag), { stdout: [[{ id: 9, name: "tap-experiment" }]] }],
      [(call: { tag: string; kind: string }) => /^recheck\.open-pulls$/.test(call.tag), { stdout: [[{ number: 3, head: { ref: "velnor/formula/fresh" }, base: { ref: "main" } }]] }],
    ] as Array<NonNullable<Parameters<typeof healthyLab>[0]>[number]>) {
      const lab = armedLab([override]);
      await makeTrial(lab.env).trial();
      expect(lab.writes()).toEqual([]);
      expect(read(lab, "collision-recheck.json").status).toBe("fail");
    }
  });

  test("an inventory that cannot be read in the recheck is a collision", async () => {
    const lab = armedLab([[tagIs(/^recheck\.open-pulls$/), { exit_code: 1, stdout: { message: "Server Error" } }]]);
    await makeTrial(lab.env).trial();
    expect(lab.writes()).toEqual([]);
    expect(read(lab, "collision-recheck.json").reason).toContain("could not be read");
  });

  test("a resumed trial repeats a completed recheck before setup", async () => {
    let collisionAppeared = false;
    let interrupted = false;
    const healthy = healthyLab();
    const lab = fakeEnv((call) => collisionAppeared && call.tag === "recheck.refs.velnor/formula/negative-control" ? { stdout: [ref("velnor/formula/negative-control")] } : healthy(call));
    lab.env.fs.writeFileSync("/state/watchdog.hb", new Date(Date.parse("2026-12-06T00:00:00Z")).toISOString());
    const step = lab.env.step;
    lab.env.step = async <T extends Json>(name: string, fn: () => Promise<T>): Promise<T> => {
      const result = await step(name, fn);
      if (name === "recheck" && !interrupted) {
        interrupted = true;
        collisionAppeared = true;
        throw new Error("stopped after recheck");
      }
      return result;
    };
    await expect(makeTrial(lab.env).trial()).rejects.toThrow("stopped after recheck");
    expect(lab.env.ledger.steps.recheck).toEqual(expect.objectContaining({ status: "pass" }));
    expect(lab.writes()).toEqual([]);

    await makeTrial(lab.env).trial();

    expect(lab.calls.filter((call) => call.tag === "recheck.refs.velnor/formula/negative-control")).toHaveLength(2);
    expect(lab.writes()).toEqual([]);
    expect(read(lab, "collision-recheck.json").status).toBe("fail");
    expect(lab.env.ledger.created.auto_merge_intent).toBe(false);
  });
});

describe("a trial that aborts before any write shows the lab unchanged", () => {
  const abortedLab = (overrides: Parameters<typeof healthyLab>[0] = []) => fakeEnv(healthyLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), { stdout: [ref("tap-experiment")] }], ...overrides]));
  const read = (lab: ReturnType<typeof fakeEnv>, name: string) => JSON.parse(String(lab.files.get(`/raw/${name}`))) as { status: string; reason?: string; observed: Obj | null };

  test("a lab read after the abort that equals the lab before it passes lab-after.json, and cleanup.json is not_run", async () => {
    const lab = abortedLab([[endpointIs(/git\/matching-refs\/heads\/tap-experiment$/), { stdout: [ref("tap-experiment")] }]]);
    await makeTrial(lab.env).trial();
    expect(lab.writes()).toEqual([]);
    const after = read(lab, "lab-after.json");
    expect(after.status).toBe("pass");
    expect(obj(after.observed).projections_equal).toBe(true);
    expect(read(lab, "cleanup.json").status).toBe("not_run");
    expect(read(lab, "cleanup.json").reason).toContain("Measurement 1 failed");
    expect(read(lab, "ruleset.json").reason).toContain("Measurement 1 failed");
  });

  test("a lab that changed after the abort fails lab-after.json", async () => {
    let changed = false;
    const lab = abortedLab([
      [tagIs(/^unchanged\.repo$/), () => ((changed = true), { stdout: { permissions: { admin: true }, allow_auto_merge: true, default_branch: "main", delete_branch_on_merge: true, visibility: "private", allow_squash_merge: true, allow_merge_commit: false, allow_rebase_merge: false } })],
    ]);
    await makeTrial(lab.env).trial();
    expect(changed).toBe(true);
    expect(read(lab, "lab-after.json").status).toBe("fail");
    expect(obj(read(lab, "lab-after.json").observed).projections_equal).toBe(false);
  });

  test("a lab that cannot be read after the abort is never shown unchanged", async () => {
    const lab = abortedLab([[tagIs(/^unchanged\.repo$/), { exit_code: 1, stdout: { message: "Server Error" } }]]);
    await makeTrial(lab.env).trial();
    expect(read(lab, "lab-after.json").status).toBe("fail");
  });
});

describe("setup starts only when the armed cleanup read the lab and matches the preflight", () => {
  const armedLab = (overrides: Parameters<typeof healthyLab>[0] = []) => {
    const lab = fakeEnv(healthyLab(overrides));
    lab.env.fs.writeFileSync("/state/watchdog.hb", new Date(Date.parse("2026-12-06T00:00:00Z")).toISOString());
    return lab;
  };
  const summaryOf = (lab: ReturnType<typeof fakeEnv>) => JSON.parse(String(lab.files.get("/raw/summary.json"))) as { verdict: string; measurements: Record<string, { status: string; reason: string | null }> };

  test("a failing cleanup.after.repo read in the armed cleanup stops the trial before setup, with no write at all", async () => {
    const lab = armedLab([[tagIs(/^cleanup\.after\.repo$/), { exit_code: 1, stdout: { message: "Server Error" } }]]);
    await makeTrial(lab.env).trial();
    expect(lab.writes()).toEqual([]);
    expect(lab.env.ledger.created.auto_merge_intent).toBe(false);
    expect(lab.env.ledger.created.branches).toEqual([]);
    const armed = JSON.parse(String(lab.files.get("/raw/cleanup-armed.json"))) as { status: string };
    expect(armed.status).toBe("fail");
    const summary = summaryOf(lab);
    expect(summary.verdict).toBe("FAIL");
    expect(summary.measurements["1"]!.status).toBe("fail");
    expect(String(summary.measurements["1"]!.reason)).toContain("armed cleanup");
    expect(summary.measurements["3"]!.status).toBe("not_run");
  });

  test("an armed cleanup whose projection differs from the preflight stops the trial before setup, with no write", async () => {
    let reads = 0;
    const lab = armedLab([[(call) => call.tag === "cleanup.after.repo", () => ((reads += 1), { stdout: { permissions: { admin: true }, allow_auto_merge: true, default_branch: "main", delete_branch_on_merge: true, visibility: "private", allow_squash_merge: true, allow_merge_commit: false, allow_rebase_merge: false } })]]);
    await makeTrial(lab.env).trial();
    expect(reads).toBe(1);
    expect(lab.writes()).toEqual([]);
    expect(String(summaryOf(lab).measurements["1"]!.reason)).toContain("armed cleanup");
  });

  test("an armed cleanup that read the lab and matches the preflight lets setup start its first write", async () => {
    const lab = armedLab();
    await makeTrial(lab.env).trial();
    expect(lab.writes().length).toBeGreaterThan(0);
    expect(lab.env.ledger.created.auto_merge_intent).toBe(true);
  });
});

describe("the queue-time record reads through the page readers and records what it could not read", () => {
  const ledgerWithRun = () => {
    const ledger = emptyLedger();
    ledger.created.runs = [9];
    return ledger;
  };
  const armedQueueLab = (overrides: NonNullable<Parameters<typeof healthyLab>[0]>) => {
    const lab = fakeEnv(healthyLab([...overrides, [endpointIs(/actions\/runs\/9$/), { stdout: { status: "completed", conclusion: "success", name: "Tap experiment check", event: "pull_request" } }]]), ledgerWithRun());
    lab.env.fs.writeFileSync("/state/watchdog.hb", new Date(Date.parse("2026-12-06T00:00:00Z")).toISOString());
    return lab;
  };
  const queueFile = (lab: ReturnType<typeof fakeEnv>) => JSON.parse(String(lab.files.get("/raw/queue-times.json"))) as { status: string; reason?: string; observed: { unreadable: string[]; rows: Obj[] } };
  const jobsPage = { jobs: [{ name: "check", created_at: "2026-12-06T00:00:00Z", started_at: "2026-12-06T00:02:00Z" }] };

  test("readable runs and jobs produce rows and pass", async () => {
    const lab = armedQueueLab([[tagIs(/^queue\.jobs\.9$/), { stdout: [jobsPage] }], [tagIs(/^queue\.run\.9$/), { stdout: { name: "Tap experiment check", event: "pull_request" } }]]);
    await makeTrial(lab.env).trial();
    const file = queueFile(lab);
    expect(file.status).toBe("pass");
    expect(file.observed.unreadable).toEqual([]);
    expect(file.observed.rows.map((row) => row.queued_minutes)).toEqual([2]);
  });

  const jobsAnswers: Array<[string, Reply, string]> = [
    ["a failed read", { exit_code: 1, stdout: { message: "Server Error" } }, "queue.jobs.9 exited 1"],
    ["an object that is not a list of pages", { exit_code: 0, stdout: { message: "not pages" } }, "queue.jobs.9 did not return a list of pages"],
    ["a page without jobs", { exit_code: 0, stdout: [{ message: "no jobs" }] }, "queue.jobs.9 returned a page without jobs"],
  ];
  for (const [name, answer, reason] of jobsAnswers) {
    test(`${name} of a run's jobs is recorded as unreadable and fails the record`, async () => {
      const lab = armedQueueLab([[tagIs(/^queue\.jobs\.9$/), answer], [tagIs(/^queue\.run\.9$/), { stdout: { name: "Tap experiment check" } }]]);
      await makeTrial(lab.env).trial();
      const file = queueFile(lab);
      expect(file.status).toBe("fail");
      expect(file.observed.unreadable).toEqual([reason]);
      expect(file.reason).toContain(reason);
      expect(file.observed.rows).toEqual([]);
    });
  }

  test("a run state that cannot be read is recorded as unreadable", async () => {
    const lab = armedQueueLab([[tagIs(/^queue\.jobs\.9$/), { stdout: [jobsPage] }], [tagIs(/^queue\.run\.9$/), { exit_code: 1, stdout: { message: "Server Error" } }]]);
    await makeTrial(lab.env).trial();
    expect(queueFile(lab).observed.unreadable).toEqual(["queue.run.9 exited 1"]);
  });
});

describe("a wait whose poll cannot read its list records why it ended", () => {
  const checkRun = (name: string, app: number): Obj => ({ name, app: { id: app }, status: "completed", conclusion: "success", completed_at: "2026-12-06T00:00:00Z" });
  const allChecks = [[...[["Formula checks", 15368], ["Other required", 15368], ["DCO", 974774]].map(([name, app]) => checkRun(name as string, app as number))]];

  test("a list that stays unreadable ends the wait expired and names the last unreadable read", async () => {
    const lab = fakeEnv(route([(call) => call.tag === "poll.x.checks", { exit_code: 1, stdout: { message: "Server Error" } }]));
    const { wait } = await makeDispatch(lab.env).waitChecks("x", "a".repeat(40), null);
    expect([wait.outcome, wait.bound]).toEqual(["expired", "queue"]);
    expect((wait as WaitRecord & { last_unreadable?: string }).last_unreadable).toBe("poll.x.checks exited 1");
    expect((wait as WaitRecord & { unreadable_polls?: number }).unreadable_polls).toBe(wait.polls);
  });

  test("a list that is unreadable once and then readable satisfies the wait and records the unreadable poll", async () => {
    let reads = 0;
    const lab = fakeEnv(route([(call) => call.tag === "poll.x.checks", () => ((reads += 1), reads === 1 ? { exit_code: 1, stdout: { message: "Server Error" } } : { stdout: [{ check_runs: allChecks[0] }] })]));
    const { wait } = await makeDispatch(lab.env).waitChecks("x", "a".repeat(40), null);
    expect(wait.outcome).toBe("satisfied");
    expect((wait as WaitRecord & { unreadable_polls?: number }).unreadable_polls).toBe(1);
  });

  test("a readable wait records no unreadable poll", async () => {
    const lab = fakeEnv(route([(call) => call.tag === "poll.x.checks", { stdout: [{ check_runs: allChecks[0] }] }]));
    const { wait } = await makeDispatch(lab.env).waitChecks("x", "a".repeat(40), null);
    expect(Object.keys(wait)).not.toContain("unreadable_polls");
  });
});

describe("a measurement concludes through its dispatch waits", () => {
  const passing = { a: pred("r", [], true) };

  test("an expired dispatch wait of the measurement fails it although every predicate is true", () => {
    const { env } = fakeEnv(route());
    env.ledger.steps["done:fresh"] = { wait: expiredWait("dispatch-run:fresh") as unknown as Json };
    const result = makeDispatch(env).conclude("fresh proposal predicate failed", passing, [], {}, "fresh", null);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("expired waits: dispatch-run:fresh (21600 seconds)");
    expect(result.observed.expired_dispatch_waits).toEqual(["dispatch-run:fresh"]);
  });

  test("an expired dispatch wait of another measurement does not fail it", () => {
    const { env } = fakeEnv(route());
    env.ledger.steps["done:owned-1"] = { wait: expiredWait("dispatch-run:owned-1") as unknown as Json };
    expect(makeDispatch(env).conclude("fresh proposal predicate failed", passing, [], {}, "fresh", null).status).toBe("pass");
  });

  test("a satisfied dispatch wait changes nothing", () => {
    const { env } = fakeEnv(route());
    env.ledger.steps["done:fresh"] = { wait: { ...expiredWait("dispatch-run:fresh"), outcome: "satisfied" } as unknown as Json };
    expect(makeDispatch(env).conclude("x", passing, [], {}, "fresh", null).status).toBe("pass");
  });
});

describe("each merge wait uses the bound the plan gives its measurement", () => {
  const T0 = Date.parse("2026-12-06T00:00:00Z");
  const checksDoneAt = new Date(T0 - 661_000).toISOString();

  function mergeLab(mergesAfterSeconds: number) {
    let now = (): number => T0;
    const lab = fakeEnv(
      route(
        [(call) => call.kind === "api" && /pulls\/123$/.test(call.endpoint), () => ({ stdout: { merged: now() >= T0 + mergesAfterSeconds * 1000, state: "open", head: { sha: "h".repeat(40) } } })],
        [(call) => call.kind === "list" && /commits\/h+\/check-runs/.test(call.endpoint), { stdout: [{ check_runs: ["Formula checks", "Other required"].map((name) => ({ name, app: { id: 15368 }, status: "completed", conclusion: "success", completed_at: checksDoneAt })).concat([{ name: "DCO", app: { id: 974774 }, status: "completed", conclusion: "success", completed_at: checksDoneAt }]) }] }],
      ),
    );
    now = lab.env.clock.now;
    return lab;
  }

  test("the fresh proposal expires its merge wait 660 seconds after the last required check completed with no merge", async () => {
    const lab = mergeLab(1_000_000);
    const result = await makeDispatch(lab.env).waitMerged("fresh", 123);
    expect(result.merged).toBe(false);
    expect([result.wait.outcome, result.wait.bound, result.wait.bound_seconds]).toEqual(["expired", "merge_observation", 660]);
  });

  test("a re-proposal merge that comes 661 seconds after its checks still passes under the 21600 second queue bound", async () => {
    const lab = mergeLab(60);
    const result = await makeDispatch(lab.env).waitMerged("rerun-c", 123);
    expect(result.merged).toBe(true);
    expect([result.wait.outcome, result.wait.bound]).toEqual(["satisfied", "queue"]);
  });

  test("a rebuilt strict-b merge that comes 661 seconds after its checks still passes under the queue bound", async () => {
    const lab = mergeLab(60);
    const result = await makeDispatch(lab.env).waitMerged("strict-b", 123);
    expect(result.merged).toBe(true);
    expect(result.wait.outcome).toBe("satisfied");
  });

  test("a re-proposal that never merges expires at the queue bound, not at 660 seconds", async () => {
    const lab = mergeLab(1_000_000);
    const result = await makeDispatch(lab.env).waitMerged("rerun-c", 123);
    expect([result.wait.outcome, result.wait.bound, result.wait.bound_seconds]).toEqual(["expired", "queue", 21600]);
  });
});

describe("job log retrieval is bounded in elapsed time", () => {
  const record = `probe\tRun\t2026-12-06T00:00:00.0000000Z RECORD {"pullRequestNumber":5,"resultingHead":"${"a".repeat(40)}"}\n`;

  function dispatched(recordOnRead: number, readMs: number, status = "completed") {
    let reads = 0;
    return fakeEnv(
      route(
        [endpointIs(/actions\/runs\/50$/), { stdout: { status, conclusion: "success", event: "workflow_dispatch", head_sha: "m", created_at: "2026-12-06T00:00:00Z" } }],
        [endpointIs(/actions\/runs\/50\/jobs/), { stdout: [[]] }],
        [(call) => call.kind === "run" && call.argv[1] === "run", () => ((reads += 1), { stdout: reads >= recordOnRead ? record : "no record yet", elapsed_ms: readMs })],
      ),
    );
  }

  test("a RECORD that appears on the second read satisfies the log wait", async () => {
    const lab = dispatched(2, 200);
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    expect((done.log_wait as unknown as WaitRecord).outcome).toBe("satisfied");
    expect(done.record_present).toBe(true);
  });

  test("a log that never shows a RECORD expires the wait at its 75 second bound, in elapsed time", async () => {
    const lab = dispatched(1_000_000, 200);
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    const wait = done.log_wait as unknown as WaitRecord;
    expect([wait.outcome, wait.bound, wait.bound_seconds]).toEqual(["expired", "log_retrieval", 75]);
    expect(wait.waited_seconds).toBeGreaterThanOrEqual(75);
    expect(wait.waited_seconds).toBeLessThanOrEqual(80);
    expect(done.record_present).toBe(false);
  });

  test("slow reads that find the RECORD only after the bound still expire the wait", async () => {
    const lab = dispatched(3, 40_000);
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    expect((done.log_wait as unknown as WaitRecord).outcome).toBe("expired");
  });

  test("a run that is not completed is read once and does not wait", async () => {
    const lab = dispatched(1_000_000, 200, "in_progress");
    const done = await makeDispatch(lab.env).dispatchDone("fresh", "fresh", { run_id: 50 });
    expect(lab.calls.filter((call) => call.kind === "run" && call.argv[1] === "run").length).toBe(1);
    expect((done.log_wait as unknown as WaitRecord).outcome).toBe("satisfied");
  });

  test("an expired log wait fails the measurement through conclude and keeps its record only in the dispatch evidence", async () => {
    const lab = dispatched(1_000_000, 200);
    const dispatch = makeDispatch(lab.env);
    await dispatch.dispatchDone("fresh", "fresh", { run_id: 50 });
    const result = dispatch.conclude("fresh proposal predicate failed", { a: pred("r", [], true) }, [], {}, "fresh", null);
    expect(result.status).toBe("fail");
    expect(result.reason).toBe("expired waits: dispatch-log:fresh (75 seconds)");
    expect(JSON.stringify(result.observed.waits)).not.toContain("dispatch-log");
  });
});

describe("the watchdog waits through waitFor on the injected clock", () => {
  const isoAt = (ms: number): string => new Date(ms).toISOString();
  const T0 = Date.parse("2026-12-06T00:00:00Z");

  function watched(setup: (lab: ReturnType<typeof fakeEnv>) => void, hooks: Parameters<typeof fakeEnv>[2] = {}) {
    const lab = fakeEnv(healthyLab(), emptyLedger(), hooks);
    setup(lab);
    return lab;
  }

  test("a heartbeat that stays stale through the recheck fires the cleanup once and marks the trial finished", async () => {
    const lab = watched((l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0 - 8000 * 1000)));
    await makeTrial(lab.env).watchdog();
    const fired = JSON.parse(String(lab.files.get("/state/watchdog-fired.json"))) as { ok: boolean };
    expect(fired.ok).toBe(true);
    expect(lab.files.has("/state/finished")).toBe(true);
  });

  test("a heartbeat that recovers during the recheck does not fire the cleanup", async () => {
    let recovered = false;
    const lab = watched(
      (l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0 - 8000 * 1000)),
      {
        onSleep: ({ now, write }) => {
          if (!recovered) write("/state/heartbeat", isoAt(now));
          recovered = true;
          if (now > T0 + 300_000) write("/state/finished", "done");
        },
      },
    );
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
    expect(lab.writes()).toEqual([]);
  });

  test("a heartbeat refreshed during the last interval of the recheck does not fire the cleanup", async () => {
    const lab = watched(
      (l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0 - 8000 * 1000)),
      {
        onSleep: ({ now, write }) => {
          if (now === T0 + 120_000) write("/state/heartbeat", isoAt(now));
          if (now > T0 + 300_000) write("/state/finished", "done");
        },
      },
    );
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
    expect(lab.writes()).toEqual([]);
  });

  test("a heartbeat that is still stale on the final read fires the cleanup after the recheck bound", async () => {
    const lab = watched(
      (l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0 - 8000 * 1000)),
      { onSleep: ({ now, write }) => (now === T0 + 120_000 ? write("/state/heartbeat", isoAt(T0 - 8000 * 1000)) : undefined) },
    );
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(true);
  });

  test("a heartbeat that stays fresh keeps the outer poll renewing past every watchdog_recheck bound without firing", async () => {
    let lastSleep = T0;
    const lab = watched((l) => l.env.fs.writeFileSync("/state/heartbeat", isoAt(T0)), {
      onSleep: ({ now, write }) => {
        lastSleep = now;
        write("/state/heartbeat", isoAt(now));
        if (now >= T0 + 600_000) write("/state/finished", "done");
      },
    });
    await makeTrial(lab.env).watchdog();
    expect(lastSleep).toBeGreaterThanOrEqual(T0 + 600_000);
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
    expect(lab.writes()).toEqual([]);
  });

  test("a trial that finished ends the watchdog without any cleanup", async () => {
    const lab = watched((l) => l.env.fs.writeFileSync("/state/finished", "done"));
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
    expect(lab.calls).toEqual([]);
  });

  test("a trial that finishes while the watchdog polls ends it", async () => {
    const lab = watched(() => undefined, { onSleep: ({ now, write }) => (now > T0 + 90_000 ? write("/state/finished", "done") : undefined) });
    await makeTrial(lab.env).watchdog();
    expect(lab.files.has("/state/watchdog-fired.json")).toBe(false);
  });
});

describe("the base branch head is verified at every step of the setup", () => {
  const COMMIT = "c".repeat(40);
  const OTHER = "d".repeat(40);
  const before = { settings: { allow_auto_merge: false } };

  type Stage = { afterCreate?: string; afterOwners?: string; afterRuleset?: string; files?: string[]; aheadBy?: number; behindBy?: number };

  function setupLab(stage: Stage = {}) {
    return fakeEnv(
      route(
        [(call) => call.method === "PATCH", { stdout: {} }],
        [endpointIs(/git\/refs$/), { stdout: {} }],
        [tagIs(/^setup\.ref-after-create$/), { stdout: { object: { sha: stage.afterCreate ?? SETUP } } }],
        [tagIs(/^setup\.ref-after-owners$/), { stdout: { object: { sha: stage.afterOwners ?? COMMIT } } }],
        [tagIs(/^setup\.read-ref$/), { stdout: { object: { sha: stage.afterRuleset ?? COMMIT } } }],
        [tagIs(/^setup\.codeowners$/), { stdout: { commit: { sha: COMMIT } } }],
        [(call) => call.method === "POST" && /rulesets$/.test(call.endpoint), { stdout: { id: 77 } }],
        [tagIs(/^setup\.readback-ruleset$/), { stdout: { ...(expectedReadback(RULESET_PAYLOAD) as Obj), id: 77 } }],
        [tagIs(/^setup\.read-codeowners$/), { stdout: { sha: "b".repeat(40), path: "CODEOWNERS" } }],
        [tagIs(/^setup\.compare-base$/), { stdout: { ahead_by: stage.aheadBy ?? 1, behind_by: stage.behindBy ?? 0, files: (stage.files ?? ["CODEOWNERS"]).map((filename) => ({ filename })) } }],
      ),
    );
  }

  const assertionsOf = (result: { ruleset: { observed: Obj } }): Obj => obj(result.ruleset.observed.assertions);
  const completeOf = (result: { ruleset: { observed: Obj } }): { value: boolean; inputs: string[] } => obj(obj(result.ruleset.observed.predicates).measurement_complete) as unknown as { value: boolean; inputs: string[] };

  test("a setup that ran every step records measurement_complete true", async () => {
    const result = await makeLab(setupLab().env).setup(before);
    expect(result.ruleset.status).toBe("pass");
    expect(completeOf(result)).toMatchObject({ value: true, inputs: [] });
  });

  test("a setup that stopped early records measurement_complete false naming the stop", async () => {
    const result = await makeLab(setupLab({ afterCreate: OTHER }).env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.failed_predicates).toEqual(["measurement_complete"]);
    expect(completeOf(result).value).toBe(false);
    expect(completeOf(result).inputs).toEqual([result.ruleset.reason!]);
  });

  test("a setup whose readback assertion fails after every step ran records measurement_complete true", async () => {
    const result = await makeLab(setupLab({ afterRuleset: OTHER }).env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(completeOf(result).value).toBe(true);
  });

  test("a setup in which nobody touched the branch asserts the exact head and the one CODEOWNERS change", async () => {
    const lab = setupLab();
    const result = await makeLab(lab.env).setup(before);
    expect(assertionsOf(result)).toMatchObject({ base_head_is_codeowners_commit: true, base_change_is_codeowners_only: true });
    expect(lab.calls.filter((call) => call.tag === "setup.codeowners").length).toBe(1);
  });

  test("a head that is not the setup commit right after the creation stops before the CODEOWNERS commit and any ruleset", async () => {
    const lab = setupLab({ afterCreate: OTHER });
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.reason).toContain("is not the setup commit");
    expect(lab.calls.some((call) => call.tag === "setup.codeowners")).toBe(false);
    expect(lab.calls.some((call) => /rulesets/.test(call.endpoint))).toBe(false);
    expect(lab.env.ledger.created.branches).toEqual(["tap-experiment"]);
  });

  test("a head that is not the CODEOWNERS commit before the ruleset stops before any ruleset", async () => {
    const lab = setupLab({ afterOwners: OTHER });
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.reason).toContain("is not the CODEOWNERS commit");
    expect(lab.calls.some((call) => /rulesets/.test(call.endpoint))).toBe(false);
  });

  test("a head that moved while the ruleset was created fails measurement 1 on the exact-head assertion", async () => {
    const lab = setupLab({ afterRuleset: OTHER });
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(assertionsOf(result).base_head_is_codeowners_commit).toBe(false);
  });

  test("a commit that carries more than the CODEOWNERS file, or is not one commit ahead of the setup commit, fails measurement 1", async () => {
    for (const stage of [{ files: ["CODEOWNERS", "Formula/x.txt"] }, { aheadBy: 2 }, { behindBy: 1 }, { files: [] }]) {
      const result = await makeLab(setupLab(stage).env).setup(before);
      expect(result.ruleset.status).toBe("fail");
      expect(assertionsOf(result).base_change_is_codeowners_only).toBe(false);
    }
  });
});

describe("setup records a branch only after creating it", () => {
  const before = { settings: { allow_auto_merge: false } };

  test("a branch that already exists is never recorded for cleanup and setup stops before any ruleset write", async () => {
    const lab = fakeEnv(
      route(
        [(call) => call.method === "PATCH", { stdout: {} }],
        [endpointIs(/git\/refs$/), { exit_code: 1, stdout: { message: "Reference already exists" } }],
      ),
    );
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(result.ruleset.reason).toContain("could not be created");
    expect(lab.env.ledger.created.branches).toEqual([]);
    expect(lab.calls.filter((call) => /rulesets/.test(call.endpoint))).toEqual([]);
  });

  test("a created branch is recorded", async () => {
    const lab = fakeEnv(route([(call) => call.method === "PATCH", { stdout: {} }], [endpointIs(/git\/refs$/), { stdout: {} }]));
    await makeLab(lab.env).setup(before);
    expect(lab.env.ledger.created.branches).toEqual(["tap-experiment"]);
  });

  test("a failed auto-merge change stops setup before the branch is created", async () => {
    const lab = fakeEnv(route([(call) => call.method === "PATCH", { exit_code: 1, stdout: { message: "Forbidden" } }]));
    const result = await makeLab(lab.env).setup(before);
    expect(result.ruleset.status).toBe("fail");
    expect(lab.calls.some((call) => /git\/refs$/.test(call.endpoint))).toBe(false);
  });
});

describe("cleanup deletes only what it recorded and fails closed", () => {
  const ledgerWith = (branches: string[], runs: number[] = [], pushed: Record<string, string[]> = {}) => {
    const ledger = emptyLedger();
    ledger.created.branches = branches;
    ledger.created.runs = runs;
    ledger.intents.pushed_heads = pushed;
    for (const [branch, heads] of Object.entries(pushed)) {
      if (heads.length > 0 && branch === "velnor/formula/owned") ledger.steps["done:owned-3"] = { label: "owned-3", record: { resultingHead: heads.at(-1)! } };
    }
    return ledger;
  };
  const OWNED = "velnor/formula/owned";

  test("a recorded branch at a head the trial pushed is deleted and an existing unrecorded branch is left alone", async () => {
    let deleted = false;
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref(OWNED)] })],
        [endpointIs(/matching-refs\/heads\/tap-experiment$/), { stdout: [ref("tap-experiment")] }],
      ]),
      ledgerWith([OWNED], [], { [OWNED]: ["a".repeat(40)] }),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes().map((call) => call.endpoint)).toEqual(["repos/tailrocks/velnor-lab/git/refs/heads/velnor/formula/owned"]);
    expect(cleanupOk(result)).toBe(true);
  });

  test("a recorded branch that no longer points at a commit the trial pushed is kept and fails the cleanup", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { stdout: [ref(OWNED, "9".repeat(40))] }]]), ledgerWith([OWNED], [], { [OWNED]: ["a".repeat(40)] }));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
    expect(result.remaining_recorded_refs).toEqual([ref(OWNED, "9".repeat(40))]);
    expect(result.actions).toEqual([{ action: "keep branch", branch: OWNED, head: "9".repeat(40), reason: `its current head ${"9".repeat(40)} does not match the confirmed dispatch RECORD resultingHead ${"a".repeat(40)}` }]);
  });

  test("a later dispatch without a resulting commit does not hide an earlier confirmed head", async () => {
    const head = "a".repeat(40);
    const ledger = ledgerWith([OWNED]);
    ledger.steps["done:owned-1"] = { label: "owned-1", record: { resultingHead: head } };
    ledger.steps["done:owned-2"] = { label: "owned-2", record: { resultingHead: "" } };
    let deleted = false;
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref(OWNED, head)] })],
      ]),
      ledger,
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(deleted).toBe(true);
    expect(lab.writes().map((call) => call.endpoint)).toEqual(["repos/tailrocks/velnor-lab/git/refs/heads/velnor/formula/owned"]);
    expect(cleanupOk(result)).toBe(true);
  });

  test("dispatch records without valid resulting heads do not authorize branch deletion", async () => {
    const ledger = ledgerWith([OWNED]);
    ledger.steps["done:owned-1"] = { label: "owned-1", record: { resultingHead: "" } };
    ledger.steps["done:owned-2"] = { label: "owned-2", record: { resultingHead: "" } };
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { stdout: [ref(OWNED)] }]]), ledger);
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
    expect(result.actions).toContainEqual({ action: "keep branch", branch: OWNED, head: "a".repeat(40), reason: "no confirmed dispatch RECORD names a resultingHead for this branch" });
  });

  test("a branch moved back to an earlier pushed head is kept and fails cleanup", async () => {
    const earlier = "a".repeat(40);
    const current = "b".repeat(40);
    const ledger = ledgerWith([OWNED], [], { [OWNED]: [earlier, current] });
    ledger.steps["done:rerun-c"] = { label: "rerun-c", record: { resultingHead: current } };
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { stdout: [ref(OWNED, earlier)] }]]), ledger);
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
    expect(result.remaining_recorded_refs).toEqual([ref(OWNED, earlier)]);
    expect(result.actions).toEqual([{ action: "keep branch", branch: OWNED, head: earlier, reason: `its current head ${earlier} does not match the confirmed dispatch RECORD resultingHead ${current}` }]);
  });

  test("a recorded branch with no pushed head is kept: only tap-experiment is deleted at any head", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { stdout: [ref(OWNED)] }]]), ledgerWith([OWNED]));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
  });

  test("an unconfirmed push without a dispatch RECORD is kept and fails cleanup", async () => {
    let deleted = false;
    const ledger = ledgerWith([], [], {});
    ledger.intents.unconfirmed_branches = [{ branch: OWNED, head: "a".repeat(40) }];
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref(OWNED)] })],
      ]),
      ledger,
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(deleted).toBe(false);
    expect(cleanupOk(result)).toBe(false);
  });

  describe("the negative-control branch is the owner's push, so its enrollment decides what is deleted", () => {
    const NEG = "velnor/formula/negative-control";
    const pushed = "a".repeat(40);
    const moved = "b".repeat(40);
    const negLab = (ledger: ReturnType<typeof emptyLedger>, at: string) => {
      let deleted = false;
      const lab = fakeEnv(
        healthyLab([
          [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/negative-control$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
          [endpointIs(/matching-refs\/heads\/velnor\/formula\/negative-control$/), () => ({ stdout: deleted ? [] : [ref(NEG, at)] })],
        ]),
        ledger,
      );
      return { lab, wasDeleted: () => deleted };
    };

    test("an owner push with no dispatch RECORD is deleted at the head the owner pushed", async () => {
      const { lab, wasDeleted } = negLab(ledgerWith([NEG], [], { [NEG]: [pushed] }), pushed);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(wasDeleted()).toBe(true);
      expect(lab.writes().map((call) => call.endpoint)).toEqual([`repos/tailrocks/velnor-lab/git/refs/heads/${NEG}`]);
      expect(cleanupOk(result)).toBe(true);
    });

    test("an owner push whose readback failed is recovered from the unconfirmed entry and deleted at that head", async () => {
      const ledger = ledgerWith([]);
      ledger.intents.unconfirmed_branches = [{ branch: NEG, head: pushed }];
      const { lab, wasDeleted } = negLab(ledger, pushed);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(wasDeleted()).toBe(true);
      expect(cleanupOk(result)).toBe(true);
    });

    test("a branch moved to the head a dispatch RECORD names is not deleted as ours", async () => {
      const ledger = ledgerWith([NEG], [], { [NEG]: [pushed] });
      ledger.steps["done:owned-neg"] = { label: "owned-neg", record: { resultingHead: moved } };
      const { lab, wasDeleted } = negLab(ledger, moved);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(wasDeleted()).toBe(false);
      expect(lab.writes()).toEqual([]);
      expect(cleanupOk(result)).toBe(false);
      expect(result.actions).toEqual([{ action: "keep branch", branch: NEG, head: moved, reason: `its current head ${moved} does not match the owner's pushed head ${pushed}` }]);
    });

    test("a dispatch RECORD alone never authorizes deleting the branch", async () => {
      const ledger = ledgerWith([NEG]);
      ledger.steps["done:owned-neg"] = { label: "owned-neg", record: { resultingHead: pushed } };
      const { lab, wasDeleted } = negLab(ledger, pushed);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(wasDeleted()).toBe(false);
      expect(cleanupOk(result)).toBe(false);
      expect(result.actions).toEqual([{ action: "keep branch", branch: NEG, head: pushed, reason: "no pushed head of the owner is recorded for this branch" }]);
    });
  });

  test("the tap-experiment branch is deleted whatever commit the merges left it at", async () => {
    let deleted = false;
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.method === "DELETE" && /heads\/tap-experiment$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/tap-experiment$/), () => ({ stdout: deleted ? [] : [ref("tap-experiment", "7".repeat(40))] })],
      ]),
      ledgerWith(["tap-experiment"]),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(deleted).toBe(true);
    expect(cleanupOk(result)).toBe(true);
  });

  describe("pull requests", () => {
    const pull = (state: string) => ({ state, merged: false, merged_at: null });
    const labWith = (recorded: number[]) => {
      const closed: number[] = [];
      const ledger = ledgerWith([OWNED], [], { [OWNED]: ["a".repeat(40)] });
      ledger.created.prs = recorded;
      const lab = fakeEnv(
        healthyLab([
          [(call) => call.kind === "list" && /pulls\?state=open/.test(call.endpoint), { stdout: [[{ number: 7, head: { ref: OWNED }, base: { ref: "tap-experiment" } }, { number: 8, head: { ref: OWNED }, base: { ref: "tap-experiment" } }]] }],
          [(call) => call.method === "PATCH" && /pulls\/(\d+)$/.test(call.endpoint), (call) => (closed.push(Number(/pulls\/(\d+)$/.exec(call.endpoint)![1])), { stdout: {} })],
          [(call) => call.kind === "api" && call.method === "GET" && /pulls\/(\d+)$/.test(call.endpoint), (call) => ({ stdout: pull(closed.includes(Number(/pulls\/(\d+)$/.exec(call.endpoint)![1])) ? "closed" : "open") })],
          [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { stdout: [] }],
        ]),
        ledger,
      );
      return { lab, closed };
    };

    test("only the pull requests of a dispatch RECORD are closed, never one found by the branch name", async () => {
      const { lab, closed } = labWith([7]);
      await makeLab(lab.env).cleanup("cleanup");
      expect(closed).toEqual([7]);
    });

    test("a pull request on a recorded branch that no RECORD named is left open", async () => {
      const { lab, closed } = labWith([]);
      await makeLab(lab.env).cleanup("cleanup");
      expect(closed).toEqual([]);
    });
  });

  test("a branch inventory that cannot be read is never deleted and fails the cleanup", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { exit_code: 1, stdout: { message: "Server Error" } }]]), ledgerWith(["velnor/formula/owned"]));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
    expect((result.unreadable as string[]).length).toBeGreaterThan(0);
  });

  test("a run that does not reach a terminal status within the cancel bound fails the cleanup and keeps both wait records", async () => {
    const lab = fakeEnv(
      healthyLab([
        [endpointIs(/actions\/runs\/7\/(force-)?cancel$/), { stdout: {} }],
        [endpointIs(/actions\/runs\/7$/), { stdout: { status: "in_progress" } }],
      ]),
      ledgerWith([], [7]),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(cleanupOk(result)).toBe(false);
    expect((result.waits as unknown as WaitRecord[]).map((wait) => [wait.name, wait.outcome])).toEqual([["cleanup:cancel:7", "expired"], ["cleanup:force-cancel:7", "expired"]]);
    expect(lab.writes().map((call) => call.endpoint)).toEqual(["repos/tailrocks/velnor-lab/actions/runs/7/cancel", "repos/tailrocks/velnor-lab/actions/runs/7/force-cancel"]);
  });

  const completeOf = (result: Obj): { value: boolean; inputs: string[] } => obj(obj(result.predicates).measurement_complete) as unknown as { value: boolean; inputs: string[] };
  const intendedRuleset = () => {
    const ledger = emptyLedger();
    ledger.created.ruleset_intent = true;
    return ledger;
  };

  test("a ruleset that cannot be found by name because the lookup is unreadable is never reported deleted", async () => {
    const lab = fakeEnv(healthyLab([[(call) => call.tag === "cleanup.rulesets-by-name", { exit_code: 1, stdout: { message: "Server Error" } }]]), intendedRuleset());
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(result.ruleset_deleted).toBe(false);
    expect(result.unreadable).toEqual(["cleanup.rulesets-by-name exited 1"]);
    expect(cleanupOk(result)).toBe(false);
  });

  test("a ruleset lookup that finds no ruleset of that name reports it deleted", async () => {
    const lab = fakeEnv(healthyLab([[(call) => call.tag === "cleanup.rulesets-by-name", { stdout: [[{ id: 5, name: "other" }]] }]]), intendedRuleset());
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(result.ruleset_deleted).toBe(true);
    expect(cleanupOk(result)).toBe(true);
  });

  test("a ruleset lookup that finds two rulesets of that name cannot tell which is ours and fails the cleanup", async () => {
    const lab = fakeEnv(healthyLab([[(call) => call.tag === "cleanup.rulesets-by-name", { stdout: [[{ id: 5, name: "tap-experiment" }, { id: 6, name: "tap-experiment" }]] }]]), intendedRuleset());
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(result.ruleset_deleted).toBe(false);
    expect(result.unreadable).toEqual(["cleanup.rulesets-by-name matched 2 rulesets named tap-experiment"]);
    expect(lab.writes()).toEqual([]);
  });

  test("a ruleset list that cannot be read after the delete is recorded as unreadable and the ruleset is not reported deleted", async () => {
    const ledger = emptyLedger();
    ledger.created.ruleset = 77;
    const lab = fakeEnv(
      healthyLab([
        [endpointIs(/rulesets\/77$/), { stdout: { id: 77 } }],
        [(call) => call.tag === "cleanup.rulesets-after", { exit_code: 1, stdout: { message: "Server Error" } }],
      ]),
      ledger,
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(result.unreadable).toEqual(["cleanup.rulesets-after exited 1"]);
    expect(result.ruleset_deleted).toBe(false);
  });

  test("a head's workflow runs that cannot be read are recorded with the reason of the page check that failed", async () => {
    const runAnswers: Array<[Reply, string]> = [
      [{ exit_code: 1, stdout: { message: "Server Error" } }, "exited 1"],
      [{ exit_code: 0, stdout: { total_count: 0, workflow_runs: [] } }, "did not return a list of pages"],
      [{ exit_code: 0, stdout: [{ total_count: 0 }] }, "returned a page without workflow_runs"],
    ];
    for (const [answer, reason] of runAnswers) {
      const ledger = emptyLedger();
      ledger.created.heads = ["f".repeat(40)];
      const lab = fakeEnv(healthyLab([[(call) => call.tag.startsWith("cleanup.runs-for-head."), answer]]), ledger);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(result.unreadable).toEqual([`cleanup.runs-for-head.${"f".repeat(12)} ${reason}`]);
      expect(cleanupOk(result)).toBe(false);
    }
  });

  test("a cleanup that read and cleared everything records measurement_complete true", async () => {
    const result = await makeLab(fakeEnv(healthyLab(), ledgerWith([])).env).cleanup("cleanup");
    expect(completeOf(result)).toMatchObject({ value: true, inputs: [] });
  });

  test("a cleanup with an unreadable inventory records measurement_complete false naming the read", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { exit_code: 1, stdout: { message: "Server Error" } }]]), ledgerWith(["velnor/formula/owned"]));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(completeOf(result).value).toBe(false);
    expect(completeOf(result).inputs).toEqual(result.unreadable as string[]);
  });

  test("a cleanup whose cancel wait expired records measurement_complete false naming the wait", async () => {
    const lab = fakeEnv(
      healthyLab([
        [endpointIs(/actions\/runs\/7\/(force-)?cancel$/), { stdout: {} }],
        [endpointIs(/actions\/runs\/7$/), { stdout: { status: "in_progress" } }],
      ]),
      ledgerWith([], [7]),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(completeOf(result)).toMatchObject({ value: false, inputs: ["cleanup:cancel:7", "cleanup:force-cancel:7"] });
  });

  describe("runs found at a recorded head are cancelled only when the experiment owns them", () => {
    const HEAD = "f".repeat(40);
    const BRANCH = "velnor/formula/owned";
    const run = (id: number, name: string, head_branch: string): Obj => ({ id, name, head_branch, head_sha: HEAD, event: "pull_request", status: "in_progress" });
    const labWith = (found: Obj[], recorded: number[] = []) => {
      const cancelled = new Set<number>();
      const ledger = ledgerWith([BRANCH], recorded);
      ledger.created.heads = [HEAD];
      return fakeEnv(
        healthyLab([
          [(call) => call.tag.startsWith("cleanup.runs-for-head."), { stdout: [{ workflow_runs: found }] }],
          [(call) => call.method === "POST" && /actions\/runs\/(\d+)\/cancel$/.test(call.endpoint), (call) => (cancelled.add(Number(/runs\/(\d+)\//.exec(call.endpoint)![1])), { stdout: {} })],
          [(call) => /actions\/runs\/(\d+)$/.test(call.endpoint), (call) => {
            const id = Number(/runs\/(\d+)$/.exec(call.endpoint)![1]);
            return { stdout: { id, status: cancelled.has(id) ? "completed" : "in_progress", conclusion: cancelled.has(id) ? "cancelled" : null } };
          }],
        ]),
        ledger,
      );
    };
    const cancelsOf = (lab: ReturnType<typeof fakeEnv>): string[] => lab.writes().map((call) => call.endpoint.replace("repos/tailrocks/velnor-lab/", "")).filter((endpoint) => endpoint.startsWith("actions/runs/"));

    test("a run of another workflow at the same head is not cancelled", async () => {
      const lab = labWith([run(1, "Tap experiment check", BRANCH), run(2, "Release", BRANCH)]);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(cancelsOf(lab)).toEqual(["actions/runs/1/cancel"]);
      expect(lab.calls.some((call) => call.tag === "cleanup.run.2")).toBe(false);
      expect((result.runs as Obj[]).map((entry) => entry.id)).toEqual([1]);
      expect(cleanupOk(result)).toBe(true);
    });

    test("an experiment-named run on a branch the experiment did not record is not cancelled", async () => {
      const lab = labWith([run(1, "Tap experiment check", BRANCH), run(3, "Tap experiment check", "someone/else")]);
      await makeLab(lab.env).cleanup("cleanup");
      expect(cancelsOf(lab)).toEqual(["actions/runs/1/cancel"]);
    });

    test("a run id recorded from the experiment's own dispatch is cancelled whatever the lookup returns", async () => {
      const lab = labWith([], [4]);
      await makeLab(lab.env).cleanup("cleanup");
      expect(cancelsOf(lab)).toEqual(["actions/runs/4/cancel"]);
    });
  });

  test("an unrecorded lab with nothing to undo passes", async () => {
    const lab = fakeEnv(healthyLab(), ledgerWith([]));
    expect(cleanupOk(await makeLab(lab.env).cleanup("cleanup"))).toBe(true);
  });
});

describe("a branch is recorded for cleanup only when a read shows it at the expected head", () => {
  const head = "c".repeat(40);
  const fresh = (stdout: Json | string, exit = 0) => fakeEnv(route([endpointIs(/matching-refs\/heads\/velnor\/formula\/fresh$/), { stdout, exit_code: exit }]));

  test("a branch at the expected head is recorded", async () => {
    const { env } = fresh([ref("velnor/formula/fresh", head)]);
    expect(await makeDispatch(env).recordBranchAtHead("velnor/formula/fresh", head)).toBe("recorded");
    expect(env.ledger.created.branches).toEqual(["velnor/formula/fresh"]);
    expect(env.ledger.intents.unconfirmed_branches).toBeUndefined();
  });

  test("a branch at another head, an absent branch and a malformed head are not ours: nothing is recorded and nothing is unconfirmed", async () => {
    const cases: Array<[Json, string]> = [
      [[ref("velnor/formula/fresh", "d".repeat(40))], head],
      [[], head],
      [[ref("velnor/formula/fresh", head)], "not-a-sha"],
      [[ref("velnor/formula/fresh-2", head)], head],
    ];
    for (const [stdout, expected] of cases) {
      const { env } = fresh(stdout);
      expect(await makeDispatch(env).recordBranchAtHead("velnor/formula/fresh", expected)).toBe("not_ours");
      expect(env.ledger.created.branches).toEqual([]);
      expect(env.ledger.intents.unconfirmed_branches).toBeUndefined();
    }
  });

  test("a zero-exit push with an empty readback is unconfirmed for the pushed head; a different head stays not ours", async () => {
    const empty = fresh([]);
    expect(await makeDispatch(empty.env).recordBranchAtHead("velnor/formula/fresh", head, true)).toBe("unreadable");
    expect(empty.env.ledger.created.branches).toEqual([]);
    expect(empty.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: "velnor/formula/fresh", head }]);
    const other = fresh([ref("velnor/formula/fresh", "d".repeat(40))]);
    expect(await makeDispatch(other.env).recordBranchAtHead("velnor/formula/fresh", head, true)).toBe("not_ours");
    expect(other.env.ledger.intents.unconfirmed_branches).toBeUndefined();
  });

  test("an unreadable inventory records an unconfirmed entry with the expected head, and only that", async () => {
    for (const [stdout, exit] of [[{ message: "Server Error" }, 1], [{ message: "Not Found" }, 0]] as const) {
      const { env } = fresh(stdout, exit);
      expect(await makeDispatch(env).recordBranchAtHead("velnor/formula/fresh", head)).toBe("unreadable");
      expect(env.ledger.created.branches).toEqual([]);
      expect(env.ledger.intents.unconfirmed_branches).toEqual([{ branch: "velnor/formula/fresh", head }]);
    }
  });

  test("the same unconfirmed branch and head is recorded once, and the entry is persisted", async () => {
    const lab = fresh({ message: "Server Error" }, 1);
    const dispatch = makeDispatch(lab.env);
    await dispatch.recordBranchAtHead("velnor/formula/fresh", head);
    await dispatch.recordBranchAtHead("velnor/formula/fresh", head);
    expect(lab.env.ledger.intents.unconfirmed_branches).toEqual([{ branch: "velnor/formula/fresh", head }]);
    expect((JSON.parse(String(lab.files.get("/state/ledger.json"))) as { intents: Obj }).intents.unconfirmed_branches).toEqual([{ branch: "velnor/formula/fresh", head }]);
  });

  test("a measurement whose branch enrollment is unconfirmed fails through conclude with the stop named, and another measurement is not touched", async () => {
    const lab = fresh({ message: "Server Error" }, 1);
    const dispatch = makeDispatch(lab.env);
    await dispatch.recordBranchAtHead("velnor/formula/fresh", head);
    const failed = dispatch.conclude("fresh proposal predicate failed", { a: pred("r", [], true) }, [], {}, "fresh", null);
    expect(failed.status).toBe("fail");
    expect(failed.failed_predicates).toEqual(["measurement_complete"]);
    expect((failed.observed.predicates as Record<string, { inputs: string[] }>).measurement_complete!.inputs).toEqual(["branch enrollment unconfirmed: velnor/formula/fresh"]);
    expect(dispatch.conclude("re-proposal predicate failed", { a: pred("r", [], true) }, [], {}, "rerun", null).status).toBe("pass");
  });
});

describe("cleanup recovers an unconfirmed branch only when it is at the expected head", () => {
  const head = "c".repeat(40);
  const unconfirmed = (...heads: string[]) => {
    const ledger = emptyLedger();
    ledger.intents.unconfirmed_branches = heads.map((entry) => ({ branch: "velnor/formula/owned", head: entry }));
    ledger.steps["done:owned-1"] = { label: "owned-1", record: { resultingHead: head } } as never;
    return ledger;
  };

  test("a branch at the expected head is deleted and the cleanup passes", async () => {
    let deleted = false;
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref("velnor/formula/owned", head)] })],
      ]),
      unconfirmed(head),
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes().map((call) => call.endpoint)).toEqual(["repos/tailrocks/velnor-lab/git/refs/heads/velnor/formula/owned"]);
    expect(cleanupOk(result)).toBe(true);
  });

  test("an in-progress check run on a recovered branch is cancelled before the branch is deleted", async () => {
    const cancelled = new Set<number>();
    let deleted = false;
    const ledger = unconfirmed(head);
    ledger.created.heads = [head];
    const lab = fakeEnv(
      healthyLab([
        [(call) => call.tag.startsWith("cleanup.runs-for-head."), { stdout: [{ workflow_runs: [{ id: 31, name: "Tap experiment check", head_branch: "velnor/formula/owned", head_sha: head, event: "pull_request", status: "in_progress" }] }] }],
        [(call) => call.method === "POST" && /actions\/runs\/31\/cancel$/.test(call.endpoint), () => (cancelled.add(31), { stdout: {} })],
        [endpointIs(/actions\/runs\/31$/), () => ({ stdout: { id: 31, status: cancelled.has(31) ? "completed" : "in_progress", conclusion: cancelled.has(31) ? "cancelled" : null } })],
        [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
        [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref("velnor/formula/owned", head)] })],
      ]),
      ledger,
    );
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes().map((call) => call.endpoint.replace("repos/tailrocks/velnor-lab/", ""))).toEqual(["actions/runs/31/cancel", "git/refs/heads/velnor/formula/owned"]);
    expect((result.runs as Obj[]).map((entry) => entry.id)).toEqual([31]);
    expect(cleanupOk(result)).toBe(true);
  });

  test("only the confirmed RECORD head is deleted; another pushed head is left alone", async () => {
    let deleted = false;
    const lab = fakeEnv(healthyLab([
      [(call) => call.method === "DELETE" && /heads\/velnor\/formula\/owned$/.test(call.endpoint), () => ((deleted = true), { stdout: {} })],
      [endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), () => ({ stdout: deleted ? [] : [ref("velnor/formula/owned", head)] })],
    ]), unconfirmed(head, "d".repeat(40)));
    await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes().map((call) => call.method)).toEqual(["DELETE"]);
    const other = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { stdout: [ref("velnor/formula/owned", "d".repeat(40))] }]]), unconfirmed(head));
    await makeLab(other.env).cleanup("cleanup");
    expect(other.writes()).toEqual([]);
  });

  test("an inventory that is still unreadable at cleanup fails the cleanup and deletes nothing", async () => {
    const lab = fakeEnv(healthyLab([[endpointIs(/matching-refs\/heads\/velnor\/formula\/owned$/), { exit_code: 1, stdout: { message: "Server Error" } }]]), unconfirmed(head));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(false);
  });

  for (const [name, pattern, ledgerOf] of [
    ["the open pull request list", /pulls\?state=open/, () => emptyLedger()],
    ["the rulesets list read after the delete", /rulesets\?per_page=100$/, () => ({ ...emptyLedger(), created: { ...emptyLedger().created, ruleset: 77 } })],
    ["the workflow run list of a recorded head", /actions\/runs\?head_sha=/, () => ({ ...emptyLedger(), created: { ...emptyLedger().created, heads: [head] } })],
  ] as const) {
    test(`${name} answering exit 0 with a body that is not a list fails the cleanup`, async () => {
      const lab = fakeEnv(healthyLab([[(call) => call.kind === "list" && pattern.test(call.endpoint), { exit_code: 0, stdout: { message: "not a list" } }]]), ledgerOf() as ReturnType<typeof emptyLedger>);
      const result = await makeLab(lab.env).cleanup("cleanup");
      expect(cleanupOk(result)).toBe(false);
      expect((result.unreadable as string[]).some((entry) => entry.includes("did not return"))).toBe(true);
    });
  }

  test("an absent branch needs no deletion", async () => {
    const lab = fakeEnv(healthyLab(), unconfirmed(head));
    const result = await makeLab(lab.env).cleanup("cleanup");
    expect(lab.writes()).toEqual([]);
    expect(cleanupOk(result)).toBe(true);
  });
});
