use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use velnor_gen::{expected_files, expected_with_notes};
use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};
use velnor_test_support::ScratchDir;

use crate::golden::{load, sample_dirs, samples};
use crate::pipeline::workflow;
use crate::private_sources::{SECTION, private_repo};
use crate::release_fixture::{APP, LOCK, release_view};

const TEST_ONLY_FLAGS: [&str; 3] = ["--no-fixed-toolchain", "--trusted-dir", "--home"];

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn token_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
}

fn has_flag_token(line: &str, flag: &str) -> bool {
    line.match_indices(flag).any(|(at, _)| {
        line[..at].chars().next_back().is_none_or(|before| !token_char(before))
            && line[at + flag.len()..]
                .chars()
                .next()
                .is_none_or(|after| !token_char(after))
    })
}

fn invokes_velnor_ci(line: &str) -> bool {
    line.contains("velnor-ci") || line.contains("VELNOR_EXEC")
}

fn text_carries_test_only_flag(text: &str) -> bool {
    text.lines()
        .any(|line| TEST_ONLY_FLAGS.iter().any(|flag| has_flag_token(line, flag)))
}

fn source_carries_test_only_flag(text: &str) -> bool {
    text.lines().any(|line| {
        invokes_velnor_ci(line) && TEST_ONLY_FLAGS.iter().any(|flag| has_flag_token(line, flag))
    })
}

fn carries_test_only_flag(path: &Path, text: &str) -> bool {
    if path.extension().is_some_and(|extension| extension == "rs") {
        source_carries_test_only_flag(text)
    } else {
        text_carries_test_only_flag(text)
    }
}

fn leaks<'a>(texts: impl IntoIterator<Item = (String, &'a str)>) -> Vec<String> {
    texts
        .into_iter()
        .filter(|(_, text)| text_carries_test_only_flag(text))
        .map(|(origin, _)| origin)
        .collect()
}

fn read_text(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()).into())
}

fn files_below(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    if fs::symlink_metadata(root)?.file_type().is_symlink() {
        return Err(format!("{} is a symbolic link", root.display()).into());
    }
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_symlink() {
                return Err(format!("{} is a symbolic link", entry.path().display()).into());
            } else if kind.is_file() {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

#[test]
fn a_workflow_carries_a_test_only_flag_wherever_the_token_stands() {
    for flag in TEST_ONLY_FLAGS {
        assert!(text_carries_test_only_flag(&format!("        run: velnor-ci fetch {flag} /tmp")));
        assert!(text_carries_test_only_flag(&format!(
            "        run: \"$VELNOR_CI_BIN\" fetch {flag} /tmp"
        )));
        assert!(text_carries_test_only_flag(&format!(
            "        run: \"$VELNOR_HELPER\" fetch {flag} /tmp"
        )));
        assert!(text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch \\\n          {flag} \"$X\""
        )));
        assert!(!text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch {flag}-dir /tmp"
        )));
        assert!(!text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch x{flag} /tmp"
        )));
    }
    assert!(!text_carries_test_only_flag(
        "useradd --no-create-home --home-dir {HOME} velnor-job"
    ));
}

#[test]
fn a_rust_source_carries_a_test_only_flag_only_in_a_velnor_ci_command() {
    for flag in TEST_ONLY_FLAGS {
        assert!(source_carries_test_only_flag(&format!("velnor-ci fetch {flag} /tmp")));
        assert!(source_carries_test_only_flag(&format!(
            ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml {flag} /tmp"
        )));
        assert!(!source_carries_test_only_flag(&format!("velnor-ci fetch {flag}-dir /tmp")));
        assert!(!source_carries_test_only_flag(&format!("bwrap {flag} /tmp")));
        assert!(!source_carries_test_only_flag(&format!(
            ".args([\"{flag}\", \"/tmp\"])"
        )));
    }
    assert!(!source_carries_test_only_flag(
        "useradd --no-create-home --home-dir {HOME} velnor-job"
    ));
    assert!(!source_carries_test_only_flag(
        "velnor-ci prose: find cargo through the runner tool directories only"
    ));
}

#[test]
fn the_flag_predicate_is_chosen_by_file_type() {
    let bare = "run: prog --home /tmp";
    let in_command = "run: velnor-ci fetch --home /tmp";
    let cases = [
        (".github/workflows/ci.yml", bare, true),
        ("generator/samples/x/expected/.github/workflows/release.yaml", bare, true),
        (".github/dependabot.yml", bare, true),
        ("generator/samples/x/view/ci/pipeline.yaml", bare, true),
        ("generator/samples/x/view/scripts/run.sh", bare, true),
        ("generator/samples/x/view/README.md", bare, true),
        ("generator/samples/x/view/crates/a/src/cli.rs", bare, false),
        ("generator/samples/x/view/crates/a/src/cli.rs", in_command, true),
        ("generator/samples/x/view/ci/pipeline.yaml", "run: prog --home-dir /tmp", false),
    ];
    for (path, text, expected) in cases {
        assert_eq!(carries_test_only_flag(Path::new(path), text), expected, "{path}: {text}");
    }
}

#[test]
fn a_symbolic_link_in_a_scanned_root_fails_the_scan() -> TestResult {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-flag-scan-{}-{nanos}",
        std::process::id()
    )));
    fs::create_dir_all(root.path().join("view"))?;
    fs::write(root.path().join("view/a.txt"), "plain")?;
    assert_eq!(files_below(root.path())?.len(), 1);
    symlink("a.txt", root.path().join("view/b.txt"))?;
    assert!(files_below(root.path()).is_err());
    fs::remove_file(root.path().join("view/b.txt"))?;
    symlink("view", root.path().join("linked"))?;
    assert!(files_below(root.path()).is_err());
    Ok(())
}

#[test]
fn a_symbolic_link_as_a_scan_root_fails_the_scan() -> TestResult {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-flag-root-{}-{nanos}",
        std::process::id()
    )));
    fs::create_dir_all(root.path().join("real"))?;
    fs::write(root.path().join("real/a.txt"), "plain")?;
    assert_eq!(files_below(&root.path().join("real"))?.len(), 1);
    symlink("real", root.path().join("link"))?;
    assert!(files_below(&root.path().join("link")).is_err());
    Ok(())
}

#[test]
fn a_file_that_is_not_utf8_text_fails_the_scan() -> TestResult {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-flag-text-{}-{nanos}",
        std::process::id()
    )));
    fs::write(root.path().join("text.txt"), "plain")?;
    fs::write(root.path().join("binary.bin"), [0xff, 0xfe, 0x00])?;
    assert_eq!(read_text(&root.path().join("text.txt"))?, "plain");
    assert!(read_text(&root.path().join("binary.bin")).is_err());
    assert!(read_text(&root.path().join("missing.txt")).is_err());
    Ok(())
}

#[test]
fn no_rendered_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let mut found = Vec::new();
    for sample in sample_dirs(&samples())? {
        let (files, _) = expected_with_notes(&load(&sample)?)?;
        found.extend(leaks(files.iter().map(|(path, text)| {
            (
                format!("{} renders {path}", sample.display()),
                text.as_str(),
            )
        })));
    }
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}

#[test]
fn no_private_sources_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let mut found = Vec::new();
    let mut fetched = false;
    for shape in ["one-job", "lint-test", "groups"] {
        let repo = private_repo(
            &["Cargo.toml"],
            &format!("shape = '{shape}'\n{SECTION}"),
            "0.1.88",
        )?;
        let text = workflow(&repo)?;
        fetched |= text.contains("fetch --manifest-path");
        found.extend(leaks([(
            format!("{shape} renders rust-ci.yml"),
            text.as_str(),
        )]));
    }
    let binary = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
    let mut release = release_view(&[APP], Some(binary))?;
    release.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{SECTION}").into_bytes(),
    );
    release
        .files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", "0.1.88").into_bytes());
    let files = expected_files(&release)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    assert!(
        text.contains("fetch --manifest-path"),
        "no private release fetch"
    );
    assert!(fetched, "no shape rendered a private fetch step");
    found.extend(leaks(files.iter().map(|(path, text)| {
        (format!("release renders {path}"), text.as_str())
    })));
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}

#[test]
fn no_checked_in_sample_or_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = files_below(&samples())?;
    paths.extend(files_below(&repository.join(".github/workflows"))?);
    assert!(!paths.is_empty(), "nothing to scan");
    let mut found = Vec::new();
    for path in paths {
        if carries_test_only_flag(&path, &read_text(&path)?) {
            found.push(path.display().to_string());
        }
    }
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}
