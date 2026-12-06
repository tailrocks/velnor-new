// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { bearer, config, connectionNamed, headers, held, messages, method, mutate, queueAuthorized, readState, record, refusal, reply, unexpected, url } from "./fake_github_core.ts";

export async function queue(path: string): Promise<never> {
  const owned = /^\/messages\/([^/]+)(?:\/(\d+))?$/.exec(path);
  const connection = connectionNamed(owned?.[1]);
  if (!owned || !connection) return unexpected();
  if (method === "GET" && !owned[2]) {
    const expired = queueAuthorized() ? refusal("poll.expired") : { status: 401 };
    if (expired) {
      record("poll", { repo: connection.repo, capacity: headers.get("x-scalesetmaxcapacity") ?? "none", last: "none", returned: "expired", token: bearer() });
      held("poll");
      reply(expired.status, { message: "expired" });
    }
    const last = Number(url.searchParams.get("lastMessageId") ?? 0);
    const deleted = new Set(readState().deleted);
    const pending = messages(connection).filter((message) => !deleted.has(message.id));
    const next = pending.find((message) => last === 0 || message.id > last);
    record("poll", { repo: connection.repo, capacity: headers.get("x-scalesetmaxcapacity") ?? "none", last: last === 0 ? "none" : last, returned: next?.id ?? "none", token: bearer() });
    if (!next) {
      await Bun.sleep(200);
      reply(202, undefined);
    }
    const jobs = next.offers.map((offer) => ({
      messageType: offer.kind ?? "JobAvailable",
      runnerRequestId: offer.request_id,
      jobId: `job-${offer.request_id}`,
      ownerName: config.owner,
      repositoryName: connection.repo,
      jobWorkflowRef: `${config.owner}/${connection.repo}/.github/workflows/ci.yml@${offer.ref}`,
      workflowRunId: offer.run_id,
      eventName: offer.event,
      requestLabels: connection.labels,
      scaleSetAssignTime: "2026-11-27T10:00:00Z",
    }));
    reply(200, { messageId: next.id, messageType: "RunnerScaleSetJobMessages", body: JSON.stringify(jobs) });
  }
  if (method === "DELETE" && owned[2]) {
    const refused = queueAuthorized() ? refusal("message.expired") : { status: 401 };
    record("message.delete", { id: owned[2], status: refused?.status ?? 204, token: bearer() });
    held("delete");
    if (refused) reply(refused.status, { message: "expired" });
    mutate((state) => state.deleted.push(Number(owned[2])));
    reply(204, undefined);
  }
  return unexpected();
}
