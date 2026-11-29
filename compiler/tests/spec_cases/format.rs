use crate::support::{Mode, Outcome, extract, validate_inventory};

pub(super) const SMALL: &str = r#"### lex-001 example
- 主根拠：`[src.encoding]`
- 結果：正常終了

自由な説明。

```suz
fn main() -> u8 { return 0 }
```

"#;

const ONE_CASE_INVENTORY: &str = r#"## 目次と件数

| 分野 | ID接頭辞 | 対応する仕様 | 件数 |
|---|---|---|---:|
| 例 | `lex` | 任意 | 1 |
| 合計 | | | 1 |

### 結果別件数

| 結果 | 件数 | 設定分 |
|---|---:|---:|
| 受理 | 1 | 1 |
| コンパイルエラー | 0 | 0 |
| 実行時パニック | 0 | 0 |
| 診断設定の比較 | 0 | 0 |
| 合計 | 1 | 1 |

## 欠番一覧

| 欠番ID | 移管先テスト |
|---|---|

"#;

#[test]
fn split_catalog_checks_cross_file_duplicates_and_missing_cases() {
    use crate::{support::catalog, test_util::TemporaryDirectory};
    use std::fs;

    let directory = TemporaryDirectory::new();
    fs::write(directory.0.join("spec-cases.md"), ONE_CASE_INVENTORY).unwrap();
    let cases = directory.0.join("spec-cases");
    fs::create_dir(&cases).unwrap();
    fs::write(cases.join("lex.md"), SMALL).unwrap();
    assert_eq!(catalog::load(&directory.0).unwrap().len(), 1);

    fs::write(cases.join("duplicate.md"), SMALL).unwrap();
    assert!(
        catalog::load(&directory.0)
            .unwrap_err()
            .contains("duplicate ID across files")
    );
    fs::remove_file(cases.join("duplicate.md")).unwrap();
    fs::remove_file(cases.join("lex.md")).unwrap();
    assert!(
        catalog::load(&directory.0)
            .unwrap_err()
            .contains("spec-cases.md: outcome: mismatch for `受理`")
    );
}

#[test]
fn malformed_markdown_is_rejected() {
    for (input, message) in [
        (format!("{SMALL}{SMALL}"), "duplicate ID"),
        (SMALL.replace("```suz", "```rust"), "unlabelled fence"),
        (SMALL.replace("lex-001", "../bad"), "invalid case heading"),
        (SMALL.replacen("\n```\n", "\n", 1), "unclosed fence"),
        (
            SMALL.replace("```suz\nfn main() -> u8 { return 0 }\n```", ""),
            "missing source",
        ),
        (format!("{SMALL}\n```suz\nother\n```\n"), "duplicate source"),
        (
            SMALL.replace("- 主根拠：`[src.encoding]`\n", ""),
            "missing primary rule",
        ),
        (
            SMALL.replace("```suz", "**ソースの誤記：**\n\n```suz"),
            "unlabelled fence",
        ),
    ] {
        let error = extract(&input).unwrap_err();
        assert!(error.contains(message), "expected {message}, got {error}");
    }
}

#[test]
fn legacy_table_format_is_rejected() {
    for label in [
        "**期待結果：**",
        "**コンパイル診断：**",
        "**パニック診断：**",
        "**警告：**",
    ] {
        let legacy = format!(
            "### lex-001 example\n- 主根拠：`[src.encoding]`\n- 結果：正常終了\n\n```suz\nfn main() -> u8 {{ return 0 }}\n```\n\n{label}\n"
        );
        assert!(
            extract(&legacy)
                .unwrap_err()
                .contains("legacy table format is no longer supported"),
            "expected legacy error for {label}"
        );
    }
}

#[test]
fn malformed_hex_is_rejected() {
    for digits in ["f", "ff gg", "é0", ""] {
        let input = SMALL.replace(
            "```suz\nfn main() -> u8 { return 0 }\n```",
            &format!("**保存用のバイト列（16進数）：**\n\n```text\n{digits}\n```"),
        );
        assert!(extract(&input).unwrap_err().contains("invalid hex"));
    }
}

#[test]
fn headings_and_labels_inside_source_are_not_metadata() {
    let input = SMALL.replace(
        "fn main() -> u8 { return 0 }",
        "### not-a-case\n- 主根拠：`[not.metadata]`\n- 結果：パニック `[rt.div-zero]` 1:1",
    );
    let s = extract(&input).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s["lex-001"].rule, "src.encoding");
    assert!(s["lex-001"].bytes.starts_with(b"### not-a-case\n"));
}

#[test]
fn labelled_output_is_exact_and_prose_is_not_parsed() {
    let input = format!(
        "{SMALL}\n**標準出力：**\n\n```text\nhello\n\n```\n\n**標準エラー：**\n\n```text\n### not-a-case\n- 結果：正常終了\n```\n"
    );
    let s = extract(&input).unwrap();
    let run = &s["lex-001"].runs[0];
    assert_eq!(run.stdout.as_deref(), Some("hello\n\n"));
    assert_eq!(
        run.stderr.as_deref(),
        Some("### not-a-case\n- 結果：正常終了\n")
    );
    let s = extract(&SMALL.replace(
        "自由な説明。",
        "実行時パニック。終了コード 101。\n\n- 箇条書きの説明。\n- 結果は、名前のエラーになる。\n  - 結果として拒否される。\n結果：は説明文の中で書ける。\n\n| 列A | 列B |\n|---|---|\n| 1 | 2 |",
    ))
    .unwrap();
    assert_eq!(s["lex-001"].runs[0].result, Outcome::Exit);
    assert_eq!(s["lex-001"].runs[0].code, Some(0));

    // 補助根拠の区切り（・と、）、空白だけの行によるメタ行かたまり終了、CRLF改行を受理する。
    let extra = "### lex-001 example\r\n- 主根拠：`[src.encoding]`\r\n- 補助根拠：`[lex.a]`・`[lex.b]`、`[lex.c]`\r\n- 結果：正常終了\r\n   \r\n説明。\r\n\r\n```suz\r\nfn main() -> u8 { return 0 }\r\n```\r\n";
    let s = extract(extra).unwrap();
    assert_eq!(s["lex-001"].secondary_rules, ["lex.a", "lex.b", "lex.c"]);
}

#[test]
fn malformed_output_blocks_are_rejected() {
    for (suffix, message) in [
        (
            "\n**標準エラー：**\nintervening prose\n```text\nx\n```\n",
            "expected text fence",
        ),
        (
            "\n**標準エラー：**\n```text\nx\n```\n**標準エラー：**\n```text\ny\n```\n",
            "duplicate stderr",
        ),
        (
            "\n**標準エラーの誤記：**\n```text\nx\n```\n",
            "unlabelled fence",
        ),
        (
            "\n**パニック前の標準エラー：**\n```text\nx\n```\n",
            "does not apply",
        ),
        ("\n**標準出力：**\n\n```text\n```\n", "empty output block"),
        ("\n**標準エラー：**\n\n```text\n```\n", "empty output block"),
    ] {
        assert!(
            extract(&format!("{SMALL}{suffix}"))
                .unwrap_err()
                .contains(message)
        );
    }
    let panic_empty = format!(
        "{}\n**パニック前の標準エラー：**\n\n```text\n```\n",
        SMALL.replace("- 結果：正常終了", "- 結果：パニック `[rt.div-zero]` 1:1")
    );
    assert!(
        extract(&panic_empty)
            .unwrap_err()
            .contains("empty output block")
    );
}

#[test]
fn cases_and_modes_come_from_the_document() {
    let second = SMALL.replace("lex-001", "example-042").replace(
        "- 結果：正常終了",
        "- 結果（警告）：正常終了 7 / 警告：`[diagnostic.arithmetic]` 1:1, `[diagnostic.arithmetic]` 1:2\n- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 1:1",
    );
    let s = extract(&format!("{SMALL}\n{second}")).unwrap();
    assert_eq!(s.len(), 2);
    let runs = &s["example-042"].runs;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].mode, Mode::Warn);
    assert_eq!(runs[0].code, Some(7));
    assert_eq!(runs[0].warning_count, 2);
    assert_eq!(runs[1].mode, Mode::Deny);
    assert_eq!(runs[1].result, Outcome::CompileError);
    assert_eq!(runs[1].code, None);
    assert!(runs[1].stdout.is_none());
    assert_eq!(
        extract(&SMALL.replace("lex-001", "diag-001")).unwrap()["diag-001"]
            .runs
            .len(),
        1
    );
}

#[test]
fn inventory_is_checked_against_the_parsed_cases() {
    let doc = format!("{ONE_CASE_INVENTORY}{SMALL}");
    let cases = extract(&doc).unwrap();
    validate_inventory(&doc, &cases).unwrap();
    for bad in [
        doc.replace("任意 | 1", "任意 | 2"),
        doc.replace("合計 | | | 1", "合計 | | | 2")
            .replace("| 受理 | 1 | 1 |", "| 受理 | 2 | 2 |")
            .replace("| 合計 | 1 | 1 |", "| 合計 | 2 | 2 |"),
        doc.replace("`lex`", "`other`"),
        doc.replace("| 受理 | 1 | 1 |", "| 受理 | 0 | 0 |").replace(
            "| コンパイルエラー | 0 | 0 |",
            "| コンパイルエラー | 1 | 1 |",
        ),
        doc.replace("| 合計 | 1 | 1 |", "| 合計 | 2 | 2 |"),
        doc.replace("| 合計 | 1 | 1 |", "| 合計 | 1 | 2 |"),
        doc.replace("| 受理 | 1 | 1 |", "| 受理 | 1 | 2 |"),
        doc.replace("| 受理 | 1 | 1 |", "| 受理 | 1 | 1 |\n| 受理 | 1 | 1 |"),
        doc.replace("### 結果別件数", "### その他"),
        doc.replace("| 実行時パニック | 0 | 0 |\n", ""),
        doc.replace("| 受理 | 1 | 1 |", "| 受理 | 1 |"),
    ] {
        assert!(validate_inventory(&bad, &cases).is_err());
    }
    let extended = format!(
        "{}{}",
        doc.replace("任意 | 1", "任意 | 2")
            .replace("合計 | | | 1", "合計 | | | 2")
            .replace("| 受理 | 1 | 1 |", "| 受理 | 2 | 2 |")
            .replace("| 合計 | 1 | 1 |", "| 合計 | 2 | 2 |"),
        SMALL.replace("lex-001", "lex-002")
    );
    validate_inventory(&extended, &extract(&extended).unwrap()).unwrap();
    let compared = format!(
        "{}{}",
        ONE_CASE_INVENTORY
            .replace("| 受理 | 1 | 1 |", "| 受理 | 0 | 0 |")
            .replace("| 診断設定の比較 | 0 | 0 |", "| 診断設定の比較 | 1 | 3 |")
            .replace("| 合計 | 1 | 1 |", "| 合計 | 1 | 3 |"),
        SMALL.replace(
            "- 結果：正常終了",
            "- 結果（通常）：正常終了\n- 結果（警告）：正常終了\n- 結果（強制）：正常終了"
        )
    );
    validate_inventory(&compared, &extract(&compared).unwrap()).unwrap();

    // 3設定の比較例から1設定だけ欠けても（件数は1のままでも）設定分の不一致で検出する。
    let missing_one_mode = compared.replace("- 結果（強制）：正常終了\n", "");
    assert!(
        validate_inventory(&missing_one_mode, &extract(&missing_one_mode).unwrap())
            .unwrap_err()
            .contains("outcome: mismatch for `診断設定の比較`")
    );

    // 欠番一覧の欠落・ID再利用・重複・不正範囲・未知接頭辞・空移管先テスト・表後の表の行を拒否する。
    let retired_ok = doc.replace(
        "| 欠番ID | 移管先テスト |\n|---|---|\n",
        "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002`〜`lex-004`・`lex-010` | test |\n",
    );
    validate_inventory(&retired_ok, &cases).unwrap();
    for (bad_retired, expected_err) in [
        (
            doc.replace("## 欠番一覧", "## 欠番の一覧"),
            "retired IDs: missing section",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-001` | test |\n",
            ),
            "retired IDs: reused retired ID: lex-001",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002`・`lex-002` | test |\n",
            ),
            "retired IDs: duplicate retired ID: lex-002",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-004`〜`lex-002` | test |\n",
            ),
            "retired IDs: invalid retired ID range",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002`〜`lex-002` | test |\n",
            ),
            "retired IDs: invalid retired ID range",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002`〜`prog-003` | test |\n",
            ),
            "retired IDs: invalid retired ID range",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `zzz-001` | test |\n",
            ),
            "retired IDs: unknown retired ID prefix: zzz-001",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002` |  |\n",
            ),
            "retired IDs: empty destination",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| lex-002 | test |\n",
            ),
            "retired IDs: invalid retired ID token",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-000` | test |\n",
            ),
            "retired IDs: invalid retired ID: lex-000",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002` | test |\n\nメモ\n\n| `lex-003` | test |\n",
            ),
            "retired IDs: unexpected table row after table",
        ),
        (
            doc.replace(
                "| 欠番ID | 移管先テスト |\n|---|---|\n",
                "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002` | test |\n\n  | `lex-003` | test |\n",
            ),
            "retired IDs: unexpected table row after table",
        ),
        (
            format!("{doc}\n## 欠番一覧\n\n| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002` | test |\n"),
            "retired IDs: duplicate section",
        ),
    ] {
        let err = validate_inventory(&bad_retired, &cases).unwrap_err();
        assert!(
            err.contains(expected_err),
            "expected {expected_err:?}, got {err:?} for:\n{bad_retired}"
        );
    }
}

#[test]
fn catalog_tables_ignore_fenced_headings_and_enforce_section_and_total_rules() {
    let cases = extract(SMALL).unwrap();

    // 1. 結果別件数：節より前のコードブロック内の見出し・表を無視し、本物の表の誤りを検出する。
    let outcome_fenced_before = format!(
        "```markdown\n### 結果別件数\n\n| 結果 | 件数 | 設定分 |\n|---|---:|---:|\n| 受理 | 1 | 1 |\n| コンパイルエラー | 0 | 0 |\n| 実行時パニック | 0 | 0 |\n| 診断設定の比較 | 0 | 0 |\n| 合計 | 1 | 1 |\n```\n\n{}",
        ONE_CASE_INVENTORY.replace("| 受理 | 1 | 1 |", "| 受理 | 999 | 999 |")
    );
    assert!(
        validate_inventory(&outcome_fenced_before, &cases)
            .unwrap_err()
            .contains("outcome: mismatch for `受理` (declared 999 cases / 999 runs, actual 1 cases / 1 runs)")
    );

    // 2. 結果別件数：同じ見出しの節が後ろにもう1つあると拒否する。
    let outcome_duplicate_section = format!(
        "{ONE_CASE_INVENTORY}\n### 結果別件数\n\n| 結果 | 件数 | 設定分 |\n|---|---:|---:|\n| 受理 | 999 | 999 |\n| 合計 | 999 | 999 |\n"
    );
    assert!(
        validate_inventory(&outcome_duplicate_section, &cases)
            .unwrap_err()
            .contains("outcome: duplicate section")
    );

    // 3. 結果別件数：表の後に空行を挟んで置かれた表の行を拒否する。
    let outcome_trailing_row = ONE_CASE_INVENTORY.replace(
        "| 合計 | 1 | 1 |\n",
        "| 合計 | 1 | 1 |\n\n| 謎の結果 | 5 | 5 |\n",
    );
    assert!(
        validate_inventory(&outcome_trailing_row, &cases)
            .unwrap_err()
            .contains("outcome: unexpected table row after table")
    );

    // 4. 結果別件数：合計行が表の最終行でない（先頭にある）と拒否する。
    let outcome_total_first = ONE_CASE_INVENTORY
        .replace("| 合計 | 1 | 1 |\n", "")
        .replace("| 受理 | 1 | 1 |\n", "| 合計 | 1 | 1 |\n| 受理 | 1 | 1 |\n");
    assert!(
        validate_inventory(&outcome_total_first, &cases)
            .unwrap_err()
            .contains("outcome: total must be the last row")
    );

    // 5. 目次と件数：節より前のコードブロック内の見出し・表を無視し、本物の表の誤りを検出する。
    let index_fenced_before = format!(
        "```markdown\n## 目次と件数\n\n| 分野 | ID接頭辞 | 対応する仕様 | 件数 |\n|---|---|---|---:|\n| 例 | `lex` | 任意 | 1 |\n| 合計 | | | 1 |\n```\n\n{}",
        ONE_CASE_INVENTORY.replace("| 例 | `lex` | 任意 | 1 |", "| 例 | `lex` | 任意 | 999 |")
    );
    assert!(
        validate_inventory(&index_fenced_before, &cases)
            .unwrap_err()
            .contains("index: count mismatch for `lex` (declared 999, actual 1)")
    );

    // 6. 目次と件数：同じ見出しの節が後ろにもう1つあると拒否する。
    let index_duplicate_section = format!(
        "{ONE_CASE_INVENTORY}\n## 目次と件数\n\n| 分野 | ID接頭辞 | 対応する仕様 | 件数 |\n|---|---|---|---:|\n| 例 | `lex` | 任意 | 999 |\n| 合計 | | | 999 |\n"
    );
    assert!(
        validate_inventory(&index_duplicate_section, &cases)
            .unwrap_err()
            .contains("index: duplicate section")
    );

    // 7. 目次と件数：表の後に空行を挟んで置かれた表の行を拒否する。
    let index_trailing_row = ONE_CASE_INVENTORY.replace(
        "| 合計 | | | 1 |\n",
        "| 合計 | | | 1 |\n\n| 謎 | `zzz` | 第99章 | 5 |\n",
    );
    assert!(
        validate_inventory(&index_trailing_row, &cases)
            .unwrap_err()
            .contains("index: unexpected table row after table")
    );

    // 8. 目次と件数：合計行が表の最終行でない（先頭にある）と拒否する。
    let index_total_first = ONE_CASE_INVENTORY
        .replace("| 合計 | | | 1 |\n", "")
        .replace(
            "| 例 | `lex` | 任意 | 1 |\n",
            "| 合計 | | | 1 |\n| 例 | `lex` | 任意 | 1 |\n",
        );
    assert!(
        validate_inventory(&index_total_first, &cases)
            .unwrap_err()
            .contains("index: total must be the last row")
    );

    // 9. 欠番一覧：コードブロック内に同じ見出しと表の例が書かれていても正常に受理する。
    let retired_fenced_example = format!(
        "```markdown\n## 欠番一覧\n\n| 欠番ID | 移管先テスト |\n|---|---|\n```\n\n{ONE_CASE_INVENTORY}"
    );
    validate_inventory(&retired_fenced_example, &cases).unwrap();

    // 10. 表の行の間にコードブロックがあると、後続の表の行は別の表として拒否する（3表すべて）。
    let fence_block = "```\nx\n```\n";
    let index_split_by_fence = ONE_CASE_INVENTORY.replace(
        "| 合計 | | | 1 |\n",
        &format!("{fence_block}| 合計 | | | 1 |\n"),
    );
    assert!(
        validate_inventory(&index_split_by_fence, &cases)
            .unwrap_err()
            .contains("index: unexpected table row after table")
    );
    let outcome_split_by_fence = ONE_CASE_INVENTORY.replace(
        "| 合計 | 1 | 1 |\n",
        &format!("{fence_block}| 合計 | 1 | 1 |\n"),
    );
    assert!(
        validate_inventory(&outcome_split_by_fence, &cases)
            .unwrap_err()
            .contains("outcome: unexpected table row after table")
    );
    let retired_split_by_fence = ONE_CASE_INVENTORY.replace(
        "| 欠番ID | 移管先テスト |\n|---|---|\n",
        &format!(
            "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002` | test |\n{fence_block}| `lex-003` | test |\n"
        ),
    );
    assert!(
        validate_inventory(&retired_split_by_fence, &cases)
            .unwrap_err()
            .contains("retired IDs: unexpected table row after table")
    );

    // 11. 閉じていないフェンスを含む文書は、目次と件数の節の外にあっても節名を付けず unclosed fence で拒否する。
    let unclosed_after_retired = format!("{ONE_CASE_INVENTORY}\n```text\nunclosed\n");
    assert_eq!(
        validate_inventory(&unclosed_after_retired, &cases).unwrap_err(),
        "unclosed fence"
    );
    let unclosed_after_outcome = ONE_CASE_INVENTORY.replace(
        "| 合計 | 1 | 1 |\n",
        "| 合計 | 1 | 1 |\n\n```text\nunclosed\n",
    );
    assert_eq!(
        validate_inventory(&unclosed_after_outcome, &cases).unwrap_err(),
        "unclosed fence"
    );

    // 12. (a) 字下げした表の行は、見出し・区切り・データ行のいずれでも字下げエラーで報告する。
    for (indented, expected) in [
        (
            ONE_CASE_INVENTORY.replace(
                "| 分野 | ID接頭辞 | 対応する仕様 | 件数 |",
                "  | 分野 | ID接頭辞 | 対応する仕様 | 件数 |",
            ),
            "index: indented table row",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---|---|---:|", "  |---|---|---|---:|"),
            "index: indented table row",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| コンパイルエラー | 0 | 0 |",
                "  | コンパイルエラー | 0 | 0 |",
            ),
            "outcome: indented table row",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 欠番ID | 移管先テスト |", "  | 欠番ID | 移管先テスト |"),
            "retired IDs: indented table row",
        ),
    ] {
        let err = validate_inventory(&indented, &cases).unwrap_err();
        assert!(err.contains(expected), "expected {expected:?}, got: {err}");
    }

    // 13. (b) 区切り行が2つある表は、区切り行の重複エラーで報告する（3表すべて）。
    for (dup_sep, expected) in [
        (
            ONE_CASE_INVENTORY.replace(
                "|---|---|---|---:|",
                "|---|---|---|---:|\n|---|---|---|---:|",
            ),
            "index: duplicate table separator",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---:|---:|", "|---|---:|---:|\n|---|---:|---:|"),
            "outcome: duplicate table separator",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---|\n", "|---|---|\n|---|---|\n"),
            "retired IDs: duplicate table separator",
        ),
    ] {
        let err = validate_inventory(&dup_sep, &cases).unwrap_err();
        assert!(err.contains(expected), "expected {expected:?}, got: {err}");
    }

    // 14. (c) 合計行の欠落と、結果別件数の規定外の分類（**合計** を含む）をそれぞれ専用の文で報告する。
    assert!(
        validate_inventory(
            &ONE_CASE_INVENTORY.replace("| 合計 | | | 1 |\n", ""),
            &cases
        )
        .unwrap_err()
        .contains("index: missing total row")
    );
    assert!(
        validate_inventory(
            &ONE_CASE_INVENTORY.replace("| 合計 | 1 | 1 |\n", ""),
            &cases
        )
        .unwrap_err()
        .contains("outcome: missing total row")
    );
    let bold_total = ONE_CASE_INVENTORY.replace("| 合計 | 1 | 1 |", "| **合計** | 1 | 1 |");
    assert!(
        validate_inventory(&bold_total, &cases)
            .unwrap_err()
            .contains("outcome: unknown outcome category: **合計**")
    );
    let unknown_outcome =
        ONE_CASE_INVENTORY.replace("| 合計 | 1 | 1 |", "| 謎の結果 | 0 | 0 |\n| 合計 | 1 | 1 |");
    assert!(
        validate_inventory(&unknown_outcome, &cases)
            .unwrap_err()
            .contains("outcome: unknown outcome category: 謎の結果")
    );

    // 15. 合計行が2つ以上ある表は、位置に関わらず合計行の重複エラーで報告する。
    for (dup_total, expected) in [
        (
            ONE_CASE_INVENTORY.replace("| 合計 | 1 | 1 |", "| 合計 | 1 | 1 |\n| 合計 | 1 | 1 |"),
            "outcome: duplicate total",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 受理 | 1 | 1 |", "| 合計 | 1 | 1 |\n| 受理 | 1 | 1 |"),
            "outcome: duplicate total",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 合計 | | | 1 |", "| 合計 | | | 1 |\n| 合計 | | | 1 |"),
            "index: duplicate total",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| 例 | `lex` | 任意 | 1 |",
                "| 合計 | | | 1 |\n| 例 | `lex` | 任意 | 1 |",
            ),
            "index: duplicate total",
        ),
    ] {
        let err = validate_inventory(&dup_total, &cases).unwrap_err();
        assert!(err.contains(expected), "expected {expected:?}, got: {err}");
    }

    // 16. 表の見出し行の直後が表の行でない（空行・コードブロック・説明文）ときは、
    //     3節とも区切り行の欠落エラーで報告する。
    for (header, sep, label) in [
        (
            "| 分野 | ID接頭辞 | 対応する仕様 | 件数 |",
            "|---|---|---|---:|",
            "index",
        ),
        ("| 結果 | 件数 | 設定分 |", "|---|---:|---:|", "outcome"),
        ("| 欠番ID | 移管先テスト |", "|---|---|", "retired IDs"),
    ] {
        for between in ["\n\n", "\n```\nx\n```\n", "\n説明文。\n"] {
            let doc_missing_sep = ONE_CASE_INVENTORY.replace(
                &format!("{header}\n{sep}"),
                &format!("{header}{between}{sep}"),
            );
            let err = validate_inventory(&doc_missing_sep, &cases).unwrap_err();
            let expected = format!("{label}: missing table separator");
            assert!(
                err.contains(&expected),
                "expected {expected:?} for {header:?} + {between:?}, got: {err}"
            );
        }
    }

    // 17. 例が0件で欠番一覧にIDがある接頭辞は目次と件数に件数0で置ける。例も欠番もない0件行は拒否する。
    let retired_only_prefix = ONE_CASE_INVENTORY
        .replace(
            "| 例 | `lex` | 任意 | 1 |\n",
            "| 例 | `lex` | 任意 | 1 |\n| 移管済み | `zzz` | 第99章 | 0 |\n",
        )
        .replace(
            "| 欠番ID | 移管先テスト |\n|---|---|\n",
            "| 欠番ID | 移管先テスト |\n|---|---|\n| `zzz-001` | test |\n",
        );
    validate_inventory(&retired_only_prefix, &cases).unwrap();
    let unused_zero_prefix = ONE_CASE_INVENTORY.replace(
        "| 例 | `lex` | 任意 | 1 |\n",
        "| 例 | `lex` | 任意 | 1 |\n| 未使用 | `zzz` | 第99章 | 0 |\n",
    );
    assert!(
        validate_inventory(&unused_zero_prefix, &cases)
            .unwrap_err()
            .contains("index: unexpected prefix `zzz` (declared 0, actual 0)")
    );
    // 17b. 例がある接頭辞の行が目次表にないときは、欠番の有無にかかわらず index: missing prefix で報告する。
    //      例がなく欠番だけの接頭辞が目次表にないときは retired IDs: unknown retired ID prefix で報告する。
    let missing_active_without_retired =
        ONE_CASE_INVENTORY.replace("| 例 | `lex` | 任意 | 1 |\n", "");
    assert_eq!(
        validate_inventory(&missing_active_without_retired, &cases).unwrap_err(),
        "index: missing prefix `lex` (actual 1)"
    );
    let missing_active_with_retired = missing_active_without_retired.replace(
        "| 欠番ID | 移管先テスト |\n|---|---|\n",
        "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002` | test |\n",
    );
    assert_eq!(
        validate_inventory(&missing_active_with_retired, &cases).unwrap_err(),
        "index: missing prefix `lex` (actual 1)"
    );
    let missing_retired_only_prefix = ONE_CASE_INVENTORY.replace(
        "| 欠番ID | 移管先テスト |\n|---|---|\n",
        "| 欠番ID | 移管先テスト |\n|---|---|\n| `zzz-001` | test |\n",
    );
    assert_eq!(
        validate_inventory(&missing_retired_only_prefix, &cases).unwrap_err(),
        "retired IDs: unknown retired ID prefix: zzz-001"
    );

    // 18. 目次と件数の「分野」「対応する仕様」列が空の行は拒否する。
    assert!(
        validate_inventory(
            &ONE_CASE_INVENTORY.replace("| 例 | `lex` | 任意 | 1 |", "|  | `lex` | 任意 | 1 |"),
            &cases
        )
        .unwrap_err()
        .contains("index: empty category name")
    );
    assert!(
        validate_inventory(
            &ONE_CASE_INVENTORY.replace("| 例 | `lex` | 任意 | 1 |", "| 例 | `lex` |  | 1 |"),
            &cases
        )
        .unwrap_err()
        .contains("index: empty spec reference")
    );

    // 19. 目次と件数・結果別件数で表の前後に説明文やコードブロックを置ける。
    let with_prose_and_fence = ONE_CASE_INVENTORY
        .replace(
            "## 目次と件数\n\n",
            "## 目次と件数\n\n目次前の説明。\n\n```text\n| 擬似 | `x` | 章 | 0 |\n```\n\n",
        )
        .replace(
            "| 合計 | | | 1 |\n",
            "| 合計 | | | 1 |\n\n目次後の説明。\n\n```text\n| 擬似 | `y` | 章 | 0 |\n```\n",
        )
        .replace(
            "### 結果別件数\n\n",
            "### 結果別件数\n\n結果別前の説明。\n\n```text\n| 擬似 | 0 | 0 |\n```\n\n",
        )
        .replace(
            "| 合計 | 1 | 1 |\n",
            "| 合計 | 1 | 1 |\n\n結果別後の説明。\n\n```text\n| 擬似 | 0 | 0 |\n```\n",
        );
    validate_inventory(&with_prose_and_fence, &cases).unwrap();

    // 20. 各検出条件のエラー文を個別に検証する（欠落・見出し行・列数・区切り行・行末|・接頭辞・数字・合計列・重複）。
    for (bad, expected) in [
        (
            ONE_CASE_INVENTORY.replace("## 目次と件数", "## 目次"),
            "index: missing section",
        ),
        (
            ONE_CASE_INVENTORY.replace("### 結果別件数", "### 結果"),
            "outcome: missing section",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| 分野 | ID接頭辞 | 対応する仕様 | 件数 |\n|---|---|---|---:|\n| 例 | `lex` | 任意 | 1 |\n| 合計 | | | 1 |\n",
                "表なし。\n",
            ),
            "index: missing table",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| 分野 | ID接頭辞 | 対応する仕様 | 件数 |",
                "| 分野 | 接頭辞 | 対応する仕様 | 件数 |",
            ),
            "index: invalid header",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 結果 | 件数 | 設定分 |", "| 結果 | 数 | 設定分 |"),
            "outcome: invalid header",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 欠番ID | 移管先テスト |", "| 欠番 | 移管先テスト |"),
            "retired IDs: invalid header",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 受理 | 1 | 1 |", "| 受理 | 1 | 1"),
            "outcome: invalid table row",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 受理 | 1 | 1 |", "| 受理 | 1 | 1 | x |"),
            "outcome: expected 3 table columns",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---:|---:|", "|--|--:|--:|"),
            "outcome: invalid table separator",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---:|---:|", "|::---::|---:|---:|"),
            "outcome: invalid table separator",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---:|---:|", "|:::---|---:|---:|"),
            "outcome: invalid table separator",
        ),
        (
            ONE_CASE_INVENTORY.replace("|---|---:|---:|", "|---|---::|---:|"),
            "outcome: invalid table separator",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 例 | `lex` | 任意 | 1 |", "| 例 | lex | 任意 | 1 |"),
            "index: invalid prefix",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 合計 | | | 1 |", "| 合計 | x | | 1 |"),
            "index: invalid total",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| 例 | `lex` | 任意 | 1 |",
                "| 例 | `lex` | 任意 | 1 |\n| 別 | `lex` | 任意 | 0 |",
            ),
            "index: duplicate category",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| 受理 | 1 | 1 |",
                "| 受理 | 1 | 1 |\n| 受理 | 0 | 0 |",
            ),
            "outcome: duplicate category",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 受理 | 1 | 1 |", "| 受理 | 01 | 1 |"),
            "outcome: invalid unsigned integer",
        ),
        (
            ONE_CASE_INVENTORY.replace(
                "| 例 | `lex` | 任意 | 1 |",
                "| 例 | `lex` | 任意 | 99999999999999999999999999999 |",
            ),
            "index: integer out of range",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 合計 | | | 1 |", "| 合計 | | | 2 |"),
            "index: total mismatch (declared 2, actual 1)",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 合計 | 1 | 1 |", "| 合計 | 2 | 2 |"),
            "outcome: total mismatch (declared 2 cases / 2 runs, actual 1 cases / 1 runs)",
        ),
        (
            ONE_CASE_INVENTORY.replace("| 実行時パニック | 0 | 0 |\n", ""),
            "outcome: missing category `実行時パニック`",
        ),
    ] {
        let err = validate_inventory(&bad, &cases).unwrap_err();
        assert!(
            err.contains(expected),
            "expected {expected:?}, got {err:?} for:\n{bad}"
        );
    }
}

#[test]
fn next_ids_accounts_for_active_and_retired_cases() {
    use crate::{support::catalog, test_util::TemporaryDirectory};
    use std::fs;

    let directory = TemporaryDirectory::new();
    let inventory = ONE_CASE_INVENTORY.replace(
        "| 欠番ID | 移管先テスト |\n|---|---|\n",
        "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-002`〜`lex-005` | test |\n",
    );
    fs::write(directory.0.join("spec-cases.md"), inventory).unwrap();
    let cases = directory.0.join("spec-cases");
    fs::create_dir(&cases).unwrap();
    fs::write(cases.join("lex.md"), SMALL).unwrap();
    assert_eq!(catalog::next_ids(&directory.0, None).unwrap(), ["lex-006"]);
    assert_eq!(
        catalog::next_ids(&directory.0, Some("lex")).unwrap(),
        ["lex-006"]
    );
    assert!(
        catalog::next_ids(&directory.0, Some("unknown"))
            .unwrap_err()
            .contains("unknown prefix: unknown")
    );

    // 999 に達した接頭辞がある場合、引数なしでは他接頭辞の次番号と該当接頭辞の上限到達を返し、
    // 該当接頭辞を指定した場合はエラーを返す。
    let overflow_inventory = ONE_CASE_INVENTORY
        .replace(
            "| 例 | `lex` | 任意 | 1 |\n",
            "| 例 | `lex` | 任意 | 1 |\n| 他 | `prog` | 任意 | 1 |\n",
        )
        .replace("| 合計 | | | 1 |", "| 合計 | | | 2 |")
        .replace("| 受理 | 1 | 1 |", "| 受理 | 2 | 2 |")
        .replace("| 合計 | 1 | 1 |", "| 合計 | 2 | 2 |")
        .replace(
            "| 欠番ID | 移管先テスト |\n|---|---|\n",
            "| 欠番ID | 移管先テスト |\n|---|---|\n| `lex-999` | test |\n",
        );
    fs::write(directory.0.join("spec-cases.md"), overflow_inventory).unwrap();
    fs::write(cases.join("prog.md"), SMALL.replace("lex-001", "prog-001")).unwrap();
    assert_eq!(
        catalog::next_ids(&directory.0, None).unwrap(),
        ["lex: overflow (max 999 reached)", "prog-002"]
    );
    assert_eq!(
        catalog::next_ids(&directory.0, Some("prog")).unwrap(),
        ["prog-002"]
    );
    assert!(
        catalog::next_ids(&directory.0, Some("lex"))
            .unwrap_err()
            .contains("ID number overflow for prefix: lex")
    );

    // load の目録エラーには spec-cases.md のファイル名が付く。
    fs::remove_file(cases.join("prog.md")).unwrap();
    fs::write(
        directory.0.join("spec-cases.md"),
        ONE_CASE_INVENTORY.replace("| 合計 | | | 1 |", "| 合計 | | | 9 |"),
    )
    .unwrap();
    let load_err = catalog::load(&directory.0).unwrap_err();
    assert!(
        load_err.contains("spec-cases.md: index: total mismatch (declared 9, actual 1)"),
        "expected spec-cases.md path and section in load error, got: {load_err}"
    );
}

#[test]
fn input_diagrams_are_compared_with_bytes_for_any_id() {
    for (diagram, hex, expected) in [
        ("a<CR><LF><FF><EOF>", "61 0d 0a ff", b"a\r\n\xff".as_slice()),
        ("z<EOF>", "7a", b"z".as_slice()),
        ("<CR><EOF>", "0d", b"\r".as_slice()),
        ("あ<LF>\nb<EOF>", "e3 81 82 0a 62", "あ\nb".as_bytes()),
    ] {
        let input = SMALL.replace(
            "```suz\nfn main() -> u8 { return 0 }\n```",
            &format!(
                "**入力図：**\n\n```text\n{diagram}\n```\n\n**保存用のバイト列（16進数）：**\n\n```text\n{hex}\n```"
            ),
        );
        assert_eq!(extract(&input).unwrap()["lex-001"].bytes, expected);
        let bad = input.replace(&format!("\n{hex}\n"), "\n00\n");
        assert!(extract(&bad).unwrap_err().contains("disagree"));
        assert!(
            extract(&input.replace("<EOF>", ""))
                .unwrap_err()
                .contains("must end")
        );
        assert!(
            extract(&input.replace("<EOF>", "<EOF><EOF>"))
                .unwrap_err()
                .contains("early")
        );
    }
}

#[test]
fn panic_expectation_is_read_from_result_line() {
    let input = SMALL.replace("- 結果：正常終了", "- 結果：パニック `[rt.div-zero]` 2:10");
    let input =
        format!("{input}\n**パニック前の標準エラー：**\n\n```text\nlogged before panic\n```\n");
    let cases = extract(&input).unwrap();
    let run = &cases["lex-001"].runs[0];
    assert_eq!(run.result, Outcome::Panic);
    assert_eq!(run.code, Some(101));
    assert_eq!(run.stderr_prefix.as_deref(), Some("logged before panic\n"));
    assert!(run.stderr.is_none());
    assert_eq!(run.panic_diagnostic.as_ref().unwrap().rule, "rt.div-zero");
}

#[test]
fn explanatory_sections_do_not_become_cases() {
    let document = r#"# Examples

### Format guide

This fenced example is documentation, not a test case.

````markdown
### fake-001 example
- 主根拠：`[fake.rule]`
- 結果：正常終了

```suz
fn main() -> u8 { return 7 }
```
````

~~~text
### fake-002 example
- 主根拠：`[fake.rule]`
~~~

## Cases

### lex-001 example ###
- 主根拠：`[src.encoding]`
- 結果：正常終了

#### Explanation within the case

The following program returns zero.

```suz
fn main() -> u8 { return 0 }
```

### Further reading

An unlabelled code block outside a case is ordinary documentation.

```text
This must not be read as case data.
```

## Appendix

- 結果：正常終了

This is not a case.
"#;
    let cases = extract(document).unwrap();
    assert_eq!(cases.len(), 1);
    assert_eq!(cases["lex-001"].rule, "src.encoding");
    assert_eq!(cases["lex-001"].bytes, b"fn main() -> u8 { return 0 }\n");

    for heading in ["# Appendix", "## Appendix", "### Further reading"] {
        let input = document.replace("### Further reading", heading);
        assert_eq!(extract(&input).unwrap().len(), 1);
    }
    for (from, to, reason) in [
        (
            "### lex-001 example ###",
            "### ../bad example",
            "invalid case heading",
        ),
        (
            "### lex-001 example ###",
            "### lex-001",
            "invalid case heading",
        ),
        ("- 主根拠：`[src.encoding]`\n", "", "missing primary rule"),
        ("```suz", "## Appendix\n\n```suz", "missing source"),
    ] {
        let error = extract(&document.replace(from, to)).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn compact_format_parses_all_variants_and_rejects_malformed_lines() {
    let doc = r#"### lex-001 exit default
- 主根拠：`[src.encoding]`
- 結果：正常終了

```suz
fn main() -> u8 { return 0 }
```

### lex-002 exit code with warning
- 主根拠：`[src.encoding]`
- 結果：正常終了 7 / 警告：`[diagnostic.arithmetic]` 2:10, `[array.redundant-handler]` 3:5

```suz
fn main() -> u8 { return 7 }
```

### lex-003 compile error
- 主根拠：`[char.literal]`
- 結果：コンパイルエラー `[char.literal]` 2:14

```suz
fn main() -> u8 { return 0 }
```

### lex-004 panic
- 主根拠：`[rt.div-zero]`
- 結果：パニック `[rt.div-zero]` 2:12

```suz
fn main() -> u8 { return 0 }
```

**パニック前の標準エラー：**

```text
before
```

### array-090 multi mode
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[array.bulk-handler]`
- 結果（通常）：正常終了
- 結果（警告）：正常終了 / 警告：`[diagnostic.arithmetic]` 4:16
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 4:16

```suz
fn main() -> u8 { return 0 }
```
"#;
    let cases = extract(doc).unwrap();
    assert_eq!(cases.len(), 5);
    assert_eq!(cases["lex-001"].runs[0].code, Some(0));
    assert_eq!(cases["lex-001"].runs[0].warning_count, 0);
    assert_eq!(cases["lex-002"].runs[0].code, Some(7));
    assert_eq!(cases["lex-002"].runs[0].warning_count, 2);
    assert_eq!(cases["lex-002"].runs[0].warnings.len(), 2);
    assert_eq!(cases["lex-003"].runs[0].result, Outcome::CompileError);
    assert_eq!(
        cases["lex-003"].runs[0].diagnostic.as_ref().unwrap().column,
        14
    );
    assert_eq!(cases["lex-004"].runs[0].result, Outcome::Panic);
    assert_eq!(cases["lex-004"].runs[0].code, Some(101));
    assert_eq!(
        cases["lex-004"].runs[0].stderr_prefix.as_deref(),
        Some("before\n")
    );
    assert_eq!(cases["array-090"].runs.len(), 3);
    assert_eq!(cases["array-090"].runs[1].mode, Mode::Warn);
    assert_eq!(cases["array-090"].runs[2].mode, Mode::Deny);

    let base = "### lex-001 test\n- 主根拠：`[src.encoding]`\n- 結果：正常終了\n\n```suz\nfn main() -> u8 { return 0 }\n```\n";
    for (bad, reason) in [
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n- 結果（通常）：正常終了",
            ),
            "duplicate mode",
        ),
        (base.replace("- 結果：", "- 結果（未知）："), "unknown mode"),
        (
            base.replace("- 結果：正常終了", "- 結果：コンパイルエラー"),
            "unknown outcome",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]`",
            ),
            "missing diagnostic position",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]` 0:1",
            ),
            "positive",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果：パニック `[char.literal]` 2:1"),
            "runtime panic rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了 / 警告：`[char.literal]` 2:1",
            ),
            "supported warning rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了 / 警告：`[diagnostic.arithmetic]` 2:1, `[diagnostic.arithmetic]` 2:1",
            ),
            "duplicate warning expectation",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果：正常終了 / 警告："),
            "empty warning list",
        ),
        (
            format!("{base}\n```suz\nfn other() -> void {{}}\n```\n"),
            "duplicate source",
        ),
        (format!("{base}\n```text\nhello\n```\n"), "unlabelled fence"),
        (format!("{base}\n~~~text\nhi\n~~~\n"), "unlabelled fence"),
        (
            format!("{base}\n  ```text\nhi\n  ```\n"),
            "unlabelled fence",
        ),
        (
            base.replace("- 結果：正常終了\n", ""),
            "missing result line",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果：正常終了 0"),
            "exit code 0 must be omitted",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果：正常終了 256"),
            "integer out of range",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果：正常終了 01"),
            "invalid unsigned integer",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果：正常終了  1"),
            "invalid unsigned integer",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]` -1:1",
            ),
            "invalid unsigned integer",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]` a:1",
            ),
            "invalid unsigned integer",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]` 1:b",
            ),
            "invalid unsigned integer",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]` 01:1",
            ),
            "invalid unsigned integer",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー  `[char.literal]` 1:1",
            ),
            "invalid diagnostic rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：コンパイルエラー `[char.literal]`  1:1",
            ),
            "invalid unsigned integer",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果:正常終了"),
            "invalid result line",
        ),
        (
            base.replace("- 結果：正常終了", "- 結果(通常):正常終了"),
            "invalid result line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了/警告：`[diagnostic.arithmetic]` 2:1",
            ),
            "unknown outcome",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了 /警告：`[diagnostic.arithmetic]` 2:1",
            ),
            "invalid unsigned integer",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了 / 警告:`[diagnostic.arithmetic]` 2:1",
            ),
            "invalid warning specification",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n-  結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n-\t結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n-　結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n-結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n* 結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n+ 結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n－ 結果（警告）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n- 副根拠：`[src.encoding]`",
            ),
            "invalid metadata line",
        ),
        (
            base.replace("- 主根拠：", "- 主根據："),
            "invalid metadata line",
        ),
        (
            base.replace("- 結果：正常終了", "  - 結果：正常終了"),
            "invalid metadata line",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 結果：正常終了\n結果（強制）：正常終了",
            ),
            "invalid metadata line",
        ),
        (
            base.replace("- 結果：正常終了", "\n- 結果：正常終了"),
            "metadata line must appear in header block",
        ),
        (
            format!("{base}\n- 結果（警告）：正常終了\n"),
            "metadata line must appear in header block",
        ),
        (
            base.replace("`[src.encoding]`", "`[src.encoding]`、`[lex.x]`"),
            "invalid primary rule",
        ),
        (
            base.replace("`[src.encoding]`", "`[src encoding!]`"),
            "invalid primary rule",
        ),
        (
            base.replace("`[src.encoding]`", " `[src.encoding]`"),
            "invalid primary rule",
        ),
        (
            base.replace("`[src.encoding]`", "`[src.encoding]` "),
            "invalid primary rule",
        ),
        (
            base.replace("`[src.encoding]`", "`[src.encoding]`。"),
            "invalid primary rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 補助根拠：なにか\n- 結果：正常終了",
            ),
            "invalid secondary rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 補助根拠：`[src.encoding]`\n- 補助根拠：`[lex.x]`\n- 結果：正常終了",
            ),
            "duplicate secondary rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 補助根拠：`[lex.a]` ・ `[lex.b]`\n- 結果：正常終了",
            ),
            "invalid secondary rule",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 補助根拠：`[lex.a]`・`[lex.a]`\n- 結果：正常終了",
            ),
            "duplicate secondary rule id",
        ),
        (
            base.replace(
                "- 結果：正常終了",
                "- 補助根拠：`[src.encoding]`\n- 結果：正常終了",
            ),
            "secondary rule duplicates primary rule",
        ),
        (
            format!("{base}\n**標準出力：**\n\n```text\nhi\n```\n\n- 結果（警告）：正常終了\n"),
            "metadata line must appear in header block",
        ),
    ] {
        let error = extract(&bad).unwrap_err();
        assert!(error.contains(reason), "expected {reason}, got {error}");
    }
}
