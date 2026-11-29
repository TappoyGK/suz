use crate::test_util::compile_and_run_c23_batch;

#[test]
fn readme_suz_examples_build_and_run() {
    // 文書から直接取り出すことで、掲載例だけが古くなったり壊れたりする変更を検出する。
    let sources = include_str!("../../../README.md")
        .split("```suz\n")
        .skip(1)
        .map(|block| block.split_once("\n```").expect("unclosed Suz example").0)
        .collect::<Vec<_>>();
    let expected: &[&[&str]] = &[&["30", "10"], &["Hello, Suz!"]];
    // 例の追加・削除時にも、実行結果の確認を忘れないようにする。
    assert_eq!(
        sources.len(),
        expected.len(),
        "README example count changed"
    );
    let names = (1..=sources.len())
        .map(|index| format!("README-example-{index}.suz"))
        .collect::<Vec<_>>();
    let inputs = sources
        .iter()
        .zip(&names)
        .map(|(source, name)| (*source, name.as_str()))
        .collect::<Vec<_>>();
    for ((output, expected), name) in compile_and_run_c23_batch(&inputs)
        .into_iter()
        .zip(expected)
        .zip(&names)
    {
        assert_eq!(output.status.code(), Some(0), "{name}: {output:?}");
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        // 説明用コメントの増減による行番号の変化では失敗させず、ログの内容を確認する。
        let messages = stderr
            .lines()
            .map(|line| line.split_once(": ").expect("expected log output").1)
            .collect::<Vec<_>>();
        assert_eq!(messages, *expected, "{name}: {stderr}");
    }
}

/// `compiler/tests/README.md` の指定 3 節の表にある `.rs` ファイル一覧が、
/// 実際のディレクトリ内の `.rs` ファイルと過不足・重複なく一致することを検証する。
fn validate_test_readme_tables(
    markdown: &str,
    actual_by_section: &[(&str, std::collections::BTreeSet<String>)],
) -> Result<(), String> {
    use std::collections::BTreeSet;

    let mut open_fence: Option<(u8, usize)> = None;
    let mut current_section: Option<&str> = None;
    let mut found_sections: BTreeSet<&str> = BTreeSet::new();
    let mut listed: std::collections::BTreeMap<&str, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let mut in_table = false;
    let mut table_rows_seen = 0usize;

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some((marker, len)) = open_fence {
            let count = trimmed.bytes().take_while(|&b| b == marker).count();
            if count >= len && trimmed[count..].trim().is_empty() {
                open_fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let marker = trimmed.as_bytes()[0];
            let count = trimmed.bytes().take_while(|&b| b == marker).count();
            open_fence = Some((marker, count));
            in_table = false;
            continue;
        }
        if let Some(title) = trimmed.strip_prefix("### ") {
            let title = title.trim();
            in_table = false;
            table_rows_seen = 0;
            if actual_by_section.iter().any(|(sec, _)| *sec == title) {
                if !found_sections.insert(title) {
                    return Err(format!("{title}: duplicate section"));
                }
                current_section = Some(title);
                listed.entry(title).or_default();
            } else {
                current_section = None;
            }
            continue;
        }
        if trimmed.starts_with('#') {
            current_section = None;
            in_table = false;
            continue;
        }
        let Some(section) = current_section else {
            continue;
        };
        if trimmed.starts_with('|') {
            in_table = true;
            table_rows_seen += 1;
            if table_rows_seen <= 2 {
                // 見出し行・区切り行を飛ばす。
                continue;
            }
            let first_cell = trimmed
                .strip_prefix('|')
                .and_then(|rest| rest.split('|').next())
                .unwrap_or("")
                .trim();
            let entry_set = listed.get_mut(section).unwrap();
            let mut rest = first_cell;
            while let Some((_, after_open)) = rest.split_once('`') {
                let Some((token, after_close)) = after_open.split_once('`') else {
                    break;
                };
                if token.ends_with(".rs") && !entry_set.insert(token.to_owned()) {
                    return Err(format!("{section}: duplicate entry `{token}`"));
                }
                rest = after_close;
            }
        } else if in_table {
            in_table = false;
        }
    }

    for (section, actual) in actual_by_section {
        let Some(entries) = listed.get(section) else {
            return Err(format!("{section}: missing section"));
        };
        let missing: Vec<&String> = actual.difference(entries).collect();
        if !missing.is_empty() {
            return Err(format!("{section}: missing entries in table: {missing:?}"));
        }
        let extra: Vec<&String> = entries.difference(actual).collect();
        if !extra.is_empty() {
            return Err(format!(
                "{section}: nonexistent entries in table: {extra:?}"
            ));
        }
    }
    Ok(())
}

fn rs_files_in(dir: &std::path::Path) -> std::collections::BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|e| e == "rs") {
                Some(entry.file_name().to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn tests_readme_tables_match_rs_files_and_reject_mismatches() {
    let tests_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let readme = std::fs::read_to_string(tests_dir.join("README.md")).unwrap();
    let actual = vec![
        ("compiler/tests/", rs_files_in(&tests_dir)),
        (
            "compiler/tests/support/",
            rs_files_in(&tests_dir.join("support")),
        ),
        (
            "compiler/tests/spec_cases/",
            rs_files_in(&tests_dir.join("spec_cases")),
        ),
    ];

    validate_test_readme_tables(&readme, &actual).unwrap();

    // 行を 1 つ消すと失敗する。
    let removed = readme.replacen("| `readme.rs` |", "| `other.rs` |", 1);
    let err_missing = validate_test_readme_tables(&removed, &actual).unwrap_err();
    assert!(
        err_missing.contains("missing entries"),
        "expected missing error, got: {err_missing}"
    );

    // 実在しないファイルの行を足すと失敗する。
    let with_extra = readme.replacen(
        "| `spec_cases.rs` |",
        "| `nonexistent.rs` | 存在しないテスト。 |\n| `spec_cases.rs` |",
        1,
    );
    let err_extra = validate_test_readme_tables(&with_extra, &actual).unwrap_err();
    assert!(
        err_extra.contains("nonexistent entries"),
        "expected nonexistent error, got: {err_extra}"
    );

    // 同じファイルの行が重複すると失敗する。
    let with_dup = readme.replacen(
        "| `spec_cases.rs` |",
        "| `spec_cases.rs` | 重複。 |\n| `spec_cases.rs` |",
        1,
    );
    let err_dup = validate_test_readme_tables(&with_dup, &actual).unwrap_err();
    assert!(
        err_dup.contains("duplicate entry"),
        "expected duplicate error, got: {err_dup}"
    );
}
