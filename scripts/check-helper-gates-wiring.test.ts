// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { accepted, disposeAll } from "./helper-gates-harness.testlib";
import { PR_ENV } from "./helper-gates-entry.testlib";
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
    fragments: ["pub mod key_gates;"],
    apply: (tree) => edit(tree.repo, LIB, (text) => text.replace("pub mod key_gates;\n", "")),
  },
  {
    name: "a gate module line twice in lib.rs",
    path: LIB,
    fragments: ["pub mod helper_gate;"],
    apply: (tree) => edit(tree.repo, LIB, (text) => text.replace("pub mod helper_gate;\n", "pub mod helper_gate;\npub mod helper_gate;\n")),
  },
  {
    name: "another lib.rs line that mentions key_gates",
    path: LIB,
    fragments: ["key_gates"],
    apply: append(LIB, "pub use key_gates::KeyGate as ShadowGate;\n"),
  },
  {
    name: "a path attribute in another crate points at a gate file",
    path: "crates/velnor-gen/src/lib.rs",
    fragments: ["path attribute"],
    apply: (tree) => tree.repo.write("crates/velnor-gen/src/lib.rs", '#[path = "../../velnor-model/src/helper_gate.rs"]\nmod gates;\n'),
  },
  {
    name: "a path attribute split over lines",
    path: "crates/velnor-gen/src/lib.rs",
    fragments: ["path attribute"],
    apply: (tree) => tree.repo.write("crates/velnor-gen/src/lib.rs", '#[\n    path = "../../velnor-model/src/helper_gate.rs"\n]\nmod gates;\n'),
  },
  {
    name: "cfg_attr in a crate source",
    path: "crates/velnor-gen/src/lib.rs",
    fragments: ["cfg_attr"],
    apply: (tree) => tree.repo.write("crates/velnor-gen/src/lib.rs", '#[cfg_attr(all(), path = "../../velnor-model/src/helper_gate.rs")]\nmod gates;\n'),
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
    name: "an include_str! of another file in a crate source",
    path: "crates/velnor-gen/src/lib.rs",
    fragments: ["include_str!"],
    apply: (tree) => tree.repo.write("crates/velnor-gen/src/lib.rs", 'pub const X: &str = include_str!("../evil.tsv");\n'),
  },
  {
    name: "a build script beside the velnor-model manifest",
    path: `${MODEL}/build.rs`,
    fragments: ["build script"],
    apply: (tree) => tree.repo.write(`${MODEL}/build.rs`, "fn main() {}\n"),
  },
];

describe("wiring: the gate sources reach the binary only through the expected paths", () => {
  test("control: the real wiring is accepted", () => {
    const tree = realTree();
    accepted(tree.repo.launch(PR_ENV));
    expect(existsSync(join(tree.repo.dir, LIB))).toBe(true);
    expect(read(tree.repo, LIB)).toContain("pub mod key_gates;");
  });

  for (const wiring of CASES) {
    test(wiring.name, () => {
      const tree = realTree();
      wiring.apply(tree);
      refusedAt(launchPr(tree, wiring.name), wiring.path, ...wiring.fragments);
    });
  }
});
