// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use anyhow::{Result, bail};

use super::super::mirror_path;
use super::super::proto::{Request, Response, encode};
use super::upstream::Upstream;
use super::{Side, bounded, sides, touch};

const BROKEN: usize = 700;

fn plant_broken_refs(mirror: &Path) -> Result<()> {
    let heads = mirror.join("refs").join("heads");
    fs::create_dir_all(&heads)?;
    for index in 0..BROKEN {
        let name = format!("broken-{index:04}-{}", "x".repeat(30));
        fs::write(heads.join(name), format!("{}\n", "b".repeat(40)))?;
    }
    Ok(())
}

async fn refetch(side: &Side) -> Response {
    bounded(
        "the second fetch",
        side.store.request(Request::FetchMirror { token: None }),
    )
    .await
}

#[tokio::test]
async fn an_oversized_reply_is_replaced_by_failed_and_the_connection_continues() -> Result<()> {
    let upstream = Upstream::new()?;
    let facts = upstream.facts()?;
    let (local, remote) = sides(facts.clone()).await?;
    for side in [&local, &remote] {
        let first = refetch(side).await;
        assert!(matches!(first, Response::Done { .. }), "{first:?}");
        plant_broken_refs(&mirror_path(&side.fixture.root(), &facts)?)?;
    }
    let Response::Done { notices } = refetch(&local).await else {
        bail!("the in-process fetch did not answer Done");
    };
    assert!(notices.len() >= BROKEN, "{} notices", notices.len());
    assert!(encode(&Response::Done { notices }).is_err());
    assert_eq!(
        refetch(&remote).await,
        Response::Failed {
            message: "the broker reply was larger than 65536 bytes".to_owned()
        }
    );
    let next = touch(&remote.store, "k-unknown").await;
    assert!(
        matches!(&next, Response::Failed { message } if message.contains("open the cache")),
        "{next:?}"
    );
    Ok(())
}
