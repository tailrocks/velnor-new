// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod fake;
mod fake_impl;
mod inspect;
mod inspect_open;
mod prune;
mod prune_pins;
mod tap;
mod tap_fake;

#[test]
fn prune_never_touches_another_tag() {
    prune::run_prune_never_touches_another_tag();
}

#[test]
fn prune_rechecks_pins_before_each_delete() {
    prune_pins::run_prune_rechecks_pins_before_each_delete();
}

#[test]
fn prune_keeps_sibling_formula_pin() {
    prune_pins::run_prune_keeps_sibling_formula_pin();
}

#[test]
fn annotated_tag_object_missing_is_an_error() {
    inspect::run_annotated_tag_object_missing_is_an_error();
}

#[test]
fn unattested_version_is_refused() {
    inspect::run_unattested_version_is_refused();
}
