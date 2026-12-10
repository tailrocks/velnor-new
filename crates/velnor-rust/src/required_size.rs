// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CACHE_KEY_MAX_UNITS, GateNeed, JSON_UNIT_MAX_BYTES, Job, JobId, MERGE_GROUP_SKIP_OUTPUT,
    REUSE_OUTPUT, REUSE_RUN_MAX_BYTES, REUSE_RUN_OUTPUT, REUSED_OUTPUT, RepoFacts, ReuseStep,
    RootSlug, StepKind, TESTS_BY_PACKAGE_OUTPUT, TESTS_IGNORED_OUTPUT, TESTS_LISTED_OUTPUT,
    TESTS_RUN_OUTPUT, TOOLS_ANCHOR_DIGEST_BYTES, TOOLS_ANCHOR_KEY_OUTPUT, TOOLS_ANCHOR_OUTPUT,
    ToolsLocalVerb, cache_lane_outputs, group_output_name, json_char_bytes, json_string_bytes,
};

const PACKAGE_ENTRY_BYTES: usize = 43;

pub(crate) fn needs_max_bytes<'a>(
    facts: &RepoFacts,
    jobs: impl IntoIterator<Item = &'a Job>,
) -> usize {
    let jobs: Vec<&Job> = jobs.into_iter().collect();
    let reuse = reuse_bytes(&jobs);
    jobs.into_iter().fold(4_usize, |total, job| {
        let outputs = job
            .plan_outputs
            .iter()
            .fold(0_usize, |total, (slug, need)| {
                total.saturating_add(property_bytes(
                    &need.output_name(slug),
                    output_bytes(facts, slug, *need),
                ))
            });
        let groups = job
            .group_outputs
            .iter()
            .fold(0_usize, |total, (slug, name)| {
                total.saturating_add(property_bytes(&group_output_name(slug, name), 4))
            });
        let tests = job.steps.iter().find_map(|step| match &step.kind {
            StepKind::Cargo(command) if command.reports_tests() => {
                Some(step.reads.as_ref().map(|plan| plan.slug.clone()))
            }
            _ => None,
        });
        let counters = match tests {
            Some(slug) => property_bytes(TESTS_RUN_OUTPUT, 20)
                .saturating_add(property_bytes(TESTS_LISTED_OUTPUT, 20))
                .saturating_add(if job.reports_ignored {
                    property_bytes(TESTS_IGNORED_OUTPUT, 20)
                } else {
                    0
                })
                .saturating_add(property_bytes(
                    TESTS_BY_PACKAGE_OUTPUT,
                    package_map_bytes(facts, slug.as_ref()),
                )),
            None => 0,
        };
        let skip_push = if job
            .steps
            .iter()
            .any(|step| matches!(step.kind, StepKind::MergeGroupPassed { .. }))
        {
            property_bytes(MERGE_GROUP_SKIP_OUTPUT, 5)
        } else {
            0
        };
        let reuse = if job
            .steps
            .iter()
            .any(|step| matches!(step.kind, StepKind::Reuse(ReuseStep::Decide { .. })))
        {
            reuse
        } else {
            0
        };
        total
            .saturating_add(64)
            .saturating_add(reuse)
            .saturating_add(skip_push)
            .saturating_add(anchor_bytes(job))
            .saturating_add(json_string_bytes(job.id.as_str()))
            .saturating_add(json_string_bytes("cancelled"))
            .saturating_add(outputs)
            .saturating_add(groups)
            .saturating_add(counters)
            .saturating_add(
                cache_lane_outputs(&job.steps)
                    .iter()
                    .fold(0_usize, |total, output| {
                        total.saturating_add(property_bytes(
                            output.name(),
                            output.max_content_bytes(),
                        ))
                    }),
            )
    })
}

fn reuse_bytes(jobs: &[&Job]) -> usize {
    let ids = jobs
        .iter()
        .flat_map(|job| {
            job.reuse
                .iter()
                .chain(job.steps.iter().filter_map(|step| step.reuse.as_ref()))
        })
        .fold(2_usize, |total, reuse| {
            total.saturating_add(json_string_bytes(&reuse.id))
        });
    property_bytes(REUSE_OUTPUT, 5)
        .saturating_add(property_bytes(REUSE_RUN_OUTPUT, REUSE_RUN_MAX_BYTES))
        .saturating_add(property_bytes(REUSED_OUTPUT, ids))
}

fn anchor_bytes(job: &Job) -> usize {
    let reads = job.steps.iter().any(|step| {
        matches!(
            step.kind,
            StepKind::ToolsLocal(ToolsLocalVerb::AnchorRead, _)
        )
    });
    if !reads {
        return 0;
    }
    let key = if job.anchor_key_output {
        property_bytes(
            TOOLS_ANCHOR_KEY_OUTPUT,
            CACHE_KEY_MAX_UNITS * JSON_UNIT_MAX_BYTES + 2,
        )
    } else {
        0
    };
    property_bytes(TOOLS_ANCHOR_OUTPUT, TOOLS_ANCHOR_DIGEST_BYTES + 2).saturating_add(key)
}

fn package_map_bytes(facts: &RepoFacts, slug: Option<&RootSlug>) -> usize {
    let Some(slug) = slug else {
        return usize::MAX;
    };
    let Some(root) = facts
        .rust_roots
        .iter()
        .find(|root| RootSlug::of(&root.manifest) == *slug)
    else {
        return usize::MAX;
    };
    root.members.iter().fold(0_usize, |total, member| {
        total
            .saturating_add(json_string_bytes(member.name.as_str()))
            .saturating_add(PACKAGE_ENTRY_BYTES)
    })
}

pub(crate) fn charge_output(jobs: &mut [Job], source: &JobId, name: &str) {
    let extra = property_bytes(name, 4);
    for job in jobs {
        if !job.needs.iter().any(|id| id == source) {
            continue;
        }
        for step in &mut job.steps {
            match &mut step.kind {
                StepKind::Verdict {
                    needs_max_bytes, ..
                }
                | StepKind::CheckMetrics {
                    needs_max_bytes, ..
                } => *needs_max_bytes = needs_max_bytes.saturating_add(extra),
                _ => {}
            }
        }
    }
}

fn property_bytes(key: &str, value_bytes: usize) -> usize {
    24_usize
        .saturating_add(json_string_bytes(key))
        .saturating_add(value_bytes)
        .saturating_add(2)
}

fn output_bytes(facts: &RepoFacts, slug: &RootSlug, need: GateNeed) -> usize {
    match need {
        GateNeed::DoctestsKnown => 5,
        GateNeed::Selected
        | GateNeed::Doctests
        | GateNeed::Docs
        | GateNeed::Deny
        | GateNeed::Machete
        | GateNeed::Policy
        | GateNeed::SelectedOrPolicy
        | GateNeed::Lint
        | GateNeed::TestsExpected
        | GateNeed::Group => 4,
        GateNeed::PackageArgs | GateNeed::PullRequestPackages | GateNeed::TestFilter => {
            let Some(root) = facts
                .rust_roots
                .iter()
                .find(|root| RootSlug::of(&root.manifest) == *slug)
            else {
                return usize::MAX;
            };
            root.members
                .iter()
                .fold(0_usize, |total, member| {
                    let name = member.name.as_str();
                    let bytes = match need {
                        GateNeed::PackageArgs | GateNeed::PullRequestPackages => {
                            json_string_bytes(name).saturating_add(4)
                        }
                        _ => name.chars().fold(12_usize, |bytes, c| {
                            bytes.saturating_add(filter_char_bytes(c))
                        }),
                    };
                    total.saturating_add(bytes)
                })
                .max(11)
        }
    }
}

fn filter_char_bytes(c: char) -> usize {
    match c {
        '%' | ':' | '#' => 3,
        c if c.is_control() || (c.is_whitespace() && c != ' ') => 8,
        c => json_char_bytes(c),
    }
}

#[cfg(test)]
#[path = "required_size_tests.rs"]
mod tests;
