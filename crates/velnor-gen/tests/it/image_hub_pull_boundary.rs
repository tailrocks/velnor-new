// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_render::{
    RenderedJob, RenderedStep, Rule, Value as Field, check_oci_image_boundary,
};

use crate::image_hub_pull::{GUARD, PUSH_TOKEN, TOKEN, USER};

const LOGIN_PIN: &str = "docker/login-action@8aa5831fb8d48d8f76594c7ddde61ae58019f550";
const BUILD_PIN: &str = "docker/build-push-action@c3c9e263c25d99ce0380d002d59b67737d91b0dc";
const PUSH_ONLY: &str = "${{ needs.c.outputs.live == 'true' && github.event_name == 'push' && github.ref == 'refs/heads/main' && github.repository == 'a/b' }}";

fn pull_login(username: &str, token: &str) -> RenderedStep {
    RenderedStep {
        name: "pull login".to_owned(),
        uses: Some(LOGIN_PIN.to_owned()),
        condition: Some(GUARD.to_owned()),
        env: vec![(
            "VELNOR_HUB_PULL_TOKEN".to_owned(),
            Field::Expr(token.to_owned()),
        )],
        with: vec![
            ("username".to_owned(), Field::Expr(username.to_owned())),
            ("password".to_owned(), Field::Expr(token.to_owned())),
        ],
        ..RenderedStep::generated()
    }
}

fn build_step() -> RenderedStep {
    RenderedStep {
        name: "build".to_owned(),
        uses: Some(BUILD_PIN.to_owned()),
        with: vec![("push".to_owned(), Field::Bool(false))],
        ..RenderedStep::generated()
    }
}

fn refused_in(condition: Option<&str>, steps: Vec<RenderedStep>) -> Vec<usize> {
    let job = RenderedJob {
        id: "image-x-oci".to_owned(),
        condition: condition.map(str::to_owned),
        permissions: vec![("contents".to_owned(), "read".to_owned())],
        steps,
        ..RenderedJob::default()
    };
    check_oci_image_boundary(&[job])
        .into_iter()
        .filter(|violation| matches!(violation.rule, Rule::ImageBoundary(_)))
        .map(|violation| violation.step)
        .collect()
}

fn refused_steps(steps: Vec<RenderedStep>) -> Vec<usize> {
    refused_in(Some(PUSH_ONLY), steps)
}

#[test]
fn a_build_job_may_hold_the_pull_login_and_nothing_like_it() {
    assert_eq!(
        refused_steps(vec![pull_login(USER, TOKEN), build_step()]),
        Vec::<usize>::new()
    );

    let mut always = pull_login(USER, TOKEN);
    always.condition = Some("${{ always() }}".to_owned());
    let mut other_password = pull_login(USER, TOKEN);
    other_password.with[1].1 = Field::Expr("${{ secrets.OTHER_PULL_TOKEN }}".to_owned());
    let mut more_env = pull_login(USER, TOKEN);
    more_env
        .env
        .push(("OTHER".to_owned(), Field::Expr(PUSH_TOKEN.to_owned())));
    for (case, login) in [
        ("another guard", always),
        ("another password", other_password),
        ("another variable", more_env),
        ("a literal username", pull_login("acme", TOKEN)),
        ("a token as username", pull_login(PUSH_TOKEN, TOKEN)),
        ("a push token", pull_login(USER, PUSH_TOKEN)),
    ] {
        assert!(
            refused_steps(vec![login, build_step()]).contains(&0),
            "{case}"
        );
    }
    let late = refused_steps(vec![build_step(), pull_login(USER, TOKEN)]);
    assert!(late.contains(&1), "a login after the build: {late:?}");
}

#[test]
fn the_pull_login_is_refused_in_a_job_that_does_not_require_a_branch_push() {
    for condition in [
        None,
        Some("${{ github.event_name == 'pull_request' }}"),
        Some("${{ github.event_name == 'merge_group' }}"),
        Some("${{ github.event_name == 'push' && github.ref == 'refs/heads/main' || github.event_name == 'merge_group' }}"),
        Some("${{ !(github.event_name == 'push' && github.ref == 'refs/heads/main') }}"),
        Some("${{ github.event_name == 'push' }}"),
        Some("${{ github.ref == 'refs/heads/main' }}"),
        Some("${{ github.event_name != 'push' && github.ref == 'refs/heads/main' }}"),
        Some("${{ github.event_name == 'push' && github.ref == 'refs/tags/v1' }}"),
        Some("${{ github.event_name == 'push' && startsWith(github.ref, 'refs/heads/') }}"),
    ] {
        assert_eq!(
            refused_in(condition, vec![pull_login(USER, TOKEN), build_step()]),
            vec![0],
            "{condition:?}"
        );
    }
}

#[test]
fn a_woken_pull_login_job_must_still_require_a_branch_push() {
    let woken = "${{ !cancelled() && needs.c.result == 'success' && github.event_name == 'push' && github.ref == 'refs/heads/main' && github.repository == 'a/b' }}";
    assert_eq!(
        refused_in(Some(woken), vec![pull_login(USER, TOKEN), build_step()]),
        Vec::<usize>::new()
    );
    assert_eq!(
        refused_in(
            Some("${{ !cancelled() && needs.c.result == 'success' }}"),
            vec![pull_login(USER, TOKEN), build_step()]
        ),
        vec![0]
    );
}
