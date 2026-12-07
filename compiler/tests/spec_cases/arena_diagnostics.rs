//! 寿命診断の由来・領域・保存先と、反復内の回収案内を元ソース上で照合する。
use suz::diagnostics::Applicability;

fn note_at(d: &suz::Diagnostic, line: usize, text: &str) {
    assert!(
        d.related
            .iter()
            .any(|n| n.line == line && n.message().contains(text)),
        "missing {line}: {text}\n{d}"
    );
}

#[test]
fn multiple_reference_origins_are_qualified_and_returning_calls_are_shown() {
    let source = "fn choose(flag: bool) -> u8 {\nvar saved: mut? i32 = nil\narena {\nvar p = new (1 as i32)\nif flag {\np = new (2 as i32)\n}\nsaved = p\n}\nreturn 0\n}\nfn main() -> u8 { return choose(true) }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!((d.rule(), d.line), ("arena.store", 8), "{d}");
    note_at(&d, 4, "one possible referenced object");
    let source = "struct Box { p: mut? i32 }\nfn choose(flag: bool, x: mut i32, y: mut i32) -> mut i32 {\nif flag { return x }\nreturn y\n}\nfn go(flag: bool) -> void {\nfix outer = new Box { p: nil }\narena {\nfix q = new (1 as i32)\nfix r = new (2 as i32)\nouter#p = choose(flag, q, r)\n}\n}\nfn main() -> u8 { return 0 }";
    for source in [
        source.to_string(),
        source.replace(
            "outer#p = choose(flag, q, r)",
            "fix picked = choose(flag, q, r)\nouter#p = picked",
        ),
    ] {
        let d = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(d.rule(), "arena.store", "{d}");
        note_at(&d, 9, "one possible referenced object");
        note_at(&d, 11, "this call may return");
        assert!(
            d.related.iter().all(|n| n.rule() != "arena.lifetime"),
            "{d}"
        );
    }
}

#[test]
fn borrowed_current_arena_does_not_end_at_the_function_return() {
    let source = "fn work() -> void {\nfor i in 0..<2 {\nfix p = new (1 as i32)\n}\n}\nfn main() -> u8 {\narena { work() }\nreturn 0 }";
    let warnings = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    let w = warnings.iter().find(|w| w.line == 3).unwrap();
    assert!(!w.message().contains("arena ends"), "{w:?}");
    assert!(
        w.related
            .iter()
            .any(|n| n.line == 1 && n.message().contains("current allocation arena")),
        "{w:?}"
    );
    assert!(!w.related.iter().any(|n| n.line == 5), "{w:?}");
}

#[test]
fn element_expression_warnings_use_array_operations_without_statement_help() {
    for operation in [
        "out#[y, x] = f(x)",
        "fix generated = new #[x: 2 => f(x)]",
        "fix reduced = sum[x: 2 => f(x)]",
    ] {
        let source = format!(
            "fn f(x: len_t) -> f32 {{\nfix p = new (1 as i32)\nreturn 0.0\n}}\nfn main() -> u8 {{\nfix out = new #[0.0 as f32; 2, 3]\n{operation}\nreturn 0 }}"
        );
        let warnings = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        let w = warnings
            .iter()
            .find(|w| w.rule() == "arena.loop-allocation")
            .unwrap();
        assert!(w.presentation.as_ref().unwrap().helps.is_empty(), "{w:?}");
        assert_eq!(w.line, 7);
        assert_eq!(w.rule(), "arena.loop-allocation");
        let primary = &w
            .presentation
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap()
            .span
            .range;
        assert_eq!(&source[primary.clone()], "f");
        let allocation = w.related.iter().find(|n| n.line == 2).unwrap();
        assert_eq!(allocation.rule(), "arena.loop-allocation");
        let note = w
            .related
            .iter()
            .find(|n| n.message().contains("array operation repeats"))
            .unwrap();
        assert_eq!(note.rule(), "arena.loop-allocation");
        let span = &note
            .presentation
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap()
            .span
            .range;
        assert_eq!(
            &source[span.clone()],
            if operation.starts_with("out") {
                "out"
            } else if operation.contains("sum[") {
                "sum"
            } else {
                "["
            }
        );
        assert_eq!(note.line, 7);
    }
}

#[test]
fn allocating_call_is_shown_once_without_hiding_forwarding_calls() {
    for value in ["q", "identity(q)"] {
        let source = format!(
            "struct Box {{ p: mut? i32 }}\nfn mk() -> mut i32 {{ return new (1 as i32) }}\nfn go() -> void {{\nfix outer = new Box {{ p: nil }}\nfor i in 0..<2 {{\narena {{\nfix q = mk()\nouter#p = {value}\n}}\n}}\n}}\nfn identity(p: mut i32) -> mut i32 {{ return p }}\nfn main() -> u8 {{ go()\nreturn 0 }}"
        );
        let d = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!((d.rule(), d.line), ("arena.store", 8));
        note_at(&d, 7, "this call may allocate");
        assert_eq!(d.related.iter().filter(|n| n.line == 7).count(), 1, "{d}");
        if value != "q" {
            note_at(&d, 8, "this call may return");
        }
    }
}

#[test]
fn storage_notes_use_the_object_instead_of_its_inner_alias() {
    for rhs in ["new (1 as i32)", "make()"] {
        let source = format!(
            "struct Box {{ p: mut? i32 }}\nfn make() -> mut i32 {{ return new (1 as i32) }}\nfn main() -> u8 {{\narena {{\nfix outer = new Box {{ p: nil }}\narena {{\nfix alias = outer\nalias#p = {rhs}\n}}\n}}\nreturn 0 }}"
        );
        for newline in ["\n", "\r\n"] {
            let source = source.replace('\n', newline);
            let d = suz::compile(source.as_bytes()).unwrap_err();
            assert_eq!(d.rule(), "arena.store", "{d}");
            assert_eq!(d.line, 8, "{d}");
            note_at(&d, 5, "destination storage");
            note_at(&d, 6, "allocation arena starts");
            note_at(&d, 4, "destination requires");
            note_at(
                &d,
                8,
                if rhs == "make()" {
                    "this call may allocate"
                } else {
                    "object is allocated"
                },
            );
            assert!(
                !d.related
                    .iter()
                    .any(|n| n.line == 7 && n.message().contains("destination")),
                "{d}"
            );
            let arena = d
                .related
                .iter()
                .find(|n| n.line == 6 && n.message().contains("arena starts"))
                .unwrap();
            let span = &arena
                .presentation
                .as_ref()
                .unwrap()
                .primary
                .as_ref()
                .unwrap()
                .span
                .range;
            assert_eq!(&source[span.clone()], "arena");
        }
    }
}

#[test]
fn return_notes_compare_inner_allocation_with_the_callers_lifetime() {
    let source =
        "fn bad() -> mut i32 {\narena {\nreturn new (1 as i32)\n}\n}\nfn main() -> u8 { return 0 }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), "arena.store", "{d}");
    assert_eq!(d.line, 3);
    note_at(&d, 3, "object is allocated");
    note_at(&d, 2, "allocation arena starts");
    note_at(&d, 1, "returned reference must remain valid in the caller");
    assert_eq!(
        d.related
            .iter()
            .filter(|n| n.line == 1
                && (n.message().contains("must remain valid")
                    || n.message().contains("destination requires")))
            .count(),
        1,
        "{d}"
    );
    let source = "fn bad(flag: bool) -> mut? i32 {\nif flag { return nil }\narena { return new (1 as i32) }\n}\nfn main() -> u8 { return 0 }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), "arena.store", "{d}");
    note_at(&d, 1, "returned reference must remain valid in the caller");
    assert!(
        !d.related
            .iter()
            .any(|n| n.line == 2 && n.message().contains("returned reference")),
        "{d}"
    );
}

#[test]
fn returned_borrow_keeps_the_real_object_and_the_shorter_limit_separate() {
    let source = "fn identity(p: mut i32) -> mut i32 { return p }\nfn main() -> u8 {\nfix p = new (1 as i32)\nvar saved: mut? i32 = nil\narena {\nsaved = identity(p)\n}\nreturn 0 }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), "arena.return-lifetime", "{d}");
    note_at(&d, 3, "object is allocated");
    note_at(&d, 4, "destination storage");
    note_at(&d, 7, "permitted lifetime ends");
    assert!(
        !d.related
            .iter()
            .any(|n| n.line == 5 && n.message().contains("allocation arena starts")),
        "{d}"
    );
}

#[test]
fn call_store_notes_keep_the_actual_destination_and_operation() {
    let source = "struct Box { p: mut? i32 }\nfn put(b: mut Box, p: mut i32) -> void { b#p = p }\nfn main() -> u8 {\nfix outer = new Box { p: nil }\narena {\nfix inner = new (1 as i32)\nput(outer, inner)\n}\nreturn 0 }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), "arena.store", "{d}");
    note_at(&d, 4, "destination storage");
    note_at(&d, 6, "object is allocated");
    note_at(&d, 5, "allocation arena starts");
    note_at(&d, 7, "applies the store to its actual arguments");
}

#[test]
fn loop_warning_identifies_the_loop_arena_and_tentative_inner_fix() {
    for head in ["loop", "while true", "for i in 0..<2", "rev i in 0..<2"] {
        let source = format!(
            "fn make() -> mut i32 {{ return new (1 as i32) }}\nfn main() -> u8 {{\narena {{\n{head} {{\nfix p = make()\nbreak\n}}\n}}\nreturn 0 }}"
        );
        let warnings = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        let w = warnings
            .iter()
            .find(|w| w.rule() == "arena.loop-allocation")
            .unwrap();
        assert_eq!(w.line, 5);
        assert!(
            w.related
                .iter()
                .any(|n| n.line == 3 && n.message().contains("allocation arena starts")),
            "{w:?}"
        );
        assert!(
            w.related
                .iter()
                .any(|n| n.line == 4 && n.message().contains("this loop repeats")),
            "{w:?}"
        );
        let helps = &w.presentation.as_ref().unwrap().helps;
        let loop_note = w
            .related
            .iter()
            .find(|n| n.message().contains("this loop repeats"))
            .unwrap();
        let span = &loop_note
            .presentation
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap()
            .span
            .range;
        assert_eq!(
            &source[span.clone()],
            head.split_whitespace().next().unwrap()
        );
        assert_eq!(helps.len(), 1);
        assert_eq!(helps[0].applicability, Applicability::Maybe);
        assert!(helps[0].edits.is_empty());
        let rendered = suz::diagnostics::Renderer {
            sources: &[],
            color: false,
        }
        .warning(w);
        assert!(
            rendered.contains("help: consider placing arena"),
            "{rendered}"
        );
        assert!(!rendered.contains("consider consider"), "{rendered}");
        assert!(
            helps[0].message.contains("inside the loop")
                && helps[0].message.contains("wrapping the whole loop")
        );
        let fixed = source.replace("fix p = make()", "arena { fix p = make() }");
        assert!(
            suz::check_source(fixed.as_bytes(), suz::ArithmeticMode::Default)
                .unwrap()
                .iter()
                .all(|w| w.rule() != "arena.loop-allocation")
        );
    }
}

#[test]
fn multiple_call_targets_are_candidates_not_a_single_allocation_site() {
    let source = "struct Box { p: mut? i32 }\nfnshape Get() -> mut i32\nfn first() -> mut i32 { return new (1 as i32) }\nfn second() -> mut i32 { return new (2 as i32) }\nfn choose(flag: bool) -> void {\nfix outer = new Box { p: nil }\nvar f: static fn Get = fn first\nif flag { f = fn second }\narena {\nouter#p = f()\n}\n}\nfn main() -> u8 { choose(true)\nreturn 0 }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), "arena.store", "{d}");
    note_at(&d, 10, "this call may allocate");
    note_at(&d, 3, "possible call target: first");
    note_at(&d, 4, "possible call target: second");
    note_at(&d, 6, "destination storage");
    assert!(
        !d.related
            .iter()
            .any(|n| [3, 4].contains(&n.line) && n.message().contains("object is allocated")),
        "{d}"
    );
}

#[test]
fn array_slice_storage_points_to_the_original_array() {
    let source = "struct Box { p: mut? i32 }\nfn main() -> u8 {\nfix outer = new #[Box { p: nil }; 2]\narena {\nfix alias = outer.[0:1]\nalias#[0] = Box { p: new (1 as i32) }\n}\nreturn 0 }";
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), "arena.store", "{d}");
    note_at(&d, 3, "destination storage");
    note_at(&d, 4, "allocation arena starts");
    assert!(
        !d.related
            .iter()
            .any(|n| n.line == 5 && n.message().contains("destination")),
        "{d}"
    );
}

#[test]
fn nested_loops_identify_the_outermost_unreclaimed_iteration() {
    let source = "fn main() -> u8 {\narena {\nloop {\nloop {\nfix p = new (1 as i32)\nbreak\n}\nbreak\n}\n}\nreturn 0 }";
    let warnings = suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    let w = &warnings[0];
    assert!(
        w.related
            .iter()
            .any(|n| n.line == 3 && n.message().contains("this loop repeats")),
        "{w:?}"
    );
    assert!(
        !w.related
            .iter()
            .any(|n| n.line == 4 && n.message().contains("this loop repeats")),
        "{w:?}"
    );
}
