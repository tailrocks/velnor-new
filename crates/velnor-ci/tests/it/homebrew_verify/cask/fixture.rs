// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::json;
use velnor_release::homebrew::{
    Archive, CaskMetadata, FormulaVersion, ReleaseFacts, Version, render_cask,
};
use velnor_release::{CaskConfig, ReleaseTarget, TapRepo, parse_config};
use velnor_test_support::ScratchDir;

use crate::homebrew_update::cli_server::{
    GH_VERSION, Reply, Routes, Server, TOKEN, add_raw, start, write_mise_shim,
};
use crate::homebrew_update::world::{COMMIT, SUMS_ID, sha256_hex};
use crate::io::Repo;
use crate::support::fresh_dir;

pub(super) const CASK_WIDGET: &str = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Widget app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-{{ version }}-arm64.dmg\"\n";
pub(super) const CASK_PEER: &str = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\nconflicts_with = [\"widget-beta\"]\ndesc = \"Widget app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-{{ version }}-arm64.dmg\"\n\n[[cask]]\nname = \"widget-beta\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\nconflicts_with = [\"widget\"]\ndesc = \"Widget beta\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-beta-{{ version }}-arm64.dmg\"\n";

pub(super) fn dmg(payload_len: usize) -> Vec<u8> {
    let data_len = payload_len.max(512);
    let sectors = (data_len as u64).div_ceil(512);
    let mut mish = vec![0_u8; 204 + 40];
    mish[0..4].copy_from_slice(b"mish");
    mish[4..8].copy_from_slice(&1_u32.to_be_bytes());
    mish[16..24].copy_from_slice(&sectors.to_be_bytes());
    mish[200..204].copy_from_slice(&1_u32.to_be_bytes());
    mish[204..208].copy_from_slice(&1_u32.to_be_bytes());
    mish[220..228].copy_from_slice(&sectors.to_be_bytes());
    mish[236..244].copy_from_slice(&(data_len as u64).to_be_bytes());
    let b64 = STANDARD.encode(&mish);
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict><key>resource-fork</key><dict><key>blkx</key><array><dict><key>Data</key><data>{b64}</data></dict></array></dict></dict>\n</plist>\n"
    );
    let xml_bytes = xml.as_bytes();
    let mut out = vec![0_u8; data_len + xml_bytes.len() + 512];
    out[data_len..data_len + xml_bytes.len()].copy_from_slice(xml_bytes);
    let trailer = data_len + xml_bytes.len();
    out[trailer..trailer + 4].copy_from_slice(b"koly");
    out[trailer + 4..trailer + 8].copy_from_slice(&4_u32.to_be_bytes());
    out[trailer + 8..trailer + 12].copy_from_slice(&512_u32.to_be_bytes());
    out[trailer + 32..trailer + 40].copy_from_slice(&(data_len as u64).to_be_bytes());
    out[trailer + 216..trailer + 224].copy_from_slice(&(data_len as u64).to_be_bytes());
    out[trailer + 224..trailer + 232].copy_from_slice(&(xml_bytes.len() as u64).to_be_bytes());
    out
}

pub(super) fn cask_doc(body: &str) -> String {
    format!("schema = 1\nbot_app = \"acme-tap-bot\"\n\n{body}")
}

pub(super) fn render_for_cask(
    cask: &CaskConfig,
    tag: &str,
    version: &str,
    payload: &[u8],
) -> String {
    let tap = TapRepo::parse("acme/homebrew-tools").unwrap_or_else(|| unreachable!());
    let ver = Version::parse(version).unwrap_or_else(|| unreachable!());
    let asset = velnor_release::homebrew::expand_asset_template(
        &cask.assets[&ReleaseTarget::MacosArm64],
        &ver,
    );
    let facts = ReleaseFacts {
        tag: tag.to_owned(),
        commit: String::new(),
        version: FormulaVersion::Stable(ver),
        archives: BTreeMap::from([(
            ReleaseTarget::MacosArm64,
            Archive {
                name: asset,
                sha256: sha256_hex(payload),
            },
        )]),
    };
    let meta = CaskMetadata {
        description: "Widget app".to_owned(),
        homepage: "https://acme.example".to_owned(),
    };
    render_cask(cask, &tap, &facts, &meta).unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) struct CaskVerifyHarness {
    _scratch: ScratchDir,
    root: PathBuf,
    pub(super) repo: Repo,
    taps: PathBuf,
    output: PathBuf,
    record: PathBuf,
    shim_dir: PathBuf,
    server: Server,
}

impl CaskVerifyHarness {
    pub(super) fn new(
        name: &str,
        toml: &str,
        tag: &str,
        version: &str,
    ) -> (Self, CaskConfig, Vec<u8>) {
        let scratch = fresh_dir("velnor-ci-verify-cask", name);
        let root = fs::canonicalize(&*scratch).unwrap_or_else(|e| unreachable!("{e}"));
        let shim_dir = root.join("shim");
        fs::create_dir_all(&shim_dir).unwrap_or_else(|e| unreachable!("{e}"));
        let cask = parse_config(toml)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .casks
            .swap_remove(0);
        let payload = dmg(1024);
        let ver = Version::parse(version).unwrap_or_else(|| unreachable!());
        let asset = velnor_release::homebrew::expand_asset_template(
            &cask.assets[&ReleaseTarget::MacosArm64],
            &ver,
        );
        let sums = format!("{}  {asset}\n", sha256_hex(&payload));
        let mut routes = Routes::new();
        let release = serde_json::json!({
            "tag_name": tag,
            "name": tag,
            "draft": false,
            "prerelease": false,
            "assets": [
                {"id": SUMS_ID, "name": "SHA256SUMS"},
                {"id": 20, "name": asset},
            ],
        });
        add_raw(
            &mut routes,
            &format!("/repos/{}/releases/tags/{tag}", cask.source),
            &release.to_string(),
            false,
        );
        add_raw(
            &mut routes,
            &format!("/repos/{}/git/ref/tags/{tag}", cask.source),
            &serde_json::json!({"object": {"type": "commit", "sha": COMMIT}}).to_string(),
            false,
        );
        routes.insert(
            format!("/repos/{}/releases/assets/{SUMS_ID}", cask.source),
            Reply {
                body: sums.into_bytes(),
                link_next: false,
            },
        );
        routes.insert(
            format!("/repos/{}/releases/assets/20", cask.source),
            Reply {
                body: payload.clone(),
                link_next: false,
            },
        );
        let server = start(routes);
        let shim_log = root.join("shim.log");
        write_mise_shim(
            &shim_dir,
            &shim_log,
            "",
            &format!("{}={tag} acme/widget=refs/tags/{tag}", cask.source),
            COMMIT,
        );
        let repo = Repo::new_under(&root, "repo");
        (
            Self {
                _scratch: scratch,
                taps: root.join("taps"),
                output: root.join("github-output.txt"),
                record: root.join("detect-record.json"),
                shim_dir,
                server,
                repo,
                root,
            },
            cask,
            payload,
        )
    }

    pub(super) fn write_base_and_merge(
        &self,
        base_files: &[(&str, &str)],
        head_edit: impl FnOnce(&Repo),
        head_ref: &str,
    ) -> (PathBuf, String) {
        for (path, text) in base_files {
            self.repo.write(path, text);
        }
        self.repo.commit();
        let base_sha = rev_head(self.repo.root());
        self.repo.git(&["checkout", "--quiet", "-b", head_ref]);
        head_edit(&self.repo);
        self.repo.commit();
        let pr_head_sha = rev_head(self.repo.root());
        self.repo
            .git(&["checkout", "--quiet", "-b", "merge", &base_sha]);
        self.repo.git(&[
            "-c",
            "user.name=lab",
            "-c",
            "user.email=lab@example.com",
            "-c",
            "commit.gpgsign=false",
            "merge",
            "--no-ff",
            "--no-commit",
            head_ref,
        ]);
        self.repo.commit();
        let event_path = self.root.join("event.json");
        let payload = json!({
            "pull_request": {
                "base": { "sha": base_sha },
                "head": {
                    "ref": head_ref,
                    "sha": pr_head_sha,
                    "repo": { "full_name": "acme/homebrew-tools" }
                }
            }
        })
        .to_string();
        fs::write(&event_path, payload).unwrap_or_else(|e| unreachable!("{e}"));
        (event_path, rev_head(self.repo.root()))
    }

    pub(super) fn run_verify(
        &self,
        event_path: &Path,
        gated_formulas: &str,
        gated_casks: &str,
    ) -> Output {
        fs::write(&self.output, "").unwrap_or_else(|e| unreachable!("{e}"));
        let path_var = format!(
            "{}:{}",
            self.shim_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        cmd.args([
            "homebrew",
            "verify",
            "--gated",
            gated_formulas,
            "--gated-casks",
            gated_casks,
            "--stage-taps-under",
        ])
        .arg(&self.taps)
        .arg("--detect-record")
        .arg(&self.record)
        .current_dir(self.repo.root())
        .env_clear()
        .env("PATH", path_var)
        .env("RUNNER_TEMP", &self.root)
        .env("GITHUB_REPOSITORY", "acme/homebrew-tools")
        .env("GITHUB_TOKEN", TOKEN)
        .env("GITHUB_API_URL", &self.server.api)
        .env("GITHUB_EVENT_PATH", event_path)
        .env("GITHUB_OUTPUT", &self.output)
        .env("VELNOR_GH_VERSION", GH_VERSION);
        cmd.output().unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(super) fn outputs(&self) -> String {
        fs::read_to_string(&self.output).unwrap_or_default()
    }

    pub(super) fn staged_tap(&self) -> PathBuf {
        self.taps.join("acme/homebrew-tools")
    }

    pub(super) fn record_path(&self) -> &Path {
        &self.record
    }
}

fn rev_head(repo_dir: &Path) -> String {
    let out = Command::new("git")
        .args(["-C", &repo_dir.to_string_lossy(), "rev-parse", "HEAD"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}
