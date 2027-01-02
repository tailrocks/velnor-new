// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use velnor_model::{RepoPath, RepoView};

use super::{accepted, refused, refused_in, scratch, verdict};

type TestResult = Result<(), Box<dyn Error>>;

pub(super) fn hk_refusal(name: &str, content: &str) -> Result<String, Box<dyn Error>> {
    let root = scratch(name);
    let mut repo = RepoView::default();
    repo.tracked_paths.insert(RepoPath::new("hk.pkl")?);
    fs::write(root.path().join("hk.pkl"), content)?;
    refused_in(root.path(), &repo)
}

pub(super) fn hk_accepted(name: &str, content: &str) -> TestResult {
    let root = scratch(name);
    let mut repo = RepoView::default();
    repo.tracked_paths.insert(RepoPath::new("hk.pkl")?);
    fs::write(root.path().join("hk.pkl"), content)?;
    if let Err(error) = verdict(root.path(), &repo) {
        return Err(format!("{content}: {error}").into());
    }
    Ok(())
}

pub(super) fn declaration(command: &str) -> String {
    format!(
        "hooks {{\n  [\"security-audit\"] {{\n    steps {{\n      [\"gitleaks-history\"] {{ check = \"{command}\" }}\n    }}\n  }}\n}}\n"
    )
}

pub(super) fn workflow_run(run: &str) -> String {
    let lines: Vec<String> = run
        .lines()
        .map(|line| format!("          {line}"))
        .collect();
    format!(
        "jobs:\n  scan:\n    timeout-minutes: 10\n    steps:\n      - run: |\n{}\n",
        lines.join("\n")
    )
}

#[test]
fn hk_pkl_real_declarations_require_ignore_gitleaks_allow() -> TestResult {
    for command in [
        "gitleaks git . --redact --config .gitleaks.toml",
        "gitleaks git . --diff HEAD~1 --ignore-gitleaks-allow",
        "gitleaks git . --staged --ignore-gitleaks-allow",
        "gitleaks git . --pre-commit --ignore-gitleaks-allow",
        "gitleaks git . --ignore-gitleaks-allow=false",
        "gitleaks git . --ignore-gitleaks-allow=F",
        "gitleaks git . --ignore-gitleaks-allow=f",
        "gitleaks git . --ignore-gitleaks-allow=0",
        "gitleaks git . --ignore-gitleaks-allow --ignore-gitleaks-allow=false",
        "gitleaks git . --log-opts --ignore-gitleaks-allow",
        "gitleaks git . && gitleaks dir .",
    ] {
        let content = declaration(command);
        assert!(
            hk_refusal("hk-declaration", &content)?.contains("gitleaks"),
            "{command}"
        );
    }
    let multiline = "hooks {\n  [\"security-audit\"] {\n    steps {\n      [\"gitleaks-history\"] {\n        check = \"\"\"\n          gitleaks git . --redact\n        \"\"\"\n      }\n    }\n  }\n}\n";
    assert!(hk_refusal("hk-multiline", multiline)?.contains("gitleaks"));
    let assigned = "hooks {\n  [\"security-audit\"] {\n    steps {\n      [\"gitleaks-history\"] {\n        check =\n          \"gitleaks git . --redact\"\n      }\n    }\n  }\n}\n";
    assert!(hk_refusal("hk-assigned", assigned)?.contains("gitleaks"));
    Ok(())
}

#[test]
fn hk_pkl_wrapped_gitleaks_scans_are_refused() -> TestResult {
    for command in [
        "mise exec -- gitleaks git . --redact",
        "sudo gitleaks git .",
        "if gitleaks git .; then echo ok; fi",
        "bash -c 'gitleaks git .'",
        "A=1 gitleaks git .",
        "env A=1 gitleaks git .",
        "sh -c \\\"gitleaks dir .\\\"",
        "bash -c 'mise exec -- gitleaks git .'",
        "zsh -c 'gitleaks dir .'",
        "mise exec -- bash -c 'gitleaks git .'",
        "su -c 'gitleaks git .'",
    ] {
        let content = declaration(command);
        match hk_refusal("hk-wrapped", &content) {
            Ok(error) if error.contains("gitleaks") => {}
            Ok(error) => return Err(format!("{command}: {error}").into()),
            Err(error) => return Err(format!("{command}: {error}").into()),
        }
    }
    Ok(())
}

#[test]
fn hk_pkl_hardened_declarations_are_accepted() -> TestResult {
    for content in [
        declaration(
            "gitleaks git . --redact --no-banner --ignore-gitleaks-allow --config .gitleaks.toml",
        ),
        declaration("gitleaks git . --ignore-gitleaks-allow=true"),
        declaration("gitleaks git . --ignore-gitleaks-allow=1"),
        declaration("mise exec -- gitleaks git . --ignore-gitleaks-allow"),
        declaration("bash -c 'gitleaks git . --ignore-gitleaks-allow'"),
        "hooks {\n  [\"security-audit\"] {\n    steps {\n      [\"gitleaks-history\"] {\n        check = \"\"\"\n          gitleaks git . --redact --ignore-gitleaks-allow\n        \"\"\"\n      }\n    }\n  }\n}\n"
            .to_owned(),
    ] {
        hk_accepted("hk-hardened", &content)?;
    }
    Ok(())
}

#[test]
fn workflow_wrapped_gitleaks_scans_are_refused() -> TestResult {
    for run in [
        "mise exec -- gitleaks git .",
        "sudo gitleaks git .",
        "if gitleaks git .; then echo ok; fi",
        "bash -c 'gitleaks git .'",
        "A=1 gitleaks git .",
        "gitleaks git . --ignore-gitleaks-allow=F",
        "gitleaks git . --ignore-gitleaks-allow=f",
        "gitleaks git . --ignore-gitleaks-allow=0",
        "gitleaks git . --ignore-gitleaks-allow --ignore-gitleaks-allow=false",
        "gitleaks git . --staged --ignore-gitleaks-allow",
        "gitleaks git . --log-opts --ignore-gitleaks-allow",
        "gitleaks git . # --ignore-gitleaks-allow",
        "gitleaks file .",
        "gitleaks --max-target-megabytes 5 git .",
        "`gitleaks git .`",
        "$(gitleaks git .)",
        "eval 'gitleaks git .'",
        "mise exec -- bash -c 'gitleaks git .'",
        "sudo -u git gitleaks git .",
        "bash -c 'gitleaks git .; echo https://example.com'",
        "bash -c \"echo https://example.com; gitleaks git .\"",
        "sh -c \"http://x && gitleaks git .\"",
        "eval 'echo https://x; gitleaks git .'",
        "bash -c 'gitleaks git . & https://x'",
    ] {
        let workflow = workflow_run(run);
        let error = refused(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
        assert!(error.contains("gitleaks") && error.contains("job scan"), "{run}");
    }
    for run in [
        "gitleaks git . --ignore-gitleaks-allow",
        "gitleaks file . --ignore-gitleaks-allow",
        "gitleaks git . --ignore-gitleaks-allow=true",
        "mise exec -- gitleaks git . --ignore-gitleaks-allow",
        "bash -c 'gitleaks git . --ignore-gitleaks-allow'",
        "gitleaks version",
    ] {
        let workflow = workflow_run(run);
        accepted(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
    }
    Ok(())
}

#[test]
fn workflow_gitleaks_arguments_and_wrapped_benign_commands_are_accepted() -> TestResult {
    for run in [
        "curl --fail --location --silent --show-error https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz --output /tmp/gitleaks.tar.gz",
        "gh release download v8.30.1 --repo gitleaks/gitleaks --pattern gitleaks_8.30.1_linux_x64.tar.gz --dir /tmp/gitleaks-bin",
        "curl -fsSL -o /usr/local/bin/gitleaks https://github.com/gitleaks/gitleaks/releases/latest/download/gitleaks",
        "git clone --depth 1 https://github.com/gitleaks/gitleaks.git /tmp/gitleaks-src",
        "gh api repos/gitleaks/gitleaks/releases/latest",
        "tar -xzf /tmp/gitleaks_8.30.1_linux_x64.tar.gz -C /tmp/gitleaks-bin",
        "cat /etc/gitleaks/config.toml",
        "ls /var/lib/gitleaks/cache",
        "echo https://github.com/gitleaks/gitleaks/releases/latest",
        "bash -c 'curl --fail --location https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz --output /tmp/gitleaks.tar.gz'",
        "mise exec -- gh release download v8.30.1 --repo gitleaks/gitleaks --pattern gitleaks_8.30.1_linux_x64.tar.gz --dir /tmp/gitleaks-bin",
        "gh release download v8.30.1 --repo=gitleaks/gitleaks --pattern=gitleaks_8.30.1_linux_x64.tar.gz --dir=/tmp/gitleaks-bin",
        "mise install gitleaks@8.30.1",
        "# gitleaks git .",
        "echo gitleaks git .",
        "echo \"run gitleaks git .\"",
        "printf '%s\\n' 'gitleaks git .'",
        "grep gitleaks file",
        "cat gitleaks file",
        "gh pr comment --body \"run gitleaks git . to scan\"",
        "gh issue create --title 'run gitleaks git .' --label extension",
        "git log -S'gitleaks git .'",
        "git log -G'gitleaks git .'",
        "git log -e'gitleaks git .'",
        "rg -e'gitleaks git .' file",
        "git log -n'gitleaks git .'",
        "echo 'gitleaks git .' | cat",
        "echo 'gitleaks git .' | sort",
        "echo 'gitleaks git .' | grep -E '(foo|bar)'",
        "echo 'gitleaks git .' | cat \"${HOME}/x\"",
        "echo 'gitleaks git .' | jq '{a: .}'",
        "echo 'gitleaks git .' | # comment\ncat",
        "echo 'gitleaks git .' 2>&1",
        "2>&1 echo 'gitleaks git .'",
        "env -S 'echo gitleaks git .'",
        "curl \"https://example.com/search?q=gitleaks&page=2\"",
        "curl \"https://example.com/search?q=gitleaks&raw\"",
        "curl \"https://example.com/a;b?q=gitleaks\"",
        "echo $'x\\'; gitleaks git .'",
        "echo $'gitleaks\\x20git\\x20.'",
        "rm /tmp/gitleaks*.tar.gz",
        "cat \"/opt/gitleaks[1]/config.toml\"",
        "docker pull zricethezav/gitleaks:v8.30.1",
        "docker tag zricethezav/gitleaks:latest local/gitleaks:latest",
    ] {
        let workflow = workflow_run(run);
        accepted(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
    }
    hk_accepted(
        "hk-download",
        &declaration(
            "curl --fail --location https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz --output /tmp/gitleaks.tar.gz",
        ),
    )?;
    Ok(())
}

#[test]
fn workflow_nested_gitleaks_scripts_and_wrappers_are_refused() -> TestResult {
    for run in [
        "zsh -c 'gitleaks git .'",
        "dash -c 'gitleaks git .'",
        "sh -lc 'gitleaks git .'",
        "bash -c 'mise exec -- gitleaks git .'",
        "sudo -u git bash -c 'gitleaks git .'",
        "bash -c 'bash -c \"gitleaks git .\"'",
        "timeout 30 gitleaks git .",
        "xargs gitleaks git .",
        "su -c 'gitleaks git .'",
        "watch gitleaks git .",
        "find . -exec gitleaks git . \\;",
        "/usr/bin/gitleaks git .",
        "mise x -- gitleaks git .",
        "env -S 'gitleaks git .'",
        "sudo env -S 'gitleaks git .'",
        "flock /tmp/lock gitleaks git .",
        "trap 'gitleaks git .' EXIT",
        "docker run zricethezav/gitleaks git .",
        "fish -c 'gitleaks git .'",
        "pwsh -Command 'gitleaks git .'",
        "python -c 'import os; os.system(\"gitleaks git .\")'",
        "sudo -uroot gitleaks git .",
        "sudo -uubuntu gitleaks git .",
        "timeout -k1s 30 gitleaks git .",
        "xargs -Ibin gitleaks git .",
        "sudo -B gitleaks git .",
        "sudo --user root gitleaks git .",
        "parallel -j 4 gitleaks git . ::: .",
        "parallel --jobs 4 gitleaks git . ::: .",
        "stdbuf --output L gitleaks git .",
        "mise -E prod exec -- gitleaks git .",
        "bash -c -e 'gitleaks git .'",
        "bash -c -- 'gitleaks git .'",
        "sh -cu -c 'gitleaks git .'",
        "mise exec -c 'gitleaks git .'",
        "mise x --command 'gitleaks git .'",
        "mise x --command='gitleaks git .'",
        "env -C /tmp gitleaks git .",
        "env --chdir /tmp gitleaks git .",
        "env -S 'sh -c' 'gitleaks git .'",
        "sudo env -S 'sh -c' 'gitleaks git .'",
        "( gitleaks git . )",
        "true & gitleaks git .",
        "foo |& gitleaks git .",
        "case foo in foo) gitleaks git . ;; esac",
        "watch -x bash -c 'gitleaks git .'",
        "docker run --rm ghcr.io/gitleaks/gitleaks:latest git .",
        "docker run --rm ghcr.io/gitleaks/gitleaks@sha256:abcd detect --source .",
        "docker run --rm zricethezav/gitleaks:v8.30.1 git .",
        "docker run --rm gitleaks:latest git .",
        "podman run --rm ghcr.io/gitleaks/gitleaks:latest dir .",
        "bash -c'gitleaks git .'",
        "sh -c'gitleaks git .'",
        "su -c'gitleaks git .'",
        "env -S'gitleaks git .'",
        "mise exec -c'gitleaks git .'",
        "pwsh -Command'gitleaks git .'",
        "cat <(gitleaks git .)",
        "echo \"$(gitleaks git .)\"",
        "gh alias set g '!gitleaks git .'",
        "gh extension exec x 'gitleaks git .'",
        "gh ext exec x 'gitleaks git .'",
        "gh ext exec x gitleaks git .",
        "echo gitleaks git . | sh",
        "echo 'gitleaks git .' | sh",
        "echo 'gitleaks git .' | bash",
        "printf 'gitleaks git .' | bash",
        "cat <<< 'gitleaks git .' | sh",
        "echo 'gitleaks git .' | xargs sh -c",
        "echo gitleaks git . | env sh",
        "echo 'gitleaks git .' | tee /tmp/scan.txt | sh",
        "echo 'gitleaks git .' > /tmp/scan.sh && sh /tmp/scan.sh",
        "env -S 'echo gitleaks git .' | sh",
        "bash -c 'echo gitleaks git . | sh'",
        "echo \"$(echo \\) ; gitleaks git .)\"",
        "echo \"$(echo ')' ; gitleaks git .)\"",
        "echo \"$(echo ')'; gitleaks git .)\"",
        "{gitleaks,} git .",
        "gitleaks* git .",
        "/tmp/gitleaks/bin/gitleaks* git .",
        "env gitleaks* git .",
        "sudo gitleaks* git .",
    ] {
        let workflow = workflow_run(run);
        let error = refused(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
        assert!(error.contains("gitleaks"), "{run}: {error}");
        assert!(error.contains("job scan"), "{run}: {error}");
    }
    Ok(())
}

#[test]
fn workflow_gitleaks_asset_execution_and_parsing_edges_are_refused() -> TestResult {
    for run in [
        "gitleaks.exe git .",
        "echo \"$(gitleaks.exe git .)\"",
        "echo 'gitleaks git .' | 2>/dev/null sh",
        "echo 'gitleaks git .' | (sh)",
        "echo 'gitleaks git .' | ( sh )",
        "echo 'gitleaks git .' | (cat </dev/null; sh)",
        "echo 'gitleaks git .' | (cat /dev/null; sh)",
        "echo 'gitleaks git .' | (head -n0; sh)",
        "echo 'gitleaks git .' | { sh; }",
        "echo 'gitleaks git .' | cat $(sh)",
        "echo 'gitleaks git .' | cat <(sh)",
        "echo 'gitleaks git .' | cat `sh`",
        "echo 'gitleaks git .' | VAR=$(sh) cat",
        "echo 'gitleaks git .' | grep -f <(sh)",
        "echo 'gitleaks git .' | X=$'a\\'' cat - | sh",
        "echo 'gitleaks git .' | cat - $'a\\'' | sh",
        "X=$'a\\'' echo 'gitleaks git .' > /tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | # comment\nsh",
        "echo 'gitleaks git .' | sort -o /tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | sort --output /tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | sort --output=/tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | sort --compress-program=sh",
        "echo 'gitleaks git .' | sort --out=/tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | sort --out /tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | sort --compress=sh",
        "echo 'gitleaks git .' | sort --comp=sh",
        "printf 'gitleaks git .\\n%.0s' {1..2000} | sort -S 1K --compress-program=sh",
        "printf 'gitleaks git .\\n%.0s' {1..2000} | sort -S 1K --compress=sh",
        "printf 'gitleaks git .\\n' | sort -o /tmp/scan.sh && sh /tmp/scan.sh",
        "echo 'gitleaks git .' | base64 -o /tmp/scan.txt && sh /tmp/scan.txt",
        "exec 3>/tmp/scan.sh; echo 'gitleaks git .' >&3; sh /tmp/scan.sh",
        "exec 1>/tmp/scan.sh; echo 'gitleaks git .' >&1; sh /tmp/scan.sh",
        "echo 'gitleaks git .' > /dev/fd/3",
        "exec 3>/tmp/scan.sh; echo 'gitleaks git .' > /dev/fd/3; sh /tmp/scan.sh",
        "echo 'gitleaks git .' | ssh host sh",
        "echo 'gitleaks git .' | mksh",
        "echo 'gitleaks git .' | csh",
        "echo 'gitleaks git .' | php",
        "echo 'gitleaks git .' | docker run --rm -i alpine sh",
        "tee /tmp/scan.sh <<< 'gitleaks git .' && sh /tmp/scan.sh",
        "cp /dev/stdin /tmp/scan.sh <<< 'gitleaks git .' && sh /tmp/scan.sh",
        "echo 'gitleaks git .' |\nsh",
        "echo 'gitleaks git .' |&\nbash -s",
        "echo 'gitleaks git .' | \n bash -s",
        "echo \\>& gitleaks git .",
        "echo a\\<& gitleaks git .",
        "echo $(echo 'gitleaks git .' | sh)",
        "echo $(printf 'gitleaks git .\\n' | sh)",
        "echo `echo gitleaks git . | sh`",
        "env -C /tmp -S'gitleaks git .'",
        "env --chdir /tmp -S'gitleaks git .'",
        "env --block-signal -S'gitleaks git .'",
        "env -S $'gitleaks\\x20git\\x20.'",
        "env -S $'gitleaks\\cIgit\\cI.'",
        "docker run --rm --entrypoint sh ghcr.io/gitleaks/gitleaks:latest -c 'gitleaks git .'",
        "sudo -u gitleaks sh -c 'gitleaks git .'",
        "echo $'a\\''; gitleaks git .",
        "pwsh -c'gitleaks git .'",
        "powershell -command'gitleaks git .'",
    ] {
        let workflow = workflow_run(run);
        let error = refused(&[(".github/workflows/ci.yml", &workflow)])
            .map_err(|error| format!("{run}: {error}"))?;
        assert!(error.contains("gitleaks"), "{run}: {error}");
        assert!(error.contains("job scan"), "{run}: {error}");
    }
    Ok(())
}
