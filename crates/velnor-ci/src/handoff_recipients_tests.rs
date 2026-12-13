// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn a_recipient_list_names_each_job_once_with_assets_it_can_index() {
    let json = r#"[{"job_key":"a","job_name":"A (x)","timeout_minutes":30,"assets":[0]},{"job_key":"b","job_name":"B","timeout_minutes":5}]"#;
    assert_eq!(parse_recipients(json, 1).map(|list| list.len()), Ok(2));
    for bad in [
        r#"[{"job_key":"a","job_name":"A","timeout_minutes":3},{"job_key":"a","job_name":"B","timeout_minutes":3}]"#,
        r#"[{"job_key":"a","job_name":"A","timeout_minutes":3,"assets":[1]}]"#,
        r#"[{"job_key":"a","job_name":"A","timeout_minutes":3},{"job_key":"b","job_name":"A","timeout_minutes":3}]"#,
        r#"[{"job_key":"a","job_name":"A","timeout_minutes":0}]"#,
        "[]",
    ] {
        assert!(parse_recipients(bad, 1).is_err(), "{bad}");
    }
}

#[test]
fn a_key_comes_only_from_the_one_step_named_velnor_key_with_a_valid_key() {
    let key = encode_public(&[9_u8; 32]);
    let named = format!("velnor-key {key}");
    assert_eq!(key_from_steps(&["Check out", &named]), Ok(Some([9_u8; 32])));
    assert_eq!(key_from_steps(&["Check out"]), Ok(None));
    assert!(key_from_steps(&[&named, &named]).is_err());
    assert!(key_from_steps(&["velnor-key"]).is_err());
    assert!(key_from_steps(&["velnor-key not-a-key"]).is_err());
}
