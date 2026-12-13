// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, bail};

use super::super::mirror_path;
use super::super::proto::{Request, Response, encode};
use super::upstream::Upstream;
use super::{Side, sides, touch};

const BROKEN: usize = 120;

fn plant_broken_refs(mirror: &Path) -> Result<()> {
    let mut heads = mirror.join("refs").join("heads");
    for level in ["a", "b", "c"] {
        heads.push(level.repeat(190));
    }
    fs::create_dir_all(&heads)?;
    for index in 0..BROKEN {
        fs::write(
            heads.join(format!("broken-{index:04}")),
            format!("{}\n", "b".repeat(40)),
        )?;
    }
    Ok(())
}

async fn refetch(side: &Side, what: &str) -> Response {
    tokio::time::timeout(
        Duration::from_secs(60),
        side.store.request(Request::FetchMirror {
            token: None,
            all_refs: false,
        }),
    )
    .await
    .expect(what)
}

#[tokio::test]
async fn an_oversized_reply_is_replaced_by_failed_and_the_connection_continues() -> Result<()> {
    let upstream = Upstream::new()?;
    let facts = upstream.facts()?;
    let (local, remote) = sides(facts.clone()).await?;
    for side in [&local, &remote] {
        let first = refetch(side, "the first fetch").await;
        assert!(matches!(first, Response::Done { .. }), "{first:?}");
        plant_broken_refs(&mirror_path(&side.fixture.root(), &facts)?)?;
    }
    let Response::Done { notices } = refetch(&local, "the in-process second fetch").await else {
        bail!("the in-process fetch did not answer Done");
    };
    assert!(notices.len() >= BROKEN, "{} notices", notices.len());
    assert!(encode(&Response::Done { notices }).is_err());
    assert_eq!(
        refetch(&remote, "the remote second fetch").await,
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
