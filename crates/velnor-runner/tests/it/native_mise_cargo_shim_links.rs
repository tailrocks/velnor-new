// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::MetadataExt;
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::exec_support::Ran;
use crate::mise_double::each_row;
use crate::mise_world::job_fixture;
use crate::native_mise_cargo_shim::routed_world;

#[derive(Clone, Copy, Debug)]
enum Planted {
    Staged,
    Wrappers,
    Bin,
}

const KEPT: &str = "kept by the victim\n";

#[test]
fn mise_action_writes_the_cargo_shim_without_leaving_the_job_temp() -> Result<()> {
    each_row(
        &[Planted::Staged, Planted::Wrappers, Planted::Bin],
        |planted| {
            let world = routed_world()?;
            world.plant_pinned_mbx()?;
            let victim_file = world.root.join("victim-file");
            let victim_dir = world.root.join("victim-dir");
            std::fs::write(&victim_file, KEPT).context("write the victim file")?;
            std::fs::create_dir_all(&victim_dir).context("create the victim dir")?;
            let before = std::fs::metadata(&victim_file)?.mode();
            let control_file = world.workspace().join("planted-control");
            let plant = match planted {
                Planted::Staged => format!(
                    "control=$(dirname \"$(dirname \"$GITHUB_ENV\")\")\nprintf '%s\\n' \"$control\" > '{}'\nmkdir -p \"$control/command-wrappers/bin\"\nln -s '{}' \"$control/command-wrappers/bin/cargo.staged\"\n",
                    control_file.display(),
                    victim_file.display()
                ),
                Planted::Wrappers => format!(
                    "control=$(dirname \"$(dirname \"$GITHUB_ENV\")\")\nprintf '%s\\n' \"$control\" > '{}'\nln -s '{}' \"$control/command-wrappers\"\n",
                    control_file.display(),
                    victim_dir.display()
                ),
                Planted::Bin => format!(
                    "control=$(dirname \"$(dirname \"$GITHUB_ENV\")\")\nprintf '%s\\n' \"$control\" > '{}'\nmkdir -p \"$control/command-wrappers\"\nln -s '{}' \"$control/command-wrappers/bin\"\n",
                    control_file.display(),
                    victim_dir.display()
                ),
            };
            let job = world.with_final_script(
                &job_fixture("mise_action_ok"),
                "d=$(printf '%s\\n' \"$PATH\" | tr ':' '\\n' | grep '/command-wrappers/bin$' | head -n1)\ntest -n \"$d\" && test -f \"$d/cargo\" && test ! -L \"$d/cargo\" && test -x \"$d/cargo\" && echo shim-ok",
            )?;
            let job = world.with_leading_script(&job, &plant)?;
            let ran = world.run(&job, &[])?;
            let control = std::fs::read_to_string(&control_file)?.trim().to_owned();
            match planted {
                Planted::Staged => {
                    ensure!(ran.has_line("job succeeded"), "{planted:?}: {}", ran.stdout);
                    ensure!(ran.has_line("shim-ok"), "{planted:?}: {}", ran.stdout);
                }
                Planted::Wrappers => {
                    let path = Path::new(&control).join("command-wrappers");
                    assert_failed_at(
                        &ran,
                        &format!(
                            "mise policy: {} is a link or not a directory; refusing to install through it",
                            path.display()
                        ),
                        2,
                    );
                }
                Planted::Bin => {
                    let path = Path::new(&control).join("command-wrappers/bin");
                    assert_failed_at(
                        &ran,
                        &format!(
                            "mise policy: {} is a link or not a directory; refusing to install through it",
                            path.display()
                        ),
                        2,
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

fn assert_failed_at(ran: &Ran, expected: &str, step: usize) {
    assert!(ran.has_line(expected), "{expected}\n{}", ran.stdout);
    assert!(
        ran.has_line(&format!("step {step} failed")),
        "{}",
        ran.stdout
    );
    assert!(ran.has_line("job failed"), "{}", ran.stdout);
    assert_eq!(ran.code, Some(1));
}
