//! 仕様例集の目録表・件数表・欠番一覧の書式検査をテストする。
use super::format::{ONE_CASE_INVENTORY, SMALL};
use crate::support::{extract, validate_inventory};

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
