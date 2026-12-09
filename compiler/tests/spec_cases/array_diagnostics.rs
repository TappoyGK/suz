//! 配列診断の修正範囲・確度・権限制限の由来を公開APIで確認する。
use suz::diagnostics::{Applicability, Renderer, SourceFile};

fn error(source: &str, rule: &str) -> suz::Diagnostic {
    let error = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(error.rule(), rule, "{source}\n{error}");
    error
}

#[test]
fn missing_markers_describe_one_edit_plan_in_original_bytes() {
    for (expression, fixed, rule, span) in [
        ("nums[0] = 9", "nums#[0] = 9", "array.write", "[0]"),
        ("nums[0] += 9", "nums#[0] += 9", "array.write", "[0]"),
        ("nums[0]", "nums.[0]", "array.index", "[0]"),
        ("nums[0:2]", "nums.[0:2]", "array.slice", "[0:2]"),
        ("nums[0:2] = 9", "nums#[0:2] = 9", "array.write", "[0:2]"),
        ("grid[y][x] = 1", "grid.[y]#[x] = 1", "array.write", "[y]"),
        ("grid[y][x]", "grid.[y].[x]", "array.index", "[y]"),
        ("grid.[y][x] = 1", "grid.[y]#[x] = 1", "array.write", "[x]"),
        ("grid[y].[x] = 1", "grid.[y]#[x] = 1", "array.write", "[y]"),
        (
            "grid[0].[1] += 1",
            "grid.[0]#[1] += 1",
            "array.write",
            "[0]",
        ),
        (
            "grid[0].[1:2] = 1",
            "grid.[0]#[1:2] = 1",
            "array.write",
            "[0]",
        ),
        (
            "items[i].field = 2",
            "items.[i]#field = 2",
            "array.index",
            "[i]",
        ),
        ("grid[y]#[x] = 1", "grid.[y]#[x] = 1", "array.write", "[y]"),
        ("grid[y].[x]", "grid.[y].[x]", "array.index", "[y]"),
        (
            "items[i].field[0] += 1",
            "items.[i].field#[0] += 1",
            "array.write",
            "[i]",
        ),
        (
            "items[i]#field = 1",
            "items.[i]#field = 1",
            "array.index",
            "[i]",
        ),
        ("PALETTE[0]", "PALETTE.[0]", "array.index", "[0]"),
        (
            "\"日本語 ${nums[0]}\"",
            "\"日本語 ${nums.[0]}\"",
            "array.index",
            "[0]",
        ),
    ] {
        for newline in ["\n", "\r\n"] {
            let source =
                format!("// 日本語\nfn main() -> u8 {{\n    {expression}\n    return 0\n}}\n")
                    .replace('\n', newline);
            let error = error(&source, rule);
            let presentation = error.presentation.as_ref().unwrap();
            let label = presentation.primary.as_ref().unwrap();
            assert_eq!(&source[label.span.range.clone()], span);
            assert_eq!(error.line, 3);
            let helps = &presentation.helps;
            assert_eq!(helps.len(), 1);
            assert_eq!(helps[0].applicability, Applicability::Certain);
            let mut edited = source.clone();
            for edit in helps[0].edits.iter().rev() {
                edited.replace_range(edit.span.range.clone(), &edit.replacement);
            }
            assert_eq!(edited, source.replace(expression, fixed));
        }
    }
}

#[test]
fn ambiguous_or_incomplete_brackets_have_no_certain_edits() {
    for fragment in [
        "identity[i32]",
        "identity[Pair]",
        "nums[",
        "nums[0",
        "nums[]",
        "nums[(0]",
        "nums[i => 1]",
    ] {
        let source = format!("fn main() -> u8 {{\n    fix value = {fragment}\n    return 0\n}}\n");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        if let Some(presentation) = &error.presentation {
            assert!(
                presentation
                    .helps
                    .iter()
                    .all(|h| h.applicability == Applicability::Maybe && h.edits.is_empty()),
                "{fragment}: {error:?}"
            );
        }
    }
}

#[test]
fn reductions_generics_and_statement_end_keep_their_own_diagnostics() {
    for input in [
        "sum[i: 3 => i]",
        "sum[=> values]",
        "sum[i: =>]",
        "sum[=>]",
        "sum[i: 3 =>",
        "sum[i 3 => i]",
        "min[x 3 => x]",
        "sum[3 => i]",
        "identity[i32](1)",
        "fn identity[i32]",
        "Pair[i32] { value: 1 }",
    ] {
        let source = format!("fn main() -> u8 {{\n    fix value = {input}\n    return 0\n}}\n");
        if let Err(error) = suz::compile(source.as_bytes()) {
            assert!(
                !matches!(error.rule(), "array.index" | "array.slice" | "array.write"),
                "{input}: {error}"
            );
        }
    }
    error(
        "fn main() -> u8 {\n    fix a = 1 fix b = 2\n    return 0\n}\n",
        "src.statement-end",
    );
}

#[test]
fn readonly_allocation_and_aliases_have_maybe_edits() {
    for alias in [
        "fix nums = values",
        "fix nums = values.[0:2]",
        "fix nums = (values)",
    ] {
        let source = format!(
            "fn main() -> u8 {{\n    fix values = new .[1, 2, 3]\n    {alias}\n    nums#[0] = 9\n    return 0\n}}\n"
        );
        for source in [source.clone(), source.replace('\n', "\r\n")] {
            let error = error(&source, "array.readonly");
            assert_eq!(error.related.len(), 1, "{error:?}");
            let note = &error.related[0];
            let range = note
                .presentation
                .as_ref()
                .unwrap()
                .primary
                .as_ref()
                .unwrap()
                .span
                .range
                .clone();
            assert_eq!(&source[range], ".[");
            assert_eq!(note.line, 2);
            let help = &error.presentation.as_ref().unwrap().helps[0];
            assert_eq!(help.applicability, Applicability::Maybe);
            assert_eq!(help.edits.len(), 1);
            let edit = &help.edits[0];
            assert_eq!(&source[edit.span.range.clone()], ".");
            assert_eq!(edit.replacement, "#");
            let rendered = Renderer {
                sources: &[SourceFile::new("array.suz", source.as_bytes())],
                color: false,
            }
            .diagnostic(&error);
            assert!(rendered.contains("note:"), "{rendered}");
            assert!(rendered.contains("help: consider"), "{rendered}");
        }
    }
}

#[test]
fn narrowed_annotations_and_parameters_point_to_the_restriction() {
    for (source, line) in [
        (
            "fn main() -> u8 {\n    fix writable = new #[1, 2, 3]\n    fix nums: .[i64] = writable\n    nums#[0] = 9\n    return 0\n}\n",
            3,
        ),
        (
            "fn change(nums: .[i64]) -> void {\n    nums#[0] = 9\n}\nfn main() -> u8 { return 0 }\n",
            1,
        ),
    ] {
        let error = error(source, "array.readonly");
        assert_eq!(error.related.len(), 1, "{error:?}");
        assert_eq!(error.related[0].line, line);
        let range = error.related[0]
            .presentation
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap()
            .span
            .range
            .clone();
        assert_eq!(&source[range], ".[");
        let help = &error.presentation.as_ref().unwrap().helps[0];
        assert_eq!(help.applicability, Applicability::Maybe);
        assert!(help.edits.is_empty());
        assert!(!help.message.contains("new #["));
    }
}

#[test]
fn unknown_origin_has_no_speculative_edits_and_writable_access_is_accepted() {
    let source = "fn get() -> .[i64] { return .[1, 2, 3] }\nfn main() -> u8 {\n    fix nums = get()\n    nums#[0] = 9\n    return 0\n}\n";
    let error = error(source, "array.readonly");
    assert!(error.related.is_empty());
    assert!(error.presentation.unwrap().helps.is_empty());
    suz::compile(
        b"fn main() -> u8 {\n    fix nums = new #[1, 2, 3]\n    nums#[0] = 9\n    return 0\n}\n",
    )
    .unwrap();
}

#[test]
fn readonly_subarrays_and_iteration_preserve_the_restriction() {
    for access in [
        "grid.[0]#[0] = 9",
        "fix row = grid.[0]\n    row#[0] = 9",
        "for row in grid { row#[0] = 9 }",
    ] {
        let source = format!(
            "fn main() -> u8 {{\n    fix grid = new .[[1, 2], [3, 4]]\n    {access}\n    return 0\n}}\n"
        );
        let error = error(&source, "array.readonly");
        assert_eq!(error.related.len(), 1, "{error:?}");
        assert_eq!(error.related[0].line, 2);
    }
}

#[test]
fn independent_inner_references_and_mutable_aliases_do_not_inherit_false_origins() {
    for input in [
        "fix outer = new .[.[1, 2]]\n    fix nums = outer.[0]",
        "fix outer = new .[.[1, 2]]\n    var nums = outer.[0]\n    nums = new .[3, 4]",
        "var nums = new .[1, 2]\n    nums = new .[3, 4]",
    ] {
        let source =
            format!("fn main() -> u8 {{\n    {input}\n    nums#[0] = 9\n    return 0\n}}\n");
        let error = error(&source, "array.readonly");
        assert!(error.related.is_empty(), "{error:?}");
        assert!(error.presentation.unwrap().helps.is_empty());
    }
}

#[test]
fn valid_generic_calls_and_function_values_are_not_array_accesses() {
    suz::compile(b"fn identity[T](value: T) -> T { return value }\nstruct Pair[T] { value: T }\nfn main() -> u8 {\n    fix call = identity[i32](1)\n    fix function = fn identity[i32]\n    fix pair = Pair[i32] { value: call }\n    return 0\n}\n").unwrap();
    let source = "fn identity[T](value: T) -> T { return value }\nfn main() -> u8 {\n    fix function = identity[i32]\n    return 0\n}\n";
    let error = error(source, "array.index");
    assert!(
        error
            .presentation
            .unwrap()
            .helps
            .iter()
            .all(|help| help.edits.is_empty() && help.applicability == Applicability::Maybe)
    );
}

#[test]
fn postfix_write_repairs_produce_accepted_programs() {
    for (input, fixed, rule) in [
        ("grid[y].[x] = 1", "grid.[y]#[x] = 1", "array.write"),
        ("grid[0].[1] += 1", "grid.[0]#[1] += 1", "array.write"),
        ("grid[0].[1:2] = 1", "grid.[0]#[1:2] = 1", "array.write"),
        ("grid[0]#[1] = 1", "grid.[0]#[1] = 1", "array.write"),
        ("items[i].field = 2", "items.[i]#field = 2", "array.index"),
        (
            "items[0].values[0] += 1",
            "items.[0].values#[0] += 1",
            "array.write",
        ),
        (
            "items[0]#values[0] = 1",
            "items.[0].values#[0] = 1",
            "array.write",
        ),
    ] {
        let source = format!(
            "struct Item {{ field: i64, values: #[i64] }}\nfn main() -> u8 {{\n    fix grid = new #[new #[1, 2], new #[3, 4]]\n    fix items = new #[Item {{ field: 0, values: new #[1, 2] }}]\n    fix y = 0\n    fix x = 1\n    fix i = 0\n    {input}\n    return 0\n}}\n"
        );
        let error = error(&source, rule);
        assert_eq!(
            (error.line, error.column),
            (8, if input.starts_with("grid") { 9 } else { 10 })
        );
        let help = &error.presentation.as_ref().unwrap().helps[0];
        assert_eq!(help.applicability, Applicability::Certain);
        let mut repaired = source.clone();
        for edit in help.edits.iter().rev() {
            repaired.replace_range(edit.span.range.clone(), &edit.replacement);
        }
        assert_eq!(repaired, source.replace(input, fixed));
        suz::compile(repaired.as_bytes()).unwrap_or_else(|error| panic!("{repaired}\n{error}"));
    }
}

#[test]
fn malformed_reductions_with_an_arrow_never_get_certain_marker_edits() {
    for input in [
        "sum[i 3 => i]",
        "min[x 3 => x]",
        "sum[3 => i]",
        "sum[i 3 =>",
        "nums[i => 1]",
    ] {
        let source = format!("fn main() -> u8 {{\n    fix value = {input}\n    return 0\n}}\n");
        let rule = if input.starts_with("nums") {
            "array.index"
        } else {
            "src.statement-end"
        };
        let error = error(&source, rule);
        assert_eq!(
            (error.line, error.column),
            (2, if input.starts_with("nums") { 21 } else { 20 })
        );
        assert!(
            error
                .presentation
                .unwrap()
                .helps
                .iter()
                .all(|help| help.applicability == Applicability::Maybe && help.edits.is_empty())
        );
    }
}

#[test]
fn append_marker_repairs_produce_accepted_programs() {
    for (input, fixed) in [
        ("texts[0] <- \"G\"", "texts#[0] <- \"G\""),
        ("texts[0:1][0] <- \"G\"", "texts.[0:1]#[0] <- \"G\""),
        ("texts[0:1].[0] <- \"G\"", "texts.[0:1]#[0] <- \"G\""),
        ("tt[0][0] <- \"G\"", "tt.[0]#[0] <- \"G\""),
        ("tt[0].[0] <- \"G\"", "tt.[0]#[0] <- \"G\""),
        ("tt.[0][0] <- \"G\"", "tt.[0]#[0] <- \"G\""),
    ] {
        let source = format!(
            "fn main() -> u8 {{\n    fix texts = new #[textbuf \"F\"]\n    fix tt = new #[new #[textbuf \"F\"]]\n    {input}\n    return 0\n}}\n"
        );
        let diagnostic = error(&source, "array.write");
        let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
        assert_eq!(help.applicability, Applicability::Certain);
        let mut repaired = source.clone();
        for edit in help.edits.iter().rev() {
            repaired.replace_range(edit.span.range.clone(), &edit.replacement);
        }
        assert_eq!(repaired, source.replace(input, fixed));
        suz::compile(repaired.as_bytes()).unwrap_or_else(|error| panic!("{repaired}\n{error}"));
    }
}

#[test]
fn bulk_append_never_has_certain_marker_edits() {
    for access in [
        "ts[0:1]",
        "ts[:1]",
        "ts[0:]",
        "ts[:]",
        "ts[]",
        "tt[0][0:1]",
        "tt[0].[0:1]",
        "tt.[0][0:1]",
        "tt[0]#[0:1]",
        "tt[0][]",
        "tt[0].[:]",
    ] {
        for newline in ["\n", "\r\n"] {
            let source = format!("fn main() -> u8 {{\n  var t = \"a\"\n  fix ts = new #[t, t]\n  fix tt = new #[ts]\n  {access} <- \"x\"\n  return 0\n}}\n").replace('\n', newline);
            let diagnostic = error(&source, "array.slice");
            assert_eq!(diagnostic.line, 5);
            let missing = if access.starts_with("tt.[0]") {
                6
            } else {
                access.find('[').unwrap()
            };
            assert_eq!(diagnostic.column, 3 + missing, "{source}");
            let helps = &diagnostic.presentation.as_ref().unwrap().helps;
            assert_eq!(helps.len(), 1);
            assert_eq!(helps[0].applicability, Applicability::Maybe, "{source}");
            assert!(helps[0].edits.is_empty(), "{source}");
        }
    }
    // 記号をすべて補っても、一括書き込みに追記は許されない。
    for access in ["ts#[0:1]", "ts#[]", "ts#[:]"] {
        let source = format!(
            "fn main() -> u8 {{\n  fix ts = new #[textbuf \"a\"]\n  {access} <- \"x\"\n  return 0\n}}\n"
        );
        error(&source, "array.bulk");
    }
}

#[test]
fn empty_brackets_use_slice_rules_across_contexts_without_edits() {
    for base in ["ts", "tt.[0]", "item.values", "get()", "(ts)"] {
        for (template, rule) in [
            ("fix v = ACCESS", "array.slice"),
            ("f(ACCESS)", "array.slice"),
            ("if ACCESS == ts { return 1 }", "array.slice"),
            ("ACCESS <- \"x\"", "array.slice"),
            ("ACCESS = 1", "array.write"),
            ("ACCESS += 1", "array.write"),
            ("fix v = ACCESS = 1", "array.slice"),
            ("fix v = ACCESS <- \"x\"", "array.slice"),
        ] {
            for brackets in ["[]", "[ ]"] {
                for newline in ["\n", "\r\n"] {
                    let statement = template.replace("ACCESS", &format!("{base}{brackets}"));
                    let source = format!("fn main() -> u8 {{\n  {statement}\n  return 0\n}}\n")
                        .replace('\n', newline);
                    let diagnostic = error(&source, rule);
                    let presentation = diagnostic.presentation.as_ref().unwrap();
                    assert_eq!(
                        &source[presentation.primary.as_ref().unwrap().span.range.clone()],
                        brackets
                    );
                    assert_eq!(diagnostic.line, 2);
                    assert_eq!(presentation.helps.len(), 1);
                    assert_eq!(
                        presentation.helps[0].applicability,
                        Applicability::Maybe,
                        "{source}"
                    );
                    assert!(presentation.helps[0].edits.is_empty(), "{source}");
                }
            }
        }
    }
}

#[test]
fn index_and_slice_repairs_cover_reads_assignments_and_compound_assignments() {
    for (base, repaired_base) in [
        ("nums", "nums"),
        ("grid[0]", "grid.[0]"),
        ("grid.[0]", "grid.[0]"),
        ("item.values", "item.values"),
        ("get(nums)", "get(nums)"),
    ] {
        for (selector, read_rule) in [("[0]", "array.index"), ("[0:1]", "array.slice")] {
            for operator in [None, Some("="), Some("+="), Some("-="), Some("*=")] {
                let input = if let Some(operator) = operator {
                    format!("{base}{selector} {operator} 1")
                } else {
                    format!("fix v = {base}{selector} or return 1")
                };
                let fixed = if let Some(operator) = operator {
                    format!("{repaired_base}#{selector} {operator} 1")
                } else {
                    format!("fix v = {repaired_base}.{selector} or return 1")
                };
                let source = format!(
                    "struct Item {{ values: #[i64] }}\nfn get(a: #[i64]) -> #[i64] {{ return a }}\nfn main() -> u8 {{\n  fix nums = new #[8, 8]\n  fix grid = new #[nums]\n  fix item = Item {{ values: nums }}\n  {input}\n  return 0\n}}\n"
                );
                let rule = if operator.is_some() {
                    "array.write"
                } else if base == "grid[0]" {
                    "array.index"
                } else {
                    read_rule
                };
                let diagnostic = error(&source, rule);
                let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
                assert_eq!(help.applicability, Applicability::Certain, "{source}");
                let mut repaired = source.clone();
                for edit in help.edits.iter().rev() {
                    repaired.replace_range(edit.span.range.clone(), &edit.replacement);
                }
                assert_eq!(repaired, source.replace(&input, &fixed));
                suz::compile(repaired.as_bytes())
                    .unwrap_or_else(|error| panic!("{repaired}\n{error}"));
            }
        }
    }
}

#[test]
fn assignment_operators_inside_values_have_no_certain_marker_edits() {
    for input in [
        "if nums[0] = 1 { return 1 }",
        "fix b = nums[0] = 2",
        "f(nums[0] = 1)",
        "fix b = grid[0].[1] = 2",
        "if grid[0].[1] = 1 { return 1 }",
        "while nums[0] = 1 { break }",
        "return nums[0] = 1",
        "nums#[0] = nums[1] = 2",
        "fix b = nums[0] += 2",
        "f(texts[0] <- \"G\")",
        "fix b = (nums[0] = 2)",
        "fix b = nums.[grid[0] = 2]",
        "\"日本語 ${nums[0] = 2}\"",
    ] {
        let source = format!("fn main() -> u8 {{\n    {input}\n    return 0\n}}\n");
        let diagnostic = error(&source, "array.index");
        let helps = &diagnostic.presentation.as_ref().unwrap().helps;
        assert_eq!(helps.len(), 1, "{source}");
        assert_eq!(helps[0].applicability, Applicability::Maybe, "{source}");
        assert!(helps[0].edits.is_empty(), "{source}");
    }
}

#[test]
fn marker_repairs_preserve_read_context_and_restore_statement_context() {
    for (input, fixed, rule) in [
        ("fix b = nums[0]", "fix b = nums.[0]", "array.index"),
        (
            "if nums[0] == 1 { return 1 }",
            "if nums.[0] == 1 { return 1 }",
            "array.index",
        ),
        (
            "if true { nums[0] = 1 }",
            "if true { nums#[0] = 1 }",
            "array.write",
        ),
        (
            "if true { fix b = 1 }\n    nums[0] = 1",
            "if true { fix b = 1 }\n    nums#[0] = 1",
            "array.write",
        ),
        ("(nums)[0] = 1", "(nums)#[0] = 1", "array.write"),
        ("get(nums)[0] = 1", "get(nums)#[0] = 1", "array.write"),
    ] {
        let source = format!(
            "fn get(a: #[i64]) -> #[i64] {{ return a }}\nfn main() -> u8 {{\n    fix nums = new #[1, 2]\n    {input}\n    return 0\n}}\n"
        );
        let diagnostic = error(&source, rule);
        let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
        assert_eq!(help.applicability, Applicability::Certain, "{source}");
        let mut repaired = source.clone();
        for edit in help.edits.iter().rev() {
            repaired.replace_range(edit.span.range.clone(), &edit.replacement);
        }
        assert_eq!(repaired, source.replace(input, fixed));
        suz::compile(repaired.as_bytes()).unwrap_or_else(|error| panic!("{repaired}\n{error}"));
    }
}

#[test]
fn bulk_writes_report_readonly_at_the_access_with_origin_notes() {
    for selector in ["[0:1]", "[]", "[nums > 0]"] {
        for (prefix, suffix, note_line, edits) in [
            (
                "fn main() -> u8 {\n    fix nums = new .[1, 2]\n",
                "    return 0\n}\n",
                Some(2),
                1,
            ),
            (
                "fn main() -> u8 {\n    fix writable = new #[1, 2]\n    fix nums: .[i64] = writable\n",
                "    return 0\n}\n",
                Some(3),
                0,
            ),
            (
                "fn change(nums: .[i64]) -> void {\n",
                "}\nfn main() -> u8 { return 0 }\n",
                Some(1),
                0,
            ),
            (
                "fn get() -> .[i64] { return .[1, 2] }\nfn main() -> u8 {\n    fix nums = get()\n",
                "    return 0\n}\n",
                None,
                0,
            ),
        ] {
            for operator in ["=", "+="] {
                for newline in ["\n", "\r\n"] {
                    let source = format!("{prefix}    nums#{selector} {operator} 1\n{suffix}");
                    let source = source.replace('\n', newline);
                    let error = error(&source, "array.readonly");
                    assert_eq!(error.column, 10);
                    let span = &error
                        .presentation
                        .as_ref()
                        .unwrap()
                        .primary
                        .as_ref()
                        .unwrap()
                        .span;
                    assert!(source[span.range.clone()].starts_with("["));
                    assert_eq!(error.line, prefix.lines().count() + 1);
                    if let Some(line) = note_line {
                        assert_eq!(error.related.len(), 1, "{source}\n{error:?}");
                        assert_eq!(error.related[0].line, line);
                        let help = &error.presentation.as_ref().unwrap().helps[0];
                        assert_eq!(help.applicability, Applicability::Maybe);
                        assert_eq!(help.edits.len(), edits);
                    } else {
                        assert!(error.related.is_empty());
                        assert!(error.presentation.unwrap().helps.is_empty());
                    }
                }
            }
        }
    }
    let source = "fn main() -> u8 {\n    fix nums = 1\n    nums#[] = 9\n    return 0\n}\n";
    let error = error(source, "array.write");
    assert!(error.related.is_empty());
    assert!(error.presentation.unwrap().helps.is_empty());
}

#[test]
fn readonly_origin_is_traced_inside_binary_destructuring() {
    for (body, otherwise) in [
        ("view#[0] = 1", ""),
        ("", " else {\n        view#[0] = 1\n    }"),
    ] {
        let source = format!(
            "fn main() -> u8 {{\n    fix buf = new #[0 as u8; 4]\n    fix view: .[u8] = buf\n    let [a: u8, ..rest] = buf {{\n        {body}\n    }}{otherwise}\n    return 0\n}}\n"
        );
        let error = error(&source, "array.readonly");
        assert_eq!(error.related.len(), 1, "{source}\n{error:?}");
        assert_eq!(error.related[0].line, 3);
        assert!(!error.presentation.as_ref().unwrap().helps.is_empty());
    }
}
