// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import type { Stats } from "node:fs";
import { lstat, readlink } from "node:fs/promises";
import { dirname, join } from "node:path";

const ADMIN_GID = 80;
const MAX_LINKS = 40;
const GROUP_WRITE = 0o020;
const OTHER_WRITE = 0o002;
const STICKY = 0o1000;
const LS = "/bin/ls";
const WRITING = ["write", "append", "add_file", "add_subdirectory", "delete_child", "delete", "writesecurity", "chown"];

export type Leaf = "file" | "directory";

type Step = { readonly kind: "root" } | { readonly kind: "parent" } | { readonly kind: "name"; readonly name: string };

function steps(path: string): Step[] {
  const parts: Step[] = path.startsWith("/") ? [{ kind: "root" }] : [];
  for (const part of path.split("/")) {
    if (part === "..") {
      parts.push({ kind: "parent" });
    } else if (part !== "" && part !== ".") {
      parts.push({ kind: "name", name: part });
    }
  }
  return parts;
}

export async function lsLines(path: string): Promise<string[] | undefined> {
  if (process.platform !== "darwin") {
    return [];
  }
  const listing = Bun.spawn([LS, "-lde", "--", path], {
    env: { LC_ALL: "C" },
    stdin: "ignore",
    stdout: "pipe",
    stderr: "ignore",
  });
  const [text, status] = await Promise.all([new Response(listing.stdout).text(), listing.exited]);
  return status === 0 ? text.split("\n").filter((line) => line !== "") : undefined;
}

export function allowsWrite(line: string): boolean {
  const entry = line.trimStart();
  const separator = entry.indexOf(": ");
  if (separator < 0 || !/^[0-9]+$/.test(entry.slice(0, separator))) {
    return false;
  }
  const rest = entry.slice(separator + 2);
  const split = rest.lastIndexOf(" ");
  if (split < 0) {
    return false;
  }
  return rest.slice(0, split).endsWith(" allow") && rest.slice(split + 1).split(",").some((name) => WRITING.includes(name));
}

async function grantsWrite(path: string): Promise<boolean> {
  const lines = await lsLines(path);
  return lines === undefined || lines.some(allowsWrite);
}

function ownerIsTrusted(uid: number, installer: number): boolean {
  return uid === 0 || uid === installer;
}

function modeIsClosed(info: Stats): boolean {
  const stickyRoot = info.isDirectory() && info.uid === 0 && (info.mode & STICKY) !== 0;
  return stickyRoot || ((info.mode & OTHER_WRITE) === 0 && ((info.mode & GROUP_WRITE) === 0 || info.gid === ADMIN_GID));
}

async function nodeIsTrusted(path: string, installer: number): Promise<boolean> {
  const info = await lstat(path).catch(() => undefined);
  return (
    info !== undefined &&
    (info.isFile() || info.isDirectory()) &&
    ownerIsTrusted(info.uid, installer) &&
    modeIsClosed(info) &&
    !(await grantsWrite(path))
  );
}

async function holderAdmits(holder: string, entry: Stats, installer: number): Promise<boolean> {
  const info = await lstat(holder).catch(() => undefined);
  const stickyRoot = info !== undefined && info.uid === 0 && (info.mode & STICKY) !== 0;
  return !stickyRoot || ownerIsTrusted(entry.uid, installer);
}

export async function untrustedPath(path: string, installer: number, leaf: Leaf): Promise<string | undefined> {
  if (!path.startsWith("/")) {
    return path;
  }
  const pending = steps(path);
  let at = "/";
  if (!(await nodeIsTrusted(at, installer))) {
    return at;
  }
  let links = 0;
  for (let step = pending.shift(); step !== undefined; step = pending.shift()) {
    if (step.kind === "root") {
      at = "/";
    } else if (step.kind === "parent") {
      at = dirname(at);
    } else {
      const entry = join(at, step.name);
      const info = await lstat(entry).catch(() => undefined);
      if (info === undefined || !(await holderAdmits(at, info, installer))) {
        return entry;
      }
      if (info.isSymbolicLink()) {
        links += 1;
        const target = links <= MAX_LINKS ? await readlink(entry).catch(() => undefined) : undefined;
        if (target === undefined) {
          return entry;
        }
        pending.unshift(...steps(target));
      } else if (await nodeIsTrusted(entry, installer)) {
        at = entry;
      } else {
        return entry;
      }
    }
  }
  const final = await lstat(at).catch(() => undefined);
  const kindMatches = leaf === "file" ? final?.isFile() === true : final?.isDirectory() === true;
  return kindMatches ? undefined : at;
}
