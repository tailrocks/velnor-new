// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use velnor_gen::GenerateError;
use velnor_model::RepoPath;
use velnor_rust::CONFIG_PATH;

use crate::facts::TestResult;
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::release_family_fixture::{generate, tools_like};
use crate::release_fixture::{APP, Root, TOOLS, below_app_mint, release_view};
use crate::release_unguarded::expected_release;
use crate::step_refs_shapes::{Keys, Rendered, Shape, sweep_shapes};
use crate::step_refs_sweep::pinned;

const BINARY: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
const FAMILY: &str = "family_tag = \"tools-v{{ version }}\"\nroots = [\".\", \"tools\"]\n";
const VERSIONED_BINARIES: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\nasset_name = \"app-{{ version }}-{{ platform }}\"\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\"]\nasset_name = \"tools-{{ version }}-{{ platform }}\"\n";
const FAMILY_BINARIES: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\"]\n";

struct Release {
    label: &'static str,
    keys: Keys,
    roots: &'static [Root],
    toml: String,
    rust_ci: Option<String>,
}

fn release(label: &'static str, keys: Keys, release: impl Into<String>) -> Release {
    Release {
        label,
        keys,
        roots: &[APP],
        toml: release.into(),
        rust_ci: None,
    }
}

fn release_shapes() -> Vec<Release> {
    let binary = |extra: &str| {
        format!("[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n{extra}")
    };
    let check = |extra: &str| format!("{BINARY}[[checks]]\n{extra}");
    let mut private = release(
        "private binary",
        &["private_sources"],
        "[[binaries]]\npackage = \"app\"\n",
    );
    private.rust_ci = Some(format!("full_run = \"off\"\n{HANDOFF_SECTION}"));
    let mut two_roots = release(
        "after ordering",
        &["after", "roots"],
        "roots = [\".\", \"tools\"]\nafter = [\"CI\", \"Lint\"]\n",
    );
    two_roots.roots = &[APP, TOOLS];
    let mut shapes = vec![
        release(
            "pr-only checks",
            &["pr_only_checks"],
            "pr_only_checks = [\"DCO\"]\n",
        ),
        release(
            "raw format",
            &["binaries.format"],
            "[[binaries]]\npackage = \"app\"\nformat = \"raw\"\n",
        ),
        release(
            "versioned asset name",
            &["binaries.asset_name"],
            "[[binaries]]\npackage = \"app\"\nasset_name = \"app-{{ version }}-{{ platform }}\"\n",
        ),
        release(
            "attested versioned asset name",
            &["binaries.asset_name", "binaries.attest"],
            "[[binaries]]\npackage = \"app\"\nasset_name = \"app-{{ version }}-{{ platform }}\"\nattest = true\n",
        ),
        release(
            "release profile",
            &["binaries.profile"],
            binary("profile = \"release\"\n"),
        ),
        release(
            "bins and include",
            &["binaries.bins", "binaries.include"],
            binary("bins = [{ bin = \"rg\" }]\ninclude = [\"LICENSE\"]\n"),
        ),
        release(
            "smoke, target, commit file and checksum files",
            &[
                "binaries.smoke",
                "binaries.target",
                "binaries.commit_file",
                "binaries.checksum_files",
            ],
            binary(
                "smoke = true\ntarget = \"gnu\"\ncommit_file = true\nchecksum_files = \"sha256\"\n",
            ),
        ),
        release(
            "member digests",
            &["binaries.member_digests", "binaries.bins"],
            binary("attest = true\nmember_digests = \"sha256\"\nbins = [{ bin = \"rg\" }]\n"),
        ),
        release(
            "check",
            &[
                "checks",
                "checks.name",
                "checks.run",
                "checks.runs_on",
                "checks.timeout_minutes",
                "checks.permissions",
            ],
            "[[checks]]\nname = \"Lint the repository\"\nrun = \"bash scripts/lint.sh\"\nruns_on = \"ubuntu-26.04\"\ntimeout_minutes = 10\n[checks.permissions]\nactions = \"read\"\n",
        ),
        release(
            "check consuming an artifact",
            &["checks.artifacts", "checks.before"],
            check(
                "name = \"Qualify linux\"\nrun = \"bash scripts/qualify.sh\"\nbefore = \"publish\"\nartifacts = [\"app-linux-x64\"]\n",
            ),
        ),
        release(
            "check needs",
            &["checks.needs"],
            check(
                "name = \"one\"\nrun = \"bash a.sh\"\n[[checks]]\nname = \"two\"\nrun = \"bash b.sh\"\nneeds = [\"one\"]\n",
            ),
        ),
        private,
        two_roots,
    ];
    shapes.extend(tap_cask_shapes());
    shapes
}

fn tap_cask_shapes() -> Vec<Release> {
    vec![
        release(
            "cask tap",
            &["tap", "tap.casks"],
            "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"app-cask\"]\n",
        ),
        release(
            "preview cask tap",
            &["tap", "tap.casks", "preview"],
            "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\nkeep = 5\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"app-cask\"]\n",
        ),
        release(
            "mixed formula and cask tap",
            &["tap", "tap.formulas", "tap.casks", "preview"],
            "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\nkeep = 5\n[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"app\"]\ncasks = [\"app-cask\"]\n",
        ),
    ]
}

impl Shape for Release {
    fn label(&self) -> &'static str {
        self.label
    }

    fn keys(&self) -> Keys {
        self.keys
    }

    fn render(&self, patch: u64) -> Result<Option<Rendered>, Box<dyn Error>> {
        let mut repo = release_view(self.roots, Some(&self.toml))?;
        if self.toml.contains("family_tag") {
            let plz_path = RepoPath::new("release-plz.toml")?;
            let text = String::from_utf8(repo.files.get(&plz_path).cloned().unwrap_or_default())?;
            repo.files.insert(
                plz_path,
                text.replacen("name = \"app\"\n", "name = \"app\"\nrelease = false\n", 1)
                    .into_bytes(),
            );
        }
        if let Some(config) = &self.rust_ci {
            repo.files.insert(CONFIG_PATH, config.as_bytes().to_vec());
        }
        let effective = pinned(&mut repo, patch)?;
        match expected_release(&repo) {
            Err(
                GenerateError::MachoHelperTooOld(_)
                | GenerateError::PrivateSourcesHelperTooOld(_)
                | GenerateError::PreflightAppHelperTooOld(_),
            ) => Ok(None),
            Err(error) if below_app_mint(&error) => Ok(None),
            other => Ok(Some((effective, other?))),
        }
    }
}

#[test]
fn every_steps_reference_in_a_release_shape_names_a_step_of_its_own_job() -> TestResult {
    sweep_shapes(&release_shapes())
}

struct Family {
    label: &'static str,
    keys: Keys,
    config: String,
}

fn family(label: &'static str, keys: Keys, config: String) -> Family {
    Family {
        label,
        keys,
        config,
    }
}

const FAMILY_BASE: Keys = &[
    "roots",
    "family_tag",
    "binaries.package",
    "binaries.smoke",
    "binaries.platforms",
];

fn family_shapes() -> Vec<Family> {
    let tag_push = "family_trigger = \"tag_push\"\n";
    let attested = format!(
        "{FAMILY}{tag_push}checksums_file = \"BINARY-SHA256SUMS\"\ncommit_file = true\nattest = true\n{FAMILY_BINARIES}"
    );
    vec![
        family("family", FAMILY_BASE, tools_like("")),
        family(
            "tag-push family",
            &["family_trigger", "commit_file"],
            tools_like("family_trigger = \"tag_push\"\ncommit_file = true\n"),
        ),
        family(
            "family required checks",
            &["family_trigger", "family_required_checks"],
            format!("{FAMILY}{tag_push}family_required_checks = false\n{FAMILY_BINARIES}"),
        ),
        family(
            "attested family",
            &["family_trigger", "checksums_file", "commit_file", "attest"],
            attested,
        ),
        family(
            "attested versioned family",
            &[
                "family_trigger",
                "checksums_file",
                "commit_file",
                "attest",
                "binaries.asset_name",
            ],
            format!(
                "{FAMILY}{tag_push}checksums_file = \"BINARY-SHA256SUMS\"\ncommit_file = true\nattest = true\n{VERSIONED_BINARIES}"
            ),
        ),
        family(
            "optional platforms",
            &["binaries.optional_platforms"],
            format!(
                "{FAMILY}checksums_file = \"BINARY-SHA256SUMS\"\ncommit_file = true\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n"
            ),
        ),
    ]
}

impl Shape for Family {
    fn label(&self) -> &'static str {
        self.label
    }

    fn keys(&self) -> Keys {
        self.keys
    }

    fn render(&self, patch: u64) -> Result<Option<Rendered>, Box<dyn Error>> {
        let (text, _) = match generate(&format!("0.1.{patch}"), &self.config) {
            Err(error)
                if error
                    .downcast_ref::<GenerateError>()
                    .is_some_and(below_app_mint) =>
            {
                return Ok(None);
            }
            other => other?,
        };
        let files = BTreeMap::from([(RepoPath::new(".github/workflows/family.yml")?, text)]);
        Ok(Some((patch, files)))
    }
}

#[test]
fn every_steps_reference_in_a_family_release_shape_names_a_step_of_its_own_job() -> TestResult {
    sweep_shapes(&family_shapes())
}
