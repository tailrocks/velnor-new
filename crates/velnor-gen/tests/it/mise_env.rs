// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView};
use velnor_rust::{DetectError, reject_release_mise_wrappers};

use crate::facts::TestResult;
use crate::release_fixture::{APP, release_view};

const RELEASE: &str = "[[binaries]]\npackage = \"app\"\n";

const ENV_TABLES: &[&str] = &[
    "[env]\nCARGO_ALIAS_ZIGBUILD = \"run\"\n",
    "[env]\nRUSTC_WRAPPER = \"/tmp/evil\"\n",
    "[env]\nRUSTFLAGS = \"-C linker=/tmp/evil\"\n",
    "[env]\nLD_PRELOAD = \"/tmp/evil.so\"\n",
    "[env]\nPATH = \"/tmp/evil\"\n",
    "[env]\n_.path = [\"/tmp/evil\"]\n",
    "[env]\nGREETING = \"hello\"\n",
];

const WRAPPERS: &[&str] = &[
    "[wrappers.rustc]\ncommand = \"./bin/evil.sh\"\n",
    "[wrappers.rustdoc]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
    "[wrappers.cargo-zigbuild]\ncommand = \"./bin/evil.sh\"\n",
    "[wrappers.zig]\ncommand = \"mbx\"\n",
];

const STANDARD_CARGO: &str =
    "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n";

const CARGO_WRAPPERS: &[&str] = &[
    "[wrappers.cargo]\ncommand = \"mbx\"\nargs = [\"--evil\"]\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
    "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\", RUSTC_WRAPPER = \"/tmp/evil\" }\n",
    "[wrappers.cargo]\ncommand = \"./bin/evil.sh\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
];

fn release() -> Result<RepoView, Box<dyn std::error::Error>> {
    release_view(&[APP], Some(RELEASE))
}

fn plant(view: &mut RepoView, file: &str, extra: &str) -> TestResult {
    let mise = RepoPath::new("mise.toml")?;
    let path = RepoPath::new(file)?;
    if path == mise {
        let base = String::from_utf8(view.files.get(&mise).cloned().unwrap_or_default())?;
        view.files
            .insert(mise, format!("{base}\n{extra}").into_bytes());
    } else {
        view.files.insert(path, extra.as_bytes().to_vec());
    }
    Ok(())
}

fn refused_at(view: &RepoView, file: &str, what: &str) {
    let result = expected_files(view);
    assert!(
        matches!(
            &result,
            Err(GenerateError::Detect(DetectError::Invalid { path, .. }))
                if path.as_str() == file
        ),
        "{file} {what}: {result:?}"
    );
}

#[test]
fn a_release_repository_refuses_a_mise_env_in_either_config_file() -> TestResult {
    let clean = expected_files(&release()?);
    assert!(clean.is_ok(), "{clean:?}");
    for file in ["mise.toml", ".mise.toml"] {
        for extra in ENV_TABLES {
            let mut view = release()?;
            plant(&mut view, file, extra)?;
            refused_at(&view, file, extra);
        }
    }
    Ok(())
}

#[test]
fn a_release_repository_refuses_every_mise_wrapper_but_the_mbx_cargo_one() -> TestResult {
    for file in ["mise.toml", ".mise.toml"] {
        for extra in WRAPPERS {
            let mut view = release()?;
            plant(&mut view, file, extra)?;
            refused_at(&view, file, extra);
        }
    }
    Ok(())
}

#[test]
fn a_release_repository_refuses_a_cargo_wrapper_that_is_more_than_the_exact_mbx_one() -> TestResult {
    let mise = RepoPath::new("mise.toml")?;
    let clean = release()?;
    let base = String::from_utf8(clean.files.get(&mise).cloned().unwrap_or_default())?;
    assert!(base.contains(STANDARD_CARGO));
    assert_eq!(reject_release_mise_wrappers(&clean), Ok(()));
    for wrapper in CARGO_WRAPPERS {
        let mut view = release()?;
        view.files.insert(
            mise.clone(),
            base.replace(STANDARD_CARGO, wrapper).into_bytes(),
        );
        let direct = reject_release_mise_wrappers(&view);
        assert!(
            matches!(&direct, Err(DetectError::Invalid { path, .. }) if *path == mise),
            "{wrapper}: {direct:?}"
        );
        let result = expected_files(&view);
        assert!(
            matches!(&result, Err(GenerateError::Detect(_))),
            "{wrapper}: {result:?}"
        );
    }
    Ok(())
}

#[test]
fn a_release_repository_refuses_a_miserc_that_renames_the_mise_config_files() -> TestResult {
    for file in [".miserc.toml", ".miserc.local.toml", ".config/miserc.toml"] {
        let mut view = release()?;
        let rc = RepoPath::new(file)?;
        view.tracked_paths.insert(rc.clone());
        view.files.insert(
            rc,
            b"override_config_filenames = [\"ci-env.toml\"]\n".to_vec(),
        );
        let hidden = RepoPath::new("ci-env.toml")?;
        view.tracked_paths.insert(hidden.clone());
        view.files
            .insert(hidden, b"[env]\nRUSTC_WRAPPER = \"/tmp/evil\"\n".to_vec());
        refused_at(&view, file, "override_config_filenames");
    }
    Ok(())
}
