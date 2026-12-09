// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";

type Tok = { readonly kind: "id" | "num" | "str" | "p"; readonly text: string; readonly line: number };
type Marker = { readonly line: number; readonly patch: number; readonly commit: string };
type Lexed = { readonly toks: readonly Tok[]; readonly markers: readonly Marker[] };
type Gate = { readonly id: string; readonly patch: number; readonly file: string; readonly line: number; readonly emit: boolean };
type Counts = { consts: number; rows: Record<string, number>; namedRows: number; inline: number };

const GATE_CALLS = new Set(["gate", "gate_untagged", "gate_value", "gate_filled"]);
const NOT_A_GATE_SERIES = new Set(["MBX_REPORTS_RELEASE"]);
const FILES: Readonly<Record<string, string>> = { RustCi: "rust-ci", Release: "release" };
const QUALIFIERS: ReadonlyMap<string, string> = new Map([["rust-ci:lint.tools@126", "alint"]]);
const INLINE: ReadonlyMap<string, { id: string; patch: number; emit: boolean }> = new Map([
  ["crates/velnor-gen/src/helper_gate.rs#0", { id: "DOCS_POST_MERGE_HELPER", patch: 97, emit: true }],
  ["crates/velnor-gen/src/helper_gate.rs#1", { id: "CHECK_ALONE_POST_MERGE_HELPER", patch: 97, emit: true }],
  ["crates/velnor-gen/src/release.rs#0", { id: "VERSION_GROUPS_HELPER", patch: 97, emit: true }],
  ["crates/velnor-render/src/steps.rs#0", { id: "TOOLS_SAVE_TIMEOUT_HELPER", patch: 126, emit: true }],
  ["crates/velnor-gen/src/key_gates/mod.rs#0", { id: "rust-ci:lint.tools@alint", patch: 126, emit: false }],
]);
const MARKER = /helper-gate:\s*first in (?:tools|rust-ci)-v0\.1\.(\d+) via ([0-9a-f]{7,40})\s*$/;

function fail(message: string): never {
  throw new Error(message);
}

function intValue(text: string): number {
  const bare = text.replaceAll("_", "").replace(/(?:u8|u16|u32|u64|u128|usize|i8|i16|i32|i64|i128|isize)$/, "");
  const match = /^(?:0x([0-9a-f]+)|0o([0-7]+)|0b([01]+)|([0-9]+))$/i.exec(bare);
  if (match === null) return fail(`unreadable integer ${text}`);
  if (match[1] !== undefined) return Number.parseInt(match[1], 16);
  if (match[2] !== undefined) return Number.parseInt(match[2], 8);
  if (match[3] !== undefined) return Number.parseInt(match[3], 2);
  return Number.parseInt(match[4] ?? "", 10);
}

function lex(source: string, where: string): Lexed {
  const toks: Tok[] = [];
  const markers: Marker[] = [];
  let i = 0;
  let line = 1;
  const note = (text: string, at: number): void => {
    const hit = MARKER.exec(text);
    if (hit !== null) markers.push({ line: at, patch: Number(hit[1]), commit: hit[2] ?? "" });
    else if (text.includes("helper-gate:")) fail(`${where}:${at}: unreadable helper-gate marker`);
  };
  const advance = (to: number): void => {
    for (; i < to; i++) if (source[i] === "\n") line++;
  };
  while (i < source.length) {
    const c = source[i] ?? "";
    const rest = source.slice(i);
    if (/\s/.test(c)) {
      advance(i + 1);
    } else if (rest.startsWith("//")) {
      const end = source.indexOf("\n", i);
      const stop = end < 0 ? source.length : end;
      note(source.slice(i, stop), line);
      advance(stop);
    } else if (rest.startsWith("/*")) {
      let depth = 0;
      let j = i;
      do {
        if (source.startsWith("/*", j)) { depth++; j += 2; }
        else if (source.startsWith("*/", j)) { depth--; j += 2; }
        else j++;
      } while (depth > 0 && j < source.length);
      note(source.slice(i, j), line);
      advance(j);
    } else if (/^(?:b?r#*")/.test(rest)) {
      const open = /^b?r(#*)"/.exec(rest) ?? fail(`${where}:${line}: bad raw string`);
      const close = `"${open[1] ?? ""}`;
      const end = source.indexOf(close, i + open[0].length);
      if (end < 0) fail(`${where}:${line}: unterminated raw string`);
      toks.push({ kind: "str", text: source.slice(i + open[0].length, end), line });
      advance(end + close.length);
    } else if (c === '"' || rest.startsWith('b"')) {
      let j = i + (c === '"' ? 1 : 2);
      let text = "";
      while (j < source.length && source[j] !== '"') {
        if (source[j] === "\\") { text += source.slice(j, j + 2); j += 2; }
        else text += source[j++];
      }
      toks.push({ kind: "str", text, line });
      advance(j + 1);
    } else if (c === "'") {
      const char = /^'(?:\\u\{[0-9a-fA-F_]+\}|\\x[0-9a-fA-F]{2}|\\.|[^\\'])'/.exec(rest);
      if (char !== null) advance(i + char[0].length);
      else { toks.push({ kind: "p", text: "'", line }); advance(i + 1); }
    } else if (/[A-Za-z_]/.test(c)) {
      const word = /^[A-Za-z_][A-Za-z0-9_]*/.exec(rest)?.[0] ?? c;
      toks.push({ kind: "id", text: word, line });
      advance(i + word.length);
    } else if (/[0-9]/.test(c)) {
      const word = /^[0-9][0-9A-Za-z_]*/.exec(rest)?.[0] ?? c;
      toks.push({ kind: "num", text: word, line });
      advance(i + word.length);
    } else {
      toks.push({ kind: "p", text: c, line });
      advance(i + 1);
    }
  }
  return { toks, markers };
}

function isTuple(toks: readonly Tok[], at: number): number | null {
  const shape = ["(", "num", ",", "num", ",", "num"];
  for (let k = 0; k < shape.length; k++) {
    const t = toks[at + k];
    if (t === undefined || (shape[k] === "num" ? t.kind !== "num" : t.text !== shape[k])) return null;
  }
  if (intValue(toks[at + 1]?.text ?? "") !== 0 || intValue(toks[at + 3]?.text ?? "") !== 1) return null;
  const tail = toks[at + 6]?.text === "," ? at + 7 : at + 6;
  return toks[tail]?.text === ")" ? tail : null;
}

function constName(toks: readonly Tok[], at: number): string | null {
  if (toks[at - 1]?.text !== "=" || toks[at - 2]?.text !== ")") return null;
  let k = at - 3;
  while (k > 0 && toks[k]?.text !== "(") k--;
  const type = toks.slice(k, at - 1).map((t) => t.text).join("");
  if (type !== "(u64,u64,u64)") return null;
  return toks[k - 1]?.text === ":" && toks[k - 3]?.text === "const" ? (toks[k - 2]?.text ?? null) : null;
}

function splitArgs(toks: readonly Tok[], open: number): { args: Tok[][]; close: number } {
  const args: Tok[][] = [[]];
  let depth = 0;
  for (let k = open; k < toks.length; k++) {
    const t = toks[k] as Tok;
    if (t.kind === "p" && "([{".includes(t.text)) { depth++; if (depth === 1) continue; }
    if (t.kind === "p" && ")]}".includes(t.text)) { depth--; if (depth === 0) return { args, close: k }; }
    if (depth === 1 && t.text === "," && t.kind === "p") args.push([]);
    else (args[args.length - 1] as Tok[]).push(t);
  }
  return fail("unbalanced gate call");
}

function rustFiles(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) rustFiles(path, out);
    else if (entry.name.endsWith(".rs")) out.push(path);
  }
  return out;
}

function sourceFiles(root: string): string[] {
  const crates = join(root, "crates");
  return readdirSync(crates, { withFileTypes: true })
    .filter((e) => e.isDirectory())
    .flatMap((e) => {
      try { return rustFiles(join(crates, e.name, "src")); } catch { return []; }
    })
    .sort();
}

function tupleValue(toks: readonly Tok[]): number {
  const found = isTuple(toks, 0);
  return found === null ? fail("not a gate tuple") : intValue(toks[5]?.text ?? "");
}

function rowId(file: string, key: string, value: string | null, filled: boolean, patch: number): string {
  const base = `${file}:${key}${value === null ? "" : `=${value}`}${filled ? "+filled" : ""}`;
  const qualifier = QUALIFIERS.get(`${base}@${patch}`);
  return qualifier === undefined ? base : `${base}@${qualifier}`;
}

function collect(root: string): { gates: Gate[]; markers: Map<string, Marker[]>; counts: Counts } {
  const files = sourceFiles(root).map((path) => {
    const rel = relative(root, path).split("\\").join("/");
    return { rel, ...lex(readFileSync(path, "utf8"), rel) };
  });
  const constants = new Map<string, number>();
  const gates: Gate[] = [];
  const counts: Counts = { consts: 0, rows: {}, namedRows: 0, inline: 0 };
  const pendingRows: { rel: string; call: string; args: Tok[][]; line: number }[] = [];
  const headers = new Map<string, number>();
  for (const f of files) {
    const seen = new Map<string, number>();
    f.toks.forEach((t, k) => {
      if (t.text === "const" && f.toks[k + 2]?.text === ":" && f.toks[k + 4]?.text === "u64") {
        const type = f.toks.slice(k + 3, k + 10).map((x) => x.text).join("");
        if (type === "(u64,u64,u64)") headers.set(`${f.rel}#${f.toks[k + 1]?.text}`, k);
      }
      const end = t.text === "(" ? isTuple(f.toks, k) : null;
      if (end === null) return;
      const name = constName(f.toks, k);
      const patch = intValue(f.toks[k + 5]?.text ?? "");
      if (name !== null) {
        if (constants.has(name)) fail(`${f.rel}:${t.line}: duplicate gate const ${name}`);
        constants.set(name, patch);
        gates.push({ id: name, patch, file: f.rel, line: t.line, emit: true });
        counts.consts++;
        return;
      }
      const prior = f.toks[k - 1];
      const callAt = prior?.text === "(" ? k - 2 : prior?.text === "," ? k : -1;
      if (f.rel.includes("/key_gates/") && callAt >= 0) return;
      const ordinal = seen.get(f.rel) ?? 0;
      seen.set(f.rel, ordinal + 1);
      const site = INLINE.get(`${f.rel}#${ordinal}`) ?? fail(`${f.rel}:${t.line}: unnamed (0, 1, ${patch}) literal`);
      if (site.patch !== patch) fail(`${f.rel}:${t.line}: inline gate is ${patch}, expected ${site.patch}`);
      counts.inline++;
      gates.push({ id: site.id, patch, file: f.rel, line: t.line, emit: site.emit });
    });
    if (/\/key_gates\/(rust_ci|release)\.rs$/.test(f.rel)) {
      f.toks.forEach((t, k) => {
        if (t.kind === "id" && GATE_CALLS.has(t.text) && f.toks[k + 1]?.text === "(" && f.toks[k - 1]?.text !== "fn") {
          pendingRows.push({ rel: f.rel, call: t.text, args: splitArgs(f.toks, k + 1).args, line: t.line });
        }
      });
    }
  }
  const named = new Set(gates.map((g) => g.id));
  for (const [key] of headers) {
    const name = key.split("#")[1] ?? "";
    if (!named.has(name) && !NOT_A_GATE_SERIES.has(name)) fail(`gate const ${key} is not a (0, 1, N) tuple`);
  }
  for (const row of pendingRows) {
    const withValue = row.call === "gate_value";
    const [file, key, third, fourth] = row.args;
    const fileName = FILES[file?.[0]?.text ?? ""] ?? fail(`${row.rel}:${row.line}: unknown config file`);
    const keyText = key?.[0]?.text ?? fail(`${row.rel}:${row.line}: no key`);
    const value = withValue ? (third?.[0]?.text ?? fail(`${row.rel}:${row.line}: no value`)) : null;
    const patchArg = (withValue ? fourth : third) ?? fail(`${row.rel}:${row.line}: no version`);
    const lastIsTuple = patchArg.length >= 6 && isTuple(patchArg, 0) !== null;
    const patch = lastIsTuple
      ? tupleValue(patchArg)
      : patchArg.length === 1 && patchArg[0]?.kind === "id"
        ? (constants.get(patchArg[0].text) ?? fail(`${row.rel}:${row.line}: unknown const ${patchArg[0].text}`))
        : fail(`${row.rel}:${row.line}: unreadable version`);
    if (!lastIsTuple) counts.namedRows++;
    counts.rows[row.call] = (counts.rows[row.call] ?? 0) + 1;
    gates.push({ id: rowId(fileName, keyText, value, row.call === "gate_filled", patch), patch, file: row.rel, line: row.line, emit: true });
  }
  const markers = new Map(files.map((f) => [f.rel, [...f.markers]] as [string, Marker[]]));
  return { gates, markers, counts };
}

function attach(gates: readonly Gate[], markers: Map<string, Marker[]>): { bound: Map<Gate, Marker>; orphans: string[] } {
  const bound = new Map<Gate, Marker>();
  const orphans: string[] = [];
  for (const [file, list] of markers) {
    const here = gates.filter((g) => g.file === file).sort((a, b) => a.line - b.line);
    for (const m of list) {
      const target = here.find((g) => g.line > m.line && g.line - m.line <= 6);
      if (target === undefined) orphans.push(`${file}:${m.line}`);
      else if (bound.has(target)) fail(`${file}:${m.line}: second marker for ${target.id}`);
      else bound.set(target, m);
    }
  }
  return { bound, orphans };
}

function main(): void {
  const root = process.argv[2] ?? ".";
  const { gates, markers, counts } = collect(root);
  const { bound, orphans } = attach(gates, markers);
  const rows = new Map<string, string>();
  const mismatched: string[] = [];
  for (const g of gates.filter((x) => x.emit)) {
    if (rows.has(g.id)) fail(`duplicate id ${g.id} at ${g.file}:${g.line}`);
    const marker = bound.get(g);
    if (marker !== undefined && marker.patch !== g.patch) mismatched.push(`${g.file}:${g.line} ${g.id} is ${g.patch}, marker says ${marker.patch}`);
    rows.set(g.id, `${g.id}\t${g.patch}\t${marker?.commit ?? "-"}`);
  }
  if (mismatched.length > 0) fail(`marker and gate disagree:\n${mismatched.join("\n")}`);
  const lines = [...rows.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([, row]) => row);
  process.stdout.write(`${lines.join("\n")}\n`);
  process.stderr.write(`${JSON.stringify({ total: lines.length, ...counts, markers: bound.size, orphanMarkers: orphans })}\n`);
}

main();
