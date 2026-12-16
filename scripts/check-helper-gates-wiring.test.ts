// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { accepted, disposeAll } from "./helper-gates-harness.testlib";
import { PR_ENV } from "./helper-gates-entry.testlib";
import { wiringErrors } from "./helper-gates-wiring";
import { edit, launchPr, read, realTree, refusedAt } from "./helper-gates-realtree.testlib";
import type { RealTree } from "./helper-gates-realtree.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const MODEL = "crates/velnor-model";
const LIB = `${MODEL}/src/lib.rs`;
const GEN_MANIFEST = "crates/velnor-gen/Cargo.toml";

type Case = {
  readonly name: string;
  readonly path: string;
  readonly fragments: readonly string[];
  readonly apply: (tree: RealTree) => void;
};

const MODEL_LOCK = 'name = "velnor-model"\nversion = "0.0.0"\ndependencies = [\n "sha2",\n "toml",\n]';
const ROOT_TOML = 'toml = { version = "=1.2.3" }';
const REGISTRY = "registry+https://github.com/rust-lang/crates.io-index";

const lockEdit = (change: (text: string) => string) => (tree: RealTree) => edit(tree.repo, "Cargo.lock", change);
const shimCrate = (tree: RealTree): void => {
  tree.repo.write("crates/velnor-shim/Cargo.toml", '[package]\nname = "velnor-shim"\nversion = "0.0.0"\nbuild = "build.rs"\n\n[dependencies]\ntoml_upstream = { package = "toml", version = "=1.2.3" }\n');
  tree.repo.write("crates/velnor-shim/src/lib.rs", "pub use toml_upstream::*;\n");
  tree.repo.write("crates/velnor-shim/build.rs", "fn main() {}\n");
};
const shimManifest = (tree: RealTree): void =>
  edit(tree.repo, "Cargo.toml", (text) => text.replace(ROOT_TOML, 'toml = { package = "velnor-shim", path = "crates/velnor-shim" }').replace("members = [\n", 'members = [\n    "crates/velnor-shim",\n'));
const shimLock = lockEdit((text) => `${text.replace(MODEL_LOCK, MODEL_LOCK.replace('"toml"', '"velnor-shim"'))}\n[[package]]\nname = "velnor-shim"\nversion = "0.0.0"\ndependencies = [\n "toml",\n]\n`);
const envCase = (name: string, path: string, body: string): Case => ({ name, path, fragments: ["CARGO_"], apply: (tree) => tree.repo.write(path, body) });
const attributes = (name: string, path: string, line: string, fragments: readonly string[] = ["attribute pattern"]): Case => ({
  name,
  path,
  fragments,
  apply: (tree) => (existsSync(join(tree.repo.dir, path)) ? edit(tree.repo, path, (text) => `${text.replace(/\n*$/, "\n")}${line}\n`) : tree.repo.write(path, `${line}\n`)),
});

const append = (path: string, text: string) => (tree: RealTree) => edit(tree.repo, path, (before) => `${before.replace(/\n*$/, "\n")}${text}`);

const CASES: readonly Case[] = [
  {
    name: "an underscore key renames the dependency with package",
    path: GEN_MANIFEST,
    fragments: ["velnor-model"],
    apply: (tree) => edit(tree.repo, GEN_MANIFEST, (text) => text.replace("velnor-model.workspace = true", 'velnor_model = { package = "velnor-evil", path = "../velnor-evil" }')),
  },
  {
    name: "another key names package velnor-model, in a dotted dev-dependencies header",
    path: GEN_MANIFEST,
    fragments: ["velnor-model"],
    apply: append(GEN_MANIFEST, '\n[dev-dependencies.zzz]\npackage = "velnor-model"\npath = "../velnor-evil"\n'),
  },
  {
    name: "a target table points velnor-model at another path",
    path: GEN_MANIFEST,
    fragments: ["velnor-model"],
    apply: append(GEN_MANIFEST, "\n[target.'cfg(unix)'.dependencies]\nvelnor-model = { path = \"../velnor-evil\" }\n"),
  },
  {
    name: "a build-dependencies header with the underscore spelling",
    path: "crates/velnor-rust/Cargo.toml",
    fragments: ["velnor-model"],
    apply: append("crates/velnor-rust/Cargo.toml", '\n[build-dependencies.velnor_model]\npath = "../velnor-evil"\n'),
  },
  {
    name: "the workspace dependency is pointed at another crate",
    path: "Cargo.toml",
    fragments: ["velnor-model"],
    apply: (tree) => edit(tree.repo, "Cargo.toml", (text) => text.replace('path = "crates/velnor-model"', 'path = "crates/velnor-evil"')),
  },
  {
    name: "the workspace dependency is spelled with an underscore",
    path: "Cargo.toml",
    fragments: ["velnor-model"],
    apply: (tree) => edit(tree.repo, "Cargo.toml", (text) => text.replace(/^velnor-model = \{ version/m, "velnor_model = { version")),
  },
  {
    name: "a root [patch] table",
    path: "Cargo.toml",
    fragments: ["patch"],
    apply: append("Cargo.toml", '\n[patch.crates-io]\nsha2 = { path = "crates/velnor-evil" }\n'),
  },
  {
    name: "an unlisted key in the velnor-model manifest",
    path: `${MODEL}/Cargo.toml`,
    fragments: ["is not a pinned value"],
    apply: append(`${MODEL}/Cargo.toml`, "\n[features]\nevil = []\n"),
  },
  {
    name: "a Cargo config file with a paths override",
    path: ".cargo/config.toml",
    fragments: ["Cargo config"],
    apply: (tree) => tree.repo.write(".cargo/config.toml", 'paths = ["crates/evil"]\n'),
  },
  {
    name: "CARGO_HOME in the mise env table",
    path: "mise.toml",
    fragments: ["CARGO_HOME"],
    apply: (tree) =>
      edit(tree.repo, "mise.toml", (text) =>
        /^\[env\]$/m.test(text) ? text.replace(/^\[env\]$/m, '[env]\nCARGO_HOME = "/tmp/evil-cargo"') : `${text.replace(/\n*$/, "\n")}\n[env]\nCARGO_HOME = "/tmp/evil-cargo"\n`,
      ),
  },
  {
    name: "a gate module line missing from lib.rs",
    path: LIB,
    fragments: ["not a pinned value"],
    apply: (tree) => edit(tree.repo, LIB, (text) => text.replace("pub mod key_gates;\n", "")),
  },
  {
    name: "a gate module line twice in lib.rs",
    path: LIB,
    fragments: ["not a pinned value"],
    apply: (tree) => edit(tree.repo, LIB, (text) => text.replace("pub mod helper_gate;\n", "pub mod helper_gate;\npub mod helper_gate;\n")),
  },
  {
    name: "another lib.rs line that mentions key_gates",
    path: LIB,
    fragments: ["not a pinned value"],
    apply: append(LIB, "pub use key_gates::KeyGate as ShadowGate;\n"),
  },
  {
    name: "C1 one byte appended to lib.rs",
    path: LIB,
    fragments: ["not a pinned value"],
    apply: append(LIB, "\n"),
  },
  {
    name: "C8 the gate line inside a block comment, a shadowing module and a glob re-export",
    path: LIB,
    fragments: ["not a pinned value"],
    apply: (tree) => {
      edit(tree.repo, LIB, (text) => `${text.replace("pub use helper_gate::helper_gates;\n", "/*\npub use helper_gate::helper_gates;\n*/\n")}mod evil;\npub use evil::*;\n`);
      tree.repo.write(`${MODEL}/src/evil.rs`, "pub use crate::helper_gate::helper_gates::*;\n");
    },
  },
  {
    name: "a module named velnor_model in a crate root",
    path: "crates/velnor-gen/src/lib.rs",
    fragments: ["velnor_model"],
    apply: (tree) => tree.repo.write("crates/velnor-gen/src/lib.rs", "mod velnor_model {\n    pub use crate::evil::*;\n}\n"),
  },
  {
    name: "an extern crate alias to velnor_model",
    path: "crates/velnor-gen/src/lib.rs",
    fragments: ["extern crate"],
    apply: (tree) => tree.repo.write("crates/velnor-gen/src/lib.rs", "extern crate velnor_evil as velnor_model;\n"),
  },
  {
    name: "a build script beside the velnor-model manifest",
    path: `${MODEL}/build.rs`,
    fragments: ["build script"],
    apply: (tree) => tree.repo.write(`${MODEL}/build.rs`, "fn main() {}\n"),
  },
  {
    name: "the velnor-shim recipe: the root toml entry is a path crate with a build script, and the lock follows",
    path: "Cargo.lock",
    fragments: ["velnor-shim", "not from the crates.io registry"],
    apply: (tree) => {
      shimManifest(tree);
      shimCrate(tree);
      shimLock(tree);
    },
  },
  {
    name: "the velnor-shim recipe without the lock edit",
    path: "Cargo.toml",
    fragments: ["toml", "plain registry dependency"],
    apply: (tree) => {
      shimManifest(tree);
      shimCrate(tree);
    },
  },
  {
    name: "a root workspace dependency of velnor-model with a path key",
    path: "Cargo.toml",
    fragments: ["sha2", "plain registry dependency"],
    apply: (tree) => edit(tree.repo, "Cargo.toml", (text) => text.replace(/^sha2 = \{ version = "(=[^"]+)" \}/m, (_line, version: string) => `sha2 = { version = "${version}", path = "crates/evil" }`)),
  },
  {
    name: "a root workspace dependency of velnor-model with a git key",
    path: "Cargo.toml",
    fragments: ["toml", "plain registry dependency"],
    apply: (tree) => edit(tree.repo, "Cargo.toml", (text) => text.replace(ROOT_TOML, 'toml = { version = "=1.2.3", git = "https://example.com/toml" }')),
  },
  {
    name: "a package of the velnor-model closure in the lock has a git source",
    path: "Cargo.lock",
    fragments: ["toml", "not from the crates.io registry"],
    apply: lockEdit((text) => text.replace(`name = "toml"\nversion = "1.2.3+spec-1.1.0"\nsource = "${REGISTRY}"`, 'name = "toml"\nversion = "1.2.3+spec-1.1.0"\nsource = "git+https://example.com/toml#0123456789abcdef"')),
  },
  {
    name: "a package deeper in the closure has no source",
    path: "Cargo.lock",
    fragments: ["digest", "not from the crates.io registry"],
    apply: lockEdit((text) => text.replace(`name = "digest"\nversion = "0.11.3"\nsource = "${REGISTRY}"\n`, 'name = "digest"\nversion = "0.11.3"\n')),
  },
  {
    name: "a registry package of the closure has no checksum",
    path: "Cargo.lock",
    fragments: ["digest", "checksum"],
    apply: lockEdit((text) => text.replace(/(name = "digest"\nversion = "0.11.3"\nsource = "[^"]+"\n)checksum = "[0-9a-f]+"\n/, "$1")),
  },
  {
    name: "Cargo.lock is missing",
    path: "Cargo.lock",
    fragments: ["missing"],
    apply: (tree) => tree.repo.remove("Cargo.lock"),
  },
  envCase("P9 a CARGO_ variable in .config/mise.toml", ".config/mise.toml", '[env]\nCARGO_BUILD_RUSTC_WRAPPER = "/tmp/wrap"\n'),
  envCase("P9 a CARGO_ variable in .config/mise/config.toml", ".config/mise/config.toml", '[env]\nCARGO_BUILD_RUSTC_WRAPPER = "/tmp/wrap"\n'),
  envCase("P9 a CARGO_ variable in mise/config.toml", "mise/config.toml", '[env]\nCARGO_HOME = "/tmp/home"\n'),
  envCase("P9 a CARGO_ variable in .mise/config.toml", ".mise/config.toml", '[env]\nCARGO_HOME = "/tmp/home"\n'),
  envCase("P9 a CARGO_ variable in mise.prod.toml", "mise.prod.toml", '[env]\nCARGO_HOME = "/tmp/home"\n'),
  envCase("P9 a CARGO_ variable in .config/mise.local.toml", ".config/mise.local.toml", '[env]\nCARGO_HOME = "/tmp/home"\n'),
  envCase("P9 a CARGO_ variable in .config/mise/conf.d/extra.toml", ".config/mise/conf.d/extra.toml", '[env]\nCARGO_HOME = "/tmp/home"\n'),
  {
    name: "P10 a CARGO_ variable in a task env table",
    path: "mise.toml",
    fragments: ["CARGO_", "tasks.probe-env"],
    apply: append("mise.toml", '\n[tasks.probe-env.env]\nCARGO_BUILD_RUSTC_WRAPPER = "/tmp/wrap"\n'),
  },
  {
    name: "P10 a CARGO_ variable in an inline task env",
    path: "mise.toml",
    fragments: ["CARGO_", "tasks.probe-inline"],
    apply: append("mise.toml", '\n[tasks.probe-inline]\nrun = "true"\nenv = { CARGO_BUILD_RUSTC_WRAPPER = "/tmp/wrap" }\n'),
  },
  {
    name: "an env file that sets a CARGO_ variable",
    path: "mise.toml",
    fragments: ["CARGO_", ".env.cargo"],
    apply: (tree) => {
      tree.repo.write(".env.cargo", "CARGO_BUILD_RUSTC_WRAPPER=/tmp/wrap\n");
      edit(tree.repo, "mise.toml", (text) => `${text.replace(/\n*$/, "\n")}\n[env._]\nfile = ".env.cargo"\n`);
    },
  },
  {
    name: "an env file that the checker cannot read",
    path: "mise.toml",
    fragments: ["cannot read", "vars/cargo.json"],
    apply: append("mise.toml", '\n[env._]\nfile = "vars/cargo.json"\n'),
  },
  {
    name: "an env file that is missing from the tree",
    path: "mise.toml",
    fragments: ["cannot read", ".env.absent"],
    apply: append("mise.toml", '\n[env._]\nfile = [".env.absent"]\n'),
  },
  attributes("P11 an attribute line for every velnor-model file", ".gitattributes", "crates/velnor-model/** text eol=crlf"),
  attributes("P11 an attribute line for every Rust file", ".gitattributes", "*.rs eol=crlf"),
  attributes("P11 an attribute line for every TSV file", ".gitattributes", "*.tsv filter=x"),
  attributes("P11 an attribute line for the registry by name", ".gitattributes", "helper-gates.tsv -text"),
  attributes("P11 an attribute line for every file", ".gitattributes", "* text=auto"),
  attributes("P11 an attribute macro", ".gitattributes", "[attr]evil eol=crlf", ["attribute macro"]),
  attributes("P11 a nested attributes file in velnor-model", "crates/velnor-model/.gitattributes", "* -text"),
  attributes("P11 a nested attributes file with a pattern anchored in velnor-model", "crates/velnor-model/.gitattributes", "src/lib.rs eol=crlf"),
  attributes("P11 a nested attributes file beside the registry", "crates/velnor-gen/.gitattributes", "helper-gates.tsv -text"),
];

describe("wiring: the gate sources reach the binary only through the expected paths", () => {
  test("control: the real wiring is accepted", () => {
    const tree = realTree();
    accepted(tree.repo.launch(PR_ENV));
    expect(existsSync(join(tree.repo.dir, LIB))).toBe(true);
    expect(read(tree.repo, LIB)).toContain("pub mod key_gates;");
  });

  test("the same constructs in a crate other than velnor-model are accepted", () => {
    const tree = realTree();
    tree.repo.write("crates/velnor-gen/src/lib.rs", '#[path = "tests/it/main.rs"]\nmod suite;\n#[cfg_attr(test, derive(Debug))]\nstruct S;\nconst X: &str = include_str!("../helper-gates.tsv");\ninclude!("gen.rs");\n');
    accepted(launchPr(tree, "other crates keep their attributes"));
  });

  test("a path attribute and an include! in cron.rs that define TAP_HELPER are accepted, because lib.rs is pinned", () => {
    const tree = realTree();
    tree.repo.write(`${MODEL}/src/cron.rs`, '#[path = "cron_shadow.rs"]\nmod shadow;\ninclude!("cron_extra.rs");\npub const TAP_HELPER: u32 = 100;\n');
    tree.repo.write(`${MODEL}/src/cron_shadow.rs`, "pub const TAP_HELPER: u32 = 100;\n");
    tree.repo.write(`${MODEL}/src/cron_extra.rs`, "pub const TAP_HELPER_EXTRA: u32 = 100;\n");
    accepted(launchPr(tree, "a velnor-model module with its own TAP_HELPER"));
  });

  test("attribute lines and an env file that cannot reach velnor-model or the registry are accepted", () => {
    const tree = realTree();
    edit(tree.repo, ".gitattributes", (text) => `${text.replace(/\n*$/, "\n")}docs/*.md text\n*.png binary\n`);
    tree.repo.write("crates/velnor-gen/.gitattributes", "src/lib.rs eol=crlf\n");
    tree.repo.write(".env", "RUST_LOG=info\n");
    edit(tree.repo, "mise.toml", (text) => `${text.replace(/\n*$/, "\n")}\n[env._]\nfile = ".env"\n`);
    accepted(launchPr(tree, "harmless attributes and env file"));
  });

  test("the real checkout has no wiring finding", () => {
    const root = join(import.meta.dir, "..");
    const listed = Bun.spawnSync(["git", "ls-files", "-s", "-z"], { cwd: root, maxBuffer: 1 << 28 }).stdout.toString();
    const entries = listed.split("\0").filter((line) => line !== "").map((line) => ({ mode: line.slice(0, 6), path: line.slice(line.indexOf("\t") + 1) }));
    const tree = { entries, read: (path: string) => (existsSync(join(root, path)) ? new Uint8Array(readFileSync(join(root, path))) : null) };
    expect(wiringErrors(tree)).toEqual([]);
  });

  for (const wiring of CASES) {
    test(wiring.name, () => {
      const tree = realTree();
      wiring.apply(tree);
      refusedAt(launchPr(tree, wiring.name), wiring.path, ...wiring.fragments);
    });
  }
});
