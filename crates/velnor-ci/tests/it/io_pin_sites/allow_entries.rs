// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::allow::{Entry, exact, owned, recorded};

const EVIDENCE: &str =
    "frozen run evidence quotes the pins and toolchain commands of the day it was taken";
const DOCS: &str =
    "documentation names toolchain commands and quotes the pins of the change it describes";
const SNAPSHOT: &str =
    "a snapshot copy of checked-in sources and docs that quote toolchain commands and pins";
const DATA: &str = "recorded run logs and plan fixtures replayed as parser input";
const SOURCE: &str =
    "Rust source that carries toolchain commands and pins as test input or help text";
const POLICY: &str = "the policy file names the mr-boxington key it pins";
const RLS: &str = "a tar fixture whose link target is the rustup proxy binary";
const RESOLVED: &str =
    "writes the toolchain that the script resolved from mise.toml a few lines earlier";
const KEY: &str = "names the core:rust tool key it resolves from mise.toml";
const INDIRECT: &str = "runs a toolchain named by a variable that its caller resolves from mise.toml, which this test checks";
const OWNED: &str = "the owned-tool build tuple recorded in [exemptions.owned-tool-bootstrap]";
const HOME: &str =
    "names the rustup home directory or proxy of an isolated test home, not a toolchain choice";
const FIXTURE: &str = "a fixture or test that feeds an arbitrary toolchain to the code under test";

pub(super) const ENTRIES: &[Entry] = &[
    recorded(
        "docs/implemented/evidence/",
        &[
            "1.27.0",
            "1.98.1",
            "1.99.1",
            "35a842e360814583e976785eeda0bd0655cb8e83",
            "<unclassified>",
            "ecabd13d1c56bd1345c230e542e9144811ad706f",
            "stable",
        ],
        801,
        EVIDENCE,
    ),
    recorded("docs/implemented/", &["1.98.1", "<unclassified>"], 55, DOCS),
    recorded(
        "docs/research/",
        &[
            "1",
            "1.100.0",
            "1.99.1",
            "2.0.1",
            "<unclassified>",
            "<unreadable>",
            "a188e68d0fd2bd36ad51dccb2b07ba6e75105f30",
            "stable",
        ],
        213,
        DOCS,
    ),
    recorded("docs/proposed/", &["<unclassified>"], 51, DOCS),
    recorded(
        "docs/reviews/",
        &["1.19.0", "1.21.0", "1.21.1", "1.98.1", "<unclassified>"],
        38,
        DOCS,
    ),
    recorded("docs/", &["<unclassified>"], 13, DOCS),
    recorded("generator/CONFIG.md", &["<unclassified>"], 15, DOCS),
    recorded(
        "generator/samples/velnor-new/",
        &["1.30.0", "1.99.1", "<unclassified>", "stable"],
        64,
        SNAPSHOT,
    ),
    exact(
        "generator/samples/mbx-remote-cache/expected/",
        Some("steps.mbx-pin.outputs.version"),
        &["${{ steps.mbx-pin.outputs.version }}"],
        1,
        "reads the mr-boxington release that the sample's mise.toml pins",
    ),
    recorded(
        "crates/velnor-ci/tests/it/data/",
        &["1.99.1", "<unclassified>"],
        97,
        DATA,
    ),
    exact(
        ".velnor/version-policy.toml",
        Some("mr-boxington = \""),
        &["<unclassified>"],
        1,
        POLICY,
    ),
    exact(
        "images/resource-probe/build-image.sh",
        Some("\"rust@${VELNOR_TOOL_RUST}\""),
        &["${VELNOR_TOOL_RUST}"],
        1,
        INDIRECT,
    ),
    exact(
        "images/runner/ubuntu-26.04/tar-semantics-test.sh",
        Some("rls"),
        &["<unclassified>"],
        3,
        RLS,
    ),
    exact(
        "qualification/mbx-cache-roundtrip.sh",
        Some("RUSTUP_TOOLCHAIN=%s"),
        &["<unreadable>"],
        1,
        RESOLVED,
    ),
    exact(
        "qualification/mbx-cache-roundtrip.sh",
        Some("rust@\"${VELNOR_TOOL_RUST}\""),
        &["${VELNOR_TOOL_RUST}"],
        3,
        INDIRECT,
    ),
    exact(
        "qualification/mbx-cache-roundtrip.sh",
        Some("'core:rust'"),
        &["<unclassified>"],
        1,
        KEY,
    ),
    exact(
        "qualification/stable-sources-resolve-tools.sh",
        Some("RUSTUP_TOOLCHAIN=%s"),
        &["<unreadable>"],
        1,
        RESOLVED,
    ),
    exact(
        "qualification/stable-sources-resolve-tools.sh",
        Some("'core:rust'"),
        &["<unclassified>"],
        1,
        KEY,
    ),
    exact(
        "qualification/stable-sources.sh",
        Some("'rust@'\"${VELNOR_TOOL_RUST}\""),
        &["${VELNOR_TOOL_RUST}"],
        1,
        INDIRECT,
    ),
    exact(
        "scripts/generator-release/stable-source-consumer.sh",
        Some("\"rust@$VELNOR_RUST_VERSION\""),
        &["$VELNOR_RUST_VERSION"],
        1,
        INDIRECT,
    ),
    owned(
        "scripts/owned_tool_source.py",
        "BOOTSTRAP = [\"rust@",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_tool_source.py",
        "OFFICIAL_MBX_VERSION = \"",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_tool_source.py",
        "mr-boxington/releases/download/v1.31.0/",
        3,
        OWNED,
    ),
    owned(
        "scripts/build-owned-tool.py",
        "lines.get(\"release\")",
        1,
        OWNED,
    ),
    exact(
        "scripts/build-owned-tool.py",
        Some("directory / \"rustup\""),
        &["<unclassified>"],
        1,
        HOME,
    ),
    owned(
        "scripts/owned_tool_qualification_evidence.py",
        ".get(\"release\") ==",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_mise_qualification.py",
        "printf \"rustc ",
        1,
        OWNED,
    ),
    owned("scripts/owned_mise_qualification.py", "\"rust@", 2, OWNED),
    exact(
        "scripts/owned_mise_qualification.py",
        Some("\"RUSTUP_HOME\""),
        &["<unclassified>"],
        2,
        HOME,
    ),
    exact(
        "scripts/owned_mise_qualification.py",
        Some("realbin/\"rustup\""),
        &["<unclassified>"],
        1,
        HOME,
    ),
    exact(
        "scripts/owned_tool_publication_test_fixtures.py",
        None,
        &["1.100.0"],
        1,
        FIXTURE,
    ),
    exact(
        "scripts/test_owned_tool_build.py",
        None,
        &["1.100.0", "1.21.1", "1.98.0", "1.99.0"],
        7,
        FIXTURE,
    ),
    exact(
        "scripts/test_owned_tool_qualification_evidence.py",
        None,
        &["1.100.0", "1.99.0"],
        2,
        FIXTURE,
    ),
    exact(
        "scripts/test_qualify_owned_tool.py",
        Some("rustc 1.100.0"),
        &["1.100.0"],
        2,
        FIXTURE,
    ),
    exact(
        "scripts/test_qualify_owned_tool.py",
        Some("mr-boxington@"),
        &["<unclassified>"],
        1,
        KEY,
    ),
    exact(
        "scripts/gate/main.test.ts",
        Some(r#"parseHostTriple("rustc 1.90.0\nhost: aarch64-apple-darwin\nrelease: 1.90.0\n")"#),
        &["1.90.0"],
        2,
        FIXTURE,
    ),
    exact(
        "scripts/gate/translate.test.ts",
        Some(r#"{ name: "rustup", run: "rustup component add clippy" },"#),
        &["<unclassified>"],
        1,
        FIXTURE,
    ),
    exact(
        "scripts/gate/translate.test.ts",
        Some(
            r#"{ job: "sample", step: "rustup", reason: "rustup tool installation", shell: "bash" },"#,
        ),
        &["<unclassified>"],
        2,
        FIXTURE,
    ),
    exact(
        "scripts/gate/translate.ts",
        Some(r#"reason: "rustup tool installation","#),
        &["<unclassified>"],
        1,
        "label for workflow setup omitted from local verification",
    ),
    exact(
        "scripts/gate/translate.ts",
        Some(r#"/^rustup (?:component|target) add\b/.test(step.run ?? "")"#),
        &["<unclassified>"],
        1,
        "matches installation commands already recorded in the workflow",
    ),
    exact(
        "scripts/gate/workflows.expected.json",
        Some(r#""reason": "rustup tool installation","#),
        &["<unclassified>"],
        8,
        "generated labels for workflow setup omitted from local verification",
    ),
    recorded("crates/velnor-ci/src/", &["<unclassified>"], 49, SOURCE),
    recorded(
        "crates/velnor-ci/tests/",
        &[
            "${{ matrix.rust }}",
            "9.1.1",
            "9.1.2",
            "9.1.3",
            "9.1.4",
            "9.1.5",
            "9.1.6",
            "9.1.9",
            "9.2.1",
            "9.2.2",
            "9.9.9",
            "<unclassified>",
            "<unreadable>",
            "nightly",
            "stable",
            "v9.1.1",
            "v9.1.2",
            "velnor",
        ],
        255,
        SOURCE,
    ),
    recorded("crates/velnor-gen/src/", &["<unclassified>"], 3, SOURCE),
    recorded(
        "crates/velnor-gen/tests/",
        &[
            "1.30.0",
            "1.99.1",
            "<unclassified>",
            "if",
            "run",
            "stable",
            "x",
        ],
        84,
        SOURCE,
    ),
    exact(
        "crates/velnor-gen/tests/token_shapes/steps.json",
        Some("\"VELNOR_MISE_LOCK\""),
        &["1.30.0", "1.99.1", "<unclassified>"],
        2,
        "recorded build-step environment for a synthetic lockfile",
    ),
    exact(
        "crates/velnor-gen/tests/token_shapes/steps.json",
        Some("RUSTUP_TOOLCHAIN"),
        &["1.99.1"],
        2,
        "recorded build-step environment for a synthetic toolchain",
    ),
    exact(
        "crates/velnor-gen/tests/token_shapes/steps.json",
        Some("mise --no-config"),
        &["1.30.0", "1.99.1"],
        4,
        "recorded exec commands for a synthetic toolchain",
    ),
    exact(
        "crates/velnor-gen/tests/token_shapes/accepted_at_40acb4c.json",
        Some("\"earlier rustup before the mint\""),
        &["<unclassified>"],
        1,
        "recorded probe label for a rustup step",
    ),
    recorded("crates/velnor-local/tests/", &["<unclassified>"], 3, SOURCE),
    recorded("crates/velnor-model/src/", &["<unclassified>"], 2, SOURCE),
    recorded("crates/velnor-model/tests/", &["<unclassified>"], 6, SOURCE),
    recorded("crates/velnor-release/src/", &["<unclassified>"], 4, SOURCE),
    recorded(
        "crates/velnor-release/tests/",
        &["<unclassified>"],
        2,
        SOURCE,
    ),
    recorded("crates/velnor-render/src/", &["<unclassified>"], 11, SOURCE),
    recorded(
        "crates/velnor-runner-cli/tests/",
        &["<unclassified>"],
        1,
        SOURCE,
    ),
    recorded("crates/velnor-runner/src/", &["<unclassified>"], 4, SOURCE),
    recorded(
        "crates/velnor-runner/tests/",
        &["<unclassified>"],
        35,
        SOURCE,
    ),
    recorded("crates/velnor-rust/src/", &["<unclassified>"], 7, SOURCE),
    recorded(
        "crates/velnor-test-support/src/",
        &["<unclassified>"],
        3,
        SOURCE,
    ),
    recorded(
        "crates/velnor-workflows/src/",
        &["<unclassified>"],
        1,
        SOURCE,
    ),
];
