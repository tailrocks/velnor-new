import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { GIT_FLAGS, PR_QUERY, WAIT_BOUNDS, gitAuthEnv, oauthScopes, scopesReceipt, userReceipt, runUntilFailure, waitFor } from "./lib.ts";
import type { CommandRecord, GitStep } from "./lib.ts";

const plan = readFileSync(new URL("../../plan.md", import.meta.url), "utf8");

function record(step: GitStep, exit: number): CommandRecord {
  return { tag: step.tag, at: "t", finished_at: "t", argv: step.argv, exit_code: exit, stdout: "", stderr: "" };
}

describe("git steps", () => {
  const steps: GitStep[] = ["fetch", "checkout", "add", "commit", "push"].map((tag) => ({ tag, argv: ["git", tag] }));

  test("stop at the first failed step and run nothing after it", async () => {
    const ran: string[] = [];
    const result = await runUntilFailure(steps, async (step) => {
      ran.push(step.tag);
      return record(step, step.tag === "commit" ? 1 : 0);
    });
    expect(ran).toEqual(["fetch", "checkout", "add", "commit"]);
    expect(result.failed?.tag).toBe("commit");
    expect(result.records.length).toBe(4);
  });

  test("stop at a failed push, the last step", async () => {
    const result = await runUntilFailure(steps, async (step) => record(step, step.tag === "push" ? 128 : 0));
    expect(result.failed?.tag).toBe("push");
    expect(result.records.length).toBe(5);
  });

  test("report no failure when every step exits zero", async () => {
    const result = await runUntilFailure(steps, async (step) => record(step, 0));
    expect(result.failed).toBeNull();
  });

  test("authenticate through an environment header, with no credential helper and no token in the arguments", () => {
    const env = gitAuthEnv("example-token-value");
    expect(env.GIT_CONFIG_KEY_0).toBe("http.https://github.com/.extraheader");
    expect(env.GIT_CONFIG_VALUE_0).toBe(`Authorization: basic ${Buffer.from("x-access-token:example-token-value").toString("base64")}`);
    expect(GIT_FLAGS).toContain("credential.helper=");
    expect(GIT_FLAGS.join(" ")).not.toContain("gh auth");
    expect(GIT_FLAGS.join(" ")).not.toContain("example-token-value");
  });
});

describe("wait bounds", () => {
  test("every bound of the harness is listed in the plan with the same number of seconds", () => {
    for (const [name, bound] of Object.entries(WAIT_BOUNDS)) expect(plan).toContain(`| ${name} | ${bound.seconds} |`);
  });

  test("every bound's plan row starts with the harness's own description of what it applies to", () => {
    for (const [name, bound] of Object.entries(WAIT_BOUNDS)) {
      const row = plan.split("\n").find((line) => line.startsWith(`| ${name} | ${bound.seconds} |`));
      expect([name, row?.replaceAll("`", "").includes(`| ${bound.applies_to}`)]).toEqual([name, true]);
    }
  });

  test("the watchdog_recheck bound names both waits that run under it, the outer poll and the second check", () => {
    const row = plan.split("\n").find((line) => line.startsWith("| watchdog_recheck |"))!;
    for (const text of [WAIT_BOUNDS.watchdog_recheck.applies_to, row]) {
      expect([text.includes("outer watchdog poll"), text.includes("second heartbeat check")]).toEqual([true, true]);
    }
  });

  test("the queue, reporting and window bounds are the plan's 21600, 900 and 1500 seconds", () => {
    expect([WAIT_BOUNDS.queue.seconds, WAIT_BOUNDS.reporting.seconds, WAIT_BOUNDS.window.seconds]).toEqual([21600, 900, 1500]);
  });

  test("a wait record carries its bound name and seconds and no unregistered status", async () => {
    const { wait } = await waitFor({ name: "w", measures: "m", intervalMs: 1, bound: "reporting", probe: async () => ({ done: true, value: null }) });
    expect(wait.bound).toBe("reporting");
    expect(wait.bound_seconds).toBe(900);
    expect("bound_status" in wait).toBe(false);
  });

  test("a probe that finishes after the deadline cannot record satisfied", async () => {
    let t = 0;
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const { wait } = await waitFor({
      name: "w",
      measures: "m",
      intervalMs: 1000,
      bound: "reporting",
      clock,
      probe: async () => {
        t += 901_000;
        return { done: true, value: null };
      },
    });
    expect(wait.outcome).toBe("expired");
    expect(wait.ended_by).toBe("bound of 900 seconds reached");
  });

  test("a probe that finishes before the deadline records satisfied", async () => {
    let t = 0;
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const { wait } = await waitFor({
      name: "w",
      measures: "m",
      intervalMs: 1000,
      bound: "reporting",
      clock,
      probe: async () => {
        t += 899_000;
        return { done: true, value: null };
      },
    });
    expect(wait.outcome).toBe("satisfied");
  });

  test("a probe that ends the wait as expired against a named bound records expired with that bound", async () => {
    let t = 0;
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const { wait, value } = await waitFor({
      name: "w",
      measures: "m",
      intervalMs: 1000,
      bound: "queue",
      clock,
      probe: async () => {
        t += 5000;
        return { done: true, value: false, ended_by: "660 seconds passed with no merge", expired: "merge_observation" as const };
      },
    });
    expect(value).toBe(false);
    expect(wait.outcome).toBe("expired");
    expect(wait.bound).toBe("merge_observation");
    expect(wait.bound_seconds).toBe(660);
    expect(wait.ended_by).toBe("660 seconds passed with no merge");
    expect(wait.waited_seconds).toBe(5);
  });

  test("no probe starts after the deadline", async () => {
    let t = 0;
    let probes = 0;
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const { wait } = await waitFor({
      name: "w",
      measures: "m",
      intervalMs: 901_000,
      bound: "reporting",
      clock,
      probe: async () => {
        probes += 1;
        return { done: false, value: null };
      },
    });
    expect(probes).toBe(1);
    expect(wait.outcome).toBe("expired");
    expect(wait.polls).toBe(1);
  });

  test("polls start one interval after the previous poll started, whatever the poll duration", async () => {
    let t = 0;
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const starts: number[] = [];
    await waitFor({
      name: "w",
      measures: "m",
      intervalMs: 200,
      bound: "reporting",
      clock,
      probe: async () => {
        starts.push(clock.now());
        t += 100;
        return { done: starts.length === 4, value: null };
      },
    });
    expect(starts).toEqual([0, 200, 400, 600]);
  });

  test("a poll that lasts longer than the interval is followed at once by the next", async () => {
    let t = 0;
    const clock = { now: () => t, sleep: async (ms: number) => void (t += ms) };
    const starts: number[] = [];
    await waitFor({
      name: "w",
      measures: "m",
      intervalMs: 200,
      bound: "reporting",
      clock,
      probe: async () => {
        starts.push(clock.now());
        t += 350;
        return { done: starts.length === 3, value: null };
      },
    });
    expect(starts).toEqual([0, 350, 700]);
  });
});

describe("plan and amendments", () => {
  const amendments = readFileSync(new URL("../amendments.md", import.meta.url), "utf8");

  test("the plan states only current rules: no dated change log and no change-specific issue link", () => {
    expect(plan).not.toContain("Preregistration amendment");
    expect(plan).not.toMatch(/issues\/3486|issue 3486|issues\/3501/);
    expect(plan).not.toMatch(/\bDate: 20\d\d-\d\d-\d\d/);
  });

  test("the plan points to each trial's amendments file with one evergreen sentence", () => {
    expect(plan).toContain("trial-<n>/amendments.md");
  });

  test("the trial-5 amendments file keeps the dated change log with the source issue and every changed predicate", () => {
    expect(amendments).toContain("https://github.com/tailrocks/velnor-new/issues/3486");
    expect(amendments).toMatch(/Date: 2026-12-0\d/);
    for (const predicate of ["norm_equal", "same_base", "both_clean", "owned_request_disabled", "t2_approval_bound_to_h1", "measurement_complete"]) expect(amendments).toContain(predicate);
    expect(amendments).toContain("issues/3501");
    expect(amendments).toContain("ubuntu-26.04");
  });
});

describe("timeline query", () => {
  test("equals the plan's query without whitespace, and asks for review requests instead of reviewDecision", () => {
    const start = plan.indexOf("-f query='\n") + "-f query='\n".length;
    const end = plan.indexOf("\n}'", start) + 2;
    const strip = (text: string): string => text.replace(/\s+/g, "");
    expect(strip(PR_QUERY)).toBe(strip(plan.slice(start, end)));
    expect(PR_QUERY).not.toContain("reviewDecision");
    expect(PR_QUERY).toContain("reviewRequests(first:20)");
  });
});

describe("the OAuth scopes of a token", () => {
  test("are read from the X-OAuth-Scopes header in any case, split on commas and trimmed", () => {
    expect(oauthScopes("HTTP/2.0 200 OK\r\nX-Oauth-Scopes: admin:org, repo,workflow\r\nX-Accepted-Oauth-Scopes: \r\n\r\n{}")).toEqual(["admin:org", "repo", "workflow"]);
    expect(oauthScopes("HTTP/2.0 200 OK\nx-oauth-scopes: repo\n\n{}")).toEqual(["repo"]);
  });

  test("an empty header is a token with no scopes", () => {
    expect(oauthScopes("HTTP/2.0 200 OK\r\nX-Oauth-Scopes: \r\n\r\n{}")).toEqual([]);
  });

  test("a response without the header, or with the text only in its body, has no readable scopes", () => {
    expect(oauthScopes("HTTP/2.0 200 OK\r\nContent-Type: application/json\r\n\r\n{}")).toBeNull();
    expect(oauthScopes("HTTP/2.0 200 OK\r\n\r\nX-Oauth-Scopes: workflow")).toBeNull();
    expect(oauthScopes("")).toBeNull();
  });
});

describe("the receipt of the owner-scopes call", () => {
  const profile = "HTTP/2.0 200 OK\r\nEtag: W/\"x\"\r\nX-Github-Request-Id: ABCD\r\nX-Oauth-Scopes: admin:org, repo, workflow\r\nX-Accepted-Oauth-Scopes: \r\n\r\n{\"login\":\"someone\",\"email\":\"a@b.c\"}";

  test("keeps only the status line and the X-OAuth-Scopes header", () => {
    expect(scopesReceipt(profile)).toBe("HTTP/2.0 200 OK\r\nX-Oauth-Scopes: admin:org, repo, workflow\r\n\r\n");
  });

  test("still yields the same scopes", () => {
    expect(oauthScopes(scopesReceipt(profile))).toEqual(oauthScopes(profile));
  });

  test("a response without the header stays unreadable", () => {
    expect(oauthScopes(scopesReceipt("HTTP/2.0 200 OK\r\nEtag: x\r\n\r\n{}"))).toBeNull();
  });
});

describe("the receipt of the user call", () => {
  test("keeps only login and id", () => {
    expect(JSON.parse(userReceipt('{"login":"a","id":1,"email":"e","bio":"b","company":"c","blog":"w","location":"l"}'))).toEqual({ login: "a", id: 1 });
  });

  test("an unparseable body records nothing", () => {
    expect(userReceipt("gh: Bad credentials")).toBe("");
    expect(userReceipt("[1]")).toBe("{}");
  });
});
