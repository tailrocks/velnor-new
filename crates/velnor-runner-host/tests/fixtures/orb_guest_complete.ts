#!/usr/bin/env bun
// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { spawnSync } from "node:child_process";

const prefix = [
  "-m",
  "velnor",
  "-u",
  "root",
  "/usr/bin/env",
  "-i",
  "PATH=/usr/sbin:/usr/bin:/sbin:/bin",
  "LC_ALL=C",
];
const argv = process.argv.slice(2);
if (argv.length < prefix.length || prefix.some((value, index) => argv[index] !== value)) {
  throw new Error(`unexpected Orb argv: ${JSON.stringify(argv)}`);
}
const finished = spawnSync(argv[prefix.length], argv.slice(prefix.length + 1), {
  stdio: "inherit",
});
if (finished.error) throw finished.error;
process.exit(finished.status ?? 1);
