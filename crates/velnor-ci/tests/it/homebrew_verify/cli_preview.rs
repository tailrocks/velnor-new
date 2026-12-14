// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::process::Output;

use velnor_ci::homebrew_verify::DetectRow;
use velnor_release::parse_config;

use super::fixture::{CONFIG_PATH, Harness, Scene, WORKFLOW};
use crate::homebrew_update::preview_selection::{
    PREVIEW_COMMIT, PREVIEW_TAG, preview_toml, preview_widget,
};
use crate::homebrew_update::world::{RENDER_ORDER, World, formula_text, platforms, sha256_hex};

fn stable_widget_world() -> World {
    let parsed = parse_config(&preview_toml(true)).unwrap_or_else(|e| unreachable!("{e}"));
    let mut world = World::new(parsed.formulas[0].clone(), "v0.7.0", "0.7.0");
    world.files.insert(
        "Cargo.toml".to_owned(),
        "[package]\nname = \"widget\"\ndescription = \"Build and ship widgets fast.\"\nhomepage = \"https://github.com/acme/widget\"\nlicense = \"Apache-2.0\"\n".to_owned(),
    );
    world
}

fn rendered_for_tap(name: &str, world: &World) -> String {
    let mut text = formula_text(name).replace("acme/tools", "tailrocks/tap");
    for (target, letter) in RENDER_ORDER.into_iter().zip(["a", "b", "c", "d"]) {
        let actual = sha256_hex(&world.bodies[&world.id_of(target)]);
        text = text.replace(&letter.repeat(64), &actual);
    }
    text
}

fn run_verify(
    harness: &Harness,
    scene: &Scene,
    gated: &str,
    attested_ref: &str,
    commit: &str,
    stage: bool,
    record: bool,
) -> Output {
    let mut args = vec![format!("--gated={gated}")];
    if stage {
        args.push("--stage-taps-under".to_owned());
        args.push(harness.taps().to_string_lossy().into_owned());
    }
    if record {
        args.push("--detect-record".to_owned());
        args.push(harness.record().to_string_lossy().into_owned());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    harness.set_attested(attested_ref, commit);
    harness
        .command(scene, &refs)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn preview_verify_stages_base_conflict_peers_and_refuses_bad_changes() {
    let preview = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let harness = Harness::new("preview-verify", &[&preview]);
    let head_preview = rendered_for_tap("widget-preview", &preview);
    let base_stable = "# base stable bytes\nclass Widget < Formula\nend\n";
    let base = [
        (CONFIG_PATH, preview_toml(true)),
        (WORKFLOW, "name: check\n".to_owned()),
        ("Formula/widget.rb", base_stable.to_owned()),
    ];
    let scene = Scene::merged_over(
        "preview-verify",
        &base,
        |repo| repo.make_executable("Formula/widget.rb"),
        |repo| repo.write_all(&[("Formula/widget-preview.rb", &head_preview)]),
    );

    let out = run_verify(
        &harness,
        &scene,
        "widget,widget-preview",
        "refs/heads/main",
        PREVIEW_COMMIT,
        true,
        true,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let outputs = harness.outputs();
    assert!(
        outputs.contains("formula-widget-preview=changed\n"),
        "{outputs}"
    );
    assert!(!outputs.contains("formula-widget=changed"), "{outputs}");
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "widget-preview"),
        Some(head_preview.clone())
    );
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "widget"),
        Some(base_stable.to_owned())
    );
    #[cfg(unix)]
    {
        let peer_path = harness
            .taps()
            .join("tailrocks/homebrew-tap/Formula/widget.rb");
        let mode = fs::metadata(&peer_path)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o644);
    }

    let wrong_ref = Harness::new("preview-wrong-ref", &[&preview]);
    let fail_ref = run_verify(
        &wrong_ref,
        &scene,
        "widget,widget-preview",
        &format!("refs/tags/{PREVIEW_TAG}"),
        PREVIEW_COMMIT,
        false,
        false,
    );
    assert_eq!(fail_ref.status.code(), Some(1));
}

#[test]
fn preview_verify_refuses_downgrade_and_channel_switch() {
    let preview = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let harness = Harness::new("preview-verify-refuse", &[&preview]);
    let head_preview = rendered_for_tap("widget-preview", &preview);
    let base_stable = "# base stable bytes\nclass Widget < Formula\nend\n";
    let downgrade_base =
        head_preview.replace("0.7.0-preview.12+abcdef0", "0.8.0-preview.1+abcdef0");
    let downgrade_scene = Scene::merged(
        "preview-downgrade",
        &[
            (CONFIG_PATH, preview_toml(true)),
            (WORKFLOW, "name: check\n".to_owned()),
            ("Formula/widget.rb", base_stable.to_owned()),
            ("Formula/widget-preview.rb", downgrade_base),
        ],
        |repo| repo.write_all(&[("Formula/widget-preview.rb", &head_preview)]),
    );
    let fail_down = run_verify(
        &harness,
        &downgrade_scene,
        "widget,widget-preview",
        "refs/heads/main",
        PREVIEW_COMMIT,
        false,
        false,
    );
    assert_eq!(fail_down.status.code(), Some(1));

    let stable_base = "class WidgetPreview < Formula\n  url \"https://github.com/acme/widget/releases/download/v0.7.0/widget-x86_64-unknown-linux-musl.tar.gz\"\nend\n";
    let switch_scene = Scene::merged(
        "preview-switch",
        &[
            (CONFIG_PATH, preview_toml(true)),
            (WORKFLOW, "name: check\n".to_owned()),
            ("Formula/widget-preview.rb", stable_base.to_owned()),
        ],
        |repo| repo.write_all(&[("Formula/widget-preview.rb", &head_preview)]),
    );
    let fail_switch = run_verify(
        &harness,
        &switch_scene,
        "widget,widget-preview",
        "refs/heads/main",
        PREVIEW_COMMIT,
        false,
        false,
    );
    assert_eq!(fail_switch.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&fail_switch.stderr)
            .contains("cannot change between the stable and the preview channel")
    );

    let tampered_preview = head_preview.replacen("fast", "hard", 1);
    assert_ne!(tampered_preview, head_preview);
    let tampered_scene = Scene::merged(
        "preview-tampered",
        &[
            (CONFIG_PATH, preview_toml(true)),
            (WORKFLOW, "name: check\n".to_owned()),
            ("Formula/widget.rb", base_stable.to_owned()),
        ],
        |repo| repo.write_all(&[("Formula/widget-preview.rb", &tampered_preview)]),
    );
    let fail_tamper = run_verify(
        &harness,
        &tampered_scene,
        "widget,widget-preview",
        "refs/heads/main",
        PREVIEW_COMMIT,
        false,
        false,
    );
    assert_eq!(fail_tamper.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&fail_tamper.stderr)
            .contains("differs from what velnor-ci homebrew update renders")
    );
}

#[test]
fn detect_record_is_stable_only() {
    let preview = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let preview_head = rendered_for_tap("widget-preview", &preview);
    let base = [
        (CONFIG_PATH, preview_toml(true)),
        (WORKFLOW, "name: check\n".to_owned()),
    ];
    let preview_only_scene = Scene::merged("detect-preview-only", &base, |repo| {
        repo.write_all(&[("Formula/widget-preview.rb", &preview_head)]);
    });
    let h1 = Harness::new("detect-preview-only", &[&preview]);
    let out1 = run_verify(
        &h1,
        &preview_only_scene,
        "widget,widget-preview",
        "refs/heads/main",
        PREVIEW_COMMIT,
        true,
        true,
    );
    assert!(
        out1.status.success(),
        "{}",
        String::from_utf8_lossy(&out1.stderr)
    );
    assert!(!h1.record().exists());
    assert!(!h1.outputs().contains("detect_record="));
    assert!(h1.outputs().contains("formula-widget-preview=changed\n"));
    assert_eq!(h1.staged("tailrocks/homebrew-tap", "widget"), None);

    let stable = stable_widget_world();
    let stable_head = rendered_for_tap("widget", &stable);
    let same_commit = "0123456789abcdef0123456789abcdef01234567";
    let same_preview = preview_widget(same_commit, "0.7.0-preview.12+0123456", true);
    let same_preview_head = rendered_for_tap("widget-preview", &same_preview)
        .replace(PREVIEW_COMMIT, same_commit)
        .replace("0.7.0-preview.12+abcdef0", "0.7.0-preview.12+0123456");
    let h3 = Harness::new("detect-mixed-same", &[&stable, &same_preview]);
    let mixed_base = [
        (CONFIG_PATH, preview_toml(true)),
        (WORKFLOW, "name: check\n".to_owned()),
        ("Formula/widget.rb", stable_head.replace("v0.7.0", "v0.6.0")),
    ];
    let mixed_same = Scene::merged("detect-mixed-same", &mixed_base, |repo| {
        repo.write_all(&[
            ("Formula/widget.rb", &stable_head),
            ("Formula/widget-preview.rb", &same_preview_head),
        ]);
    });
    let out3 = run_verify(
        &h3,
        &mixed_same,
        "widget,widget-preview",
        "refs/tags/v0.7.0 refs/heads/main",
        same_commit,
        true,
        true,
    );
    assert!(
        out3.status.success(),
        "{}",
        String::from_utf8_lossy(&out3.stderr)
    );
    let rows: Vec<DetectRow> = serde_json::from_str(
        &fs::read_to_string(h3.record()).unwrap_or_else(|e| unreachable!("{e}")),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row.formula == "widget"));
    assert_eq!(
        h3.staged("tailrocks/homebrew-tap", "widget"),
        Some(stable_head)
    );
    assert_eq!(
        h3.staged("tailrocks/homebrew-tap", "widget-preview"),
        Some(same_preview_head)
    );
}

#[test]
fn transitive_conflict_chain_and_sentinel_base_peer_are_staged_from_base() {
    let preview = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let config = format!(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\nname = \"alpha\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nbin = \"widget\"\ndepends_on = [\"jq\", \"gh\"]\nconflicts_with = [\"beta\"]\nchannel = \"preview\"\n\n[formula.platforms]\n{}\n[[formula]]\nname = \"beta\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\nbin = \"widget\"\nconflicts_with = [\"alpha\", \"gamma\"]\n\n[formula.platforms]\n{}\n[[formula]]\nname = \"gamma\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\nbin = \"widget\"\nconflicts_with = [\"beta\"]\nlinux_packages = [\"libssl-dev\"]\n\n[formula.platforms]\n{}",
        platforms("widget"),
        platforms("widget"),
        platforms("widget"),
    );
    let parsed = parse_config(&config).unwrap_or_else(|e| unreachable!("{e}"));
    let mut alpha_world = preview.clone();
    alpha_world.formula = parsed.formulas[0].clone();
    let alpha_head = rendered_for_tap("widget-preview", &alpha_world)
        .replace("class WidgetPreview", "class Alpha")
        .replace("tailrocks/tap/widget-preview", "tailrocks/tap/alpha")
        .replace(
            "conflicts_with \"tailrocks/tap/widget\"",
            "conflicts_with \"tailrocks/tap/beta\"",
        );
    let beta_sentinel = "class Beta < Formula\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.tar.gz\"\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    let gamma_base = "# gamma at base\n";
    let harness = Harness::new("transitive-stage", &[&alpha_world]);
    let base = [
        (CONFIG_PATH, config),
        (WORKFLOW, "name: check\n".to_owned()),
        ("Formula/beta.rb", beta_sentinel.to_owned()),
        ("Formula/gamma.rb", gamma_base.to_owned()),
    ];
    let scene = Scene::merged("transitive-stage", &base, |repo| {
        repo.write_all(&[("Formula/alpha.rb", &alpha_head)]);
    });
    let out = run_verify(
        &harness,
        &scene,
        "alpha,beta,gamma",
        "refs/heads/main",
        PREVIEW_COMMIT,
        true,
        false,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let outputs = harness.outputs();
    assert!(outputs.contains("formula-alpha=changed\n"), "{outputs}");
    assert!(!outputs.contains("formula-beta="), "{outputs}");
    assert!(!outputs.contains("formula-gamma="), "{outputs}");
    assert!(!outputs.contains("libssl-dev"), "{outputs}");
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "beta"),
        Some(beta_sentinel.to_owned())
    );
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "gamma"),
        Some(gamma_base.to_owned())
    );
}
