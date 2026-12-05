// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { writeSync } from "node:fs";

export type Guest = {
  root: string;
  setting(name: string): string;
};

export function real(guest: Guest, path: string): string {
  return `${guest.root}${path}`;
}

let truncated = false;
let spoken = false;

export function truncateOutput(): void {
  truncated = true;
}

export function say(text: string): void {
  if (!truncated) {
    writeSync(1, text);
    return;
  }
  if (spoken) return;
  const end = text.indexOf("\n");
  writeSync(1, end < 0 ? text : text.slice(0, end + 1));
  spoken = end >= 0;
}

export function complain(text: string): void {
  writeSync(2, text);
}

export function list(guest: Guest, name: string): string[] {
  return guest.setting(name).split(";").filter((entry) => entry !== "");
}
