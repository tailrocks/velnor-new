// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{MetadataExt, symlink};

use anyhow::{Context, Result, ensure};

use crate::mise_double::each_row;
use crate::mise_world::{assert_failed, job_fixture};
use crate::native_mise_cargo_shim::routed_world;

#[derive(Clone, Copy, Debug)]
enum Planted {
    StagedLink,
    WrappersLink,
    BinLink,
}

const KEPT: &str = "kept by the victim\n";

#[test]
fn mise_action_writes_the_cargo_shim_without_leaving_the_job_temp() -> Result<()> {
    each_row(
        &[Planted::StagedLink, Planted::WrappersLink, Planted::BinLink],
        |planted| {
            let world = routed_world()?;
            world.plant_pinned_mbx()?;
            let wrappers = world.temp().join("command-wrappers");
            let bin = wrappers.join("bin");
            let victim_file = world.root.join("victim-file");
            let victim_dir = world.root.join("victim-dir");
            std::fs::write(&victim_file, KEPT).context("write the victim file")?;
            std::fs::create_dir_all(&victim_dir).context("create the victim dir")?;
            let before = std::fs::metadata(&victim_file)?.mode();
            let refused = match planted {
                Planted::StagedLink => {
                    std::fs::create_dir_all(&bin).context("create the shim dir")?;
                    symlink(&victim_file, bin.join("cargo.staged")).context("link staged")?;
                    None
                }
                Planted::WrappersLink => {
                    std::fs::create_dir_all(world.temp()).context("create the temp dir")?;
                    symlink(&victim_dir, &wrappers).context("link command-wrappers")?;
                    Some(wrappers.clone())
                }
                Planted::BinLink => {
                    std::fs::create_dir_all(&wrappers).context("create command-wrappers")?;
                    symlink(&victim_dir, &bin).context("link bin")?;
                    Some(bin.clone())
                }
            };
            let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
            match refused {
                Some(path) => assert_failed(
                    &ran,
                    &format!(
                        "mise policy: {} is a link or not a directory; refusing to install through it",
                        path.display()
                    ),
                ),
                None => {
                    ensure!(ran.has_line("job succeeded"), "{planted:?}: {}", ran.stdout);
                    let shim = std::fs::symlink_metadata(bin.join("cargo"))?;
                    ensure!(
                        shim.is_file() && shim.mode() & 0o777 == 0o755,
                        "{planted:?}: the shim is not a 0755 regular file"
                    );
                }
            }
            ensure!(
                std::fs::read_to_string(&victim_file)? == KEPT
                    && std::fs::metadata(&victim_file)?.mode() == before,
                "{planted:?}: the victim file changed"
            );
            let left: Vec<_> = std::fs::read_dir(&victim_dir)?.collect();
            ensure!(
                left.is_empty(),
                "{planted:?}: {left:?} created in the victim dir"
            );
            Ok(())
        },
    )
}
