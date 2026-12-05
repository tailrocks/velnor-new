// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprCall, ExprLit, ExprMethodCall, Ident, ItemConst, ItemMod, ItemStatic,
    Lit, Macro, Token,
};

const PROGRAM: &str = "git";
const PATH_TAIL: &str = "/git";
const HELPERS: &str = "io_git";
const CONCAT: &str = "concat";
const SPAWNERS: [&str; 2] = ["Command", "process"];

#[derive(Default)]
struct Names {
    guard: bool,
    git: bool,
    spawn: bool,
}

type Arguments = Punctuated<Expr, Token![,]>;

fn names_program(value: &str) -> bool {
    value == PROGRAM || value.ends_with(PATH_TAIL) || value.contains(HELPERS)
}

fn is_macro(mac: &Macro, name: &str) -> bool {
    mac.path
        .segments
        .last()
        .is_some_and(|segment| segment.ident == name)
}

fn arguments(mac: &Macro) -> syn::Result<Arguments> {
    mac.parse_body_with(Arguments::parse_terminated)
}

fn joined(arguments: &Arguments) -> String {
    arguments
        .iter()
        .map(|argument| match argument {
            Expr::Lit(ExprLit {
                lit: Lit::Str(text),
                ..
            }) => text.value(),
            Expr::Macro(inner) if is_macro(&inner.mac, CONCAT) => {
                self::arguments(&inner.mac).map_or_default(|nested| joined(&nested))
            }
            _ => String::new(),
        })
        .collect()
}

impl<'ast> Visit<'ast> for Names {
    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        if !self.guard {
            visit::visit_item_const(self, item);
        }
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        if !self.guard {
            visit::visit_item_static(self, item);
        }
    }

    fn visit_attribute(&mut self, attribute: &'ast Attribute) {
        if !attribute.path().is_ident("doc") {
            visit::visit_attribute(self, attribute);
        }
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        for attribute in &module.attrs {
            self.visit_attribute(attribute);
        }
        for item in module.content.iter().flat_map(|(_, items)| items) {
            self.visit_item(item);
        }
    }

    fn visit_ident(&mut self, ident: &'ast Ident) {
        self.git |= ident == HELPERS;
        self.spawn |= SPAWNERS.iter().any(|name| ident == name);
    }

    fn visit_lit(&mut self, lit: &'ast Lit) {
        match lit {
            Lit::Str(text) => self.git |= names_program(&text.value()),
            Lit::ByteStr(bytes) => self.git |= names_program(&String::from_utf8_lossy(&bytes.value())),
            _ => {}
        }
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(path) = &*call.func {
            self.git |= path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == PROGRAM);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        self.git |= call.method == PROGRAM;
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if let Ok(parsed) = arguments(mac) {
            if is_macro(mac, CONCAT) {
                self.git |= names_program(&joined(&parsed));
            }
            for argument in &parsed {
                self.visit_expr(argument);
            }
        } else {
            let text = mac.tokens.to_string();
            self.git |= text.contains(&format!("\"{PROGRAM}\""))
                || text.contains(&format!("{PATH_TAIL}\""))
                || text.contains(HELPERS);
            self.spawn |= SPAWNERS.iter().any(|name| text.contains(name));
        }
    }
}

fn scan(file: &syn::File, guard: bool) -> Names {
    let mut names = Names {
        guard,
        ..Names::default()
    };
    names.visit_file(file);
    names
}

pub(super) fn names_git(file: &syn::File) -> bool {
    scan(file, false).git
}

pub(super) fn breaks_the_guard_rules(file: &syn::File) -> bool {
    let names = scan(file, true);
    names.git || names.spawn
}
