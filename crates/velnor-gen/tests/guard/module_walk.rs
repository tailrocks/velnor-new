// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprLit, ItemMod, Lit, LitStr, Macro, Meta, Token};

const DEPTH_LIMIT: usize = 32;

pub(super) struct Compiled {
    pub(super) path: PathBuf,
    pub(super) module: Vec<String>,
    pub(super) file: syn::File,
}

pub(super) struct Walk {
    pub(super) files: Vec<Compiled>,
    pub(super) problems: Vec<String>,
}

#[derive(Clone)]
struct Scope {
    file: PathBuf,
    dir: PathBuf,
    relative: Option<String>,
    module: Vec<String>,
}

struct Walker<'a> {
    read: &'a dyn Fn(&Path) -> Option<String>,
    walk: Walk,
    seen: HashSet<(PathBuf, Vec<String>)>,
}

struct Items<'w, 'a> {
    walker: &'w mut Walker<'a>,
    scope: Scope,
}

pub(super) fn walk(root: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Walk {
    let mut walker = Walker {
        read,
        walk: Walk {
            files: Vec::new(),
            problems: Vec::new(),
        },
        seen: HashSet::new(),
    };
    let scope = Scope {
        file: root.to_path_buf(),
        dir: root.parent().map_or_default(Path::to_path_buf),
        relative: None,
        module: Vec::new(),
    };
    if !walker.walk_file(root.to_path_buf(), scope, false) {
        walker.problem(format!("{} is missing", root.display()));
    }
    walker.walk
}

fn normalize(path: &Path) -> Option<PathBuf> {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => normal.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normal.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(normal)
}

fn parse(source: &str, expression_allowed: bool) -> syn::Result<syn::File> {
    syn::parse_file(source).or_else(|error| {
        if expression_allowed {
            syn::parse_file(&format!("fn included_expression() {{ let _ = {source}; }}"))
                .map_err(|_| error)
        } else {
            Err(error)
        }
    })
}

fn named(path: &syn::Path, name: &str) -> bool {
    path.get_ident().is_some_and(|ident| ident.unraw() == name)
}

fn without_strings(text: &str) -> String {
    let mut kept = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '"' {
            while let Some(inside) = characters.next() {
                if inside == '\\' {
                    characters.next();
                } else if inside == '"' {
                    break;
                }
            }
            kept.push(' ');
        } else {
            kept.push(character);
        }
    }
    kept
}

fn opens_a_brace_module(after: &str) -> bool {
    after
        .trim_start()
        .trim_start_matches('$')
        .trim_start()
        .trim_start_matches(|part: char| part.is_alphanumeric() || part == '_')
        .trim_start()
        .starts_with('{')
}

fn assigns(after: &str) -> bool {
    after
        .trim_start()
        .strip_prefix('=')
        .is_some_and(|rest| !rest.starts_with(['=', '>']))
}

fn loads_modules_or_files(body: &str) -> bool {
    let text = without_strings(body);
    let is_word = |part: char| part.is_alphanumeric() || part == '_';
    let mut rest = text.as_str();
    while let Some(start) = rest.find(is_word) {
        let length = rest[start..].find(|part| !is_word(part)).unwrap_or(rest.len() - start);
        let after = &rest[start + length..];
        match &rest[start..start + length] {
            "include" => return true,
            "path" if assigns(after) => return true,
            "mod" if !opens_a_brace_module(after) => return true,
            _ => {}
        }
        rest = after;
    }
    false
}

fn literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Some(text.value()),
        _ => None,
    }
}

fn collect_paths(meta: &Meta, conditional: bool, found: &mut Vec<(Option<String>, bool)>) {
    match meta {
        Meta::NameValue(pair) if named(&pair.path, "path") => {
            found.push((literal(&pair.value), conditional));
        }
        Meta::Path(path) if named(path, "path") => found.push((None, conditional)),
        Meta::List(list) if named(&list.path, "cfg_attr") => {
            if let Ok(inner) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            {
                for nested in inner.iter().skip(1) {
                    collect_paths(nested, true, found);
                }
            }
        }
        _ => {}
    }
}

fn path_attributes(attributes: &[Attribute]) -> Vec<(Option<String>, bool)> {
    let mut found = Vec::new();
    for attribute in attributes {
        collect_paths(&attribute.meta, false, &mut found);
    }
    found
}

impl Walker<'_> {
    fn problem(&mut self, text: String) {
        self.walk.problems.push(text);
    }

    fn walk_file(&mut self, path: PathBuf, scope: Scope, expression_allowed: bool) -> bool {
        if scope.module.len() > DEPTH_LIMIT {
            self.problem(format!("{} nests modules too deeply", path.display()));
            return true;
        }
        if !self.seen.insert((path.clone(), scope.module.clone())) {
            return true;
        }
        let Some(source) = (self.read)(&path) else {
            return false;
        };
        match parse(&source, expression_allowed) {
            Err(error) => self.problem(format!("{} does not parse: {error}", path.display())),
            Ok(file) => {
                let module = scope.module.clone();
                Items {
                    walker: &mut *self,
                    scope,
                }
                .visit_file(&file);
                self.walk.files.push(Compiled { path, module, file });
            }
        }
        true
    }

    fn load_module(&mut self, target: &Path, base: &Scope, relative: Option<String>) -> bool {
        let Some(path) = normalize(target) else {
            self.problem(format!("{} leaves the tests folder", target.display()));
            return true;
        };
        let scope = Scope {
            file: path.clone(),
            dir: path.parent().map_or_default(Path::to_path_buf),
            relative,
            module: base.module.clone(),
        };
        self.walk_file(path, scope, false)
    }

    fn include(&mut self, target: &Path, base: &Scope) {
        let Some(path) = normalize(target) else {
            self.problem(format!("{} leaves the tests folder", target.display()));
            return;
        };
        let scope = Scope {
            file: path.clone(),
            dir: path.parent().map_or_default(Path::to_path_buf),
            relative: None,
            module: base.module.clone(),
        };
        if !self.walk_file(path, scope, true) {
            self.problem(format!("{} is missing", target.display()));
        }
    }
}

impl Items<'_, '_> {
    fn module_directory(&self, name: &str) -> PathBuf {
        match &self.scope.relative {
            Some(relative) => self.scope.dir.join(relative).join(name),
            None => self.scope.dir.join(name),
        }
    }

    fn file_module(&mut self, name: &str, child: &Scope, targets: &[String], with_default: bool) {
        let mut found = false;
        for target in targets {
            found |= self
                .walker
                .load_module(&self.scope.dir.join(target), child, None);
        }
        if with_default {
            let base = match &self.scope.relative {
                Some(relative) => self.scope.dir.join(relative),
                None => self.scope.dir.clone(),
            };
            found |= self
                .walker
                .load_module(&base.join(format!("{name}.rs")), child, Some(name.to_string()));
            found |= self
                .walker
                .load_module(&base.join(name).join("mod.rs"), child, None);
        }
        if !found {
            let file = self.scope.file.display();
            self.walker.problem(format!("{file}: mod {name} has no file"));
        }
    }
}

impl<'ast> Visit<'ast> for Items<'_, '_> {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        let name = module.ident.unraw().to_string();
        let attributes = path_attributes(&module.attrs);
        let file = self.scope.file.display().to_string();
        if attributes.iter().any(|(target, _)| target.is_none()) {
            self.walker
                .problem(format!("{file}: the path of mod {name} is not a literal"));
        }
        let targets: Vec<String> = attributes
            .iter()
            .filter_map(|(target, _)| target.clone())
            .collect();
        let with_default =
            targets.is_empty() || attributes.iter().any(|(_, conditional)| *conditional);
        let mut child = self.scope.clone();
        child.module.push(name.clone());
        match &module.content {
            Some((_, items)) => {
                let mut directories: Vec<PathBuf> = targets
                    .iter()
                    .map(|target| self.scope.dir.join(target))
                    .collect();
                if with_default {
                    directories.push(self.module_directory(&name));
                }
                for directory in directories {
                    let scope = Scope {
                        dir: directory,
                        relative: None,
                        ..child.clone()
                    };
                    let mut inner = Items {
                        walker: &mut *self.walker,
                        scope,
                    };
                    for item in items {
                        inner.visit_item(item);
                    }
                }
            }
            None => self.file_module(&name, &child, &targets, with_default),
        }
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if loads_modules_or_files(&mac.tokens.to_string()) {
            let file = self.scope.file.display();
            self.walker
                .problem(format!("{file}: a macro names mod, include or path"));
        }
        if mac
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident.unraw() == "include")
        {
            if let Ok(target) = mac.parse_body::<LitStr>() {
                let directory = self.scope.file.parent().unwrap_or(Path::new(""));
                let target = directory.join(target.value());
                let scope = self.scope.clone();
                self.walker.include(&target, &scope);
            } else {
                let file = self.scope.file.display();
                self.walker
                    .problem(format!("{file}: include! path is not a literal"));
            }
        }
        visit::visit_macro(self, mac);
    }
}
