// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;

use velnor_runner_github::workflow_run::{
    RepositoryTarget, RepositoryVisibility, WorkflowRunError, get_workflow_content,
};
use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

struct Replies(VecDeque<String>);

impl Transport for Replies {
    fn exchange(&mut self, _request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let body = self.0.pop_front().ok_or(TransportFail::Reset)?;
        Ok(Exchange {
            status: 200,
            body: body.into_bytes(),
        })
    }
}

fn replies(filename: &str) -> Replies {
    Replies(VecDeque::from([
        r#"{"id":42,"name":"repo","full_name":"owner/repo","owner":{"login":"owner"},"private":false}"#.to_owned(),
        r#"{"sha":"1111111111111111111111111111111111111111","message":"commit","tree":{"sha":"2222222222222222222222222222222222222222"},"parents":[]}"#.to_owned(),
        r#"{"sha":"2222222222222222222222222222222222222222","tree":[{"path":".github","mode":"040000","type":"tree","sha":"3333333333333333333333333333333333333333"}],"truncated":false}"#.to_owned(),
        r#"{"sha":"3333333333333333333333333333333333333333","tree":[{"path":"workflows","mode":"040000","type":"tree","sha":"4444444444444444444444444444444444444444"}],"truncated":false}"#.to_owned(),
        format!(r#"{{"sha":"4444444444444444444444444444444444444444","tree":[{{"path":"{filename}","mode":"100644","type":"blob","sha":"2e65efe2a145dda7ee51d1741299f848e5bf752e","size":1}}],"truncated":false}}"#),
        r#"{"sha":"2e65efe2a145dda7ee51d1741299f848e5bf752e","encoding":"base64","size":1,"content":"YQ=="}"#.to_owned(),
    ]))
}

fn target() -> RepositoryTarget<'static> {
    RepositoryTarget {
        id: 42,
        owner: "owner",
        name: "repo",
        visibility: RepositoryVisibility::Public,
    }
}

#[test]
fn get_workflow_content_accepts_workflow_filenames_containing_at_signs() {
    let mut transport = replies("release@nightly.yml");
    let content = get_workflow_content(
        &mut transport,
        target(),
        "1111111111111111111111111111111111111111",
        ".github/workflows/release@nightly.yml",
        "token",
    )
    .expect("workflow content should be retrieved");
    assert_eq!(content.path(), ".github/workflows/release@nightly.yml");
    assert_eq!(content.bytes(), b"a");

    let mut transport = replies("release.yml");
    assert_eq!(
        get_workflow_content(
            &mut transport,
            target(),
            "1111111111111111111111111111111111111111",
            ".github/workflows/../release.yml",
            "token",
        ),
        Err(WorkflowRunError::InvalidRequest)
    );
}
