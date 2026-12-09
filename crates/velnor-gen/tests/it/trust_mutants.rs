// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub(crate) enum Seg {
    Key(String),
    Idx(usize),
}

pub(crate) fn show(path: &[Seg]) -> String {
    path.iter()
        .map(|seg| match seg {
            Seg::Key(key) => format!("/{key}"),
            Seg::Idx(index) => format!("[{index}]"),
        })
        .collect()
}

pub(crate) fn at<'a>(doc: &'a mut Value, path: &[Seg]) -> Option<&'a mut Value> {
    let mut node = doc;
    for seg in path {
        node = match seg {
            Seg::Key(key) => node.get_mut(key)?,
            Seg::Idx(index) => node.get_mut(*index)?,
        };
    }
    Some(node)
}

fn nodes(value: &Value, path: &mut Vec<Seg>, out: &mut Vec<Vec<Seg>>) {
    out.push(path.clone());
    let children: Vec<(Seg, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(k, v)| (Seg::Key(k.clone()), v)).collect(),
        Value::Array(items) => items.iter().enumerate().map(|(i, v)| (Seg::Idx(i), v)).collect(),
        _ => Vec::new(),
    };
    for (seg, child) in children {
        path.push(seg);
        nodes(child, path, out);
        path.pop();
    }
}

fn changed_leaf(value: &Value) -> Option<Value> {
    match value {
        Value::String(text) => Some(Value::String(format!("{text}x"))),
        Value::Bool(flag) => Some(Value::Bool(!flag)),
        Value::Number(number) => Some(json!(number.as_i64().unwrap_or(0) + 1)),
        Value::Null => Some(Value::String("x".into())),
        _ => None,
    }
}

fn remove(doc: &mut Value, path: &[Seg]) -> Option<()> {
    let (last, parent_path) = path.split_last()?;
    let parent = at(doc, parent_path)?;
    match last {
        Seg::Key(key) => parent.as_object_mut()?.remove(key).map(|_| ()),
        Seg::Idx(index) => (*index < parent.as_array()?.len()).then(|| {
            parent.as_array_mut().map(|items| items.remove(*index));
        }),
    }
}

fn edits(doc: &Value, path: &[Seg]) -> Vec<(&'static str, Value)> {
    let mut found = Vec::new();
    let mut work = doc.clone();
    let Some(node) = at(&mut work, path) else {
        return found;
    };
    if let Some(leaf) = changed_leaf(node) {
        let mut next = doc.clone();
        if let Some(slot) = at(&mut next, path) {
            *slot = leaf;
            found.push(("change", next));
        }
    }
    if node.is_object() {
        let mut next = doc.clone();
        if let Some(map) = at(&mut next, path).and_then(Value::as_object_mut) {
            map.insert("mutant".into(), json!("1"));
            found.push(("add a key", next));
        }
    }
    if !path.is_empty() {
        let mut next = doc.clone();
        if remove(&mut next, path).is_some() {
            found.push(("delete", next));
        }
    }
    if let Some(Seg::Idx(index)) = path.last() {
        let mut next = doc.clone();
        let parent = at(&mut next, &path[..path.len() - 1]).and_then(Value::as_array_mut);
        if let Some(items) = parent {
            let copy = items[*index].clone();
            items.insert(*index, copy);
            found.push(("duplicate", next.clone()));
        }
        let mut next = doc.clone();
        let parent = at(&mut next, &path[..path.len() - 1]).and_then(Value::as_array_mut);
        if let Some(items) = parent.filter(|items| *index + 1 < items.len() && items[*index] != items[*index + 1]) {
            items.swap(*index, *index + 1);
            found.push(("swap with the next", next));
        }
    }
    found
}

pub(crate) fn mutants(doc: &Value, roots: &[Vec<Seg>]) -> Vec<(String, Value)> {
    let mut all = Vec::new();
    for root in roots {
        let mut copy = doc.clone();
        let Some(subtree) = at(&mut copy, root) else {
            continue;
        };
        let mut paths = Vec::new();
        nodes(subtree, &mut Vec::new(), &mut paths);
        for relative in paths {
            let full: Vec<Seg> = root.iter().cloned().chain(relative).collect();
            for (op, next) in edits(doc, &full) {
                if &next != doc {
                    all.push((format!("{op} {}", show(&full)), next));
                }
            }
        }
    }
    all
}

pub(crate) fn keys(path: &[&str]) -> Vec<Seg> {
    path.iter().map(|key| Seg::Key((*key).to_owned())).collect()
}

pub(crate) fn accepted_report(total: usize, accepted: &[String], what: &str) -> String {
    format!(
        "{} of {total} {what} were accepted: {:?}",
        accepted.len(),
        &accepted[..accepted.len().min(5)]
    )
}

pub(crate) fn refused_report(total: usize, refused: &[String], what: &str) -> String {
    format!(
        "{} of {total} {what} were refused: {:?}",
        refused.len(),
        &refused[..refused.len().min(5)]
    )
}
