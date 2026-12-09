// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

pub(crate) const WRITE_NAMES: [&str; 8] = [
    "write", "copy", "rename", "remove_file", "remove_dir", "remove_dir_all", "create_dir", "create_dir_all",
];
pub(crate) const PRODUCT_WRITERS: [&str; 3] = ["write_sample", "record_sample", "bless"];

#[derive(Clone)]
pub(crate) enum Callee {
    Local(String),
    Crate(String),
}

#[derive(Default)]
pub(crate) struct Facts {
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) first_write: Option<usize>,
    pub(crate) callees: Vec<Callee>,
    pub(crate) strings: Vec<String>,
    pub(crate) idents: BTreeSet<String>,
    pub(crate) first_read: Option<usize>,
    pub(crate) dynamic_read: Option<usize>,
}

pub(crate) enum ConstExpr {
    Text(String),
    Name(String),
    Join(Vec<ConstExpr>),
}

pub(crate) struct FileFacts {
    pub(crate) path: String,
    pub(crate) consts: Vec<(String, ConstExpr)>,
    pub(crate) fns: Vec<Facts>,
}

pub(crate) struct Imports(BTreeMap<String, Vec<String>>);

impl Imports {
    fn resolve(&self, path: &[String]) -> Vec<String> {
        match path.first().and_then(|head| self.0.get(head)) {
            Some(full) => full.iter().chain(&path[1..]).cloned().collect(),
            None => path.to_vec(),
        }
    }

    fn collect(&mut self, tree: &syn::UseTree, prefix: &mut Vec<String>) {
        match tree {
            syn::UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.collect(&path.tree, prefix);
                prefix.pop();
            }
            syn::UseTree::Name(name) => self.bind(name.ident.to_string(), prefix, &name.ident.to_string()),
            syn::UseTree::Rename(rename) => self.bind(rename.rename.to_string(), prefix, &rename.ident.to_string()),
            syn::UseTree::Group(group) => group.items.iter().for_each(|item| self.collect(item, prefix)),
            syn::UseTree::Glob(_) => {}
        }
    }

    fn bind(&mut self, alias: String, prefix: &[String], leaf: &str) {
        let mut full = prefix.to_vec();
        full.push(leaf.to_owned());
        self.0.insert(alias, full);
    }
}

pub(crate) fn is_write_path(path: &[String]) -> bool {
    let tail = |n: usize| path.len() >= n;
    (tail(2) && path[path.len() - 2] == "fs" && WRITE_NAMES.contains(&path[path.len() - 1].as_str()))
        || (tail(2) && path[path.len() - 2] == "File" && path[path.len() - 1].starts_with("create"))
        || path.last().is_some_and(|last| last == "OpenOptions" || last == "symlink")
}

pub(crate) fn is_env_read(path: &[String]) -> bool {
    path.len() >= 2 && path[path.len() - 2] == "env" && matches!(path[path.len() - 1].as_str(), "var" | "var_os")
}

pub(crate) fn names_a_switch(text: &str) -> bool {
    text.contains("UPDATE_") || text.contains("_UPDATE")
}

pub(crate) struct Body<'a> {
    pub(crate) imports: &'a Imports,
    pub(crate) facts: Facts,
}

impl Body<'_> {
    fn call(&mut self, path: &syn::Path, args: Option<&syn::Expr>, line: usize) {
        let raw: Vec<String> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
        let full = self.imports.resolve(&raw);
        if let Some(last) = raw.last() {
            if PRODUCT_WRITERS.contains(&last.as_str()) {
                self.facts.first_write.get_or_insert(line);
            }
            let first = full.first().map(String::as_str).unwrap_or_default();
            let typed = full.len() == 2 && first.chars().next().is_some_and(char::is_uppercase);
            if matches!(first, "crate" | "super" | "self") {
                self.facts.callees.push(Callee::Crate(last.clone()));
            } else if full.len() == 1 || typed {
                self.facts.callees.push(Callee::Local(last.clone()));
            }
        }
        if is_write_path(&full) {
            self.facts.first_write.get_or_insert(line);
        }
        if is_env_read(&full) {
            self.facts.first_read.get_or_insert(line);
            let literal = matches!(args, Some(syn::Expr::Lit(literal)) if matches!(literal.lit, syn::Lit::Str(_)));
            if !literal {
                self.facts.dynamic_read.get_or_insert(line);
            }
        }
    }

    fn tokens(&mut self, stream: TokenStream, line: usize) {
        let mut flat = Vec::new();
        flatten(stream, &mut flat);
        for (index, token) in flat.iter().enumerate() {
            match token {
                Flat::Ident(name) => {
                    self.facts.idents.insert(name.clone());
                    let next_is_call = matches!(flat.get(index + 1), Some(Flat::Open));
                    let path = path_ending_at(&flat, index);
                    let full = self.imports.resolve(&path);
                    if is_write_path(&full) || name == "OpenOptions" {
                        self.facts.first_write.get_or_insert(line);
                    }
                    if next_is_call && is_env_read(&full) {
                        self.facts.first_read.get_or_insert(line);
                        if !matches!(flat.get(index + 2), Some(Flat::Str(_))) {
                            self.facts.dynamic_read.get_or_insert(line);
                        }
                    }
                    if matches!(name.as_str(), "env" | "option_env") && matches!(flat.get(index + 1), Some(Flat::Bang)) {
                        self.facts.first_read.get_or_insert(line);
                    }
                }
                Flat::Str(text) => self.facts.strings.push(text.clone()),
                _ => {}
            }
        }
    }
}

pub(crate) enum Flat {
    Ident(String),
    Str(String),
    Colon,
    Open,
    Bang,
    Other,
}

pub(crate) fn flatten(stream: TokenStream, out: &mut Vec<Flat>) {
    for token in stream {
        match token {
            TokenTree::Group(group) => {
                if group.delimiter() == Delimiter::Parenthesis {
                    out.push(Flat::Open);
                }
                flatten(group.stream(), out);
            }
            TokenTree::Ident(ident) => out.push(Flat::Ident(ident.to_string())),
            TokenTree::Literal(literal) => match syn::parse_str::<syn::LitStr>(&literal.to_string()) {
                Ok(text) => out.push(Flat::Str(text.value())),
                Err(_) => out.push(Flat::Other),
            },
            TokenTree::Punct(punct) if punct.as_char() == ':' => out.push(Flat::Colon),
            TokenTree::Punct(punct) if punct.as_char() == '!' => out.push(Flat::Bang),
            TokenTree::Punct(_) => out.push(Flat::Other),
        }
    }
}

pub(crate) fn path_ending_at(flat: &[Flat], index: usize) -> Vec<String> {
    let mut path = Vec::new();
    let mut at = index;
    loop {
        let Flat::Ident(name) = &flat[at] else { break };
        path.insert(0, name.clone());
        if at >= 3 && matches!(flat[at - 1], Flat::Colon) && matches!(flat[at - 2], Flat::Colon) {
            at -= 3;
        } else {
            break;
        }
    }
    path
}

impl<'ast> Visit<'ast> for Body<'_> {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*call.func {
            self.call(&path.path, call.args.first(), call.span().start().line);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
        self.facts.strings.push(literal.value());
    }

    fn visit_ident(&mut self, ident: &'ast proc_macro2::Ident) {
        self.facts.idents.insert(ident.to_string());
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.tokens(mac.tokens.clone(), mac.span().start().line);
        let name = mac.path.segments.last().map(|segment| segment.ident.to_string()).unwrap_or_default();
        if matches!(name.as_str(), "env" | "option_env") {
            self.facts.first_read.get_or_insert(mac.span().start().line);
        }
    }
}

pub(crate) struct Collector {
    pub(crate) imports: Imports,
    pub(crate) depth: usize,
    pub(crate) whole_file: bool,
    pub(crate) fns: Vec<Facts>,
    pub(crate) consts: Vec<(String, ConstExpr)>,
}

pub(crate) fn has_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || (attr.path().is_ident("cfg")
                && matches!(&attr.meta, syn::Meta::List(list) if list.tokens.to_string().contains("test")))
    })
}

impl Collector {
    fn in_test(&self) -> bool {
        self.whole_file || self.depth > 0
    }

    fn analyze(&mut self, name: &str, attrs: &[syn::Attribute], block: &syn::Block, line: usize) {
        if !(self.in_test() || has_test_attr(attrs)) {
            return;
        }
        let mut body = Body { imports: &self.imports, facts: Facts { name: name.to_owned(), line, ..Facts::default() } };
        body.visit_block(block);
        self.fns.push(body.facts);
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut imports = Imports(std::mem::take(&mut self.imports.0));
        imports.collect(&item.tree, &mut Vec::new());
        self.imports = imports;
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        let test = has_test_attr(&item.attrs) || item.ident == "tests";
        self.depth += usize::from(test);
        visit::visit_item_mod(self, item);
        self.depth -= usize::from(test);
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        if let Some(value) = const_expr(&item.expr) {
            self.consts.push((item.ident.to_string(), value));
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.analyze(&item.sig.ident.to_string(), &item.attrs, &item.block, item.span().start().line);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.analyze(&item.sig.ident.to_string(), &item.attrs, &item.block, item.span().start().line);
    }
}

pub(crate) fn const_expr(expr: &syn::Expr) -> Option<ConstExpr> {
    match expr {
        syn::Expr::Lit(literal) => match &literal.lit {
            syn::Lit::Str(text) => Some(ConstExpr::Text(text.value())),
            _ => None,
        },
        syn::Expr::Path(path) => path.path.get_ident().map(|ident| ConstExpr::Name(ident.to_string())),
        syn::Expr::Macro(mac) if mac.mac.path.is_ident("concat") => {
            let parts = mac.mac.parse_body_with(syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated).ok()?;
            parts.iter().map(const_expr).collect::<Option<Vec<_>>>().map(ConstExpr::Join)
        }
        _ => None,
    }
}

pub(crate) fn const_value(expr: &ConstExpr, known: &BTreeMap<String, String>) -> Option<String> {
    match expr {
        ConstExpr::Text(text) => Some(text.clone()),
        ConstExpr::Name(name) => known.get(name).cloned(),
        ConstExpr::Join(parts) => parts.iter().map(|part| const_value(part, known)).collect::<Option<Vec<_>>>().map(|v| v.concat()),
    }
}

pub(crate) fn resolve_consts(files: &[FileFacts]) -> BTreeMap<String, String> {
    let mut known = BTreeMap::new();
    for _ in 0..3 {
        for file in files {
            for (name, expr) in &file.consts {
                if let Some(value) = const_value(expr, &known) {
                    known.insert(name.clone(), value);
                }
            }
        }
    }
    known
}

pub(crate) fn is_test_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    path.contains("/tests/") || name == "tests.rs" || name.ends_with("_tests.rs")
}

pub(crate) const TRIGGERS: [&str; 12] = [
    "fs", "File", "OpenOptions", "env", "write_sample", "record_sample", "bless", "concat", "UPDATE", "write", "copy", "remove",
];
pub(crate) fn analyse(path: &str, source: &str) -> Result<FileFacts, String> {
    let mut facts = FileFacts { path: path.to_owned(), consts: Vec::new(), fns: Vec::new() };
    let file = syn::parse_file(source).map_err(|error| format!("{path}: {error}"))?;
    if !TRIGGERS.iter().any(|trigger| source.contains(trigger)) {
        return Ok(facts);
    }
    let mut collector = Collector { imports: Imports(BTreeMap::new()), depth: 0, whole_file: is_test_path(path), fns: Vec::new(), consts: Vec::new() };
    collector.visit_file(&file);
    facts.fns = collector.fns;
    facts.consts = collector.consts;
    Ok(facts)
}

pub(crate) fn crate_of(path: &str) -> &str {
    path.strip_prefix("crates/").and_then(|rest| rest.split('/').next()).unwrap_or_default()
}

