#!/usr/bin/env bun
// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import {
  appendFileSync,
  chmodSync,
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
  writeSync,
} from "node:fs";
import { FFIType, dlopen } from "bun:ffi";
import { spawn } from "node:child_process";
import { basename } from "node:path";
import { guestCommand, listing, sandboxCleanup } from "./fake_orb_guest.ts";
import { say, truncateOutput } from "./fake_orb_base.ts";
import { ORB_FAILED } from "./fake_orb_system.ts";

const WRAPPER = '"$@"; status=$?; printf "\\n%s %s\\n" velnor-orb-end "$status"; exit "$status"';
const RUNNER = "/var/lib/velnor/bin/velnor-runner";
const GUEST_JOBS = "/run/velnor/jobs";
const FRAME_LIMIT = 64 * 1024;
const root = import.meta.dir;
const settings = new Map<string, string>();
for (const line of readFileSync(`${root}/fake_orb.env`, "utf8").split("\n")) {
  const at = line.indexOf("=");
  if (at > 0) settings.set(line.slice(0, at), line.slice(at + 1));
}

function setting(name: string): string {
  return settings.get(name) ?? "";
}

const GUEST_HOLD_CAP_MS = 60_000;
const seen = setting("FAKE_ORB_SEEN");
const table = setting("FAKE_ORB_PS");
const exits: Array<() => void> = [];
let call = 0;

function finish(code: number): never {
  for (const hook of exits) hook();
  if (call > 0) writeFileSync(`${seen}/calls/${call}.status`, `${code}\n`);
  process.exit(code);
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "EPERM";
  }
}

function gone(): boolean {
  const owner = setting("FAKE_TEST_PID");
  return !existsSync(root) || (owner !== "" && !alive(Number(owner)));
}

function lock(): void {
  const directory = `${seen}/.lock`;
  for (let tries = 0; ; ) {
    try {
      mkdirSync(directory);
      writeFileSync(`${directory}/owner`, String(process.pid));
      return;
    } catch {
      const owner = existsSync(`${directory}/owner`) ? Number(readFileSync(`${directory}/owner`, "utf8")) : 0;
      if (owner > 0 && !alive(owner)) {
        rmSync(directory, { recursive: true, force: true });
        continue;
      }
      if (gone()) finish(75);
      tries += 1;
      if (tries > 3000) finish(75);
      Bun.sleepSync(10);
    }
  }
}

function unlock(): void {
  rmSync(`${seen}/.lock`, { recursive: true, force: true });
}

function counter(name: string): number {
  lock();
  const file = `${seen}/${name}`;
  const next = (existsSync(file) ? Number(readFileSync(file, "utf8")) : 0) + 1;
  writeFileSync(file, `${next}\n`);
  unlock();
  return next;
}

function environment(): string {
  return `${Object.entries(process.env)
    .map(([key, value]) => `${key}=${value ?? ""}`)
    .join("\n")}\n`;
}

function inTable(pid: string): boolean {
  return existsSync(table) && readFileSync(table, "utf8").split("\n").some((line) => line.trimStart().startsWith(`${pid} `));
}

function dropFromTable(pid: string): void {
  lock();
  if (existsSync(table)) {
    const kept = readFileSync(table, "utf8")
      .split("\n")
      .filter((line) => line !== "" && !line.trimStart().startsWith(`${pid} `));
    writeFileSync(`${table}.tmp`, kept.map((line) => `${line}\n`).join(""));
    renameSync(`${table}.tmp`, table);
  }
  unlock();
}

function addToTable(line: string): void {
  lock();
  appendFileSync(table, `${line}\n`);
  unlock();
}

function hang(name: string): void {
  if (setting("FAKE_ORB_HANG") !== name) return;
  writeFileSync(`${seen}/hang.${call}.pid`, `${process.pid}\n`);
  while (!existsSync(`${seen}/unhang`) && !gone()) Bun.sleepSync(50);
  finish(70);
}

function holdStdout(): void {
  const mode = setting("FAKE_ORB_GRANDCHILD");
  if (mode === "") return;
  const child = spawn("sleep", ["30"], {
    stdio: ["ignore", "inherit", "ignore"],
    detached: mode === "escaped",
  });
  writeFileSync(`${seen}/grandchild.${call}.pid`, `${child.pid}\n`);
  child.unref();
}

function immortal(pid: string): boolean {
  if (existsSync(`${seen}/release`)) return false;
  return setting("FAKE_ORB_PS_IMMORTAL").split(",").includes(pid);
}

function text(value: string | undefined): string {
  return value ?? "";
}

const GUEST_PREFIX = [
  "-m",
  "velnor",
  "-u",
  "root",
  "/usr/bin/env",
  "-i",
  "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
  "LC_ALL=C",
];

let sentinel = false;

function exitGuest(code: number): never {
  if (sentinel) writeSync(1, `\nvelnor-orb-end ${code}\n`);
  return finish(code);
}

function wrapped(inner: string[]): never {
  const program = text(inner[0]);
  const named = setting("FAKE_ORB_CUT") !== "" && setting("FAKE_ORB_CUT") === program;
  const cut = named || (program === "ps" && setting("FAKE_ORB_PS_TRUNCATE") !== "");
  if (cut) truncateOutput();
  sentinel = !cut;
  return dispatch(inner);
}

function inGuest(args: string[]): never {
  if (GUEST_PREFIX.some((word, at) => args[at] !== word)) {
    writeFileSync(`${seen}/unbuilt`, `${args.join(" ")}\n`);
    finish(64);
  }
  const rest = args.slice(GUEST_PREFIX.length);
  if (rest[0] === "sh" && rest[1] === "-c" && rest[2] === WRAPPER && rest[3] === "sh") return wrapped(rest.slice(4));
  return dispatch(rest);
}

function dispatch(rest: string[]): never {
  switch (rest[0]) {
    case "ps":
      return listProcesses();
    case "kill":
      for (const pid of rest.slice(2)) {
        appendFileSync(`${seen}/kills`, `${pid}\n`);
        if (!immortal(pid)) dropFromTable(pid);
      }
      return finish(0);
    case RUNNER:
      return runner(rest);
    default: {
      const guest = { root: `${root}/guest`, setting };
      const code = guestCommand(guest, rest);
      return code === ORB_FAILED ? finish(1) : exitGuest(code ?? 64);
    }
  }
}

function listProcesses(): never {
  hang("ps");
  const failures = Number(setting("FAKE_ORB_PS_FAIL") || "0");
  if (failures > 0 && inTable("7001")) {
    const file = `${seen}/ps.failed`;
    const failed = existsSync(file) ? Number(readFileSync(file, "utf8")) : 0;
    if (failed < failures) {
      writeFileSync(file, `${failed + 1}\n`);
      exitGuest(1);
    }
  }
  if (setting("FAKE_ORB_PS_ENDLESS") !== "") {
    const chunk = `${"x".repeat(262143)}\n`;
    try {
      for (;;) {
        writeSync(1, chunk);
        Bun.sleepSync(5);
      }
    } catch {
      finish(1);
    }
  }
  const lines = [
    ...(setting("FAKE_ORB_PS_NO_INIT") === "" ? ["1 /sbin/init\n"] : []),
    ...(existsSync(table) ? [readFileSync(table, "utf8")] : []),
  ].join("");
  writeFileSync(`${seen}/calls/${call}.out`, lines);
  say(lines);
  return exitGuest(0);
}

function escapeGroup(): void {
  const libc = dlopen(process.platform === "darwin" ? "libSystem.B.dylib" : "libc.so.6", {
    getpgid: { args: [FFIType.i32], returns: FFIType.i32 },
    setpgid: { args: [FFIType.i32, FFIType.i32], returns: FFIType.i32 },
  });
  libc.symbols.setpgid(0, libc.symbols.getpgid(process.ppid));
}

function frames(input: Buffer): [Buffer, Buffer] {
  const parts: Buffer[] = [];
  let at = 0;
  while (parts.length < 2) {
    const length = at + 4 <= input.length ? input.readUInt32BE(at) : 0;
    if (length < 1 || length > FRAME_LIMIT || at + 4 + length > input.length) finish(65);
    parts.push(input.subarray(at + 4, at + 4 + length));
    at += 4 + length;
  }
  return [parts[0] as Buffer, parts[1] as Buffer];
}

function flood(descriptor: number, chunk: string): void {
  for (;;) {
    try {
      writeSync(descriptor, chunk);
      return;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EAGAIN") return;
      Bun.sleepSync(1);
    }
  }
}

function noise(): void {
  const line = "rust_runner_job=cleaned reservation=999 exit=forged\n";
  const chunk = line.repeat(Math.floor(1048576 / line.length));
  for (let mebibytes = Number(setting("FAKE_RUNNER_NOISE_MIB") || "0"); mebibytes > 0; mebibytes -= 1) {
    flood(1, chunk);
    flood(2, chunk);
  }
}

function option(rest: string[], flag: string): string {
  return text(rest[rest.indexOf(flag) + 1]);
}

function runner(rest: string[]): never {
  if (rest[1] === "sandbox-cleanup") return exitGuest(sandboxCleanup({ root: `${root}/guest`, setting }, rest));
  if (rest[1] !== "sandbox") finish(64);
  if (setting("FAKE_RUNNER_ESCAPE") !== "") escapeGroup();
  const work = `${root}/guest${option(rest, "--work-dir")}`;
  const reservation = option(rest, "--reservation");
  const name = `${basename(work)}.jit`;
  const [jit, trusted] = frames(readFileSync(0));
  const jobs = `${root}/guest${GUEST_JOBS}/${reservation}`;
  writeFileSync(`${seen}/${name}`, jit);
  writeFileSync(`${seen}/${reservation}.json`, trusted);
  mkdirSync(jobs, { recursive: true });
  writeFileSync(`${jobs}/trusted.json`, trusted);
  writeFileSync(`${seen}/${name}.env`, environment());
  writeFileSync(`${seen}/${name}.argv`, `${rest.join("\n")}\n`);
  mkdirSync(work, { recursive: true });
  const stage = work.replace("/gen/work/", "/gen/stage/");
  mkdirSync(stage, { recursive: true });
  writeFileSync(`${stage}/staged`, "");
  const standIn = setting("FAKE_RUNNER_PS_PID");
  addToTable(`${standIn === "" ? process.pid : standIn} ${rest.join(" ")}`);
  if (standIn === "") exits.push(() => dropFromTable(String(process.pid)));
  if (setting("FAKE_RUNNER_LOCK") !== "") {
    mkdirSync(`${work}/locked`, { recursive: true });
    writeFileSync(`${work}/locked/keep`, "");
    chmodSync(`${work}/locked`, 0o500);
    writeFileSync(`${seen}/${name}.locked`, "");
  }
  const held = setting("FAKE_RUNNER_HOLD") !== "";
  const child = held ? Bun.spawn(["sleep", "60"], { stdin: "ignore", stdout: "ignore", stderr: "ignore" }) : undefined;
  if (child) writeFileSync(`${seen}/${name}.child`, `${child.pid}\n`);
  writeFileSync(`${seen}/${name}.pid`, `${process.pid}\n`);
  if (child) {
    while (!existsSync(`${seen}/release-${name}`) && !gone()) Bun.sleepSync(50);
    child.kill();
  }
  noise();
  rmSync(jobs, { recursive: true, force: true });
  if (setting("FAKE_RUNNER_BREACH") !== "") {
    mkdirSync(jobs, { recursive: true });
    writeFileSync(`${jobs}/breach.json`, `{"breach":"${setting("FAKE_RUNNER_BREACH")}"}\n`);
  }
  if (setting("FAKE_RUNNER_STARTED") !== "") {
    mkdirSync(jobs, { recursive: true });
    writeFileSync(`${jobs}/started.json`, '{"started":true}\n');
  }
  return finish(Number(setting("FAKE_RUNNER_EXIT") || "0"));
}

const args = process.argv.slice(2);
appendFileSync(setting("FAKE_ORB_LOG"), `${args.join(" ")}\n`);
mkdirSync(`${seen}/calls`, { recursive: true });
call = counter("calls.count");
if (setting("FAKE_REQUESTS") !== "") {
  lock();
  const file = `${seen}/seq`;
  const sequence = (existsSync(file) ? Number(readFileSync(file, "utf8")) : 0) + 1;
  writeFileSync(file, `${sequence}\n`);
  appendFileSync(setting("FAKE_REQUESTS"), `${sequence} - ORB ${call} ${args.join(" ")}\n`);
  unlock();
}
writeFileSync(`${seen}/calls/${call}.env`, environment());
switch (args[0]) {
  case "list":
    hang("list");
    if (setting("FAKE_ORB_FAIL") !== "") finish(1);
    holdStdout();
    writeSync(1, readFileSync(setting("FAKE_ORB_LIST")));
    finish(0);
  case "create":
    writeFileSync(setting("FAKE_ORB_LIST"), listing(args));
    finish(0);
  case "version":
    writeSync(1, `Version: ${setting("FAKE_ORB_VERSION") || "2.2.5 (2020500)"}\nCommit: fake\n`);
    finish(0);
  case "-m": {
    if (Number(setting("FAKE_ORB_SLOW_GUEST_MS")) > 0) Bun.sleepSync(Number(setting("FAKE_ORB_SLOW_GUEST_MS")));
    const hold = setting("FAKE_ORB_GUEST_HOLD");
    if (hold !== "" && args.join(" ").includes(setting("FAKE_ORB_GUEST_HOLD_CALL"))) {
      writeFileSync(`${hold}.reached`, "");
      for (let waited = 0; existsSync(hold) && waited < GUEST_HOLD_CAP_MS; waited += 10) Bun.sleepSync(10);
    }
    inGuest(args);
  }
  default:
    finish(64);
}
