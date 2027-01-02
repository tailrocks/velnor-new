// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::broker::{Request, Response, StoreWriter, Token};
use crate::exec::{ExecError, StepContext};

pub(super) async fn ask(
    store: &StoreWriter,
    ctx: &mut StepContext<'_>,
    request: impl FnOnce(Option<Token>) -> Request,
) -> Result<(), ExecError> {
    let token = ctx.github_token.clone().map(Token::new);
    let pending = store.request(request(token));
    let response = match ctx.cancel.clone() {
        Some(cancel) => tokio::select! {
            response = pending => response,
            () = cancel.cancelled() => return Err(ExecError::Cancelled),
        },
        None => pending.await,
    };
    match response {
        Response::Done { notices } => {
            for notice in notices {
                ctx.log(&notice);
            }
            Ok(())
        }
        Response::Sound => Ok(()),
        Response::Failed { message } => Err(ExecError::Invalid(message)),
        Response::Hello(_)
        | Response::Ready
        | Response::Published { .. }
        | Response::AlreadyExists
        | Response::Denied(_) => Err(ExecError::Invalid(
            "store broker protocol error: unexpected answer to a mirror request".to_owned(),
        )),
    }
}
