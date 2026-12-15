// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Every key `.velnor/rust-ci.toml` accepts, with the first `velnor-ci` that parses it.

use super::{ConfigFile::RustCi, KeyGate, gate, gate_untagged, gate_value};
use crate::{CLEANUP_RUNNER_HELPER, GATE_RUNNER_HELPER, HELPER_MINIMUM};

// helper-gate: first in tools-v0.1.116 via 1adc10de34
const IMAGE_HELPER: (u64, u64, u64) = (0, 1, 116);

// helper-gate: first in tools-v0.1.129 via 66313bed69
const SECRET_PATTERNS_HELPER: (u64, u64, u64) = (0, 1, 129);

pub(super) const RUST_CI: &[KeyGate] = &[
    // helper-gate: first in tools-v0.1.92 via 1605e9c34d
    gate(RustCi, "budget", (0, 1, 92)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.affected", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.affected.main_wall_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.affected.pr_wall_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.affected.runner_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.affected.setup_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.full", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.full.main_wall_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.full.pr_wall_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.full.runner_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.full.setup_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.92 via 1605e9c34d
    gate(RustCi, "budget.main_wall_seconds", (0, 1, 92)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.none", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.none.main_wall_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.none.pr_wall_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.none.runner_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.104 via 1a20fc47fe
    gate(RustCi, "budget.none.setup_seconds", (0, 1, 104)),
    // helper-gate: first in tools-v0.1.92 via 1605e9c34d
    gate(RustCi, "budget.pr_wall_seconds", (0, 1, 92)),
    // helper-gate: first in tools-v0.1.92 via 1605e9c34d
    gate(RustCi, "budget.runner_seconds", (0, 1, 92)),
    // helper-gate: first in tools-v0.1.92 via 1605e9c34d
    gate(RustCi, "budget.setup_seconds", (0, 1, 92)),
    // helper-gate: first in tools-v0.1.88 via 08d1b3495d
    gate(RustCi, "cache", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.109 via a755b81e3a
    gate(RustCi, "cache.mbx", (0, 1, 109)),
    // helper-gate: first in tools-v0.1.88 via 08d1b3495d
    gate(RustCi, "cache.mbx_remote", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.129 via cf8f1827f83
    gate_value(RustCi, "cache.mbx_remote", "cluster", (0, 1, 129)),
    // helper-gate: first in rust-ci-v0.1.82 via c0d0b51181
    gate(RustCi, "cache_budget_bytes", (0, 1, 82)),
    gate(RustCi, "cache_check_blocks", HELPER_MINIMUM),
    // helper-gate: first in rust-ci-v0.1.82 via bfc3528bd7
    gate(RustCi, "cache_debug", (0, 1, 82)),
    // helper-gate: first in tools-v0.1.91 via 240848918a
    gate(RustCi, "check_alone", (0, 1, 91)),
    // helper-gate: first in tools-v0.1.110 via 097ba810d5
    gate(RustCi, "check_configurations", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.110 via 097ba810d5
    gate(RustCi, "check_configurations.configurations", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.110 via 097ba810d5
    gate(RustCi, "check_configurations.root", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.88 via 5e731ce593
    gate(RustCi, "ci", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.130 via 59e173879a
    gate_untagged(RustCi, "ci.cancel_superseded_push", (0, 1, 130)),
    // helper-gate: first in tools-v0.1.133 via c807b22259
    gate_untagged(RustCi, "ci.reuse_pr_verdict", (0, 1, 133)),
    // helper-gate: first in tools-v0.1.125 via 6a8b0be5f8
    gate_untagged(RustCi, "ci.route_by_job_authority", (0, 1, 125)),
    // helper-gate: first in tools-v0.1.88 via 5e731ce593
    gate(RustCi, "ci.skip_push_after_merge_group", (0, 1, 88)),
    gate(RustCi, "ci_debuginfo", HELPER_MINIMUM),
    gate(RustCi, "cleanup_runner", CLEANUP_RUNNER_HELPER),
    // helper-gate: first in tools-v0.1.130 via 17be80420c
    gate(RustCi, "gate_runner", GATE_RUNNER_HELPER),
    // helper-gate: first in tools-v0.1.93 via 3147d5485a
    gate(RustCi, "crates_mirror", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.93 via 3147d5485a
    gate(RustCi, "crates_mirror.cainfo", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.93 via 3147d5485a
    gate(RustCi, "crates_mirror.registry", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.93 via 3147d5485a
    gate(RustCi, "crates_mirror.runner", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.110 via 7f7d94a6a4
    gate(RustCi, "crates_mirror.trusted_runner", (0, 1, 110)),
    gate(RustCi, "default_branch", HELPER_MINIMUM),
    gate(RustCi, "default_ignores", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.88 via 76a0485485
    gate(RustCi, "docs", (0, 1, 88)),
    gate(RustCi, "exclude", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.109 via 579150def8
    gate(RustCi, "external_workflows", (0, 1, 109)),
    // helper-gate: first in rust-ci-v0.1.82 via b2413d7709
    gate(RustCi, "fork_runner", (0, 1, 82)),
    gate(RustCi, "full_run", HELPER_MINIMUM),
    gate(RustCi, "helper", HELPER_MINIMUM),
    gate(RustCi, "helper.path", HELPER_MINIMUM),
    gate_untagged(RustCi, "image", IMAGE_HELPER),
    gate_untagged(RustCi, "image.attestations", IMAGE_HELPER),
    gate_untagged(RustCi, "image.bins", IMAGE_HELPER),
    gate_untagged(RustCi, "image.context", IMAGE_HELPER),
    gate_untagged(RustCi, "image.control_runner", IMAGE_HELPER),
    gate_untagged(RustCi, "image.default_features", IMAGE_HELPER),
    gate_untagged(RustCi, "image.dockerfile", IMAGE_HELPER),
    gate_untagged(RustCi, "image.features", IMAGE_HELPER),
    gate_untagged(RustCi, "image.glibc", IMAGE_HELPER),
    gate_untagged(RustCi, "image.inputs", IMAGE_HELPER),
    gate_untagged(RustCi, "image.name", IMAGE_HELPER),
    gate_untagged(RustCi, "image.openssl", IMAGE_HELPER),
    gate_untagged(RustCi, "image.package", IMAGE_HELPER),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.artifact_id", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.artifact_sha256", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.binary_sha256", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.checkout_sha", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.ci_run", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.image_run", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.pull_request", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.source_sha", (0, 1, 121)),
    // helper-gate: first in tools-v0.1.121 via 7bbf53ec55
    gate_untagged(RustCi, "image.pinned.tree_sha", (0, 1, 121)),
    gate_untagged(RustCi, "image.pr_build", IMAGE_HELPER),
    gate_untagged(RustCi, "image.pr_only_checks", IMAGE_HELPER),
    gate_untagged(RustCi, "image.profile", IMAGE_HELPER),
    gate_untagged(RustCi, "image.publish_runner", IMAGE_HELPER),
    gate_untagged(RustCi, "image.registry", IMAGE_HELPER),
    gate_untagged(RustCi, "image.registry.host", IMAGE_HELPER),
    gate_untagged(RustCi, "image.registry.repository", IMAGE_HELPER),
    gate_untagged(RustCi, "image.registry.token", IMAGE_HELPER),
    gate_untagged(RustCi, "image.registry.username", IMAGE_HELPER),
    gate_untagged(RustCi, "image.registry.visibility", IMAGE_HELPER),
    gate_untagged(RustCi, "image.release_actors", IMAGE_HELPER),
    gate_untagged(RustCi, "image.root", IMAGE_HELPER),
    gate_untagged(RustCi, "image.stage", IMAGE_HELPER),
    gate_untagged(RustCi, "image.timeout_minutes", IMAGE_HELPER),
    // helper-gate: first in tools-v0.1.99 via 0b991d8ce7
    gate(RustCi, "hosted", (0, 1, 99)),
    gate(RustCi, "inputs", HELPER_MINIMUM),
    gate(RustCi, "inputs.glob", HELPER_MINIMUM),
    gate(RustCi, "inputs.packages", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint", (0, 1, 89)),
    gate(RustCi, "lint.allow", SECRET_PATTERNS_HELPER),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.config", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.112 via 3b6bcec329
    gate(RustCi, "lint.from_source", (0, 1, 112)),
    // helper-gate: first in tools-v0.1.113 via 10c0a52766
    gate(RustCi, "lint.gate_on_plan", (0, 1, 113)),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.id", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.111 via 78cb5295bf
    gate(RustCi, "lint.inputs", (0, 1, 111)),
    // helper-gate: first in tools-v0.1.130 via 48a2b21a35
    gate(RustCi, "lint.job", (0, 1, 130)),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.kind", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.110 via ef61950555
    gate_value(RustCi, "lint.kind", "generated-check", (0, 1, 110)),
    gate_value(
        RustCi,
        "lint.kind",
        "secret-patterns",
        SECRET_PATTERNS_HELPER,
    ),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.name", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.probe", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.task", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.89 via 330573ef6d
    gate(RustCi, "lint.timeout_minutes", (0, 1, 89)),
    gate(RustCi, "lint.tools", (0, 1, 89)),
    // helper-gate: first in tools-v0.1.126 via f45d50ee6c
    gate(RustCi, "lint.tools", (0, 1, 126)),
    // helper-gate: first in tools-v0.1.85 via e79060d249
    gate(RustCi, "mbx_shared_store", (0, 1, 85)),
    gate(RustCi, "nextest_harnesses", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.132 via 5a90ea031810d9b51109a3efded1d87d8cecbe7d
    gate(RustCi, "nested_target_dirs", (0, 1, 132)),
    gate(RustCi, "non_inputs", HELPER_MINIMUM),
    gate(RustCi, "on_main", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.126 via bd85b6e7e1
    gate(RustCi, "os", (0, 1, 126)),
    // helper-gate: first in tools-v0.1.111 via 050fcb6e15
    gate(RustCi, "policy", (0, 1, 111)),
    // helper-gate: first in tools-v0.1.111 via 050fcb6e15
    gate(RustCi, "policy.deny", (0, 1, 111)),
    // helper-gate: first in tools-v0.1.111 via 050fcb6e15
    gate(RustCi, "policy.deny_checks", (0, 1, 111)),
    // helper-gate: first in tools-v0.1.112 via 7ee5c51932
    gate(RustCi, "policy.gate_on_plan", (0, 1, 112)),
    // helper-gate: first in tools-v0.1.88 via e061b56eac
    gate(RustCi, "pr_ci", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.88 via eb3f4deda4
    gate(RustCi, "private_sources", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.129 via fb8e883fb6
    gate(RustCi, "self_hosted_only", (0, 1, 129)),
    // helper-gate: first in tools-v0.1.129 via fb8e883fb6
    gate(RustCi, "credential_runner", (0, 1, 129)),
    // helper-gate: first in tools-v0.1.111 via d4ec926378
    gate(RustCi, "public_sources", (0, 1, 111)),
    // helper-gate: first in tools-v0.1.111 via d4ec926378
    gate(RustCi, "public_sources.git", (0, 1, 111)),
    // helper-gate: first in tools-v0.1.88 via eb3f4deda4
    gate(RustCi, "private_sources.app_id", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.125 via 4d1c3aee51
    gate(RustCi, "private_sources.environment", (0, 1, 125)),
    // helper-gate: first in tools-v0.1.88 via eb3f4deda4
    gate(RustCi, "private_sources.private_key", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.88 via eb3f4deda4
    gate(RustCi, "private_sources.repositories", (0, 1, 88)),
    // helper-gate: first in tools-v0.1.129 via fb8e883fb6
    gate(RustCi, "private_sources.runner", (0, 1, 129)),
    // helper-gate: first in tools-v0.1.125 via 4d1c3aee51
    gate(RustCi, "private_sources.signing_public_key", (0, 1, 125)),
    // helper-gate: first in tools-v0.1.109 via 202c8c0ed6
    gate(RustCi, "release_assets", (0, 1, 109)),
    // helper-gate: first in tools-v0.1.109 via 202c8c0ed6
    gate(RustCi, "release_assets.asset", (0, 1, 109)),
    // helper-gate: first in tools-v0.1.109 via 202c8c0ed6
    gate(RustCi, "release_assets.dest", (0, 1, 109)),
    // helper-gate: first in tools-v0.1.109 via 202c8c0ed6
    gate(RustCi, "release_assets.repo", (0, 1, 109)),
    // helper-gate: first in tools-v0.1.109 via 202c8c0ed6
    gate(RustCi, "release_assets.sha256", (0, 1, 109)),
    // helper-gate: first in tools-v0.1.109 via 202c8c0ed6
    gate(RustCi, "release_assets.tag", (0, 1, 109)),
    gate(RustCi, "required_check", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.109 via 7f64ddb2c4
    gate(RustCi, "root_timeouts", (0, 1, 109)),
    gate(RustCi, "runner", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.134 via 023985073d
    gate(RustCi, "runner_cost", (0, 1, 134)),
    // helper-gate: first in tools-v0.1.134 via 023985073d
    gate(RustCi, "runner_cost.second_job_seconds", (0, 1, 134)),
    // helper-gate: first in tools-v0.1.110 via 7f7d94a6a4
    gate(RustCi, "trusted_runner", (0, 1, 110)),
    gate(RustCi, "shape", HELPER_MINIMUM),
    gate(RustCi, "skip_draft_pull_requests", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.92 via b3dda9d553
    gate(RustCi, "sparse_checkout", (0, 1, 92)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.110 via aa57f4a0fd
    gate(RustCi, "test_groups.artifacts", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.110 via aa57f4a0fd
    gate(RustCi, "test_groups.artifacts.name", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.110 via aa57f4a0fd
    gate(RustCi, "test_groups.artifacts.paths", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.110 via aa57f4a0fd
    gate(RustCi, "test_groups.artifacts.retention_days", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.110 via aa57f4a0fd
    gate(RustCi, "test_groups.artifacts.when", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.events", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.filter", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.99 via 0b991d8ce7
    gate(RustCi, "test_groups.hosted", (0, 1, 99)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.name", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.needs", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.107 via fde99af9d9
    gate(RustCi, "test_groups.no_tests", (0, 1, 107)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.paths", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.110 via aa57f4a0fd
    gate(RustCi, "test_groups.partitions", (0, 1, 110)),
    // helper-gate: first in tools-v0.1.107 via ffac3edc63
    gate(RustCi, "test_groups.restore_cache", (0, 1, 107)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.root", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.runner", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.test_threads", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.90 via 85f4392434
    gate(RustCi, "test_groups.timeout_minutes", (0, 1, 90)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.107 via ecf0352364
    gate(RustCi, "test_lane.all_features", (0, 1, 107)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane.doc", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.119 via b22e3fa09b
    gate(RustCi, "test_lane.exclusive", (0, 1, 119)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane.features", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane.filter", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.119 via b22e3fa09b
    gate(RustCi, "test_lane.hosted", (0, 1, 119)),
    // helper-gate: first in tools-v0.1.107 via 9d5c60385d
    gate(RustCi, "test_lane.job", (0, 1, 107)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane.lint", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.119 via b22e3fa09b
    gate(RustCi, "test_lane.needs", (0, 1, 119)),
    // helper-gate: first in tools-v0.1.107 via ecf0352364
    gate(RustCi, "test_lane.no_default_features", (0, 1, 107)),
    // helper-gate: first in tools-v0.1.126 via bd85b6e7e1
    gate(RustCi, "test_lane.os", (0, 1, 126)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane.packages", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.93 via 3099634289
    gate(RustCi, "test_lane.root", (0, 1, 93)),
    // helper-gate: first in tools-v0.1.119 via b22e3fa09b
    gate(RustCi, "test_lane.runner", (0, 1, 119)),
    // helper-gate: first in tools-v0.1.109 via 7f64ddb2c4
    gate(RustCi, "test_lane.timeout_minutes", (0, 1, 109)),
    // helper-gate: first in rust-ci-v0.1.82 via f304690c07
    gate(RustCi, "test_setup", (0, 1, 82)),
    // helper-gate: first in rust-ci-v0.1.82 via f304690c07
    gate(RustCi, "test_setup.name", (0, 1, 82)),
    // helper-gate: first in rust-ci-v0.1.82 via f304690c07
    gate(RustCi, "test_setup.root", (0, 1, 82)),
    // helper-gate: first in rust-ci-v0.1.82 via f304690c07
    gate(RustCi, "test_setup.run", (0, 1, 82)),
    // helper-gate: first in tools-v0.1.109 via beb70d5433
    gate(RustCi, "test_setup.phase", (0, 1, 109)),
    gate(RustCi, "timeout_minutes", HELPER_MINIMUM),
    // helper-gate: first in tools-v0.1.117 via d2d77eb15c2905ea3b3ee6d13d8b9bccbeba2a32
    gate_untagged(RustCi, "workspace_features", (0, 1, 117)),
    // helper-gate: first in tools-v0.1.96 via 61067c17fc
    gate(RustCi, "workspace_groups", (0, 1, 96)),
    // helper-gate: first in tools-v0.1.96 via 61067c17fc
    gate(RustCi, "workspace_groups.name", (0, 1, 96)),
    // helper-gate: first in tools-v0.1.96 via 61067c17fc
    gate(RustCi, "workspace_groups.roots", (0, 1, 96)),
];
