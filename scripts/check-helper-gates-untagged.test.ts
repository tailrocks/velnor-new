// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
"use strict";
import { afterAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { OTHER, Repo } from "./helper-gates-repo.testlib";
import type { Row } from "./helper-gates-repo.testlib";
import { accepted, disposeAll, refusedWith, say, track } from "./helper-gates-harness.testlib";

setDefaultTimeout(120_000);
afterAll(disposeAll);

const TAP = "TAP_HELPER";

function untagged(): { repo: Repo; base: string } {
  const repo = track(new Repo());
  repo.release(99, null);
  repo.release(126, null);
  repo.release(127, null);
  repo.state(127, [OTHER, [TAP, 125]]);
  const base = repo.commit("main adds the registry with TAP_HELPER at 125");
  return { repo, base };
}

function pull(manifest: number, rows: readonly Row[]): ReturnType<Repo["check"]> {
  const { repo, base } = untagged();
  repo.state(manifest, rows);
  repo.commit("pr");
  return repo.check(base);
}

describe("a registry that no release tag carries yet", () => {
  test("D1 a raise above the latest release is accepted", () => {
    const outcome = pull(127, [OTHER, [TAP, 128]]);
    accepted(outcome);
    expect(outcome.stdout).toContain("helper gates: OK");
  });

  test("D2 the fail-closed side stays closed", () => {
    refusedWith(pull(127, [OTHER, [TAP, 126]]), say.claim(TAP, 126, 127));
    refusedWith(pull(127, [OTHER, [TAP, 128, "0123456789abcdef0123456789abcdef01234567"]]), say.unreleasedVia(TAP, 128, 127));
    refusedWith(pull(128, [OTHER, [TAP, 128]]), say.claim(TAP, 128, 128));
  });
});

const LEGACY = "LEGACY_HELPER";
const TEST_ONLY = "TEST_ONLY_HELPER";

function legacyHistory(): { repo: Repo; intro: string; wrong: string; base: string } {
  const repo = track(new Repo());
  repo.release(99, null);
  repo.writeRaw("crates/velnor-gen/src/legacy.rs", `pub const ${LEGACY}: (u64, u64, u64) = (0, 1, 100);\n`);
  const intro = repo.commit("introduce the legacy production gate");
  repo.release(100, null);
  const wrong = repo.release(127, null);
  repo.state(127, [OTHER, [LEGACY, 120]]);
  const base = repo.commit("bootstrap the registry after the production gate");
  return { repo, intro, wrong, base };
}

describe("production declarations before registry bootstrap", () => {
  test("D3 release-floor and introducing-commit provenance come from historical production Rust", () => {
    const { repo, intro, base } = legacyHistory();
    repo.state(127, [OTHER, [LEGACY, 100, intro]]);
    repo.commit("lower the legacy gate to its actual introduction");
    const outcome = repo.check(base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.correction(100, 100, intro));
  });

  test("D4 a correction must cite the production-introducing commit", () => {
    const { repo, intro, wrong, base } = legacyHistory();
    repo.state(127, [OTHER, [LEGACY, 100, wrong]]);
    repo.commit("cite a different commit");
    refusedWith(repo.check(base), say.wrongVia(LEGACY, wrong, 100, intro));
  });

  test("D5 a base-only test constant establishes no provenance", () => {
    const repo = track(new Repo());
    repo.release(99, null);
    repo.release(100, null);
    repo.release(127, null);
    repo.writeRaw("crates/velnor-gen/tests/legacy.rs", `const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`);
    repo.state(127, [OTHER]);
    const base = repo.commit("add a test-only lookalike on the base");
    repo.state(127, [OTHER, [TEST_ONLY, 100]]);
    repo.commit("claim the test-only lookalike");
    refusedWith(repo.check(base), say.claim(TEST_ONLY, 100, 127));
  });

  test("D5b an inline cfg(test) module establishes no release provenance", () => {
    const repo = track(new Repo());
    repo.release(99, null);
    repo.writeRaw("crates/velnor-gen/src/legacy.rs", `#[cfg(test)]\nmod tests {\n const RAW: &str = r#"}"#;\n pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n}\n`);
    repo.release(100, null);
    repo.release(127, null);
    repo.state(127, [OTHER]);
    const base = repo.commit("add a test-only lookalike on the base");
    repo.state(127, [OTHER, [TEST_ONLY, 100]]);
    repo.commit("claim the inline test-only lookalike");
    refusedWith(repo.check(base), say.claim(TEST_ONLY, 100, 127));
  });

  const outOfLine: readonly (readonly [string, readonly (readonly [string, string])[]])[] = [
    ["a root file", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\nmod tests;\n"], ["crates/velnor-gen/src/tests.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a module file", [["crates/velnor-gen/src/legacy.rs", "#[cfg(test)]\n#[allow(dead_code)]\npub(crate) mod tests;\n"], ["crates/velnor-gen/src/legacy/tests.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a mod.rs directory", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\nmod tests;\n"], ["crates/velnor-gen/src/tests/mod.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a module the test module declares", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\nmod tests;\n"], ["crates/velnor-gen/src/tests.rs", "mod inner;\n"], ["crates/velnor-gen/src/tests/inner.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a path attribute", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\n#[path = \"fixtures/gates.rs\"]\nmod gates;\n"], ["crates/velnor-gen/src/fixtures/gates.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a path attribute on a module the test module declares", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\nmod tests;\n"], ["crates/velnor-gen/src/tests.rs", "#[path = \"../fixtures.rs\"]\nmod nested;\n"], ["crates/velnor-gen/src/fixtures.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a file module inside an inline test module", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\nmod tests {\n    mod fixture;\n}\n"], ["crates/velnor-gen/src/tests/fixture.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a file module two inline modules deep in a test module", [["crates/velnor-gen/src/legacy.rs", "#[cfg(test)]\nmod tests {\n    mod inner {\n        mod deep;\n    }\n}\n"], ["crates/velnor-gen/src/legacy/tests/inner/deep.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
    ["a path attribute inside an inline test module", [["crates/velnor-gen/src/lib.rs", "#[cfg(test)]\nmod tests {\n    #[path = \"fixtures/gates.rs\"]\n    mod gates;\n}\n"], ["crates/velnor-gen/src/tests/fixtures/gates.rs", `pub const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`]]],
  ];

  for (const [label, files] of outOfLine) {
    test(`D5b2 an out-of-line cfg(test) module in ${label} establishes no release provenance`, () => {
      const repo = track(new Repo());
      repo.release(99, null);
      for (const [path, body] of files) repo.writeRaw(path, body);
      repo.release(100, null);
      repo.release(127, null);
      repo.state(127, [OTHER]);
      const base = repo.commit("add an out-of-line test-only lookalike on the base");
      repo.state(127, [OTHER, [TEST_ONLY, 100]]);
      repo.commit("claim the out-of-line test-only lookalike");
      refusedWith(repo.check(base), say.claim(TEST_ONLY, 100, 127));
    });
  }

  test("D5b3 a module that is not cfg(test) still establishes release provenance", () => {
    const repo = track(new Repo());
    repo.release(99, null);
    repo.writeRaw("crates/velnor-gen/src/lib.rs", "mod real;\n");
    repo.writeRaw("crates/velnor-gen/src/real.rs", `pub const ${LEGACY}: (u64, u64, u64) = (0, 1, 100);\n`);
    repo.release(100, null);
    repo.release(127, null);
    repo.state(127, [OTHER]);
    const base = repo.commit("bootstrap the registry after the production gate");
    repo.state(127, [OTHER, [LEGACY, 100]]);
    repo.commit("claim the production gate at its release");
    accepted(repo.check(base));
  });

  test("D5c gate-shaped text in a string literal or a comment establishes no release provenance", () => {
    const declaration = `const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);`;
    const spellings: readonly (readonly [string, string])[] = [
      ["a raw string", `pub const EXAMPLE: &str = r#"${declaration}"#;\n`],
      ["a plain string", `pub const EXAMPLE: &str = "${declaration}";\n`],
      ["a line comment", `// ${declaration}\n`],
      ["a block comment", `/* ${declaration} */\n`],
    ];
    for (const [spelling, source] of spellings) {
      const repo = track(new Repo());
      repo.release(99, null);
      repo.writeRaw("crates/velnor-gen/src/legacy.rs", source);
      repo.release(100, null);
      repo.release(127, null);
      repo.state(127, [OTHER]);
      const base = repo.commit(`add ${spelling} that spells a gate on the base`);
      repo.state(127, [OTHER, [TEST_ONLY, 100]]);
      repo.commit(`claim the gate that only ${spelling} spells`);
      refusedWith(repo.check(base), say.claim(TEST_ONLY, 100, 127));
    }
  });

  test("D5d a real declaration after gate-shaped text in a string still counts", () => {
    const repo = track(new Repo());
    repo.release(99, null);
    repo.writeRaw("crates/velnor-gen/src/legacy.rs", `pub const EXAMPLE: &str = "gate(RustCi, \\"k\\", (0, 1, 130))";\npub const ${LEGACY}: (u64, u64, u64) = (0, 1, 100);\n`);
    const intro = repo.commit("introduce the legacy production gate beside a string that spells another");
    repo.release(100, null);
    repo.release(127, null);
    repo.state(127, [OTHER, [LEGACY, 120]]);
    const base = repo.commit("bootstrap the registry after the production gate");
    repo.state(127, [OTHER, [LEGACY, 100, intro]]);
    repo.commit("lower the legacy gate to its actual introduction");
    const outcome = repo.check(base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.correction(100, 100, intro));
  });

  test("D6 a partial release registry retains production Rust provenance", () => {
    const repo = track(new Repo());
    repo.release(99, [OTHER]);
    repo.writeRaw("crates/velnor-gen/src/legacy.rs", `pub const ${LEGACY}: (u64, u64, u64) = (0, 1, 100);\n`);
    const intro = repo.commit("introduce a production gate omitted by the registry");
    repo.release(100, [OTHER]);
    repo.release(127, [OTHER]);
    repo.state(127, [OTHER, [LEGACY, 120]]);
    const base = repo.commit("bootstrap the omitted gate at a later patch");
    repo.state(127, [OTHER, [LEGACY, 100, intro]]);
    repo.commit("correct the omitted gate from its production history");
    const outcome = repo.check(base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.correction(100, 100, intro));
  });

  test("D7 a base-only test constant establishes no provenance beside a partial release registry", () => {
    const repo = track(new Repo());
    repo.release(99, [OTHER]);
    repo.release(100, [OTHER]);
    repo.release(127, [OTHER]);
    repo.writeRaw("crates/velnor-gen/tests/legacy.rs", `const ${TEST_ONLY}: (u64, u64, u64) = (0, 1, 100);\n`);
    repo.state(127, [OTHER]);
    const base = repo.commit("add a test-only lookalike on the base");
    repo.state(127, [OTHER, [TEST_ONLY, 100]]);
    repo.commit("claim the test-only lookalike");
    refusedWith(repo.check(base), say.claim(TEST_ONLY, 100, 127));
  });

  test("D8 strict registry evidence overrides conflicting production patches at tags and commits", () => {
    const repo = track(new Repo());
    repo.release(99, [OTHER]);
    repo.writeRaw("crates/velnor-gen/src/legacy.rs", `pub const ${LEGACY}: (u64, u64, u64) = (0, 1, 100);\n`);
    repo.state(99, [OTHER, [LEGACY, 120]]);
    const intro = repo.commit("declare production at 100 and the registry at 120");
    repo.release(100, [OTHER, [LEGACY, 120]]);
    repo.release(120, [OTHER, [LEGACY, 120]]);
    const base = repo.release(127, [OTHER, [LEGACY, 120]]);
    repo.state(127, [OTHER, [LEGACY, 100, intro]]);
    repo.commit("claim the conflicting production patch");
    refusedWith(repo.check(base), say.floor(LEGACY, 100, 120));
    repo.state(127, [OTHER, [LEGACY, 120, intro]]);
    repo.commit("cite the registry introduction");
    const outcome = repo.check(base);
    accepted(outcome);
    expect(outcome.stdout).toContain(say.correction(120, 120, intro));
  });
});
