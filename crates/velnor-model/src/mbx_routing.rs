// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::de::{DeTable, DeValue};
use toml::{Spanned, Value};

use crate::mbx_config::{MBX_OPTION, RUST_TOOLS};

#[derive(Clone, Copy)]
enum Scope {
    Root,
    Tools,
    RustTool,
    Plain,
}

impl Scope {
    fn omits(self, key: &str) -> bool {
        matches!(
            (self, key),
            (Self::Root, "wrappers") | (Self::RustTool, MBX_OPTION)
        )
    }

    fn within(self, key: &str) -> Self {
        match (self, key) {
            (Self::Root, "tools") => Self::Tools,
            (Self::Tools, tool) if RUST_TOOLS.contains(&tool) => Self::RustTool,
            _ => Self::Plain,
        }
    }
}

fn quoted(text: &str) -> String {
    Value::String(text.to_owned()).to_string()
}

fn fields(table: &DeTable<'_>, scope: Scope, routed: &mut bool) -> Vec<String> {
    let mut entries: Vec<_> = table.iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    let mut rendered = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        let name = key.get_ref().as_ref();
        if scope.omits(name) {
            *routed = true;
        } else {
            let text = inline(value, scope.within(name), routed);
            rendered.push(format!("{} = {text}", quoted(name)));
        }
    }
    rendered
}

fn inline(value: &Spanned<DeValue<'_>>, scope: Scope, routed: &mut bool) -> String {
    match value.get_ref() {
        DeValue::String(text) => quoted(text),
        DeValue::Integer(number) => number.to_string(),
        DeValue::Float(number) => number.to_string(),
        DeValue::Boolean(flag) => flag.to_string(),
        DeValue::Datetime(moment) => moment.to_string(),
        DeValue::Array(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| inline(item, scope, routed))
                .collect();
            format!("[{}]", items.join(", "))
        }
        DeValue::Table(table) => format!("{{ {} }}", fields(table, scope, routed).join(", ")),
    }
}

pub fn strip_mbx_routing(source: &str) -> Result<Option<String>, toml::de::Error> {
    let document = DeTable::parse(source)?;
    let mut routed = false;
    let lines = fields(document.get_ref(), Scope::Root, &mut routed);
    Ok(routed.then(|| lines.join("\n") + "\n"))
}
