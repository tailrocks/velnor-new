use velnor_release::ReleasePlan;

use crate::release::{LINT_IGNORE, Source};
use crate::yaml::{Yaml, entry, text};

pub(super) fn trigger(plan: &ReleasePlan, branch: &str, source: &Source) -> Yaml {
    let names = |items: &[&str]| Yaml::Seq(items.iter().map(|item| text(item)).collect());
    if let (true, Some(family)) = (source.tag_push, &plan.family) {
        let (before, after) = family.tag_affixes();
        let glob = format!("{}*{}", escape_filter(&before), escape_filter(&after));
        return Yaml::Map(vec![entry(
            "push",
            Yaml::Map(vec![entry("tags", names(&[&glob]))]),
        )]);
    }
    let after: Vec<String> = plan.after.iter().map(|name| escape_filter(name)).collect();
    let after: Vec<&str> = after.iter().map(String::as_str).collect();
    Yaml::Map(vec![entry(
        "workflow_run",
        Yaml::Noted(
            LINT_IGNORE.to_owned(),
            Box::new(Yaml::Map(vec![
                entry("workflows", names(&after)),
                entry("types", names(&["completed"])),
                entry("branches", names(&[&escape_filter(branch)])),
            ])),
        ),
    )])
}

pub(crate) fn escape_filter(name: &str) -> String {
    name.chars()
        .flat_map(|ch| {
            let escaped = matches!(ch, '\\' | '*' | '?' | '+' | '[' | ']' | '!');
            escaped.then_some('\\').into_iter().chain([ch])
        })
        .collect()
}
