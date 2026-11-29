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
/// 実際のディレクトリ内の `.rs` ファイルと過不足・重複なく一致することを検査する。
fn validate_test_readme_tables(
    markdown: &str,
    actual_by_section: &[(&str, std::collections::BTreeSet<String>)],
) -> Result<(), String> {
    use crate::support::markdown::{FenceStep, heading, step_fence};
    use std::collections::{BTreeMap, BTreeSet};

    let mut open_fence: Option<(u8, usize)> = None;
    let mut current_section: Option<&str> = None;
    let mut found_sections: BTreeSet<&str> = BTreeSet::new();
    let mut listed: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut errors: Vec<String> = Vec::new();
    let mut table_rows_seen = 0usize;

    for line in markdown.lines() {
        match step_fence(&mut open_fence, line) {
            FenceStep::Opened | FenceStep::Inside | FenceStep::Closed => {
                table_rows_seen = 0;
                continue;
            }
            FenceStep::Outside => {}
        }
        if let Some((level, title)) = heading(line) {
            table_rows_seen = 0;
            if level == 3 && actual_by_section.iter().any(|(sec, _)| *sec == title) {
                if !found_sections.insert(title) {
                    errors.push(format!("{title}: duplicate section"));
                }
                current_section = Some(title);
                listed.entry(title).or_default();
            } else {
                current_section = None;
            }
            continue;
        }
        let Some(section) = current_section else {
            continue;
        };
        let trimmed = line.trim_start();
        if trimmed.starts_with('|') {
            table_rows_seen += 1;
            if table_rows_seen <= 2 {
                // 各表の見出し行・区切り行を飛ばす。
                continue;
            }
            let first_cell = trimmed
                .strip_prefix('|')
                .and_then(|rest| rest.split('|').next())
                .unwrap_or("")
                .trim();
            let entry_set = listed.get_mut(section).unwrap();
            let mut extracted_any = false;
            let mut invalid_part = false;
            for part in first_cell.split('・').map(str::trim) {
                if !part.contains(".rs") {
                    continue;
                }
                if let Some(inner) = part.strip_prefix('`').and_then(|s| s.strip_suffix('`'))
                    && !inner.contains('`')
                    && !inner.contains('/')
                    && !inner.contains('\\')
                    && inner.ends_with(".rs")
                    && inner.len() > 3
                {
                    extracted_any = true;
                    if !entry_set.insert(inner.to_owned()) {
                        errors.push(format!("{section}: duplicate entry `{inner}`"));
                    }
                } else {
                    invalid_part = true;
                }
            }
            if invalid_part || (first_cell.contains(".rs") && !extracted_any) {
                errors.push(format!(
                    "{section}: invalid file entry in column 1: `{first_cell}`"
                ));
            }
        } else {
            table_rows_seen = 0;
            // 先頭の `|` を書き忘れた表の行を、単なる「行がない」ではなく書式誤りとして報告する。
            if trimmed.contains('|')
                && trimmed
                    .split('|')
                    .next()
                    .is_some_and(|cell| cell.contains(".rs"))
            {
                errors.push(format!(
                    "{section}: invalid table row (missing leading `|`): `{trimmed}`"
                ));
            }
        }
    }

    if open_fence.is_some() {
        errors.push("unclosed fence".to_owned());
    }

    for (section, actual) in actual_by_section {
        let Some(entries) = listed.get(section) else {
            errors.push(format!("{section}: missing section"));
            continue;
        };
        let missing: Vec<&String> = actual.difference(entries).collect();
        if !missing.is_empty() {
            errors.push(format!("{section}: missing entries in table: {missing:?}"));
        }
        let extra: Vec<&String> = entries.difference(actual).collect();
        if !extra.is_empty() {
            errors.push(format!(
                "{section}: nonexistent entries in table: {extra:?}"
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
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
fn tests_readme_tables_match_rs_files() {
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
}

#[test]
fn tests_readme_table_validator_handles_markdown_and_reports_all_errors() {
    use std::collections::BTreeSet;
    let set =
        |names: &[&str]| -> BTreeSet<String> { names.iter().map(|s| (*s).to_owned()).collect() };
    let sample = "\
### compiler/tests/

| ファイル | 内容 |
|---|---|
| `entry.rs` | 入口。 |

### compiler/tests/support/

| ファイル | 内容 |
|---|---|
| `helper.rs` | 補助。 |

### compiler/tests/spec_cases/

| ファイル | 内容 |
|---|---|
| `a.rs` | A。 |
| `b.rs`・`b_runtime.c` | B。 |
";
    let actual = vec![
        ("compiler/tests/", set(&["entry.rs"])),
        ("compiler/tests/support/", set(&["helper.rs"])),
        ("compiler/tests/spec_cases/", set(&["a.rs", "b.rs"])),
    ];
    validate_test_readme_tables(sample, &actual).unwrap();

    // 1. 行を 1 つ消すと不足として失敗する。
    let removed_row = sample.replace("| `a.rs` | A。 |\n", "");
    let err = validate_test_readme_tables(&removed_row, &actual).unwrap_err();
    assert!(
        err.contains("missing entries") && err.contains("a.rs"),
        "{err}"
    );

    // 2. 行のないファイルを 1 つ足すと不足として失敗する。
    let added_file = vec![
        ("compiler/tests/", set(&["entry.rs"])),
        ("compiler/tests/support/", set(&["helper.rs"])),
        ("compiler/tests/spec_cases/", set(&["a.rs", "b.rs", "c.rs"])),
    ];
    let err = validate_test_readme_tables(sample, &added_file).unwrap_err();
    assert!(
        err.contains("missing entries") && err.contains("c.rs"),
        "{err}"
    );

    // 3. 実在しないファイルの行・重複行・複数節の誤りが同時にある場合、すべて報告する。
    let multi_err = sample
        .replace(
            "| `entry.rs` | 入口。 |\n",
            "| `entry.rs` | 入口。 |\n| `ghost.rs` | 幽霊。 |\n",
        )
        .replace("| `a.rs` | A。 |\n", "| `b.rs` | 重複。 |\n");
    let err = validate_test_readme_tables(&multi_err, &actual).unwrap_err();
    assert!(
        err.contains("compiler/tests/: nonexistent entries")
            && err.contains("ghost.rs")
            && err.contains("compiler/tests/spec_cases/: duplicate entry `b.rs`")
            && err.contains("compiler/tests/spec_cases/: missing entries")
            && err.contains("a.rs"),
        "expected all errors to be reported together, got:\n{err}"
    );

    // 4. 4 文字字下げの ``` はフェンスでなく、閉じ #・タブ区切り見出し・#not-heading・2 表を正しく扱う。
    let md_edges = "    ```
    not a fence
###\tcompiler/tests/ ###

#not-heading

| ファイル | 内容 |
|---|---|
| `entry.rs` | 入口。 |

### compiler/tests/support/

| ファイル | 内容 |
|---|---|
| `helper.rs` | 補助。 |

### compiler/tests/spec_cases/

| ファイル | 内容 |
|---|---|
| `a.rs` | A。 |

表の間の説明。

| ファイル | 内容 |
|---|---|
| `b.rs` | B。 |
";
    validate_test_readme_tables(md_edges, &actual).unwrap();

    // 5. 1 列目の書き方の誤り（バッククォートなし・二重バッククォート・パス付き・先頭 | 欠落）を検出する。
    for bad_row in [
        "| a.rs | A。 |\n",
        "| ``a.rs`` | A。 |\n",
        "| `spec_cases/a.rs` | A。 |\n",
        "`a.rs` | A。 |\n",
    ] {
        let broken = sample.replace("| `a.rs` | A。 |\n", bad_row);
        let err = validate_test_readme_tables(&broken, &actual).unwrap_err();
        assert!(
            err.contains("invalid file entry") || err.contains("invalid table row"),
            "expected format error for {bad_row:?}, got:\n{err}"
        );
    }
}
