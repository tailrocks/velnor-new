// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use syn::ext::IdentExt;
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

#[derive(Default, PartialEq)]
enum Role {
    #[default]
    Test,
    Guard,
}

#[derive(Default)]
struct Names {
    role: Role,
    exempt: bool,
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
        .is_some_and(|segment| segment.ident.unraw() == name)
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

impl Names {
    fn names(&mut self, found: bool) {
        if !self.exempt {
            self.git |= found;
        }
    }
}

impl<'ast> Visit<'ast> for Names {
    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        let outer = self.exempt;
        self.exempt |= self.role == Role::Guard;
        visit::visit_item_const(self, item);
        self.exempt = outer;
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        let outer = self.exempt;
        self.exempt |= self.role == Role::Guard;
        visit::visit_item_static(self, item);
        self.exempt = outer;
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
        let ident = ident.unraw();
        self.names(ident == HELPERS);
        self.spawn |= SPAWNERS.iter().any(|name| ident == name);
    }

    fn visit_lit(&mut self, lit: &'ast Lit) {
        let value = match lit {
            Lit::Str(text) => text.value(),
            Lit::ByteStr(bytes) => String::from_utf8_lossy(&bytes.value()).into_owned(),
            Lit::CStr(bytes) => bytes.value().to_string_lossy().into_owned(),
            _ => return,
        };
        self.names(names_program(&value));
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(path) = &*call.func {
            self.names(
                path.path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident.unraw() == PROGRAM),
            );
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        self.names(call.method.unraw() == PROGRAM);
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        self.visit_path(&mac.path);
        if let Ok(parsed) = arguments(mac) {
            if is_macro(mac, CONCAT) {
                self.names(names_program(&joined(&parsed)));
            }
            for argument in &parsed {
                self.visit_expr(argument);
            }
        } else {
            let text = mac.tokens.to_string();
            self.names(
                text.contains(&format!("\"{PROGRAM}\""))
                    || text.contains(&format!("{PATH_TAIL}\""))
                    || text.contains(HELPERS),
            );
            self.spawn |= SPAWNERS.iter().any(|name| text.contains(name));
        }
    }
}

fn scan(file: &syn::File, role: Role) -> Names {
    let mut names = Names {
        role,
        ..Names::default()
    };
    names.visit_file(file);
    names
}

pub(super) fn names_git(file: &syn::File) -> bool {
    scan(file, Role::Test).git
}

pub(super) fn breaks_the_guard_rules(file: &syn::File) -> bool {
    let names = scan(file, Role::Guard);
    names.git || names.spawn
}
