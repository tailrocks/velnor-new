#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
config="${1:-$repo/.alint.yml}"
alint_bin="${ALINT:-alint}"
scanner="${NO_DOCTESTS_SCANNER:-$repo/scripts/no-doctests.py}"
work="$(mktemp -d "${TMPDIR:-/tmp}/no-doctests.XXXXXX")"
trap 'rm -rf "$work"' EXIT

rule="$work/rule.yml"
{
  printf 'version: 1\nrules:\n'
  awk '/^  - id: no-doctests/ {on = 1; print; next} /^  - id: / {on = 0} on && /^[^ #]/ {exit} on {print}' "$config"
} > "$rule"
grep -q 'id: no-doctests$' "$rule" || { echo "no-doctests rule not found in $config" >&2; exit 2; }
grep -q 'id: no-doctests-scanner' "$rule" || { echo "no-doctests-scanner rule not found in $config" >&2; exit 2; }

fails=0
# check <name> <fail|pass> <file content with printf %b escapes>
check() {
  local name="$1" expect="$2" dir="$work/$1"
  mkdir -p "$dir/crates/fx/src" "$dir/scripts"
  cp "$scanner" "$dir/scripts/no-doctests.py"
  printf '%b' "$3" > "$dir/crates/fx/src/lib.rs"
  if "$alint_bin" check -c "$rule" "$dir" >/dev/null 2>&1; then got=pass; else got=fail; fi
  if [ "$got" != "$expect" ]; then
    echo "FAIL $name: expected $expect, got $got"
    fails=$((fails + 1))
  else
    echo "ok   $name ($got)"
  fi
}

check fenced_outer      fail '/// ```\n/// let x = 1;\n/// ```\nfn f() {}\n'
check fenced_inner      fail '//! ~~~\n//! let x = 1;\n//! ~~~\n'
check blank_then_indent fail '/// text\n///\n///     code\nfn f() {}\n'
check heading_indent    fail '/// # Title\n///     code\nfn f() {}\n'
check attr_between      fail '/// prose\n///\n#[allow(dead_code)]\n///     code\nfn f() {}\n'
check crlf_blank_indent fail '/// a\r\n///\r\n///     code\r\nfn f() {}\r\n'
check include_str       fail '#[doc = include_str!("README.md")]\nfn f() {}\n'
check attr_doc_fence    fail '#[doc = "```\\nlet x = 1;\\n```"]\nfn f() {}\n'
check attr_nested_include fail '#![cfg_attr(all(), doc = include_str!("README.md"))]\nfn f() {}\n'
check indent_list_cont  pass '/// - item\n///     onto the next line\nfn f() {}\n'
check prose_cont_line   pass '/// prose\n///     let x = 1;\nfn f() {}\n'
check prose_cont_three  pass '/// one\n/// two\n///     let x = 1;\nfn f() {}\n'
check prose_cont_wide   pass '/// prose\n///       let x = 1;\nfn f() {}\n'
check prose_cont_block  pass '/**\n * prose\n *     let x = 1;\n */\nfn f() {}\n'
check prose_cont_attr   pass '#[doc = "prose\n    let x = 1;"]\nfn f() {}\n'
check quote_lazy_cont   pass '/// > quote\n///     let x = 1;\nfn f() {}\n'
check hr_indent         fail '/// ---\n///     let x = 1;\nfn f() {}\n'
check list5_bare        fail '/// -     let x = 1;\nfn f() {}\n'
check list5_after_prose fail '/// text\n/// -     let x = 1;\nfn f() {}\n'
check list5_num         fail '/// text\n/// 1.     let x = 1;\nfn f() {}\n'
check list5_star        fail '/// *     let x = 1;\nfn f() {}\n'
check list5_plus        fail '/// +     let x = 1;\nfn f() {}\n'
check list5_paren       fail '/// 1)     let x = 1;\nfn f() {}\n'
check list5_quoted      fail '/// >     - let x = 1;\nfn f() {}\n'
check list5_block       fail '/**\n * text\n * -     let x = 1;\n */\nfn f() {}\n'
check list5_attr        fail '#[doc = "text\n-     let x = 1;"]\nfn f() {}\n'
check quote5_after_prose fail '/// text\n/// >     let x = 1;\nfn f() {}\n'
check block_outer_fence fail '/** ```\n * let x = 1;\n * ```\n */\nfn f() {}\n'
check block_inner_tilde fail '/*! ~~~\n * let x = 1;\n * ~~~\n */\nfn f() {}\n'
check block_one_line    fail '/** ```let x = 1;``` */\nfn f() {}\n'
check block_fence_later fail '/**\n * prose\n *\n * ```\n * f();\n * ```\n */\nfn f() {}\n'
check block_glued_fence fail '/**```let x = 1; */\nfn f() {}\n'
check plain_prose       pass '/// plain prose\n//! more prose\nfn f() {}\n'
check block_prose       pass '/** plain prose\n * more prose\n */\n/*! also prose */\nfn f() {}\n'
check block_fence_code  pass '/** prose */\nfn f() { let s = "```"; }\n'
check plain_block_fence pass '/* ```\n * not a doc\n */\nfn f() {}\n'
check empty_block_code  pass '/**/\nfn f() { let s = "```"; }\n'
check block_star_close  pass '/** prose **/\nfn f() { let s = "```"; }\n'
check nested_block_fence fail '/** outer /* nested */\n * ```\n * let x = 1;\n * ```\n */\nfn f() {}\n'
check str_block_literal pass 'fn f() { let s = "/** ```"; }\n'
check str_inner_literal pass 'fn f() { let s = "/*! ~~~"; }\n'
check unicode_ident   pass 'fn café() {}\n/** plain prose */\nfn f() {}\n'
check shebang_block    pass '#!/usr/bin/env run /** ```\nfn f() {}\n'
check block_indent_code fail '/**\n * prose\n *\n *     let x = 1;\n */\nfn f() {}\n'
check block_inline_span pass '/** Use ```foo``` as an inline code span. */\nfn f() {}\n'
check block_inline_mid  pass '/**\n * Call ~~~ here and ``` there.\n */\nfn f() {}\n'
check block_tilde_fence fail '/**\n * prose\n * ~~~\n * f();\n * ~~~\n */\nfn f() {}\n'
check str_line_fence    pass 'fn f() { let s = "\n/// ```\n"; }\n'
check raw_str_line_fence pass 'const S: &str = r#"\n/// ```\n"#;\nfn f() {}\n'
check str_line_indent   pass 'fn f() { let s = "\n///     code\n"; }\n'
check line_inline_span  pass '/// Use ```foo``` as code.\nfn f() {}\n'
check str_slashes_fence fail 'fn f() { let u = "http://x"; }\n/// ```\n/// f();\n/// ```\nfn g() {}\n'
check raw_then_fence    fail 'const S: &str = r#"x"#;\n/// ```\nfn g() {}\n'
check attr_in_string    pass 'fn f() { let s = "#[doc = include_str!(x)]"; }\n'
check attr_after_string fail 'fn f() { let s = "a"; }\n#[doc = include_str!(README.md)]\nfn g() {}\n'
check raw_attr_body    fail '#[doc = r"```\nassert_eq!(1, 2);\n```"]\npub fn f() {}\n'
check raw_hash_attr    fail '#[doc = r#"```\nx\n```"#]\npub fn f() {}\n'
check raw_inner_attr   fail '#![doc = r"```\nx\n```"]\nfn f() {}\n'
check cfg_attr_plain   fail '#[cfg_attr(docsrs, doc = "```\nx\n```")]\npub fn f() {}\n'
check cfg_attr_raw     fail '#[cfg_attr(docsrs, doc = r"```\nx\n```")]\npub fn f() {}\n'
check ws_hash_bracket  fail '# [doc = "```\nx\n```"]\npub fn f() {}\n'
check ws_in_bracket    fail '#[ doc = "```\nx\n```" ]\npub fn f() {}\n'
check ws_inner_bang    fail '#! [doc = "```\nx\n```"]\npub fn f() {}\n'
check attr_inline_span pass '#[doc = "Use ```foo``` inline"]\npub fn f() {}\n'
check attr_fence_start fail '#[doc = "```foo``` inline"]\npub fn f() {}\n'
check let_doc_string   pass 'fn f() { let doc = "```"; }\n'
check attr_indent4    fail '#![doc = "Prose\n\n    let x = 1;\n"]\nfn f() {}\n'
check attr_nested_incl fail '#![doc = concat!("intro", include_str!("README.md"))]\nfn f() {}\n'
check bq_line_fence    fail '/// > ```\n/// let x = 1;\n/// > ```\nfn f() {}\n'
check bq_nospace       fail '/// >```\n/// let x = 1;\n/// >```\nfn f() {}\n'
check bq_bang          fail '//! > ```\n//! let x = 1;\n//! > ```\n'
check bq_block_fence   fail '/**\n * > ```\n * let x = 1;\n * > ```\n */\nfn f() {}\n'
check bq_nested_line   fail '/// > > ```\n/// let x = 1;\n/// > > ```\nfn f() {}\n'
check bq_nested_block  fail '/**\n * > > ```\n * let x = 1;\n */\nfn f() {}\n'
check bq_tilde_line    fail '/// > ~~~\n/// let x = 1;\n/// > ~~~\nfn f() {}\n'
check bq_tilde_block   fail '/**\n * > ~~~\n * let x = 1;\n */\nfn f() {}\n'
check bq_attr_fence    fail '#[doc = "> ```\nlet x = 1;\n> ```"]\nfn f() {}\n'
check bq_attr_nested   fail '#[doc = "> > ```\nlet x = 1;"]\nfn f() {}\n'
check bq_attr_tilde    fail '#[doc = "> ~~~\nlet x = 1;"]\nfn f() {}\n'
check bq_indent_line   fail '/// >     let x = 1;\nfn f() {}\n'
check bq_indent_block  fail '/**\n * >     let x = 1;\n */\nfn f() {}\n'
check bq_indent_attr   fail '#[doc = ">     let x = 1;"]\nfn f() {}\n'
check list_dash_line   fail '/// - ```\n///   let x = 1;\nfn f() {}\n'
check list_star_line   fail '/// * ```\n///   let x = 1;\nfn f() {}\n'
check list_plus_line   fail '/// + ```\n///   let x = 1;\nfn f() {}\n'
check list_num_line    fail '/// 1. ```\n///    let x = 1;\nfn f() {}\n'
check list_paren_line  fail '/// 1) ```\n///    let x = 1;\nfn f() {}\n'
check list_tilde_line  fail '/// - ~~~\n///   let x = 1;\nfn f() {}\n'
check list_star_block  fail '/**\n * * ```\n *   let x = 1;\n */\nfn f() {}\n'
check list_num_block   fail '/**\n * 1. ```\n *    let x = 1;\n */\nfn f() {}\n'
check list_attr_fence  fail '#[doc = "- ```\nlet x = 1;"]\nfn f() {}\n'
check list_bq_fence    fail '/// > - ```\n/// >   let x = 1;\nfn f() {}\n'
check bq_prose         pass '/// > quoted prose\n/// > more prose\nfn f() {}\n'
check bq_block_prose   pass '/**\n * > quoted prose\n */\nfn f() {}\n'
check bq_indent4_prose pass '/// >    not code\nfn f() {}\n'
check list_prose       pass '/// - item text\n/// 1. step text\n/// * bullet\nfn f() {}\n'
check bq_inline_span   pass '/// > Use ```foo``` as code.\nfn f() {}\n'
check list_inline_span pass '/// - Call ``` here\nfn f() {}\n'
check bq_str_literal   pass 'fn f() { let s = "> ```"; }\n'
check list_str_literal pass 'fn f() { let s = "- ```\n    x"; }\n'
check attr_hex_escape_fence fail '#![doc = "prose\\x0a```\\x0aassert_eq!(1, 2);\\x0a```"]\npub fn f() {}\n'
check attr_unicode_escape_fence fail '#![doc = "prose\\u{a}```\\u{a}assert_eq!(1, 2);\\u{a}```"]\npub fn f() {}\n'
check attr_line_cont_fence fail '#![doc = "prose\\n\\\n```\\nassert_eq!(1, 2);\\n```"]\npub fn f() {}\n'
check attr_escape_backtick_fence fail '#[doc = "\\x60\\x60\\x60\\nlet x = 1;\\n\\x60\\x60\\x60"]\npub fn f() {}\n'
check attr_unicode_backtick_fence fail '#[doc = "\\u{60}\\u{60}\\u{60}\\nlet x = 1;\\n\\u{60}\\u{60}\\u{60}"]\npub fn f() {}\n'
check attr_escape_inline_pass pass '#[doc = "Use \\x60\\x60\\x60foo inline"]\npub fn f() {}\n'
check attr_gap_comment_fence fail '#[doc /* gap */ = "```\\nassert_eq!(1, 1);\\n```"]\npub fn f() {}\n'
check attr_gap_comment_include fail '#[doc /* gap */ = include_str!("README.md")]\npub fn f() {}\n'
check attr_gap_line_comment_fence fail '#[doc // gap\n = "```\\nassert_eq!(1, 1);\\n```"]\npub fn f() {}\n'
check footnote_block_unclosed fail '/**\n * prose\n *\n * [^x]: ```\n * assert_eq!(1, 2);\n */\nfn f() {}\n'
check footnote_line_unclosed fail '/// [^x]: ```\n/// assert_eq!(1, 2);\nfn f() {}\n'
check footnote_prose_pass pass '/// [^x]: plain footnote text\n/// assert_eq!(1, 2);\nfn f() {}\n'
check cfg_attr_meta_after_doc pass '#[cfg_attr(all(), doc = "prose", deprecated(note = "```not docs```"))]\npub fn f() {}\n'
check cfg_attr_doc_concat_comma fail '#[cfg_attr(all(), doc = concat!("prose", "```\\nx\\n```"))]\npub fn f() {}\n'
check cfg_attr_doc_then_fence fail '#[cfg_attr(all(), doc = "prose", doc = "```\\nx\\n```")]\npub fn f() {}\n'
check shebang_attr_sep fail '#! /* separator */ [allow(dead_code)] /** ```\n */\nfn f() {}\n'
check line_space_tab   fail '/// \tlet x = 1;\nfn f() {}\n'
check attr_tab_indent  fail '#[doc = "prose\\n\\n\\tassert_eq!(1, 1);"]\npub fn f() {}\n'
check attr_cr_fence    fail '#[doc = "prose\\r\\r```\\rassert_eq!(1, 1);\\r```"]\npub fn f() {}\n'
check attr_gap_opener  fail '#/* gap */[doc = "```\\nassert_eq!(1, 1);\\n```"]\npub fn f() {}\n'
check attr_empty_marker fail '#[doc = "1.\\n       assert_eq!(1, 1);"]\npub fn f() {}\n'
check cfg_doc_value    pass '#![allow(unexpected_cfgs)]\n#[cfg(doc = "```not documentation```")]\npub fn f() {}\n'
check attr_env_macro   fail '#[doc = env!("MYDOC")]\npub fn f() {}\n'
check attr_margin_pass pass '#[doc = "    assert!(true);"]\npub fn f() {}\n'
check attr_margin_fence fail '#[doc = "    assert!(true);\\n\\nprose\\n\\n        code();"]\npub fn f() {}\n'
check attr_gap_macro_bang fail '#[doc = env /* gap */ !("MYDOC")]\npub fn f() {}\n'
check attr_raw_ident_doc fail '#[r#doc = "```\\nassert_eq!(1, 1);\\n```"]\npub fn f() {}\n'
check attr_gap_hash_fence fail '# /* gap */ [doc = "```\\nassert_eq!(1, 1);\\n```"]\npub fn f() {}\n'
check shebang_gap_attr  fail '#!/* g */[doc = "```\\nassert_eq!(1, 1);\\n```"]\npub fn f() {}\n'
check line_tab_indent   fail '/// text\n///\n/// \tassert_eq!(1, 1);\npub fn f() {}\n'
check block_tab_indent  fail '/**\n * prose\n *\n * \tassert_eq!(1, 1);\n */\npub fn f() {}\n'
check attr_cr_indent    fail '#![doc = "prose\\r\\r    assert_eq!(1, 1);\\r"]\npub fn f() {}\n'
check line_list_indent  fail '/// -     assert_eq!(1, 1);\npub fn f() {}\n'
check block_list_indent fail '/**\n * -     assert_eq!(1, 1);\n */\npub fn f() {}\n'
check attr_list_indent  fail '#[doc = "-     assert_eq!(1, 1);"]\npub fn f() {}\n'
check line_tab_no_space pass '/// text\n///\n///\tassert_eq!(1, 1);\npub fn f() {}\n'
check block_tab_no_indent pass '/**\n * prose\n *\n *\tassert_eq!(1, 1);\n */\npub fn f() {}\n'
check line_list_prose   pass '/// -    not code\npub fn f() {}\n'
check task_fence_line  fail '/// - [ ] ```\n///   let x = 1;\npub fn f() {}\n'
check task_fence_block fail '/**\n * - [ ] ```\n *   let x = 1;\n */\npub fn f() {}\n'
check dash_adjacent_prose pass '/// Doc.\n/// -- text\n/// --     text\npub fn f() {}\n'
check line_tab_then_space pass '/// text\n///\n///\t assert_eq!(1, 1);\npub fn f() {}\n'
check line_tab_two_tabs fail '/// text\n///\n///\t\tassert_eq!(1, 1);\npub fn f() {}\n'
check line_tab_then_four fail '/// text\n///\n///\t    assert_eq!(1, 1);\npub fn f() {}\n'
check fence_indent_after_prose pass '/// prose\n///     ```\n///     let x = 1;\n///     ```\npub fn g() {}\n'
check fence_3sp_after_prose fail '/// prose\n///    ```\n///    let x = 1;\n///    ```\npub fn k() {}\n'
check cfg_attr_predicate_doc pass '#![allow(unexpected_cfgs)]\n#[cfg_attr(doc = "```not documentation```", allow(dead_code))]\npub fn h() {}\n'

check setext_eq_line fail '/// Title\n/// ===\n///     let x = 1;\nfn f() {}\n'
check setext_eq_block fail '/** Title\n * ===\n *     let x = 1;\n */\nfn f() {}\n'
check setext_eq_attr fail '#[doc = "Title\n===\n    let x = 1;"]\nfn f() {}\n'
check starless_block_indent fail '/**\n    Prose.\n\n        let x = 1;\n*/\nfn f() {}\n'
check html_script_closed fail '/// <script></script>\n///     let x = 1;\nfn f() {}\n'
check html_pre_closed fail '/// <pre>x</pre>\n///     let x = 1;\nfn f() {}\n'
check html_comment_closed fail '/// <!-- note -->\n///     let x = 1;\nfn f() {}\n'
check html_pi_closed fail '/// <?x ?>\n///     let x = 1;\nfn f() {}\n'
check ordered_two_after_prose pass '/// prose\n/// 2.     text\npub fn f() {}\n'
check ordered_two_block_pass pass '/** prose\n * 2.     let x = 1;\n */\npub fn g() {}\n'
check ordered_two_attr_pass pass '#[doc = "prose\n2.     let x = 1;"]\npub fn h() {}\n'
check quote_indent_after_prose pass '/// prose\n///     > let x = 1;\npub fn q() {}\n'
check html_term_prose pass '/// Does `?>` work?\n/// 2.     text\nfn f() {}\n'
check html_arrow_prose pass '/// a --> b\n/// 2.     text\nfn f() {}\n'
check list_reset_prose pass '/// 1. item\n///\n/// prose\n/// 2.     text\nfn f() {}\n'
check ord0_after_prose pass '/// prose\n/// 0.     text\nfn f() {}\n'
check ord2_after_prose pass '/// prose\n/// 2.     text\nfn f() {}\n'
check ord2_after_prose_then_ord2 pass '/// prose\n/// 2. ordinary continuation\n/// 3.     text\nfn f() {}\n'
check ord2_attr_prose pass '#[doc = "prose\n2.     text"]\nfn f() {}\n'
check ord2_block_prose pass '/**\n * prose\n * 2.     text\n */\nfn f() {}\n'
check ord2_paren_prose pass '/// prose\n/// 2)     text\nfn f() {}\n'
check quote_continuation pass '/// > prose\n/// >     assert_eq!(1, 1);\nfn f() {}\n'
check quote_continuation_wide pass '/// > prose\n/// >       assert_eq!(1, 1);\nfn f() {}\n'
check quote_continuation_chain pass '/// > prose\n/// >     assert_eq!(1, 1);\n/// > more\nfn f() {}\n'
check list_heading_interrupt fail '/// - item\n/// # heading\n///     assert!(true);\nfn f() {}\n'
check raw_html_empty_container fail '/// - <pre>\n/// >\n///     assert!(true);\nfn f() {}\n'
check thematic_break_dash_list fail '/// - - -\n///     assert!(true);\nfn f() {}\n'
check thematic_break_star_list fail '/// * * *\n///     assert!(true);\nfn f() {}\n'
check empty_quote_ends_list fail '/// - item\n/// >\n///     assert!(true);\nfn f() {}\n'
check nested_quote_keeps_list fail '/// - item\n///   > continuation\n///       assert!(true);\nfn f() {}\n'
check nested_ordered_after_prose fail '/// prose\n/// 1. 2.     compile_error!("ran");\npub fn n1() {}\n'
check ordered_after_quote fail '/// > quote\n/// 2.     compile_error!("ran");\npub fn n2() {}\n'
check lazy_ordered_in_quote fail '/// > quote\n/// continuation\n/// 2.     compile_error!("x");\nfn f() {}\n'
check quote_type7_code fail '/// text\n/// > <x>\n///     assert_eq!(1, 1);\npub fn f() {}\n'
check footnote_indent4_prose pass '/// text[^x]\n///\n/// [^x]: footnote\n///\n///     continuation\npub fn f() {}\n'
check footnote_fenced_continuation fail '/// [^x]: footnote\n///\n///     ```\n///     assert!(true);\n///     ```\nfn f() {}\n'
check block_two_tab_indent fail '/**\n *\t\tassert!(true);\n*/\nfn f() {}\n'
check list_after_quote_continuation pass '/// > prose\n/// - item\n///       continuation text\nfn f() {}\n'
check list_after_quote_blank_code fail '/// > prose\n/// - item\n///\n///       assert!(true);\nfn f() {}\n'
check declaration_splits_line_docs fail '/// <pre>\npub struct B; /// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n'
check setext_same_container pass '/// > prose\n/// ===\n///     assert!(true);\nfn f() {}\n'
check setext_four_space_underline pass '/// prose\n///     ===\n///     assert!(true);\nfn f() {}\n'
check block_html_indented fail '/**\n * prose\n *\n *     <pre>\n */\nfn f() {}\n'
check block_single_line_list fail '/** *     assert!(true); */\nfn f() {}\n'
check task_list_heading fail '/// - [ ] # heading\n///       assert!(true);\nfn f() {}\n'
check tuple_field_doc_state fail 'pub struct S(#[doc = "<pre>"] (), #[doc = "```\\nassert!(true);\\n```"] ());\n'
check setext_eq_indent fail '/// prose\n/// ===\n///     assert_eq!(1, 1);\nfn f() {}\n'
check html_block_fence pass '/// <div>\n/// > ```\n/// > assert_eq!(1, 1);\n/// > ```\n/// </div>\nfn f() {}\n'
check html_after_prose pass '/// prose\n/// <div>\n/// ```\n/// assert_eq!(1, 1);\n/// ```\nfn f() {}\n'
check html_span_block_start pass '/// <span>\n/// ```\n/// assert_eq!(1, 1);\n/// ```\nfn f() {}\n'
check html_one_line_comment fail '/// <!-- comment -->\n///     assert_eq!(1, 2);\nfn f() {}\n'
check html_one_line_script fail '/// <script></script>\n///     assert_eq!(1, 2);\nfn f() {}\n'
check html_one_line_prose fail '/// prose\n/// <!-- comment -->\n///     assert_eq!(1, 2);\nfn f() {}\n'
check html_multiline_close fail '/// <!--\n/// -->\n///     assert_eq!(1, 2);\nfn f() {}\n'
check html_pre_raw_fence pass '/// <pre>\n/// ```\n/// assert_eq!(1, 1);\n/// ```\n/// </pre>\nfn f() {}\n'
check quote_code_span pass '/// > ```foo``` inline\nfn f() {}\n'
check line_code_span_start pass '/// ```foo``` inline\nfn f() {}\n'
check quote_raw_continuation pass '/// > <!--\n/// > ```\n/// > assert_eq!(1, 1);\n/// > -->\nfn f() {}\n'
check item_dash_pre_indented_fence pass '/// - <pre>\n///   ```rust\n///   assert_eq!(1, 1);\n///   ```\npub fn f() {}\n'
check item_dash_comment_indented_fence pass '/// - <!--\n///   ```rust\n///   assert_eq!(1, 1);\n///   -->\npub fn f() {}\n'
check item_ordered_pre_indented_fence pass '/// 1. <pre>\n///    ```rust\n///    assert_eq!(1, 1);\n///    ```\npub fn f() {}\n'
check item_lazy_text_pre_col0_pass pass '/// - item\n/// <pre>\n/// ```rust\n/// assert_eq!(1, 1);\n/// ```\npub fn f() {}\n'
check cdata_upper_fence pass '/// <![CDATA[\n/// ```\n/// assert_eq!(1, 2);\n/// ```\npub fn f() {}\n'
check type6_self_close_fence pass '/// <div/>\n/// ```\n/// assert_eq!(1, 2);\n/// ```\npub fn f() {}\n'
check attr_split_across_item pass '#[doc = "<pre>"]\npub fn g() {}\n#[doc = "</pre>\\n```\\nassert_eq!(1, 2);\\n```"]\npub fn f() {}\n'
check list5_pre_html       fail '/// -     <pre>\npub fn f() {}\n'
check ordered_cont_blank_indent fail '/// prose\n/// 2. more\n///\n///     code\npub fn f() {}\n'
check inner_outer_html_attr fail '#![doc = "<pre>"]\n#[doc = "```\\nassert!(true);\\n```"]\npub fn f() {}\n'
check thematic_two_underscores pass '/// __\n///     code\npub fn f() {}\n'
check attr_tab_common_margin pass '#[doc = "\\tassert!(true);"]\npub fn f() {}\n'
check list_then_quote_code fail '/// - item\n/// >     assert!(true);\npub fn f() {}\n'
check list_relative_hr     fail '/// - item\n///     ---\n///       assert!(true);\npub fn f() {}\n'
check footnote_empty_quote fail '/// [^x]: note\n/// >\n///     assert!(true);\npub fn f() {}\n'
check nested_list_cont     pass '/// - - item\n///       continuation text\npub fn f() {}\n'
check triple_list_cont     pass '/// - - - item\n///       continuation text\npub fn f() {}\n'
check block_margin_tab     pass '/** \tassert!(true); */\npub fn f() {}\n'
check block_margin_tab_prose fail '/**\n * prose\n *\n * \tassert!(true);\n */\npub fn f() {}\n'
check concat_split_html    fail '#[doc = concat!("<span>", "text\\n```\\nassert!(true);\\n```")]\npub fn f() {}\n'
check ordered_cont_html    fail '/// prose\n/// 2. <span>\n///    ```\n///    assert!(true);\n///    ```\npub fn f() {}\n'
check list_relative_html   fail '/// - item\n///\n///     <!-- note -->\n///       assert!(true);\npub fn f() {}\n'
check indented_footnote_code fail '/// prose\n///\n///     [^x]: note\npub fn f() {}\n'
check footnote_continuation pass '/// [^x]: note\n///\n///     more note\npub fn f() {}\n'
check concat_numeric_arg   fail '#[doc = concat!("<span>", 42, "\\n```\\nassert!(true);\\n```")]\npub fn f() {}\n'
check concat_bool_arg      fail '#[doc = concat!("a", true, "b")]\npub fn f() {}\n'
check list_relative_quote  fail '/// - item\n///     >\n///       assert!(true);\npub fn f() {}\n'
check list_html_then_quote fail '/// - <div>\n/// >     assert!(true);\npub fn f() {}\n'
check footnote_list_relative_end fail '/// - item\n///\n///   [^x]: note\n///     # heading\n///       assert!(true);\npub fn f() {}\n'
check attr_line_shared_html fail '#[doc = "<pre>"]\n/// </pre>\n#[doc = "\\n    assert!(true);\\nprose"]\npub fn f() {}\n'
check attr_after_raw_line  pass '/// <pre>\n#[doc = "```\\nassert!(true);\\n```"]\npub fn f() {}\n'
check line_blank_joined    pass '/// prose\n\n/// more\n///     code\npub fn f() {}\n'
check list_nested_quote_cont pass '/// - item\n///     > q\n///     > more\npub fn f() {}\n'
check cfg_attr_html_then_line_fence fail '#[cfg_attr(any(), doc = "<div>")]\n/// ```rust\n/// x\n/// ```\npub fn f(){}\n'
check cfg_attr_html_then_attr_fence fail '#[cfg_attr(any(), doc = "<div>")]\n#[doc = "```rust\\nx\\n```"]\npub fn f(){}\n'
check cfg_attr_feature_gate_html fail '#[cfg_attr(feature = "x", doc = "<pre>")]\n/// ```rust\n/// x\n/// ```\npub fn f(){}\n'
check cfg_attr_list_then_indent fail '#[cfg_attr(feature = "x", doc = "- item")]\n///     code\npub fn f(){}\n'
check cfg_attr_empty_closes_html fail '/// <div>\n#[cfg_attr(all(), doc = "")]\n#[doc = "```rust\\nx\\n```"]\npub fn f(){}\n'
check cfg_attr_newline_closes_html fail '/// <div>\n#[cfg_attr(all(), doc = "\\n")]\n/// ```rust\n/// x\n/// ```\npub fn f(){}\n'
check cfg_attr_blank_closes_html fail '/// <div>\n#[cfg_attr(all(), doc = "\\n\\n")]\n#[doc = "```rust\\nx\\n```"]\npub fn f(){}\n'
check cfg_attr_closes_raw  fail '/// <pre>\n#[cfg_attr(all(), doc = "</pre>")]\n#[doc = "```rust\\nx\\n```"]\npub fn f(){}\n'
check cfg_attr_raw_then_indent fail '#[cfg_attr(all(), doc = "<pre>")]\n/// </pre>\n#[doc = "\\n    code"]\npub fn f(){}\n'

missing="$work/scanner_missing"
mkdir -p "$missing/crates/fx/src"
printf '%b' '/** ```\n * f();\n * ```\n */\nfn f() {}\n' > "$missing/crates/fx/src/lib.rs"
if "$alint_bin" check -c "$rule" "$missing" >/dev/null 2>&1; then got=pass; else got=fail; fi
if [ "$got" != fail ]; then
  echo "FAIL scanner_missing: expected fail, got $got"
  fails=$((fails + 1))
else
  echo "ok   scanner_missing (fail)"
fi

bad_utf8="$work/not_utf8"
mkdir -p "$bad_utf8/scripts"
cp "$repo/scripts/no-doctests.py" "$bad_utf8/scripts/"
printf 'fn f() { let s = "caf\xe9"; }\n' > "$bad_utf8/bad.rs"
out="$(python3 -I "$bad_utf8/scripts/no-doctests.py" "$bad_utf8/bad.rs" 2>&1)" && utf_rc=0 || utf_rc=$?
if [ "$utf_rc" -eq 1 ] && printf '%s' "$out" | grep -q 'not valid UTF-8' && ! printf '%s' "$out" | grep -q Traceback; then
  echo "ok   non_utf8_error (fail, one line)"
else
  echo "FAIL non_utf8_error: rc=$utf_rc output=$out"
  fails=$((fails + 1))
fi

if [ "$fails" -ne 0 ]; then
  echo "no-doctests fixtures: $fails failing"
  exit 1
fi
echo "no-doctests fixtures: OK"
