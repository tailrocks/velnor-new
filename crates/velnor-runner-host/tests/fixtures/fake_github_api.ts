// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { config, method, offers, phase, record, reply, repository, scriptedReply, unexpected } from "./fake_github_core.ts";
import { pullJson, repository as repositoryJson, runJson, treeId, trees } from "./fake_github_shapes.ts";

export function api(path: string): never {
  const base = `/repos/${repository}`;
  if (method === "POST" && path === `${base}/actions/runners/registration-token`) reply(201, { token: "registration-token" });
  if (method === "POST" && config.organization && path === `/orgs/${config.organization}/actions/runners/registration-token`) reply(201, { token: "registration-token" });
  if (method === "POST" && path === "/actions/runner-registration") reply(200, { url: config.admin_url, token: "admin-token" });
  if (method === "GET" && path === base) {
    const scripted = scriptedReply("repo.get");
    record("repo.get", { status: scripted?.status ?? 200, phase: phase() || "none" });
    if (scripted?.status && scripted.status !== 200) reply(scripted.status, { message: "unavailable" });
    reply(200, { ...repositoryJson(config), ...scripted?.patch });
  }
  const run = /^\/repos\/[^/]+\/[^/]+\/actions\/runs\/(\d+)(?:\/attempts\/\d+)?$/.exec(path);
  if (method === "GET" && run?.[1]) {
    const scripted = scriptedReply("run.get");
    record("run.get", { run: run[1], status: scripted?.status ?? 200, unreadable: scripted?.raw !== undefined });
    if (scripted?.raw !== undefined) reply(200, scripted.raw);
    if (scripted?.status && scripted.status !== 200) reply(scripted.status, { message: "unavailable" }, scripted.headers);
    const offer = offers().find((candidate) => candidate.run_id === Number(run[1]));
    if (offer) reply(200, runJson(config, offer, path.includes("/attempts/")));
  }
  const workflow = /^\/repos\/[^/]+\/[^/]+\/actions\/workflows\/(\d+)$/.exec(path);
  if (method === "GET" && workflow?.[1]) {
    const scripted = scriptedReply("workflow.get");
    record("workflow.get", { workflow: workflow[1], status: scripted?.status ?? 200, unreadable: scripted?.raw !== undefined });
    if (scripted?.raw !== undefined) reply(200, scripted.raw);
    if (scripted?.status && scripted.status !== 200) reply(scripted.status, { message: "unavailable" }, scripted.headers);
    const offer = offers().find((candidate) => candidate.run_id > 0);
    if (offer) reply(200, { id: Number(workflow[1]), path: offer.workflow_path ?? ".github/workflows/ci.yml", state: "active", ...scripted?.patch });
  }
  const pull = /^\/repos\/[^/]+\/[^/]+\/pulls\/(\d+)$/.exec(path);
  if (method === "GET" && pull?.[1]) {
    const offer = offers().find((candidate) => candidate.pr?.number === Number(pull[1]));
    if (offer?.pr) {
      const scripted = scriptedReply("pull.get");
      record("pull.get", { number: pull[1], unreadable: scripted?.raw !== undefined });
      if (scripted?.raw !== undefined) reply(200, scripted.raw);
      reply(200, pullJson(config, offer.pr, offer));
    }
  }
  const commit = /^\/repos\/[^/]+\/[^/]+\/git\/commits\/([0-9a-f]{40})$/.exec(path);
  if (method === "GET" && commit?.[1]) {
    const offer = offers().find((candidate) => candidate.sha === commit[1]);
    if (offer) {
      const parents = offer.pr ? (offer.pr.merge_parents ?? [offer.pr.base_sha, offer.pr.head_sha]) : [];
      reply(200, { sha: offer.sha, message: "commit", tree: { sha: treeId(offer, "root") }, parents: parents.map((parent) => ({ sha: parent })) });
    }
  }
  const object = /^\/repos\/[^/]+\/[^/]+\/git\/(?:trees|blobs)\/([0-9a-f]{40})$/.exec(path);
  if (method === "GET" && object?.[1]) {
    for (const offer of offers()) {
      const found = trees(offer)[object[1]];
      if (found) reply(200, found);
    }
  }
  return unexpected();
}
