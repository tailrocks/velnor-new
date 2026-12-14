// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{AssetProblem, FamilyError, ReleaseError, ReleasePlan, ReleaseRunners};

use crate::fixture::{MISE_LOCK, MISE_TOML, PLZ, files};

const HEADER: &str = "family_tag = \"tools-v{{ version }}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";

pub(super) fn read_plan(
    release_toml: &str,
    extra_mise: &str,
    extra_lock: &str,
) -> Result<ReleasePlan, ReleaseError> {
    let mut repo = files();
    repo.release_plz_toml.insert(
        ".".to_owned(),
        PLZ.replacen("name = \"app\"\n", "name = \"app\"\nrelease = false\n", 1),
    );
    repo.release_toml = Some(release_toml.to_owned());
    if !extra_mise.is_empty() {
        repo.mise_tomls = vec![format!("{MISE_TOML}{extra_mise}")];
    }
    if !extra_lock.is_empty() {
        repo.mise_lock = format!("{MISE_LOCK}{extra_lock}");
    }
    ReleasePlan::read(&repo)
}

fn asset_problem(release_toml: &str) -> AssetProblem {
    match read_plan(release_toml, "", "") {
        Err(ReleaseError::InvalidAsset(_, problem)) => problem,
        other => unreachable!("expected InvalidAsset, got {other:?}"),
    }
}

fn one_asset(body: &str) -> String {
    format!("{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\n{body}")
}

#[test]
fn requires_family_tag_and_rejects_bad_asset_names_and_files() {
    let without_family = "[[binaries]]\npackage = \"app\"\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n";
    assert_eq!(
        read_plan(without_family, "", ""),
        Err(ReleaseError::Family(FamilyError::NeedsFamilyTag {
            key: "assets"
        }))
    );

    let too_long = "a".repeat(65);
    for bad_name in ["", "MacApp", "-bad", "_bad", "bad name", too_long.as_str()] {
        let toml = format!(
            "{HEADER}\n[[assets]]\nname = {}\nfile = \"a.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n",
            toml::Value::String(bad_name.to_owned())
        );
        assert!(
            matches!(asset_problem(&toml), AssetProblem::InvalidName),
            "{bad_name:?}"
        );
    }

    let dup_name = format!(
        "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo 1\"]\n\n[[assets]]\nname = \"a\"\nfile = \"b.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo 2\"]\n"
    );
    assert_eq!(asset_problem(&dup_name), AssetProblem::DuplicateName);

    for bad_file in [
        "",
        "/abs.zip",
        "../escape.zip",
        "dist/.hidden.zip",
        "dist/-lead.zip",
        "dist/trail.",
        "dist/a b.zip",
        "dist/",
    ] {
        let toml = format!(
            "{HEADER}\n[[assets]]\nname = \"a\"\nfile = {}\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n",
            toml::Value::String(bad_file.to_owned())
        );
        assert!(
            matches!(asset_problem(&toml), AssetProblem::InvalidFile(_)),
            "{bad_file:?}"
        );
    }
}

#[test]
fn rejects_reserved_duplicate_and_colliding_asset_filenames() {
    for reserved in ["dist/SHA256SUMS", "COMMIT", "VERSION", "BINARY-SHA256SUMS"] {
        let toml = format!(
            "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"{reserved}\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
        );
        assert!(
            matches!(asset_problem(&toml), AssetProblem::ReservedFile(_)),
            "{reserved}"
        );
    }

    let custom_sums = "family_tag = \"tools-v{{ version }}\"\nchecksums_file = \"CUSTOM-SUMS\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"a\"\nfile = \"dist/CUSTOM-SUMS\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n";
    assert_eq!(
        asset_problem(custom_sums),
        AssetProblem::ReservedFile("CUSTOM-SUMS".to_owned())
    );

    let dup_file = format!(
        "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"one/app.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo 1\"]\n\n[[assets]]\nname = \"b\"\nfile = \"two/app.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo 2\"]\n"
    );
    assert_eq!(
        asset_problem(&dup_file),
        AssetProblem::DuplicateFile("app.zip".to_owned())
    );

    let archive_collision = "family_tag = \"tools-v{{ version }}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"a\"\nfile = \"dist/app-x86_64-unknown-linux-musl.tar.gz\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n";
    assert_eq!(
        asset_problem(archive_collision),
        AssetProblem::CollidesWithBinary("app-x86_64-unknown-linux-musl.tar.gz".to_owned())
    );

    for raw_name in [
        "app-linux-x64",
        "app-linux-x64.sha256",
        "app-linux-x64.provenance.json",
    ] {
        let raw_collision = format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\nformat = \"raw\"\n[[assets]]\nname = \"a\"\nfile = \"dist/{raw_name}\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
        );
        assert_eq!(
            asset_problem(&raw_collision),
            AssetProblem::CollidesWithBinary(raw_name.to_owned())
        );
    }
}

#[test]
fn rejects_expressions_and_invalid_runners_and_commands() {
    for (expr_toml, key) in [
        (
            format!(
                "{HEADER}\n[[assets]]\nname = \"${{{{ github.ref }}}}\"\nfile = \"a.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
            ),
            "assets.name",
        ),
        (
            format!(
                "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"${{{{ github.sha }}}}.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
            ),
            "assets.file",
        ),
        (
            format!(
                "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"${{{{ matrix.os }}}}\"\nrun = [\"echo ok\"]\n"
            ),
            "assets.runs_on",
        ),
        (
            one_asset("run = [\"echo ${{{{ github.sha }}}}\"]\n"),
            "assets.run",
        ),
        (
            one_asset("tools = [\"${{{{ inputs.t }}}}\"]\nrun = [\"echo ok\"]\n"),
            "assets.tools",
        ),
        (
            one_asset("run = [\"echo ok\"]\n[assets.env]\nFOO = \"${{{{ secrets.BAR }}}}\"\n"),
            "assets.env",
        ),
    ] {
        assert!(
            matches!(
                read_plan(&expr_toml, "", ""),
                Err(ReleaseError::ExpressionInValue { key: found, .. }) if found == key
            ),
            "{key}"
        );
    }

    assert_eq!(
        asset_problem(&format!(
            "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"   \"\nrun = [\"echo ok\"]\n"
        )),
        AssetProblem::EmptyRunner
    );
    assert_eq!(
        asset_problem(&format!(
            "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"bad runner\"\nrun = [\"echo ok\"]\n"
        )),
        AssetProblem::RunnerCharacters("bad runner".to_owned())
    );
    let mut ubuntu_repo = files();
    ubuntu_repo.release_plz_toml.insert(
        ".".to_owned(),
        PLZ.replacen("name = \"app\"\n", "name = \"app\"\nrelease = false\n", 1),
    );
    ubuntu_repo.runners = ReleaseRunners::Ubuntu2604;
    let retired = format!("ubuntu-{}.04", 24);
    ubuntu_repo.release_toml = Some(format!(
        "{HEADER}\n[[assets]]\nname = \"a\"\nfile = \"a.zip\"\nruns_on = \"{retired}\"\nrun = [\"echo ok\"]\n"
    ));
    assert!(matches!(
        ReleasePlan::read(&ubuntu_repo),
        Err(ReleaseError::InvalidAsset(
            _,
            AssetProblem::RunnerRefused(_)
        ))
    ));
    assert_eq!(
        asset_problem(&one_asset("run = []\n")),
        AssetProblem::EmptyRunList
    );
    assert_eq!(
        asset_problem(&one_asset("run = [\"   \"]\n")),
        AssetProblem::EmptyCommand
    );
    assert_eq!(
        asset_problem(&one_asset("run = [\"echo\\nhi\"]\n")),
        AssetProblem::ControlCharacterInCommand
    );
}

#[test]
fn rejects_forbidden_shell_syntax_and_bare_mise() {
    for cmd in [
        "echo a | cat",
        "echo a && echo b",
        "echo a || echo b",
        "echo a; echo b",
        "echo $(id)",
        "echo `id`",
        "diff <(a) b",
        "tee >(cat)",
        "cat < in",
        "echo hi > out",
        "if true",
        "for x in a",
        "while true",
        "case x in",
        "coproc cat",
        "tee $GITHUB_ENV",
    ] {
        let toml = one_asset(&format!(
            "run = [{}]\n",
            toml::Value::String(cmd.to_owned())
        ));
        assert!(
            matches!(asset_problem(&toml), AssetProblem::ForbiddenShellSyntax(_)),
            "{cmd}"
        );
    }
    for mise_cmd in [
        "mise run build",
        "/usr/local/bin/mise install",
        "env A=1 mise x",
    ] {
        assert_eq!(
            asset_problem(&one_asset(&format!("run = [\"{mise_cmd}\"]\n"))),
            AssetProblem::BareMiseInvocation,
            "{mise_cmd}"
        );
    }
}

#[test]
fn rejects_invalid_tools_env_and_timeouts() {
    for bad_tool in ["", "-flag", "bun@1.4.4"] {
        let toml = one_asset(&format!("tools = [\"{bad_tool}\"]\nrun = [\"echo ok\"]\n"));
        assert!(
            matches!(asset_problem(&toml), AssetProblem::InvalidTool(_)),
            "{bad_tool}"
        );
    }
    assert_eq!(
        asset_problem(&one_asset(
            "tools = [\"bun\", \"bun\"]\nrun = [\"echo ok\"]\n"
        )),
        AssetProblem::DuplicateTool("bun".to_owned())
    );
    for bad_key in ["1BAD", "A-B"] {
        let toml = one_asset(&format!(
            "run = [\"echo ok\"]\n[assets.env]\n{bad_key} = \"1\"\n"
        ));
        assert!(
            matches!(asset_problem(&toml), AssetProblem::InvalidEnvKey(_)),
            "{bad_key}"
        );
    }
    for reserved in [
        "MISE_NO_CONFIG",
        "github_token",
        "ACTIONS_RUNTIME_TOKEN",
        "RUNNER_TEMP",
        "VELNOR_COMMIT",
        "PATH",
        "BASH_ENV",
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
        "DYLD_FRAMEWORK_PATH",
        "dyld_library_path",
        "NODE_OPTIONS",
        "LD_LIBRARY_PATH",
        "XDG_CACHE_HOME",
        "GIT_EXEC_PATH",
        "GIT_CONFIG_PARAMETERS",
        "git_ssh_command",
        "SHELLOPTS",
        "PS4",
        "HOME",
        "TMPDIR",
    ] {
        let toml = one_asset(&format!(
            "run = [\"echo ok\"]\n[assets.env]\n{reserved} = \"1\"\n"
        ));
        assert!(
            matches!(asset_problem(&toml), AssetProblem::ReservedEnvKey(_)),
            "{reserved}"
        );
    }
    assert_eq!(
        asset_problem(&one_asset(
            "run = [\"echo ok\"]\n[assets.env]\nFOO = \"a\\nb\"\n"
        )),
        AssetProblem::ControlCharacterInEnv("FOO".to_owned())
    );
    for bad_timeout in [0_u16, 361] {
        assert_eq!(
            asset_problem(&one_asset(&format!(
                "run = [\"echo ok\"]\ntimeout_minutes = {bad_timeout}\n"
            ))),
            AssetProblem::TimeoutOutOfRange
        );
    }
}

#[test]
fn enforces_binary_id_collisions_unicode_separators_and_run_length() {
    let custom_runner = format!(
        "{HEADER}\n[[assets]]\nname = \"custom\"\nfile = \"custom.zip\"\nruns_on = \"custom-box\"\nrun = [\"{}\"]\n",
        "a".repeat(2_000)
    );
    assert!(read_plan(&custom_runner, "", "").is_ok());

    for (pkg, name) in [
        ("asset", "linux-x64"),
        ("Asset", "linux-x64"),
        ("asset-macos", "macos-linux-x64"),
    ] {
        let mut repo = files();
        let pkg_plz = format!(
            "[workspace]\ngit_tag_name = \"{{{{ package }}}}-v{{{{ version }}}}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npublish_no_verify = true\npublish_timeout = \"5m\"\n\n[[package]]\nname = \"{pkg}\"\nrelease = false\n"
        );
        repo.release_plz_toml.insert(".".to_owned(), pkg_plz);
        repo.release_toml = Some(format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"{pkg}\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"{name}\"\nfile = \"out.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
        ));
        assert_eq!(
            ReleasePlan::read(&repo),
            Err(ReleaseError::InvalidAsset(
                name.to_owned(),
                AssetProblem::BinaryIdCollision {
                    package: pkg.to_owned(),
                    platform: "linux-x64".to_owned(),
                }
            ))
        );
    }

    for sep in ["\u{2028}", "\u{2029}"] {
        let toml = one_asset(&format!("run = [\"echo{sep}hi\"]\n"));
        assert_eq!(
            asset_problem(&toml),
            AssetProblem::ControlCharacterInCommand
        );
    }
    assert_eq!(
        asset_problem(&one_asset(&format!("run = [\"{}\"]\n", "a".repeat(2_001)))),
        AssetProblem::RunTooLong
    );
}
