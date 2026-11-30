use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn write(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, text).unwrap();
}

fn member(root: &Path, name: &str, manifest_extra: &str, lib: &str) {
    write(
        root,
        &format!("{name}/Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n{manifest_extra}\n"),
    );
    write(root, &format!("{name}/src/lib.rs"), lib);
}

fn fixture(root: &Path) {
    write(
        root,
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"lib-a\",\"lib-b\",\"lib-d\",\"other\",\"leaf\",\"mid\",\"far\",\"devonly\",\"ren\"]\n",
    );
    member(root, "lib-a", "[features]\nx = []\n", "pub const X_ON: bool = cfg!(feature = \"x\");\n#[test] fn a_plain() {}\n#[cfg(feature = \"x\")]\n#[test] fn a_x_only() {}\n");
    member(root, "lib-b", "[features]\ny = []\n", "#[test] fn b_plain() {}\n#[cfg(feature = \"y\")]\n#[test] fn b_y_only() {}\n");
    member(root, "lib-d", "[features]\ndefault = [\"dflt\"]\ndflt = []\n", "#[test] fn d_plain() {}\n#[cfg(feature = \"dflt\")]\n#[test] fn d_dflt_only() {}\n");
    member(root, "other", "", "#[test] fn o_plain() {}\n");
    member(
        root,
        "leaf",
        "[features]\nwk = [\"lib-b?/y\"]\nstrong = [\"lib-b/y\"]\n\n[dependencies]\nlib-a = { path = \"../lib-a\" }\nlib-b = { path = \"../lib-b\", optional = true }\nlib-d = { path = \"../lib-d\", default-features = false }\n",
        "#[test] fn l_plain() { assert!(true); }\n",
    );
    member(root, "mid", "[dependencies]\nlib-a = { path = \"../lib-a\" }\n", "#[test] fn m_plain() {}\n");
    member(root, "far", "[dependencies]\nmid = { path = \"../mid\" }\n", "#[test] fn f_plain() {}\n");
    member(root, "devonly", "[dev-dependencies]\nlib-a = { path = \"../lib-a\" }\n", "#[test] fn v_plain() {}\n");
    member(root, "ren", "[dependencies]\nrename = { package = \"lib-a\", path = \"../lib-a\" }\n", "#[test] fn r_plain() {}\n");
    write(root, ".gitignore", "target\n");
    let git = |args: &[&str]| {
        let out = Command::new("git").current_dir(root).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}");
    };
    git(&["init", "-q"]);
    let lock = clean_command(root, "cargo").args(["generate-lockfile", "--offline"]).output().unwrap();
    assert!(lock.status.success(), "{}", String::from_utf8_lossy(&lock.stderr));
    git(&["add", "-A"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "f"]);
}

fn clean_command(root: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_clear().current_dir(root);
    for key in ["PATH", "HOME", "RUSTUP_HOME", "CARGO_HOME", "RUSTUP_TOOLCHAIN", "TMPDIR", "MISE_DATA_DIR", "MISE_CONFIG_DIR", "MISE_TRUSTED_CONFIG_PATHS"] {
        if let Ok(value) = std::env::var(key) {
            command.env(key, value);
        }
    }
    command
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_BUILD_JOBS", "2")
        .env("MBX_CACHE_DIR", root.join("mbx"));
    command
}

struct Run {
    code: Option<i32>,
    stderr: String,
    stdout: String,
    secs: f64,
}

fn cargo(root: &Path, args: &[&str]) -> Run {
    let mut command = clean_command(root, "cargo");
    command.args(args);
    exec(command)
}

fn exec(mut command: Command) -> Run {
    let start = Instant::now();
    let out = match command.output() {
        Ok(out) => out,
        Err(e) => {
            return Run { code: None, stderr: format!("SPAWN-ERROR {:?}: {e}", command.get_program()), stdout: String::new(), secs: start.elapsed().as_secs_f64() };
        }
    };
    Run {
        code: out.status.code(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        secs: start.elapsed().as_secs_f64(),
    }
}

fn tests_of(run: &Run) -> String {
    let mut names: Vec<&str> = run
        .stdout
        .lines()
        .filter_map(|line| line.split_whitespace().last())
        .collect();
    names.sort_unstable();
    names.join(",")
}

fn list(root: &Path, flags: &[&str]) -> Run {
    let mut args = vec!["nextest", "list", "--locked", "--offline", "--ignore-default-filter", "--message-format", "oneline"];
    args.extend_from_slice(flags);
    cargo(root, &args)
}

fn report(out: &mut String, id: &str, flags: &str, run: &Run) {
    let verdict = if run.code == Some(0) { "ACCEPTED" } else { "REFUSED" };
    let excerpt: String = run.stderr.lines().filter(|l| !l.trim().is_empty() && !l.contains("Compiling")).take(6).collect::<Vec<_>>().join(" | ");
    let excerpt: String = excerpt.chars().take(420).collect();
    let _ = writeln!(out, "{id}\t{verdict}\tcode={:?}\t{:.1}s\t{flags}\ttests=[{}]\tstderr=[{excerpt}]", run.code, run.secs, tests_of(run));
}

fn scratch(name: &str) -> PathBuf {
    let base = std::env::var("SPIKE_TMP").unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned());
    let dir = PathBuf::from(base).join(format!("{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn emit(name: &str, text: &str) {
    println!("{text}");
    if let Ok(dir) = std::env::var("SPIKE_OUT") {
        let tag = std::env::var("SPIKE_TAG").unwrap_or_default();
        fs::write(Path::new(&dir).join(format!("{name}.{tag}.tsv")), text).unwrap();
    }
}

#[test]
fn probes_c1_to_c10() {
    let root = scratch("probes");
    let started = Instant::now();
    fixture(&root);
    let mut out = String::new();
    let _ = writeln!(out, "fixture\t{:.1}s", started.elapsed().as_secs_f64());
    let probes: &[(&str, &[&str])] = &[
        ("c1", &["-p", "leaf", "--features", "x"]),
        ("c2", &["-p", "leaf", "--no-default-features", "--features", "lib-a/x"]),
        ("c3", &["-p", "far", "--no-default-features", "--features", "lib-a/x"]),
        ("c4", &["-p", "devonly", "--no-default-features", "--features", "lib-a/x"]),
        ("c5", &["-p", "lib-a", "-p", "other", "--features", "x"]),
        ("c5b", &["-p", "lib-a", "-p", "other", "--no-default-features", "--features", "lib-a/x"]),
        ("c6-rename", &["-p", "ren", "--no-default-features", "--features", "rename/x"]),
        ("c6-real", &["-p", "ren", "--no-default-features", "--features", "lib-a/x"]),
        ("c7", &["--workspace", "--features", "x"]),
        ("c7-all", &["--workspace", "--all-features"]),
        ("c7-nd", &["--workspace", "--no-default-features", "--features", "x"]),
        ("weak-off", &["-p", "leaf", "--no-default-features", "--features", "wk"]),
        ("weak-on", &["-p", "leaf", "--no-default-features", "--features", "wk,lib-b"]),
        ("strong", &["-p", "leaf", "--no-default-features", "--features", "strong"]),
        ("weak-qual", &["-p", "leaf", "--no-default-features", "--features", "leaf/wk"]),
        ("dfalse-plain", &["-p", "leaf"]),
        ("dfalse-nd", &["-p", "leaf", "--no-default-features"]),
        ("dfalse-ws-nd", &["--workspace", "--no-default-features"]),
        ("dfalse-ws", &["--workspace"]),
        ("dfalse-leaf+d", &["-p", "leaf", "-p", "lib-d", "--no-default-features"]),
    ];
    for (id, flags) in probes {
        let run = list(&root, flags);
        report(&mut out, id, &flags.join(" "), &run);
    }
    let run = cargo(&root, &["-Zfeature-unification", "metadata", "--format-version", "1", "--no-deps", "--offline"]);
    report(&mut out, "c8", "-Zfeature-unification metadata", &run);
    let run = cargo(&root, &["--config", "resolver.feature-unification=\"package\"", "metadata", "--format-version", "1", "--no-deps", "--offline"]);
    report(&mut out, "c8-config", "--config resolver.feature-unification=package", &run);
    let run = cargo(&root, &["--version"]);
    let _ = writeln!(out, "cargo --version\t{}", run.stdout.trim());
    let mut sh = clean_command(&root, "sh");
    sh.args(["-c", "type -a cargo; type -a cargo-nextest; type -a mbx"]);
    let run = exec(sh);
    let _ = writeln!(out, "c9-type\t{}{}", run.stdout.replace('\n', " | "), run.stderr.replace('\n', " | "));
    let mbx = root.join("mbx");
    let count = if mbx.exists() { walk(&mbx) } else { 0 };
    let _ = writeln!(out, "c9-mbx-entries\t{count}\texists={}", mbx.exists());
    let compile_time = env!("CARGO_BIN_EXE_velnor-ci");
    let runtime = std::env::var("NEXTEST_BIN_EXE_velnor-ci").ok();
    let _ = writeln!(out, "exe\tcompile_time={compile_time} exists={}\truntime_var={runtime:?}\tcurrent_exe={:?}", Path::new(compile_time).exists(), std::env::current_exe().ok());
    let nextest_env: Vec<String> = std::env::vars().filter(|(k, _)| k.starts_with("NEXTEST") || k.starts_with("CARGO")).map(|(k, v)| format!("{k}={v}")).collect();
    let _ = writeln!(out, "parent-env\t{}", nextest_env.join(" "));
    for (label, binary) in [("c10-compile_time", Some(compile_time.to_owned())), ("c10-runtime", runtime.clone())] {
        let Some(binary) = binary else { continue };
        let mut command = clean_command(&root, &binary);
        command.args(["lane-guard", "--features", "x", "--filter", "test(a_x_only)"]);
        let run = exec(command);
        let _ = writeln!(out, "{label}\tcode={:?}\t{:.1}s\tstdout=[{}]\tstderr=[{}]", run.code, run.secs, run.stdout.trim().replace('\n', " | "), run.stderr.lines().rev().take(4).collect::<Vec<_>>().join(" | ").chars().take(500).collect::<String>());
    }
    let mut command = clean_command(&root, compile_time);
    command.args(["lane-guard", "--features", "x", "--filter", "test(a_x_only)"]);
    command.env("NEXTEST_BIN_EXE_velnor-ci", "x");
    let _ = fs::remove_dir_all(&root);
    emit("probes", &out);
}

fn walk(path: &Path) -> usize {
    let mut count = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            count += 1;
            if entry.path().is_dir() {
                count += walk(&entry.path());
            }
        }
    }
    count
}

fn p2(mode: &str, extra: &[&str]) {
    let root = scratch(&format!("p2-{mode}"));
    let started = Instant::now();
    fixture(&root);
    let mut out = String::new();
    let narrowed: &[&[&str]] = &[&["-p", "lib-a"], &["-p", "leaf"], &["-p", "mid"], &["-p", "far"], &["-p", "devonly"], &["-p", "ren"], &["-p", "lib-d"]];
    let mut worst: f64 = 0.0;
    for (i, packages) in narrowed.iter().enumerate() {
        let flags: Vec<&str> = packages.iter().chain(extra.iter()).copied().collect();
        let run = list(&root, &flags);
        worst = worst.max(run.secs);
        report(&mut out, &format!("p2-{mode}-n{i}"), &flags.join(" "), &run);
    }
    for (i, prefix) in [vec!["--workspace"], vec!["--workspace", "--features", "x"]].iter().enumerate() {
        let flags: Vec<&str> = prefix.iter().chain(extra.iter().filter(|f| **f != "lib-a/x")).copied().collect();
        let run = list(&root, &flags);
        report(&mut out, &format!("p2-{mode}-w{i}"), &flags.join(" "), &run);
    }
    let _ = writeln!(out, "p2-{mode}-total\t{:.1}s\tworst-single-list={worst:.1}s", started.elapsed().as_secs_f64());
    let _ = fs::remove_dir_all(&root);
    emit(&format!("p2_{mode}"), &out);
}

#[test]
fn p2_plain() {
    p2("plain", &[]);
}

#[test]
fn p2_all() {
    p2("all", &["--all-features"]);
}

#[test]
fn p2_nodefault() {
    p2("nodefault", &["--no-default-features", "--features", "lib-a/x"]);
}
