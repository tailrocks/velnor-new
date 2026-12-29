// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn a_nested_root_is_restored_below_its_outer_root_after_the_outer_replaced_a_link() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("velnor-restore-{}", uuid::Uuid::new_v4()));
    let _cleanup = Cleanup(dir.clone());
    let source = dir.join("source/data");
    fs::create_dir_all(source.join("sub"))?;
    fs::write(source.join("sub/f"), "inner")?;
    fs::write(source.join("top"), "outer")?;
    let archive = dir.join("in.tar");
    pack(
        &[source.clone(), source.join("sub")],
        &job(),
        File::create(&archive)?,
        None,
    )?;
    let workspace = dir.join("workspace");
    let outside = dir.join("outside");
    fs::create_dir_all(&workspace)?;
    fs::create_dir(&outside)?;
    std::os::unix::fs::symlink(&outside, workspace.join("data"))?;
    let data = workspace.join("data");
    unpack(
        &archive,
        &[data.clone(), data.join("sub")],
        &job(),
        Umask::read(),
        None,
    )?;
    let restored = fs::read_to_string(data.join("sub/f")).ok();
    let leaked = fs::read_dir(&outside)?.count();
    assert!(fs::symlink_metadata(&data)?.is_dir());
    assert_eq!(restored.as_deref(), Some("inner"));
    assert_eq!(leaked, 0);
    Ok(())
}

#[test]
fn a_nested_root_under_an_outer_root_restored_as_a_file_is_refused() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("velnor-restore-{}", uuid::Uuid::new_v4()));
    let _cleanup = Cleanup(dir.clone());
    let workspace = dir.join("workspace");
    fs::create_dir_all(&workspace)?;
    let archive = dir.join("in.tar");
    write_tar(
        &archive,
        &[
            ("0", EntryType::Regular, None),
            ("1/", EntryType::Directory, None),
        ],
    )?;
    let data = workspace.join("data");
    let result = unpack(
        &archive,
        &[data.clone(), data.join("sub")],
        &job(),
        Umask::read(),
        None,
    );
    let error = result.err().map(|error| format!("{error:#}"));
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("was restored as a link or file")),
        "{error:?}"
    );
    assert!(fs::symlink_metadata(&data)?.is_file());
    Ok(())
}

#[test]
fn a_sibling_spelled_with_dotdot_does_not_nest_under_a_regular_root_or_descend_parent() -> Result<()>
{
    let dir = std::env::temp_dir().join(format!("velnor-restore-{}", uuid::Uuid::new_v4()));
    let _cleanup = Cleanup(dir.clone());
    let workspace = dir.join("workspace");
    fs::create_dir_all(workspace.join("data"))?;
    let archive = dir.join("in.tar");
    write_tar(
        &archive,
        &[
            ("0/", EntryType::Directory, None),
            ("1/", EntryType::Directory, None),
            ("1/f", EntryType::Regular, None),
        ],
    )?;
    let data = workspace.join("data");
    let other = data.join("../other");
    unpack(&archive, &[data, other], &job(), Umask::read(), None)?;
    assert_eq!(fs::read_to_string(workspace.join("other/f"))?, "data");

    let linked_ws = dir.join("linked");
    fs::create_dir_all(linked_ws.join("sub/deep"))?;
    std::os::unix::fs::symlink("sub/deep", linked_ws.join("data"))?;
    let linked_archive = dir.join("linked.tar");
    write_tar(
        &linked_archive,
        &[
            ("1/", EntryType::Directory, None),
            ("1/f", EntryType::Regular, None),
            ("0/", EntryType::Directory, None),
        ],
    )?;
    let linked_data = linked_ws.join("data");
    let linked_other = linked_data.join("../other");
    let refused = unpack(
        &linked_archive,
        &[linked_data, linked_other],
        &job(),
        Umask::read(),
        None,
    );
    let error = refused.err().map(|error| format!("{error:#}"));
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("leaves another declared path through a link")),
        "{error:?}"
    );
    assert!(!linked_ws.join("sub/other").exists());
    Ok(())
}

#[test]
fn a_trailing_dotdot_path_does_not_follow_an_archive_link_into_another_root() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("velnor-restore-{}", uuid::Uuid::new_v4()));
    let _cleanup = Cleanup(dir.clone());
    let workspace = dir.join("workspace");
    let temp = dir.join("temp");
    fs::create_dir_all(&workspace)?;
    fs::create_dir_all(temp.join("sub"))?;
    let target = temp.join("sub");
    let target_text = target.to_str().context("utf8 target")?;
    let archive = dir.join("in.tar");
    write_tar(
        &archive,
        &[
            ("0/data", EntryType::Symlink, Some(target_text)),
            ("1/escaped", EntryType::Regular, None),
        ],
    )?;
    let job = JobRoots::open(&workspace, &temp, &temp)?;
    let result = unpack(
        &archive,
        &[workspace.clone(), workspace.join("data/..")],
        &job,
        Umask::read(),
        None,
    );
    let error = result.err().map(|error| format!("{error:#}"));
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("leaves another declared path through a link")),
        "{error:?}"
    );
    assert_eq!(fs::read_dir(&temp)?.count(), 1);
    Ok(())
}
