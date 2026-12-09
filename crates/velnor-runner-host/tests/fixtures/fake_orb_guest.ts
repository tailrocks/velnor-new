// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import {
  chmodSync,
  readdirSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { spawn } from "node:child_process";
import { basename } from "node:path";
import { createHash } from "node:crypto";
import { Guest, complain, list, real, say } from "./fake_orb_base.ts";
import { shapeScript, systemCommand } from "./fake_orb_system.ts";

export type { Guest } from "./fake_orb_base.ts";

function owners(guest: Guest): Map<string, number> {
  const table = new Map<string, number>();
  for (const pair of guest.setting("FAKE_GUEST_OWNERS").split(",")) {
    const at = pair.indexOf("=");
    if (at > 0) table.set(pair.slice(0, at), Number(pair.slice(at + 1)));
  }
  return table;
}

function modes(guest: Guest): Map<string, number> {
  const table = new Map<string, number>();
  for (const pair of guest.setting("FAKE_GUEST_MODES").split(",")) {
    const at = pair.indexOf("=");
    if (at > 0) table.set(pair.slice(0, at), parseInt(pair.slice(at + 1), 8));
  }
  return table;
}

function kind(mode: number): string {
  if ((mode & 0o170000) === 0o040000) return "directory";
  if ((mode & 0o170000) === 0o120000) return "symbolic link";
  return "regular file";
}

function stat(guest: Guest, paths: string[]): number {
  const owned = owners(guest);
  const moded = modes(guest);
  let code = 0;
  for (const path of paths) {
    try {
      const found = lstatSync(real(guest, path));
      const mode = moded.get(path) ?? found.mode & 0o7777;
      say(`${path} ${owned.get(path) ?? 0} 0 ${mode.toString(8)} ${kind(found.mode)}\n`);
    } catch {
      complain(`stat: cannot statx '${path}': No such file or directory\n`);
      code = 1;
    }
  }
  return code;
}

function install(guest: Guest, args: string[]): number {
  if (!args.includes("-d")) return 64;
  const mode = parseInt(args[args.indexOf("-m") + 1], 8);
  for (const path of args.slice(args.indexOf("-m") + 2)) {
    mkdirSync(real(guest, path), { recursive: true });
    chmodSync(real(guest, path), mode);
  }
  return 0;
}

function sha256(guest: Guest, path: string): number {
  try {
    const sum = createHash("sha256").update(readFileSync(real(guest, path))).digest("hex");
    say(`${sum}  ${path}\n`);
    return 0;
  } catch {
    complain(`sha256sum: ${path}: No such file or directory\n`);
    return 1;
  }
}

function fallocate(guest: Guest, body: string, size: number, path: string): number {
  const cap = Number(guest.setting("FAKE_GUEST_CAP_BYTES") || "0");
  const refused = guest.setting("FAKE_GUEST_NO_CAP") === "" && size > cap;
  if (body.includes("set -C")) rmSync(real(guest, path), { force: true });
  writeFileSync(real(guest, path), "");
  if (refused) {
    complain(`fallocate: fallocate failed: ${guest.setting("FAKE_GUEST_CAP_ERROR") || "No space left on device"}\n`);
  }
  if (body.includes("rm -f --")) rmSync(real(guest, path), { force: true });
  return refused ? 1 : 0;
}

function stage(guest: Guest, path: string): number {
  const target = real(guest, path);
  const bytes = readFileSync(0);
  if (guest.setting("FAKE_GUEST_STREAM_FAIL") !== "") {
    writeFileSync(target, bytes.subarray(0, 1));
    return 1;
  }
  writeFileSync(target, guest.setting("FAKE_GUEST_CORRUPT_STREAM") === "" ? bytes : Buffer.concat([bytes, Buffer.from("!")]));
  chmodSync(target, 0o700);
  return 0;
}

function mounted(guest: Guest, path: string): boolean {
  return list(guest, "FAKE_GUEST_MOUNTS").some((mount) => {
    const target = mount.split(" ")[0];
    return target === path || target.startsWith(`${path}/`);
  });
}

function grumble(kibibytes: number): void {
  if (kibibytes <= 0) return;
  complain("forged\nrust_runner_job=cleaned reservation=999 exit=forged\n");
  const line = `${"x".repeat(1023)}\n`;
  for (let written = 0; written < kibibytes; ) {
    try {
      complain(line);
      written += 1;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "EAGAIN") return;
      Bun.sleepSync(1);
    }
  }
}

export function sandboxCleanup(guest: Guest, rest: string[]): number {
  if (guest.setting("FAKE_GUEST_FINDMNT_FAIL") !== "") return 70;
  const wedged = guest.setting("FAKE_CLEANUP_WEDGE") !== "";
  const parents = ["/srv/velnor/gen/work", "/srv/velnor/gen/stage", "/run/velnor/jobs"];
  if (rest[2] === "--all") {
    const left = new Set<string>();
    for (const parent of parents.filter((path) => existsSync(real(guest, path)))) {
      for (const name of readdirSync(real(guest, parent))) {
        if (wedged || mounted(guest, `${parent}/${name}`)) left.add(name);
        else purge(`${real(guest, parent)}/${name}`);
      }
    }
    for (const name of left) say(`${name}\n`);
    return 0;
  }
  grumble(Number(guest.setting("FAKE_CLEANUP_NOISE_KIB") || "0"));
  if (guest.setting("FAKE_CLEANUP_STDERR_HELD") !== "") {
    const held = spawn("sleep", ["30"], { stdio: ["ignore", "ignore", "inherit"], detached: true });
    writeFileSync(`${guest.setting("FAKE_ORB_SEEN")}/cleanup-held.pid`, `${held.pid}\n`);
    held.unref();
  }
  if (guest.setting("FAKE_CLEANUP_HANG") !== "") Bun.sleepSync(120_000);
  const dirs = parents.map((parent) => `${parent}/${rest[3]}`);
  if (wedged || dirs.some((dir) => mounted(guest, dir))) return 70;
  for (const dir of dirs) purge(real(guest, dir));
  return dirs.some((dir) => existsSync(real(guest, dir))) ? 1 : 0;
}

const WORLD_WRITABLE = ["/tmp", "/var/tmp", "/var/lock", "/dev/shm"];

function owned(guest: Guest, body: string, home: string): number {
  const writable = body.includes("-type d -perm -0002") ? WORLD_WRITABLE : [];
  const pruned = [home, ...writable, ...Array.from(body.matchAll(/-path (\/\S+)/g), (found) => found[1])];
  for (const path of list(guest, "FAKE_GUEST_OWNED")) {
    if (!pruned.some((root) => path === root || path.startsWith(`${root}/`))) say(`${path}\n`);
  }
  return 0;
}

const STOCK_SYSCTL = "fs.protected_hardlinks=1,fs.protected_symlinks=1,kernel.yama.ptrace_scope=0";

function sysctl(guest: Guest, keys: string[]): number {
  const settings = new Map(
    (guest.setting("FAKE_GUEST_SYSCTL") || STOCK_SYSCTL).split(",").map((pair) => pair.split("=") as [string, string]),
  );
  let status = Number(guest.setting("FAKE_GUEST_SYSCTL_STATUS") || "0");
  for (const key of keys) {
    const value = settings.get(key);
    if (value === undefined) {
      complain(`sysctl: cannot stat /proc/sys/${key.replaceAll(".", "/")}: No such file or directory\n`);
      status = 255;
    } else {
      say(`${value}\n`);
    }
  }
  return status;
}

function script(guest: Guest, rest: string[]): number | undefined {
  const [, , body, , ...args] = rest;
  if (body.includes("fallocate -l")) return fallocate(guest, body, Number(args[0]), args[1]);
  if (body.includes("set -e; umask 077")) return stage(guest, args[0]);
  if (body.includes("-group")) return owned(guest, body, args[0]);
  if (body.includes("printf")) {
    const target = real(guest, args[1]);
    if (body.includes("set -C")) rmSync(`${target}.new`, { force: true });
    writeFileSync(`${target}.new`, `${args[0]}\n`);
    renameSync(`${target}.new`, target);
    return 0;
  }
  return shapeScript(guest, body, args);
}

export function guestCommand(guest: Guest, rest: string[]): number | undefined {
  switch (rest[0]) {
    case "stat":
      return rest[1] === "-f" ? statFilesystem(guest, rest.slice(4)) : stat(guest, rest.slice(3));
    case "sysctl":
      return sysctl(guest, rest.slice(2));
    case "install":
      return install(guest, rest.slice(1));
    case "sha256sum":
      return sha256(guest, rest[1]);
    case "mv":
      return move(guest, rest.slice(1));
    case "chmod":
      chmodSync(real(guest, rest[3]), parseInt(rest[1], 8));
      return 0;
    case "rm":
      return remove(guest, rest.slice(1));
    case "find":
      return findSockets(guest, rest.slice(1));
    case "btrfs":
      say(`    Free (estimated):\t\t ${guest.setting("FAKE_GUEST_FREE") || String(2 ** 50)}\t(min: 0)\n`);
      return 0;
    case "cat":
    case "/usr/bin/cat":
      try {
        say(readFileSync(real(guest, rest[1]), "utf8"));
        return 0;
      } catch {
        return 1;
      }
    case "sh":
      return script(guest, rest);
    default:
      return systemCommand(guest, rest);
  }
}

function move(guest: Guest, args: string[]): number {
  const split = args.indexOf("--");
  const [source, destination] = args.slice(split + 1).map((path) => real(guest, path));
  const noTarget = args.slice(0, split).some((flag) => /^-[a-zA-Z]*T/.test(flag));
  let target = destination;
  const entry = noTarget ? lstatSync(destination, { throwIfNoEntry: false }) : statSync(destination, { throwIfNoEntry: false });
  if (entry?.isDirectory()) {
    if (noTarget) {
      complain(`mv: cannot overwrite directory '${destination}' with non-directory\n`);
      return 1;
    }
    target = `${destination}/${basename(source)}`;
  }
  renameSync(source, target);
  if (guest.setting("FAKE_GUEST_SWAP_STAGE") !== "") writeFileSync(target, "swapped-in-flight");
  return 0;
}

function purge(path: string): void {
  let found;
  try {
    found = lstatSync(path);
  } catch {
    return;
  }
  if ((found.mode & 0o170000) === 0o040000) {
    chmodSync(path, 0o700);
    for (const name of readdirSync(path)) purge(`${path}/${name}`);
  }
  rmSync(path, { recursive: true, force: true });
}

function remove(guest: Guest, args: string[]): number {
  const paths = args.slice(args.indexOf("--") + 1);
  for (const path of paths) rmSync(real(guest, path), { force: true });
  return 0;
}

function findSockets(guest: Guest, args: string[]): number {
  const follows = args[0] === "-H";
  const [root, flag] = follows ? [args[1], args[2]] : [args[0], args[1]];
  if (flag !== "-type") return 64;
  if (!follows && lstatSync(real(guest, root), { throwIfNoEntry: false })?.isSymbolicLink()) return 0;
  for (const socket of list(guest, "FAKE_GUEST_SOCKETS")) say(`${socket}\n`);
  return 0;
}

function statFilesystem(guest: Guest, paths: string[]): number {
  for (const _ of paths) say(`${guest.setting("FAKE_GUEST_FS") || "btrfs"}\n`);
  return 0;
}

export function listing(args: string[]): string {
  const flag = (name: string): boolean => args.includes(name);
  const value = (name: string): string => args[args.indexOf(name) + 1] ?? "";
  const disk = value("--disk");
  const config: Record<string, unknown> = {
    isolated: flag("--isolated"),
    forward_ssh_agent: !flag("--isolated"),
    isolate_network: flag("--isolate-network"),
  };
  if (flag("--mount")) config.mounts = [{ source: value("--mount").split(":")[0], destination: value("--mount").split(":")[1] }];
  if (disk.endsWith("G")) config.disk_limit_bytes = Number(disk.slice(0, -1)) * 2 ** 30;
  return `${JSON.stringify([{ name: "velnor", image: { distro: "ubuntu", arch: "arm64" }, config }])}\n`;
}
