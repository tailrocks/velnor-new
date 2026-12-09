// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::verdict_world::{World, jobs_from, path};

const PAGE: usize = 100;

fn page_route(page: u32) -> String {
    path(&format!(
        "/actions/runs/100/jobs?filter=latest&per_page=100&page={page}"
    ))
}

fn fillers(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("filler-{n}")).collect()
}

fn first_page(total: usize) -> Vec<u8> {
    let names = fillers(PAGE - 3);
    let mut entries = vec![
        ("Required", "success", &[][..]),
        (
            "rust",
            "success",
            &[("Format", "success"), ("Test", "success")][..],
        ),
        ("Alint", "success", &[][..]),
    ];
    entries.extend(names.iter().map(|name| (name.as_str(), "success", &[][..])));
    jobs_from(1, &entries, 1, total)
}

fn later_page(first_id: usize, count: usize, total: usize) -> Vec<u8> {
    let names = fillers(count);
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), "success", &[][..]))
        .collect();
    jobs_from(first_id, &entries, 1, total)
}

fn reuse(first: Vec<u8>, second: Vec<u8>) -> (String, String) {
    let mut world = World::new();
    world.routes.insert(page_route(1), first);
    world.routes.insert(page_route(2), second);
    let result = world.run();
    (result.outputs["reuse"].clone(), result.stdout())
}

#[test]
fn a_run_whose_two_pages_agree_on_the_total_is_reused() {
    let (reuse, stdout) = reuse(first_page(101), later_page(PAGE + 1, 1, 101));
    assert_eq!(reuse, "true", "{stdout}");
}

#[test]
fn a_total_that_shrinks_between_pages_leaves_reuse_off() {
    let (reuse, stdout) = reuse(first_page(200), later_page(PAGE + 1, 1, 101));
    assert_eq!(reuse, "false", "{stdout}");
}

#[test]
fn duplicate_job_ids_leave_reuse_off() {
    let (reuse, stdout) = reuse(first_page(150), later_page(1, 50, 150));
    assert_eq!(reuse, "false", "{stdout}");
}
