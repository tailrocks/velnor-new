// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{
    CompileInputs, HelperRelease, InputKey, InputOwner, RepoPath, RepoView, RustCiConfig,
    RustMember, RustRoot, UnownedPackage,
};

use crate::audit_job::audited_on_pull_requests;
use crate::config_exclude::InferredSources;
use crate::doc_steps::modules::{
    ModuleFile, ModuleWalk, declares_file_module, directory_of, resolve_tracked,
};
use crate::doc_steps::tokens::{Token, tokens};
use crate::error::DetectError;
use crate::lock::{LOCK_PATH, parse_lock};
use crate::reads::{INPUTS_LOCK, parse_inputs_lock};
use crate::select::relative;
use crate::toml_file::table;

const MACROS: &[&str] = &["include_str", "include_bytes", "include"];

pub(crate) fn add_embedded_inputs(
    inputs: &mut CompileInputs,
    view: &RepoView,
    roots: &[RustRoot],
    unowned: &BTreeMap<RepoPath, UnownedPackage>,
    config: &RustCiConfig,
) {
    let evidence = IncludeEvidence::of(
        view.files
            .get(&LOCK_PATH)
            .and_then(|bytes| parse_lock(bytes).ok())
            .as_ref(),
        config,
    );
    let members: Vec<&RustMember> = roots.iter().flat_map(|root| &root.members).collect();
    let inferred = InferredSources::new(config, &view.tracked_paths);
    for member in &members {
        let owner = InputOwner::at(member.name.clone(), member.manifest.clone());
        for key in Scan::member(view, member, &members, evidence, &inferred).run() {
            inputs.entry(key).or_default().insert(owner.clone());
        }
    }
    for (manifest, package) in unowned {
        let owner = InputOwner::at(package.name.clone(), manifest.clone());
        for key in dependency_inputs(view, manifest) {
            inputs.entry(key).or_default().insert(owner.clone());
        }
    }
}

fn dependency_inputs(view: &RepoView, manifest: &RepoPath) -> BTreeSet<InputKey> {
    let Some(table) = view.files.get(manifest).and_then(|bytes| table(bytes).ok()) else {
        return BTreeSet::new();
    };
    let lib = table.get("lib");
    let package = table.get("package");
    let autolib = package
        .and_then(|package| package.get("autolib"))
        .and_then(toml::Value::as_bool);
    let build = package.and_then(|package| package.get("build"));
    let base = directory_of(manifest);
    let mut unresolved = false;
    let library = (lib.is_some() || autolib != Some(false)).then(|| {
        lib.and_then(|lib| lib.get("path"))
            .and_then(toml::Value::as_str)
            .unwrap_or("src/lib.rs")
    });
    let build_script = (build.and_then(toml::Value::as_bool) != Some(false))
        .then(|| build.and_then(toml::Value::as_str).unwrap_or("build.rs"));
    let targets: BTreeSet<_> = library
        .into_iter()
        .chain(build_script)
        .filter_map(|path| resolve_tracked(view, &base, path, || unresolved = true))
        .collect();
    let directory = manifest.parent();
    let mut scan = Scan {
        view,
        directory: directory.as_ref(),
        evidence: IncludeEvidence::SourceOnly,
        reads: BTreeSet::new(),
        inferred: BTreeSet::new(),
        walk: ModuleWalk::new(targets.iter().map(|path| (path, true, ()))),
    };
    for target in &targets {
        if relative(directory.as_ref(), target).is_none() {
            scan.reads.insert(InputKey::Path(target.clone()));
        }
    }
    if unresolved {
        scan.reads.insert(InputKey::Unresolved);
    }
    scan.run()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IncludeEvidence {
    Audited,
    SourceOnly,
}

impl IncludeEvidence {
    pub(crate) fn of(helper: Option<&HelperRelease>, config: &RustCiConfig) -> Self {
        if audited_on_pull_requests(helper, config) {
            Self::Audited
        } else {
            Self::SourceOnly
        }
    }
}

enum Embedded<'t> {
    Literal(&'t str),
    ManifestDir(String),
    Output,
    Unresolved,
}

struct Scan<'a> {
    view: &'a RepoView,
    directory: Option<&'a RepoPath>,
    evidence: IncludeEvidence,
    reads: BTreeSet<InputKey>,
    inferred: BTreeSet<&'a RepoPath>,
    walk: ModuleWalk<()>,
}

impl<'a> Scan<'a> {
    fn member(
        view: &'a RepoView,
        member: &'a RustMember,
        members: &[&RustMember],
        evidence: IncludeEvidence,
        inferred: &InferredSources<'_>,
    ) -> Self {
        let nested: Vec<&RepoPath> = members
            .iter()
            .filter(|other| other.manifest != member.manifest)
            .filter_map(|other| other.directory.as_ref())
            .collect();
        let targets: BTreeSet<_> = member
            .targets
            .iter()
            .filter_map(|target| target.source.as_ref())
            .collect();
        let mut bases = vec![(member.directory.clone(), Some(&member.manifest))];
        bases.extend(
            targets
                .iter()
                .filter(|source| relative(member.directory.as_ref(), source).is_none())
                .map(|source| (source.parent(), None)),
        );
        let inferred: BTreeSet<_> = view
            .tracked_paths
            .iter()
            .filter(|path| {
                targets.contains(path)
                    || (is_rust_source(path)
                        && bases.iter().any(|(base, manifest)| {
                            inferred.contains(base.as_ref(), *manifest, path)
                                && !nested.iter().any(|directory| {
                                    Some(*directory) != base.as_ref()
                                        && relative(base.as_ref(), directory).is_some()
                                        && relative(Some(directory), path).is_some()
                                })
                        }))
            })
            .collect();
        let walk = ModuleWalk::new(
            inferred
                .iter()
                .map(|&path| (path, targets.contains(path), ())),
        );
        Self {
            view,
            directory: member.directory.as_ref(),
            evidence,
            reads: BTreeSet::new(),
            inferred,
            walk,
        }
    }

    fn run(mut self) -> BTreeSet<InputKey> {
        while let Some((file, ())) = self.walk.next() {
            match self.view.files.get(&file.path) {
                Some(bytes) => self.scan(&file, &String::from_utf8_lossy(bytes)),
                None if self.view.symlinks.contains(&file.path) || !is_rust_source(&file.path) => {
                    self.reads.insert(InputKey::Unresolved);
                }
                None => {}
            }
        }
        self.reads
    }

    fn scan(&mut self, file: &ModuleFile, text: &str) {
        let tokens = tokens(text);
        let mut unresolved = false;
        let children = file.children(&tokens, |base, path| {
            resolve_tracked(self.view, base, path, || unresolved = true)
        });
        if unresolved || children.unresolved {
            self.reads.insert(InputKey::Unresolved);
        }
        for (child, _) in children.files {
            if !self.inferred.contains(&child.path) {
                self.reads.insert(InputKey::Path(child.path.clone()));
            }
            self.walk.extend([(child, ())]);
        }
        for (at, token) in tokens.iter().enumerate() {
            let Token::Ident(name) = token else { continue };
            if !MACROS.contains(name) {
                continue;
            }
            let [
                Token::Punct('!'),
                Token::Punct('(' | '[' | '{'),
                argument @ ..,
            ] = &tokens[at + 1..]
            else {
                continue;
            };
            let audited = self.evidence == IncludeEvidence::Audited;
            let resolved = match embedded(argument) {
                Embedded::Literal(literal) => literal_path(literal).and_then(|path| {
                    resolve_tracked(self.view, &directory_of(&file.path), path, || {})
                }),
                Embedded::ManifestDir(joined) if audited => {
                    joined.strip_prefix('/').and_then(|path| {
                        resolve_tracked(self.view, &self.directory_parts(), path, || {})
                    })
                }
                Embedded::Output if audited => continue,
                Embedded::ManifestDir(_) | Embedded::Output | Embedded::Unresolved => None,
            };
            let Some(resolved) = resolved else {
                self.reads.insert(InputKey::Unresolved);
                continue;
            };
            if *name == "include" {
                self.follow(&resolved);
            }
            self.reads.insert(InputKey::Path(resolved));
        }
    }

    fn directory_parts(&self) -> Vec<&'a str> {
        self.directory.map_or_else(Vec::new, |directory| {
            directory.as_str().split('/').collect()
        })
    }

    fn follow(&mut self, included: &RepoPath) {
        if self.view.files.contains_key(included) || is_rust_source(included) {
            self.walk
                .extend([(ModuleFile::inferred(included, true), ())]);
        } else {
            self.reads.insert(InputKey::Unresolved);
        }
    }
}

fn embedded<'t>(argument: &[Token<'t>]) -> Embedded<'t> {
    match argument {
        [Token::Str(literal), ..] => Embedded::Literal(literal),
        [
            Token::Ident("concat"),
            Token::Punct('!'),
            Token::Punct('('),
            Token::Ident("env"),
            Token::Punct('!'),
            Token::Punct('('),
            Token::Str(variable),
            Token::Punct(')'),
            rest @ ..,
        ] => match (*variable, literals(rest)) {
            ("CARGO_MANIFEST_DIR", Some(joined)) => Embedded::ManifestDir(joined),
            ("OUT_DIR", Some(joined)) if !joined.split('/').any(|part| part == "..") => {
                Embedded::Output
            }
            _ => Embedded::Unresolved,
        },
        _ => Embedded::Unresolved,
    }
}

fn literals(rest: &[Token<'_>]) -> Option<String> {
    let mut joined = String::new();
    let mut rest = rest;
    loop {
        match rest {
            [Token::Punct(','), Token::Str(literal), tail @ ..] => {
                joined.push_str(literal_path(literal)?);
                rest = tail;
            }
            [Token::Punct(')'), ..] | [Token::Punct(','), Token::Punct(')'), ..] => {
                return Some(joined);
            }
            _ => return None,
        }
    }
}

fn literal_path(literal: &str) -> Option<&str> {
    (!literal.contains('\\')).then_some(literal)
}

#[must_use]
pub fn is_rust_source(path: &RepoPath) -> bool {
    std::path::Path::new(path.as_str())
        .extension()
        .is_some_and(|extension| extension == "rs")
}

pub(crate) fn locked_inputs(view: &RepoView) -> Result<CompileInputs, DetectError> {
    view.files.get(&INPUTS_LOCK).map_or_else(
        || Ok(CompileInputs::new()),
        |bytes| parse_inputs_lock(bytes),
    )
}

#[must_use]
pub fn is_plain_source(path: &RepoPath, bytes: &[u8]) -> bool {
    is_rust_source(path)
        && !bytes.windows(7).any(|window| window == b"include")
        && !(bytes.windows(3).any(|window| window == b"mod")
            && declares_file_module(&tokens(&String::from_utf8_lossy(bytes))))
}
