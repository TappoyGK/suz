//! 基本診断の原因位置・助言と、確実な置換の適用結果を公開APIで確認する。
use suz::diagnostics::{Applicability, Help};

fn error(source: &str, rule: &str) -> suz::Diagnostic {
    let error = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(error.rule(), rule, "{source}\n{error}");
    error
}
fn repaired(source: &str, help: &Help) -> String {
    let mut source = source.to_owned();
    for edit in help.edits.iter().rev() {
        source.replace_range(edit.span.range.clone(), &edit.replacement);
    }
    source
}

#[test]
fn basic_names_logs_and_fields_have_non_prescriptive_advice() {
    for (source, rule, word) in [
        (
            "struct P { x: i32 }\nfn main() -> u8 { return 0 }",
            "name.type",
            "Point",
        ),
        (
            "fn main() -> u8 { log \"hello\"\nreturn 0 }",
            "log.level",
            "log info",
        ),
        (
            "struct Point { x: i32 }\nfn main() -> u8 { var p = Point { x: 0 }\np.x = 1\nreturn 0 }",
            "assign.target",
            "final field",
        ),
    ] {
        let diagnostic = error(source, rule);
        let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
        assert_eq!(help.applicability, Applicability::Maybe);
        assert!(help.edits.is_empty());
        assert!(help.message.contains(word), "{diagnostic:?}");
    }
}

#[test]
fn missing_main_result_has_an_exact_insertion_in_original_bytes() {
    for newline in ["\n", "\r\n"] {
        let source = "// 日本語\nfn main() { return 0 }\n".replace('\n', newline);
        let diagnostic = error(&source, "fn.return-type");
        let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
        assert_eq!(help.applicability, Applicability::Certain);
        let fixed = repaired(&source, help);
        assert_eq!(fixed, source.replace("main() {", "main() -> u8 {"));
        suz::compile(fixed.as_bytes()).unwrap();
    }
    let diagnostic = error(
        "fn other() {}\nfn main() -> u8 { return 0 }",
        "fn.return-type",
    );
    assert!(diagnostic.presentation.unwrap().helps.is_empty());
}

#[test]
fn unmatched_delimiters_point_to_the_opening_token() {
    for (source, opening, rule) in [
        ("fn main() -> u8 {\nreturn 0", "{", "src.statement-end"),
        ("fn main() -> u8 {\nreturn 0\n", "{", "syntax.grammar"),
        (
            "fn main() -> u8 {\nfix x = (1\nreturn 0\n}",
            "(",
            "syntax.grammar",
        ),
        (
            "fn main() -> u8 {\nfix x = nums.[0\nreturn 0\n}",
            "[",
            "syntax.grammar",
        ),
    ] {
        let diagnostic = error(source, rule);
        assert_eq!(diagnostic.related.len(), 1, "{diagnostic:?}");
        let span = &diagnostic.related[0]
            .presentation
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap()
            .span;
        assert_eq!(&source[span.range.clone()], opening);
        assert!(
            diagnostic
                .presentation
                .unwrap()
                .helps
                .iter()
                .all(|h| h.edits.is_empty())
        );
    }
    let diagnostic = error("fn main() -> u8 { fix n = ) }", "syntax.grammar");
    assert!(diagnostic.related.is_empty(), "{diagnostic:?}");
}

#[test]
fn missing_list_closers_are_distinguished_from_missing_commas_and_operators() {
    for marked in [
        "fn main() -> u8 {\nfix s = \"((\"\nfix v = g@(1, (2 + 3)\nreturn 0\n}",
        "fn main() -> u8 {\nfix a = .@[1, 2\nreturn 0\n}",
        "fn main() -> u8 {\nfix a = .@[.[1, 2], .[3, 4]\nreturn 0\n}",
        "fn main() -> u8 {\nfix p = Point @{ x: 1\nreturn 0",
        "fn main() -> u8 { fix v = g@(1, (2 + 3)",
        "fn main() -> u8 { fix a = .@[1, 2",
        "fn main() -> u8 { fix p = Point @{ x: 1",
        "fn pick(a: .@[i32; _\n) -> void {}",
        "fn pick(a: .@[i32; _",
    ] {
        for newline in ["\n", "\r\n"] {
            let marked =
                format!("struct Point {{ x: i32, y: i32 }}\n{marked}").replace('\n', newline);
            let offset = marked.find('@').unwrap();
            let source = marked.replace('@', "");
            let diagnostic = error(&source, "src.list-comma");
            let note = diagnostic.related.first().expect("opening delimiter note");
            assert_eq!(
                note.presentation
                    .as_ref()
                    .unwrap()
                    .primary
                    .as_ref()
                    .unwrap()
                    .span
                    .range,
                offset..offset + 1,
                "{source}\n{diagnostic:?}"
            );
            assert!(
                diagnostic
                    .presentation
                    .unwrap()
                    .helps
                    .iter()
                    .all(|h| h.edits.is_empty())
            );
        }
    }
    for (source, rule) in [
        (
            "fn main() -> u8 { fix v = g(1 2)\nreturn 0 }",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 { fix a = .[1 2]\nreturn 0 }",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 { fix p = Point { x: 1 y: 2 }\nreturn 0 }",
            "src.list-comma",
        ),
        ("fn pick(a: .[i32; _ _]) -> void {}", "src.list-comma"),
        (
            "fn main() -> u8 { fix x = ((1 + 2) 3)\nreturn 0 }",
            "syntax.grammar",
        ),
        (
            "fn main() -> u8 { fix x = a.[1 2]\nreturn 0 }",
            "syntax.grammar",
        ),
    ] {
        let source = format!("struct Point {{ x: i32, y: i32 }}\n{source}");
        let diagnostic = error(&source, rule);
        assert!(diagnostic.related.is_empty(), "{source}\n{diagnostic:?}");
    }
    let source = "fn main() -> u8 { fix a = a.[(1]\nreturn 0 }";
    let diagnostic = error(source, "syntax.grammar");
    assert_eq!(diagnostic.related.len(), 1);
    assert_eq!(diagnostic.related[0].column, 30);
}

#[test]
fn element_starts_suppress_missing_closer_notes() {
    for (body, rule) in [
        (
            "fn main() -> u8 { fix v = g(\n1\n2\n)\nreturn 0 }",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 { fix v = .[\n1\n2\n]\nreturn 0 }",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 { fix v = Point {\nx: 1\ny: 2\n}\nreturn 0 }",
            "src.list-comma",
        ),
        (
            "fn g(\nx: i32\ny: i32\n) -> i32 { return x }",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 { fix v = (1\n2)\nreturn 0 }",
            "syntax.grammar",
        ),
        ("fn pick(a: .[i32; _\n_]) -> void {}", "src.list-comma"),
        (
            "fn main() -> u8 { fix s = \"${(1 2)}\"\nreturn 0 }",
            "syntax.grammar",
        ),
        (
            "fn main() -> u8 { fix v = g(\n(1 + 2)\ng(3, 4)\n)\nreturn 0 }",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 { fix v = .[\n.[1, 2]\n.[3, 4]\n]\nreturn 0 }",
            "src.trailing-comma",
        ),
    ] {
        for newline in ["\n", "\r\n"] {
            let source =
                format!("struct Point {{ x: i32, y: i32 }}\n{body}").replace('\n', newline);
            let diagnostic = error(&source, rule);
            assert!(diagnostic.related.is_empty(), "{source}\n{diagnostic:?}");
            assert!(
                diagnostic.presentation.as_ref().unwrap().helps.is_empty(),
                "{source}\n{diagnostic:?}"
            );
        }
    }
    // 後続の文字列・コメントにある閉じ記号や、内側の呼び出しの閉じ記号は対応相手ではない。
    for tail in [
        "return \" ) \"\n}",
        "// )\nreturn 0\n}",
        "fix x = h(2)\nreturn 0\n}",
    ] {
        let source = format!("fn main() -> u8 {{ fix v = g(1\n{tail}");
        let diagnostic = error(&source, "src.list-comma");
        assert_eq!(diagnostic.related.len(), 1, "{source}\n{diagnostic:?}");
        assert_eq!(diagnostic.related[0].column, 28);
    }
}

#[test]
fn impossible_element_starts_report_the_current_opener() {
    for (marked, rule) in [
        (
            "fn main() -> u8 { fix s = \"${g(@(1}\"\nreturn 0 }",
            "syntax.grammar",
        ),
        (
            "fn main() -> u8 {\nfix p = Point @{ x: 1\nreturn 0\n}",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 {\nfix s = \"}\" // }\nfix p = Point @{ x: 1\nreturn 0\n}",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 {\nfix v = g(1, @(2 + 3\nreturn 0\n}",
            "syntax.grammar",
        ),
        (
            "fn main() -> u8 {\nfix v = .[.@[1, 2\nreturn 0\n}",
            "src.list-comma",
        ),
        (
            "fn main() -> u8 {\nfix p = Point { x: Point @{ x: 1\nreturn 0\n}",
            "src.list-comma",
        ),
    ] {
        for newline in ["\n", "\r\n"] {
            let marked = format!("struct Point {{ x: i32 }}\n{marked}").replace('\n', newline);
            let offset = marked.find('@').unwrap();
            let source = marked.replace('@', "");
            let diagnostic = error(&source, rule);
            assert_eq!(diagnostic.related.len(), 1, "{source}\n{diagnostic:?}");
            let note = &diagnostic.related[0];
            assert_eq!(
                note.presentation
                    .as_ref()
                    .unwrap()
                    .primary
                    .as_ref()
                    .unwrap()
                    .span
                    .range,
                offset..offset + 1,
                "{source}\n{diagnostic:?}"
            );
            assert!(
                diagnostic
                    .presentation
                    .as_ref()
                    .unwrap()
                    .helps
                    .iter()
                    .all(|h| h.applicability == Applicability::Maybe && h.edits.is_empty())
            );
        }
    }
}

#[test]
fn unrelated_delimiters_do_not_change_closing_notes() {
    for (body, rule) in [
        ("fix v = (1 2)", "syntax.grammar"),
        ("fix v = g(1 2)", "src.list-comma"),
        ("fix v = a.[1 2]", "syntax.grammar"),
        ("fix v = g(\n1\n2\n)", "src.list-comma"),
        ("fix v = .[\n1\n2\n]", "src.list-comma"),
        ("fix v = Point {\nx: 1\ny: 2\n}", "src.list-comma"),
        ("fix v = (1\n2)", "syntax.grammar"),
        // 名前で始まる式は閉じ括弧とコンマのどちらの欠落とも解釈できる。
        ("fix v = g(1\nx + 2", "src.list-comma"),
    ] {
        for tail in ["", "fix w = g(1, 2", "fix w = .[1, 2", "if true {"] {
            let source = format!(
                "struct Point {{ x: i32, y: i32 }}\nfn main() -> u8 {{\n{body}\n{tail}\nreturn 0\n}}"
            );
            let diagnostic = error(&source, rule);
            assert!(diagnostic.related.is_empty(), "{source}\n{diagnostic:?}");
            assert!(diagnostic.presentation.as_ref().unwrap().helps.is_empty());
        }
    }
    for (marked, rule) in [
        (
            "fn main() -> u8 { fix v = g@(1\nfix w = g(2))\nreturn 0 }",
            "src.list-comma",
        ),
        ("fn g@(x: i32, y: i32 -> i32 { return x }", "src.list-comma"),
        ("fn id@[T, U(x: T) -> T { return x }", "src.list-comma"),
        (
            "fn main() -> u8 { fix v = @(1 +\n2\nreturn 0 }",
            "syntax.grammar",
        ),
        ("fn main() -> u8 { fix v = @(1 + 2\n}", "syntax.grammar"),
    ] {
        let offset = marked.find('@').unwrap();
        let source = marked.replace('@', "");
        let diagnostic = error(&source, rule);
        assert_eq!(diagnostic.related.len(), 1, "{source}\n{diagnostic:?}");
        assert_eq!(
            diagnostic.related[0]
                .presentation
                .as_ref()
                .unwrap()
                .primary
                .as_ref()
                .unwrap()
                .span
                .range,
            offset..offset + 1
        );
    }
}

#[test]
fn receiver_diagnostics_distinguish_bindings_and_accept_mut_temporary_pointers() {
    let prefix = "struct Counter { value: i32 }\nfn Counter#add(n: i32) -> void { self#value += n }\nfn make() -> mut Counter { return new Counter { value: 0 } }\n";
    for (body, word) in [
        ("fix c = Counter { value: 0 }\nc#add(1)", "fix"),
        ("fix c: ref Counter = make()\nc#add(1)", "ref"),
        ("(Counter { value: 0 })#add(1)", "receiver expression"),
    ] {
        let source = format!("{prefix}fn main() -> u8 {{ {body}\nreturn 0 }}");
        let diagnostic = error(&source, "method.write-target");
        assert!(
            diagnostic
                .related
                .iter()
                .any(|n| n.message().contains(word)),
            "{diagnostic:?}"
        );
        assert!(
            diagnostic
                .presentation
                .unwrap()
                .helps
                .iter()
                .all(|h| h.applicability == Applicability::Maybe && h.edits.is_empty())
        );
    }
    for body in ["make()#add(1)", "var c = Counter { value: 0 }\nc#add(1)"] {
        suz::compile(format!("{prefix}fn main() -> u8 {{ {body}\nreturn 0 }}").as_bytes()).unwrap();
    }
}

#[test]
fn missing_handlers_report_error_types_cast_ranges_and_unproven_bounds() {
    let prefix = "error ReadError { Bad }\nfn read() -> i32 or ReadError { fail ReadError.Bad }\n";
    let diagnostic = error(
        &format!("{prefix}fn main() -> u8 {{ fix n = read()\nreturn 0 }}"),
        "err.must-handle",
    );
    assert!(diagnostic.related.iter().any(|n| n.line == 2));
    assert!(
        diagnostic
            .related
            .iter()
            .any(|n| n.message().contains("ReadError"))
    );
    let diagnostic = error(
        &format!("{prefix}fn main() -> u8 {{ fix action = fn read\nfix n = action()\nreturn 0 }}"),
        "err.must-handle",
    );
    assert!(
        diagnostic
            .related
            .iter()
            .any(|n| n.message().contains("function value")),
        "{diagnostic:?}"
    );
    let diagnostic = error(
        "error ReadError { Bad }\nfn read() -> void or ReadError { fail ReadError.Bad }\nfn main() -> u8 { read()\nreturn 0 }",
        "err.must-handle",
    );
    assert!(
        diagnostic
            .presentation
            .as_ref()
            .unwrap()
            .helps
            .iter()
            .any(|h| h.message.contains("void call has no fallback value"))
    );
    let diagnostic = error(
        "fn narrow(n: u16) -> u8 { return n as u8 }\nfn main() -> u8 { return 0 }",
        "expr.cast-handler",
    );
    assert!(
        diagnostic
            .related
            .iter()
            .any(|n| n.message().contains("65535") && n.message().contains("255")),
        "{diagnostic:?}"
    );
    let diagnostic = error(
        "fn pick(a: .[i32], i: i32) -> i32 { return a.[i] }\nfn main() -> u8 { return 0 }",
        "array.access-handler",
    );
    assert!(
        diagnostic
            .related
            .iter()
            .any(|n| n.message().contains("0 <= index < length")),
        "{diagnostic:?}"
    );
    let source = "fn main() -> u8 { var n: u8 = 1\nn += 1\nreturn n }";
    suz::compile(source.as_bytes()).unwrap();
}

#[test]
fn return_handler_advice_never_hoists_conditional_evaluation() {
    for input in [
        "if ready && ((n as u8 or return 7) > 0) {}",
        "if ready || ((n as u8 or return 7) > 0) {}",
        "while (n as u8 or return 7) > 0 { break }",
        "fix x = f(1, n as u8 or return 7)",
    ] {
        let source =
            format!("fn main() -> u8 {{ fix ready = false\nfix n: u16 = 300\n{input}\nreturn 0 }}");
        let diagnostic = error(&source, "expr.or-return-position");
        let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
        assert!(help.edits.is_empty());
        for word in [
            "short-circuiting",
            "branches",
            "loop",
            "argument",
            "successfully",
            "propagates",
        ] {
            assert!(help.message.contains(word), "{help:?}");
        }
    }
    let diagnostic = error(
        "fn main() -> u8 { fix n: u16 = 300\nfix x = ifexpr true { n as u8 or return 7 } else { 0 }\nreturn 0 }",
        "expr.jump-prohibited",
    );
    let help = &diagnostic.presentation.as_ref().unwrap().helps[0];
    assert!(help.edits.is_empty());
    assert!(help.message.contains("does not permit"));
}

#[test]
fn redundant_handler_edits_preserve_grouping_comments_and_generated_code() {
    for fallback in ["16", "-1", "(16 + 1)"] {
        for newline in ["\n", "\r\n"] {
            let source = format!("fn pick(a: .[i32], i: i32) -> i32 {{\nif 0 <= i < len a {{ return (a.[i] or {fallback}) // keep 日本語\n}}\nreturn 0\n}}\nfn main() -> u8 {{ return 0 }}").replace('\n',newline);
            let warnings =
                suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
            let warning = warnings
                .iter()
                .find(|w| w.rule() == "array.redundant-handler")
                .unwrap();
            assert!(!warning.related.is_empty());
            let help = &warning.presentation.as_ref().unwrap().helps[0];
            if fallback.starts_with('(') {
                assert!(help.edits.is_empty());
                continue;
            }
            assert_eq!(help.applicability, Applicability::Certain);
            let fixed = repaired(&source, help);
            assert!(fixed.contains("// keep 日本語"));
            assert_eq!(
                suz::compile(source.as_bytes()).unwrap(),
                suz::compile(fixed.as_bytes()).unwrap()
            );
            assert!(
                !suz::check_source(fixed.as_bytes(), suz::ArithmeticMode::Default)
                    .unwrap()
                    .iter()
                    .any(|w| w.rule() == "array.redundant-handler")
            );
        }
    }
}
