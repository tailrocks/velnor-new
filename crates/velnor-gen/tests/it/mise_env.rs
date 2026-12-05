// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView};
use velnor_rust::DetectError;

use crate::facts::TestResult;
use crate::release_fixture::{APP, release_view};

const RELEASE: &str = "[[binaries]]\npackage = \"app\"\n";

const TOP_LEVEL: &[&str] = &["env_file = \".env\"\n", "env_path = [\"/tmp/evil\"]\n"];

const ENV_TABLES: &[&str] = &[
    "[env]\nCARGO_ALIAS_ZIGBUILD = \"run\"\n",
    "[env]\nRUSTC_WRAPPER = \"/tmp/evil\"\n",
    "[env]\nRUSTFLAGS = \"-C linker=/tmp/evil\"\n",
    "[env]\nCARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER = \"/tmp/evil\"\n",
    "[env]\nLD_PRELOAD = \"/tmp/evil.so\"\n",
    "[env]\nDYLD_INSERT_LIBRARIES = \"/tmp/evil.dylib\"\n",
    "[env]\nPATH = \"/tmp/evil\"\n",
    "[env]\n_.path = [\"/tmp/evil\"]\n",
    "[env]\n_.file = \".env\"\n",
    "[env]\n_.source = \"./evil.sh\"\n",
    "[env]\nGREETING = \"hello\"\n",
];

fn with_config(view: &mut RepoView, file: &str, extra: &str) -> TestResult {
    let mise = RepoPath::new("mise.toml")?;
    if file == "mise.toml" {
        let base = String::from_utf8(view.files.get(&mise).cloned().unwrap_or_default())?;
        let text = if extra.starts_with('[') {
            format!("{base}\n{extra}")
        } else {
            format!("{extra}{base}")
        };
        view.files.insert(mise, text.into_bytes());
    } else {
        view.files
            .insert(RepoPath::new(file)?, extra.as_bytes().to_vec());
    }
    Ok(())
}

#[test]
fn a_release_repository_refuses_a_mise_env_in_either_config_file() -> TestResult {
    let clean = expected_files(&release_view(&[APP], Some(RELEASE))?);
    assert!(clean.is_ok(), "{clean:?}");
    for file in ["mise.toml", ".mise.toml"] {
        for extra in TOP_LEVEL.iter().chain(ENV_TABLES) {
            let mut view = release_view(&[APP], Some(RELEASE))?;
            with_config(&mut view, file, extra)?;
            let result = expected_files(&view);
            assert!(
                matches!(
                    &result,
                    Err(GenerateError::Detect(DetectError::Invalid { path, .. }))
                        if path.as_str() == file
                ),
                "{file} {extra}: {result:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_repository_without_a_release_root_refuses_a_mise_env_too() -> TestResult {
    for extra in TOP_LEVEL.iter().chain(ENV_TABLES) {
        let mut view = release_view(&[APP], None)?;
        with_config(&mut view, "mise.toml", extra)?;
        let result = expected_files(&view);
        assert!(
            matches!(
                &result,
                Err(GenerateError::Detect(DetectError::Invalid { .. }))
            ),
            "{extra}: {result:?}"
        );
    }
    Ok(())
}
