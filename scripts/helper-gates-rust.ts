// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { REGISTRY_PATH } from "./helper-gates-rules";
import type { Gate, Registry } from "./helper-gates-rules";

export const MODEL = "crates/velnor-model";
export const GENERATED = {
  named: `${MODEL}/src/helper_gate/helper_gates.rs`,
  rustCi: `${MODEL}/src/key_gates/rust_ci.rs`,
  release: `${MODEL}/src/key_gates/release.rs`,
} as const;

export const GENERATE_COMMAND = "mise run generate-helper-gates";
export const TWO_STEPS =
  "gate files change in two steps: PR-A adds the new renderer version or pin to scripts/helper-gates-rust.ts, and after it merges PR-B changes the gate files; see the Renderer and pins section of docs/implemented/ci-maintenance/repo-verification.md";

export type Renderer = {
  readonly version: number;
  readonly render: (registry: Registry) => ReadonlyMap<string, string>;
};

export const PINS: Record<string, string[]> = {
  [`${MODEL}/Cargo.toml`]: ["8f25044711f94d1edf7a9cf8a37842019c7dc82d0f9f14f3659fb9af5fecf7a8"],
  [`${MODEL}/src/helper_gate.rs`]: ["a2c165cf80e4dcf27810aa0eac3a51f7f89c47b6bad0f08226c88da624c7bd24", "fc509c27ada37ef9f015a776fb65684fd1e29e897d79254527be30cdc72f8563"],
  [`${MODEL}/src/lib.rs`]: ["f4e9bef454bac9649e446412ecd36d2ea94c4e752f9c5c803a509e161fb284b1", "d3d0a684cfd0bd3c4ad95f6b386094dd26ab60250fc0a8b4ec67293c097ca4ca", "c8e977c12fea6cfbb89de3371a3ea116ae2682377a7c19d070972583aab7da26", "145e7d232f6874cc2282d7c25a45d3523267bb792c63f037cc3e56ef98dad77e", "826a945de06bd6325c77f094f1382180c62e23b1238fb587408b3c17266144eb", "99db69ad6e6f97903ad6b5b8ca967704fa9d9416bd311c7437289454af1f6b2e", "dc0501ee5a617ee30d0ee714c431b315af250c3665dab123073cb2f780bbb5f4", "c97a4bf226b565aff6e830eb3f1be278feebd2a6c626d9faf58efd6176fe6857"],
  [`${MODEL}/src/key_gates/mod.rs`]: ["140d0e2602711046c1ba16bd882d714cd35018c1ca82bcd347b294b00924debc", "8aef17a220caa07d9835b10299e3fa567cf35f1a804a8ada871b1bdcb43c858b"],
};

const HEADER = `// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// Generated from ${REGISTRY_PATH} by scripts/helper-gates-rust.ts. Do not edit; run: ${GENERATE_COMMAND}
`;

const CONFIG_ID = /^(rust-ci|release):([a-z0-9_.]+)(?:=([A-Za-z0-9_.-]+))?(\+filled)?(?:@([a-z0-9_-]+))?$/;
const RESERVED = new Set(["ALL", "RUST_CI", "RELEASE"]);

type ConfigRow = {
  readonly file: "RustCi" | "Release";
  readonly key: string;
  readonly value: string | null;
  readonly filled: boolean;
  readonly scope: string | null;
  readonly gate: Gate;
};

export function sha256(data: string | Uint8Array): string {
  return new Bun.CryptoHasher("sha256").update(data).digest("hex");
}

function safe(gate: Gate): number {
  if (!Number.isSafeInteger(gate.patch)) throw new Error(`${gate.id}: patch is not a safe integer`);
  return gate.patch;
}

const viaOf = (gate: Gate): string => (gate.via === null ? "" : `.via(${JSON.stringify(gate.via)})`);

function constName(row: ConfigRow): string {
  return `${row.key.replaceAll(".", "_").toUpperCase()}_${(row.scope ?? "").replaceAll("-", "_").toUpperCase()}`;
}

function constructor(row: ConfigRow): { readonly helper: string; readonly text: string } {
  const patch = safe(row.gate);
  const key = JSON.stringify(row.key);
  if (row.value === null && !row.filled) return { helper: "gate", text: `gate(${row.file}, ${key}, ${patch})` };
  if (row.value === null) return { helper: "gate_filled", text: `gate_filled(${row.file}, ${key}, ${patch})` };
  const value = JSON.stringify(row.value);
  if (!row.filled) return { helper: "gate_value", text: `gate_value(${row.file}, ${key}, ${value}, ${patch})` };
  return { helper: "row", text: `row(${row.file}, ${key}, Some(${value}), true, ${patch})` };
}

function renderNamed(names: readonly Gate[]): string {
  const lines = names.map((gate) => {
    if (RESERVED.has(gate.id)) throw new Error(`${gate.id}: the name is reserved by the generated module`);
    return `pub const ${gate.id}: HelperGate = HelperGate::named(${JSON.stringify(gate.id)}, ${safe(gate)})${viaOf(gate)};`;
  });
  const list = names.map((gate) => `    ${gate.id},\n`).join("");
  return `${HEADER}\nuse super::HelperGate;\n\n${lines.join("\n")}${lines.length === 0 ? "" : "\n"}\npub const ALL: &[HelperGate] = &[\n${list}];\n`;
}

function renderConfig(file: "RustCi" | "Release", rows: readonly ConfigRow[]): string {
  const table = file === "RustCi" ? "RUST_CI" : "RELEASE";
  if (rows.length === 0) return `${HEADER}\nuse super::KeyRow;\n\npub(super) const ${table}: &[KeyRow] = &[];\n`;
  const helpers = new Set<string>();
  const consts: string[] = [];
  const entries = rows.map((row) => {
    const built = constructor(row);
    helpers.add(built.helper);
    if (row.scope === null) return `    ${built.text}${viaOf(row.gate)},\n`;
    const name = constName(row);
    if (RESERVED.has(name)) throw new Error(`${row.gate.id}: the constant name ${name} is reserved`);
    consts.push(`pub const ${name}: KeyRow = ${built.text}${viaOf(row.gate)}.scoped(${JSON.stringify(row.scope)});\n`);
    return `    ${name},\n`;
  });
  const names = consts.map((text) => /^pub const (\w+):/.exec(text)?.[1] ?? "");
  if (new Set(names).size !== names.length) throw new Error(`${file}: two scoped rows give the same constant name`);
  const imports = [`ConfigFile::${file}`, "KeyRow", ...[...helpers].sort()].join(", ");
  const block = consts.length === 0 ? "" : `${consts.join("")}\n`;
  return `${HEADER}\nuse super::{${imports}};\n\n${block}pub(super) const ${table}: &[KeyRow] = &[\n${entries.join("")}];\n`;
}

function renderV1(registry: Registry): ReadonlyMap<string, string> {
  const named: Gate[] = [];
  const rustCi: ConfigRow[] = [];
  const release: ConfigRow[] = [];
  for (const gate of registry.values()) {
    const match = CONFIG_ID.exec(gate.id);
    if (match === null) {
      named.push(gate);
      continue;
    }
    const row: ConfigRow = {
      file: match[1] === "rust-ci" ? "RustCi" : "Release",
      key: match[2] ?? "",
      value: match[3] ?? null,
      filled: match[4] !== undefined,
      scope: match[5] ?? null,
      gate,
    };
    (row.file === "RustCi" ? rustCi : release).push(row);
  }
  return new Map([
    [GENERATED.named, renderNamed(named)],
    [GENERATED.rustCi, renderConfig("RustCi", rustCi)],
    [GENERATED.release, renderConfig("Release", release)],
  ]);
}

export const RENDERERS: Renderer[] = [{ version: 1, render: renderV1 }];

export function newestRenderer(): Renderer {
  const latest = RENDERERS[RENDERERS.length - 1];
  if (latest === undefined) throw new Error("the checker has no renderer");
  return latest;
}

export function firstDifference(want: string, have: string): number {
  const wanted = want.split("\n");
  const found = have.split("\n");
  for (let index = 0; index < Math.max(wanted.length, found.length); index += 1) {
    if (wanted[index] !== found[index]) return index + 1;
  }
  return 0;
}

export type FileAt = (path: string) => Uint8Array | null;

export function gateFileErrors(registry: Registry, read: FileAt): string[] {
  const errors: string[] = [];
  const decoder = new TextDecoder("utf-8", { fatal: false });
  for (const [path, hashes] of Object.entries(PINS)) {
    const bytes = read(path);
    if (bytes === null) errors.push(`${path}: missing`);
    else if (!hashes.includes(sha256(bytes))) errors.push(`${path}: sha256 ${sha256(bytes)} is not a pinned value`);
  }
  let best: { readonly render: ReadonlyMap<string, string>; readonly bad: string[] } | null = null;
  for (const renderer of RENDERERS) {
    const render = renderer.render(registry);
    const bad = [...render].filter(([path, text]) => {
      const bytes = read(path);
      return bytes === null || sha256(bytes) !== sha256(text);
    });
    if (best === null || bad.length <= best.bad.length) best = { render, bad: bad.map(([path]) => path) };
  }
  for (const path of best?.bad ?? []) {
    const bytes = read(path);
    const want = best?.render.get(path) ?? "";
    errors.push(bytes === null ? `${path}: missing; run: ${GENERATE_COMMAND}` : `${path}: differs at line ${firstDifference(want, decoder.decode(bytes))} from the file rendered from ${REGISTRY_PATH}; run: ${GENERATE_COMMAND}`);
  }
  if (errors.length > 0) errors.push(TWO_STEPS);
  return errors;
}
