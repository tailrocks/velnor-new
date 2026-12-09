// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;

use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

pub(super) const QUEUE: &str = "_apis/runtime/runnerscalesets/7/sessions/s/messages";

pub(super) struct Script {
    replies: VecDeque<Result<Exchange, TransportFail>>,
    routes: Vec<(String, Result<Exchange, TransportFail>)>,
    pub(super) seen: Vec<SessionRequest>,
}

impl Script {
    pub(super) fn once(status: u16, body: &str) -> Self {
        Self::replies(vec![Ok(exchange(status, body))])
    }

    pub(super) fn replies(replies: Vec<Result<Exchange, TransportFail>>) -> Self {
        Self {
            replies: VecDeque::from(replies),
            routes: Vec::new(),
            seen: Vec::new(),
        }
    }

    pub(super) fn with_route(
        mut self,
        path_suffix: &str,
        reply: Result<Exchange, TransportFail>,
    ) -> Self {
        self.routes.push((path_suffix.to_owned(), reply));
        self
    }

    pub(super) fn with_workflow(self, id: i64, path: &str) -> Self {
        let body = format!(r#"{{"id":{id},"path":"{path}"}}"#);
        self.with_route(
            &format!("/actions/workflows/{id}"),
            Ok(exchange(200, &body)),
        )
    }

    pub(super) fn fail(fail: TransportFail) -> Self {
        Self::replies(vec![Err(fail)])
    }
}

pub(super) fn exchange(status: u16, body: &str) -> Exchange {
    Exchange {
        status,
        body: body.as_bytes().to_vec(),
    }
}

impl Transport for Script {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        self.seen.push(request.clone());
        if let Some(position) = self
            .routes
            .iter()
            .position(|(suffix, _)| request.path.ends_with(suffix.as_str()))
        {
            return self.routes.remove(position).1;
        }
        self.replies
            .pop_front()
            .unwrap_or(Err(TransportFail::Reset))
    }
}

pub(super) fn header<'a>(request: &'a SessionRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}
