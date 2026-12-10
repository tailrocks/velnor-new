// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::{Command, Stdio};

const LS: &str = "/bin/ls";
const WRITING: [&str; 8] = [
    "write",
    "append",
    "add_file",
    "add_subdirectory",
    "delete_child",
    "delete",
    "writesecurity",
    "chown",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AclEntry {
    pub(crate) allow: bool,
    pub(crate) permissions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AclError {
    Listing,
    NotUtf8,
    Unparsable,
}

pub(crate) fn grants_write(path: &Path) -> bool {
    acl_entries(path).map_or(true, |entries| allows_writing(&entries))
}

fn allows_writing(entries: &[AclEntry]) -> bool {
    entries.iter().any(|entry| {
        entry.allow
            && entry
                .permissions
                .iter()
                .any(|name| WRITING.contains(&name.as_str()))
    })
}

pub(crate) fn has_any_acl(text: &str) -> bool {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let marker = lines
        .next()
        .and_then(|line| line.split_whitespace().next())
        .and_then(|mode| mode.as_bytes().get(10).copied());
    marker == Some(b'+') || lines.next().is_some()
}

pub(crate) fn command(lister: &Path, path: &Path) -> Command {
    let mut command = Command::new(lister);
    command
        .env_clear()
        .env("LC_ALL", "C")
        .arg(if cfg!(target_os = "macos") {
            "-lde"
        } else {
            "-ld"
        })
        .arg("--")
        .arg(path);
    command
}

pub(crate) fn acl_entries(path: &Path) -> Result<Vec<AclEntry>, AclError> {
    if !cfg!(target_os = "macos") {
        return Ok(Vec::new());
    }
    let output = command(Path::new(LS), path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| AclError::Listing)?;
    if !output.status.success() {
        return Err(AclError::Listing);
    }
    parse(&String::from_utf8(output.stdout).map_err(|_| AclError::NotUtf8)?)
}

fn parse(listing: &str) -> Result<Vec<AclEntry>, AclError> {
    let mut lines = listing.lines().filter(|line| !line.trim().is_empty());
    if lines.next().is_none() {
        return Err(AclError::Unparsable);
    }
    lines.map(entry).collect()
}

fn entry(line: &str) -> Result<AclEntry, AclError> {
    let (index, rest) = line
        .trim_start()
        .split_once(": ")
        .ok_or(AclError::Unparsable)?;
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(AclError::Unparsable);
    }
    let (head, permissions) = rest.rsplit_once(' ').ok_or(AclError::Unparsable)?;
    let allow = if head.ends_with(" allow") {
        true
    } else if head.ends_with(" deny") {
        false
    } else {
        return Err(AclError::Unparsable);
    };
    Ok(AclEntry {
        allow,
        permissions: permissions.split(',').map(str::to_owned).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str =
        "drwxr-xr-x+ 5 user  staff  160 Nov 29 10:00 /path/x\n 0: group:everyone deny delete\n";
    const ALLOW: &str = "drwxr-xr-x+ 5 user  staff  160 Nov 29 10:00 /x\n 0: user:Some Name allow list,add_file,search,delete_child,file_inherit\n 1: group:everyone deny delete\n";

    #[test]
    fn a_deny_delete_entry_is_an_acl_that_grants_no_write() {
        let entries = parse(LISTING).expect("parse");
        assert_eq!(
            entries,
            vec![AclEntry {
                allow: false,
                permissions: vec!["delete".to_owned()]
            }]
        );
    }

    #[test]
    fn an_allow_entry_with_a_writing_permission_is_parsed_with_its_name_spaces() {
        let entries = parse(ALLOW).expect("parse");
        assert_eq!(entries.len(), 2);
        assert!(entries[0].allow);
        assert!(entries[0].permissions.iter().any(|name| name == "add_file"));
        assert!(!entries[1].allow);
    }

    #[test]
    fn a_plus_after_the_mode_bits_marks_an_acl_and_only_there() {
        let plain = "drwxr-xr-x  5 user  staff  160 Nov 29 10:00 /x\n";
        let marked = "drwxr-xr-x+ 5 user  staff  160 Nov 29 10:00 /x\n";
        let plus_in_name = "drwxr-xr-x  5 user  staff  160 Nov 29 10:00 /a+b\n";
        assert!(!has_any_acl(plain));
        assert!(!has_any_acl(plus_in_name));
        assert!(has_any_acl(marked));
        assert!(has_any_acl(&format!("{plain}{plain}")));
    }

    #[test]
    fn the_two_policies_differ_on_a_deny_delete_entry() {
        let entries = parse(LISTING).expect("parse");
        assert!(!allows_writing(&entries));
        assert!(has_any_acl(LISTING));
    }

    #[test]
    fn a_plus_in_the_mode_column_alone_is_an_acl_that_grants_no_write() {
        let marked = "drwxr-xr-x+ 5 user  staff  160 Nov 29 10:00 /x\n";
        let entries = parse(marked).expect("parse");
        assert_eq!(entries, Vec::new());
        assert!(!allows_writing(&entries));
        assert!(has_any_acl(marked));
    }

    #[test]
    fn a_listing_without_acl_lines_has_no_entries() {
        let plain = "drwx------ 5 user  staff  160 Nov 29 10:00 /x\n";
        assert_eq!(parse(plain), Ok(Vec::new()));
    }

    #[test]
    fn a_garbled_acl_line_is_an_error_not_an_absence() {
        let garbled = "drwx------+ 5 user staff 160 Nov 29 10:00 /x\n something odd\n";
        assert_eq!(parse(garbled), Err(AclError::Unparsable));
        let no_verdict = "drwx------+ 5 u s 1 Nov 29 10:00 /x\n 0: user:a maybe write\n";
        assert_eq!(parse(no_verdict), Err(AclError::Unparsable));
        assert_eq!(parse(""), Err(AclError::Unparsable));
    }
}
