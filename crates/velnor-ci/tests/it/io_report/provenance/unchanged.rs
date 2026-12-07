use super::{Repo, event, progress};
use super::super::{ResultTest, metadata_inputs};

const ROOT: &str = "[workspace]\nmembers=['macros','app']\nresolver='2'\n[workspace.dependencies]\ndeadpool-postgres='0.14'\n";
const ROOT_CHANGED: &str = "[workspace]\nmembers=['macros','app']\nresolver='2'\n[workspace.dependencies]\ndeadpool-postgres='0.15'\n";

fn workspace(name: &str) -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = Repo::new(name);
    repo.write_all(&[
        ("Cargo.toml", ROOT),
        ("Cargo.lock", "version=4\n"),
        (
            "macros/Cargo.toml",
            "[package]\nname='schemalane-macros'\nversion='0.1.1'\nedition='2024'\n",
        ),
        ("macros/src/lib.rs", "pub fn macro_input() {}\n"),
        (
            "app/Cargo.toml",
            "[package]\nname='schemalane'\nversion='0.1.1'\nedition='2024'\n",
        ),
        ("app/src/lib.rs", "pub fn app_input() {}\n"),
    ]);
    metadata_inputs(&repo)?;
    velnor_gen::io::write_metadata(repo.root())?;
    repo.git(&["add", "."]);
    repo.commit();
    assert!(super::super::cli(&repo, &["inputs", "save"]).status.success());
    Ok(repo)
}

fn restored(
    base: &Repo,
    name: &str,
    change: Option<(&str, &str)>,
) -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = base.fork(name);
    if let Some((path, text)) = change {
        repo.write(path, text);
    }
    assert!(super::super::cli(&repo, &["inputs", "restore"]).status.success());
    Ok(repo)
}

fn reports_recompile(metrics: &velnor_ci::report::LaneMetrics, package: &str) -> bool {
    metrics.violations.iter().any(|line| {
        line.contains(package) && line.contains("compiled despite usable restored inputs")
    })
}

#[test]
fn changed_workspace_inputs_explain_member_rebuilds_but_unexplained_rebuilds_stay_visible()
-> ResultTest {
    let base = workspace("report-workspace-inputs-base")?;
    let control = restored(&base, "report-workspace-inputs-control", None)?;
    let control_event = event(&control, "Compiling", "schemalane-macros", "0.1.1", true);
    let control_metrics = progress(&control, &[control_event])?;
    assert!(control_metrics.caches[0].usable_same_lock, "{control_metrics:?}");
    assert!(reports_recompile(&control_metrics, "schemalane-macros"));

    let root_changed = restored(
        &base,
        "report-workspace-root-manifest-changed",
        Some(("Cargo.toml", ROOT_CHANGED)),
    )?;
    let events = [
        event(&root_changed, "Compiling", "schemalane-macros", "0.1.1", true),
        event(&root_changed, "Compiling", "schemalane", "0.1.1", true),
    ];
    let root_metrics = progress(&root_changed, &events)?;
    assert!(root_metrics.caches[0].usable_same_lock, "{root_metrics:?}");
    assert!(!reports_recompile(&root_metrics, "schemalane-macros"));
    assert!(!reports_recompile(&root_metrics, "schemalane"));

    let member_changed = restored(
        &base,
        "report-workspace-member-source-changed",
        Some(("macros/src/lib.rs", "pub fn macro_input_changed() {}\n")),
    )?;
    let member_event = event(&member_changed, "Compiling", "schemalane-macros", "0.1.1", true);
    let member_metrics = progress(&member_changed, &[member_event])?;
    assert!(member_metrics.caches[0].usable_same_lock, "{member_metrics:?}");
    assert!(!reports_recompile(&member_metrics, "schemalane-macros"));
    Ok(())
}
