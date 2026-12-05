// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_rust::DetectError;

use crate::facts::TestResult;
use crate::release_fixture::{APP, release_view};

const RELEASE: &str = "[[binaries]]\npackage = \"app\"\n";

const REFUSED: &[&str] = &[
    "[env]\nCARGO_ALIAS_ZIGBUILD = \"run\"\n",
    "[env]\nRUSTC_WRAPPER = \"/tmp/evil\"\n",
    "[env]\nRUSTFLAGS = \"-C linker=/tmp/evil\"\n",
    "[env]\nLD_PRELOAD = \"/tmp/evil.so\"\n",
    "[env]\nPATH = \"/tmp/evil\"\n",
    "[env]\n_.path = [\"/tmp/evil\"]\n",
    "[env]\nGREETING = \"hello\"\n",
];

#[test]
fn a_release_repository_refuses_a_mise_env_in_either_config_file() -> TestResult {
    let clean = expected_files(&release_view(&[APP], Some(RELEASE))?);
    assert!(clean.is_ok(), "{clean:?}");
    for file in ["mise.toml", ".mise.toml"] {
        for extra in REFUSED {
            let mut view = release_view(&[APP], Some(RELEASE))?;
            let mise = RepoPath::new("mise.toml")?;
            let path = RepoPath::new(file)?;
            if path == mise {
                let base = String::from_utf8(view.files.get(&mise).cloned().unwrap_or_default())?;
                view.files.insert(mise, format!("{base}\n{extra}").into_bytes());
            } else {
                view.files.insert(path, extra.as_bytes().to_vec());
            }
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
