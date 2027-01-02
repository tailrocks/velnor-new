// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    CargoCommand, FilterRef, RepoFacts, RepoPath, RustMember, Shape, StepKind, Target, TargetKind,
    TargetName, Timings, When,
};
use velnor_rust::{SecondJob, decide_shape, plan};

use crate::facts::TestResult;
use crate::select::{facts, member, name};

pub(crate) fn timings(lint: u64, test: u64, tests: u64) -> Timings {
    Timings {
        lint_build_seconds: lint,
        test_build_seconds: test,
        test_seconds: tests,
        test_binary_seconds: BTreeMap::new(),
    }
}

#[test]
fn the_shape_follows_the_config_and_otherwise_the_shorter_of_the_two_builds() {
    let cases = [
        (None, None, Shape::OneJob),
        (None, Some(timings(6, 30, 20)), Shape::LintAndTest),
        (None, Some(timings(30, 6, 20)), Shape::LintAndTest),
        (None, Some(timings(5, 300, 20)), Shape::OneJob),
        (None, Some(timings(300, 2, 20)), Shape::OneJob),
        (
            Some(Shape::OneJob),
            Some(timings(300, 300, 20)),
            Shape::OneJob,
        ),
        (Some(Shape::LintAndTest), None, Shape::LintAndTest),
        (Some(Shape::BuildThenGroups), None, Shape::BuildThenGroups),
    ];
    for (configured, measured, shape) in cases {
        assert_eq!(
            decide_shape(
                configured,
                measured.as_ref(),
                SecondJob {
                    seconds: 5,
                    runner_cost_pin: false,
                },
            )
            .shape,
            shape,
            "{configured:?} {measured:?}"
        );
    }
}

#[test]
fn without_a_measured_shard_threshold_long_tests_stay_in_the_shared_job() {
    for (lint, test, shape) in [(2, 2, Shape::OneJob), (30, 30, Shape::LintAndTest)] {
        let second_job = SecondJob {
            seconds: 5,
            runner_cost_pin: false,
        };
        let decision = decide_shape(None, Some(&timings(lint, test, 100_000)), second_job);
        assert_eq!(decision.shape, shape);
    }
}

pub(crate) fn target(kind: TargetKind) -> Target {
    Target {
        name: TargetName::new("t").unwrap_or_else(|e| unreachable!("{e}")),
        kinds: vec![kind],
        tests: true,
        doctest: kind == TargetKind::Lib,
        source: None,
        requires_features: false,
        required_features: Vec::new(),
    }
}

pub(crate) fn with_targets(package: &str, kinds: &[TargetKind]) -> RustMember {
    RustMember {
        targets: kinds.iter().map(|kind| target(*kind)).collect(),
        ..member(package, &format!("crates/{package}"), &[])
    }
}

fn crates(count: usize) -> Vec<RustMember> {
    (0..count)
        .map(|index| with_targets(&format!("c{index:03}"), &[TargetKind::Lib]))
        .collect()
}

pub(crate) fn job_ids(facts: &RepoFacts) -> Vec<String> {
    plan(facts)
        .jobs
        .iter()
        .map(|job| job.id.to_string())
        .collect()
}

#[test]
fn the_job_ids_do_not_grow_with_the_number_of_crates() {
    for (shape, ids) in [
        (None, vec!["rust", "required", "cache"]),
        (
            Some(Shape::LintAndTest),
            vec!["rust-plan", "rust-lint", "rust-test", "required", "cache"],
        ),
    ] {
        let mut small = facts(vec![("Cargo.toml", crates(3))]);
        let mut large = facts(vec![("Cargo.toml", crates(150))]);
        small.config.shape = shape;
        large.config.shape = shape;
        assert_eq!(job_ids(&small), ids);
        assert_eq!(job_ids(&large), ids);
    }
}

fn cargo_steps(facts: &RepoFacts) -> Vec<(CargoCommand, When, Option<RepoPath>)> {
    plan(facts).jobs[0]
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::Cargo(command) => Some((command.clone(), step.when, step.directory.clone())),
            _ => None,
        })
        .collect()
}

fn alone(package: &str) -> CargoCommand {
    CargoCommand::CheckAlone {
        package: name(package),
    }
}

#[test]
fn the_single_job_runs_each_check_once_in_order_then_each_crate_with_a_library_or_binary_alone()
-> TestResult {
    let members = vec![
        with_targets("bin", &[TargetKind::Bin, TargetKind::Test]),
        with_targets("examples", &[TargetKind::Example, TargetKind::Bench]),
        with_targets("lib", &[TargetKind::Lib]),
        with_targets("macro", &[TargetKind::ProcMacro]),
        with_targets("tests-only", &[TargetKind::Test]),
        RustMember {
            targets: vec![Target {
                requires_features: true,
                ..target(TargetKind::Bin)
            }],
            ..member("gated", "crates/gated", &[])
        },
    ];
    let steps = cargo_steps(&facts(vec![("tools/Cargo.toml", members)]));
    let commands: Vec<CargoCommand> = steps.iter().map(|(c, _, _)| c.clone()).collect();
    assert_eq!(
        commands,
        [
            CargoCommand::FmtCheck,
            CargoCommand::Clippy { extra: Vec::new() },
            CargoCommand::NextestRun {
                filter: FilterRef::All,
                ci_profile: false,
                ci_default_filter: false,
            },
            CargoCommand::Doctest,
            CargoCommand::Doc,
            alone("bin"),
            alone("lib"),
            alone("macro"),
        ]
    );
    let directory = Some(RepoPath::new("tools")?);
    assert!(
        steps
            .iter()
            .all(|(_, when, dir)| *when == When::NotCancelled && *dir == directory)
    );

    let binaries = vec![with_targets("bin", &[TargetKind::Bin])];
    let commands: Vec<CargoCommand> = cargo_steps(&facts(vec![("Cargo.toml", binaries)]))
        .into_iter()
        .map(|(c, _, _)| c)
        .collect();
    assert!(!commands.contains(&CargoCommand::Doctest), "{commands:?}");

    let untested = RustMember {
        targets: vec![Target {
            tests: false,
            ..target(TargetKind::Bin)
        }],
        ..member("untested", "crates/untested", &[])
    };
    let mut no_tests = facts(vec![("Cargo.toml", vec![untested])]);
    let commands: Vec<CargoCommand> = cargo_steps(&no_tests)
        .into_iter()
        .map(|(c, _, _)| c)
        .collect();
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, CargoCommand::NextestRun { .. })),
        "{commands:?}"
    );
    for shape in [Shape::LintAndTest, Shape::BuildThenGroups] {
        no_tests.config.shape = Some(shape);
        assert_eq!(
            job_ids(&no_tests),
            ["rust-plan", "rust-lint", "required", "cache"]
        );
    }
    Ok(())
}
