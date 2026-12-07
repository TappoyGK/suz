//! 証明失敗の条件・根拠・失効は、実際に検査した経路と原文位置に対応する。
use suz::diagnostics::Applicability;

#[test]
fn interval_failure_reports_inputs_result_and_required_bounds_without_inventing_relations() {
    let source = "@expects(0 <= i && i <= 3 && 0 <= j && j <= 5)\nfn read(i: i32, j: i32) -> i32 {\nfix a = new .[7 as i32; 10]\nreturn a.[i * j]\n}\nfn main() -> u8 { return 0 }";
    let diagnostic = error(source, "array.access-handler");
    let text = notes(&diagnostic);
    for expected in [
        "known range of i at evaluation: 0..=3",
        "known range of j at evaluation: 0..=5",
        "calculated range of (i * j): 0..=15",
        "required: index in 0..=9",
    ] {
        assert!(text.contains(expected), "missing {expected}: {diagnostic}");
    }
    assert!(!text.contains("relationship is not used"), "{diagnostic}");
    let source = "fn read(i: i32, j: i32) -> i32 {\nfix a = new .[7 as i32; 10]\nif 0 <= i && 0 <= j && i * j < 10 { return a.[i * j] }\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let diagnostic = error(source, "array.access-handler");
    let text = notes(&diagnostic);
    assert!(!text.contains("len a + -10"), "{diagnostic}");
    assert!(
        !text.contains("retained fact: (i * j) < 10"),
        "{diagnostic}"
    );
    assert_eq!(
        text.matches("axis 1 of a has length 10").count(),
        1,
        "{diagnostic}"
    );
    assert!(!text.contains("retained fact: len a"), "{diagnostic}");
    assert!(!text.contains("retained fact: 10"), "{diagnostic}");
    assert!(
        diagnostic.related.iter().any(|note| note.line == 3
            && note
                .message()
                .contains("this relationship is not used to narrow ranges: (i * j) < 10")),
        "{diagnostic}"
    );
}

fn error(source: &str, rule: &str) -> suz::Diagnostic {
    let d = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(d.rule(), rule, "{source}\n{d}");
    assert!(
        d.presentation
            .as_ref()
            .unwrap()
            .helps
            .iter()
            .all(|h| h.applicability == Applicability::Maybe && h.edits.is_empty())
    );
    d
}
fn notes(d: &suz::Diagnostic) -> String {
    d.related
        .iter()
        .map(|n| n.message())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn call_reports_first_unproven_conjunct_and_argument_mapping() {
    let source = "@expects(n >= 0 && n != 0)\nfn positive(n: i32) -> i32 { return n }\nfn caller(x: i32) -> i32 {\nif x >= 0 { return positive(x) }\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(d.message().contains("n != 0"), "{d}");
    assert!(!d.message().contains("n >= 0"), "{d}");
    let n = notes(&d);
    assert!(n.contains("parameter n maps to argument 1: x"), "{d}");
    assert!(n.contains("retained fact"), "{d}");
    assert!(!n.contains("invalidated"), "{d}");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 1 && n.message().contains("precondition declared")),
        "{d}"
    );
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 4 && n.message().contains("retained fact")),
        "{d}"
    );
}

#[test]
fn assignment_reports_only_real_related_losses_in_original_newlines() {
    let source = "@expects(n != 0)\nfn nonzero(n: i32) -> i32 { return n }\nfn caller(x: i32, unrelated: i32) -> i32 {\nvar k = x\nif k != 0 && unrelated > 3 {\nk = 0\nreturn nonzero(k)\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    for newline in ["\n", "\r\n"] {
        let source = source.replace('\n', newline);
        let d = error(&source, "contract.expects");
        let n = notes(&d);
        assert!(n.contains("previously retained fact"), "{d}");
        assert!(n.contains("invalidated"), "{d}");
        assert!(!n.contains("unrelated"), "{d}");
        let invalidation = d
            .related
            .iter()
            .find(|n| n.message().contains("invalidated") && n.line == 6)
            .expect("assignment site");
        let span = &invalidation
            .presentation
            .as_ref()
            .unwrap()
            .primary
            .as_ref()
            .unwrap()
            .span
            .range;
        assert_eq!(&source[span.clone()], "k");
    }
}

#[test]
fn never_retained_condition_has_no_invalidation_note() {
    let source = "@expects(n != 0)\nfn nonzero(n: i32) -> i32 { return n }\nfn caller(x: i32) -> i32 { return nonzero(x) }\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(!notes(&d).contains("invalidated"), "{d}");
    assert!(
        d.presentation
            .as_ref()
            .unwrap()
            .helps
            .iter()
            .any(|h| h.message.contains("@expects") && h.message.contains("if"))
    );
}

#[test]
fn postcondition_reports_return_substitution_and_lost_guard() {
    let source = "@ensures(return != 0)\nfn caller(x: i32) -> i32 {\nvar k = x\nif k != 0 {\nk = 0\nreturn k\n}\nreturn 1\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.ensures");
    assert!(d.message().contains("return != 0"), "{d}");
    assert!(notes(&d).contains("invalidated"), "{d}");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 1 && n.message().contains("postcondition declared")),
        "{d}"
    );
}

#[test]
fn array_bounds_report_names_and_assignment_loss() {
    let source = "fn pick(a: .[i32], x: i32) -> i32 {\nvar i = x\nif 0 <= i < len a {\ni = -1\nreturn a.[i]\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "array.access-handler");
    assert!(d.message().contains("0 <= i < len a"), "{d}");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 4 && n.message().contains("invalidated")),
        "{d}"
    );
    let slice = "fn pick(a: .[i32], i: i32, j: i32) -> .[i32] { return a.[i:j] }\nfn main() -> u8 { return 0 }";
    let d = error(slice, "array.access-handler");
    assert!(d.message().contains("0 <= i <= j <= len a"), "{d}");
    let call = "fn next() -> i32 { return 1 }\nfn pick(a: .[i32]) -> i32 { return a.[next()] }\nfn main() -> u8 { return 0 }";
    let d = error(call, "array.access-handler");
    assert!(d.message().contains("0 <= next() < len a"), "{d}");
}

#[test]
fn extremum_reports_the_unproven_nonempty_condition() {
    for expression in ["min[=> a]", "max[i => a.[i]]"] {
        let source = format!(
            "fn pick(a: .[i32]) -> i32 {{ return {expression} }}\nfn main() -> u8 {{ return 0 }}"
        );
        let d = error(&source, "array.access-handler");
        assert!(d.message().contains("0 < len a"), "{d}");
    }
}

#[test]
fn shared_call_invalidation_has_call_site_and_no_invented_local_loss() {
    let source = "@expects(.p != 0)\nfn nonzero(p: mut i32) -> i32 { return .p }\nfn change(p: mut i32) -> void { #p = 0 }\nfn caller(p: mut i32) -> i32 {\nif .p != 0 {\nchange(p)\nreturn nonzero(p)\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 6 && n.message().contains("invalidated")),
        "{d}"
    );
    let unchanged = source.replace("change(p)\n", "");
    suz::compile(unchanged.as_bytes()).unwrap();
}

#[test]
fn joined_loss_is_path_qualified_and_reestablished_guard_succeeds() {
    let source = "@expects(n != 0)\nfn nonzero(n: i32) -> i32 { return n }\nfn caller(x: i32, b: bool) -> i32 {\nvar k = x\nif k != 0 {\nif b { k = 0 }\nreturn nonzero(k)\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        notes(&d).contains("invalidated the retained fact on this path"),
        "{d}"
    );
    let guarded = source.replace("return nonzero(k)", "if k != 0 { return nonzero(k) }");
    suz::compile(guarded.as_bytes()).unwrap();
}

#[test]
fn successive_branch_losses_keep_each_condition_and_location_once() {
    for count in [1, 8, 32] {
        let mut source = String::from(
            "fn g() -> i32 { return 0 }\n@expects(n > 0)\nfn h(n: i32) -> i32 { return n }\nfn caller(n: i32) -> i32 {\n",
        );
        for k in 0..count {
            source.push_str(&format!("var x{k}: i32 = n + {k}\n"));
        }
        for k in 0..count {
            source.push_str(&format!("if n > {k} {{ x{k} = g() }}\n"));
        }
        source.push_str("return h(n)\n}\nfn main() -> u8 { return 0 }");
        let d = error(&source, "contract.expects");
        let losses: Vec<_> = d
            .related
            .iter()
            .filter(|n| n.message().contains("invalidated"))
            .collect();
        assert_eq!(losses.len(), count, "{d}");
        for k in 0..count {
            let expected = if k == 0 {
                "n == x0".to_string()
            } else {
                format!("x{k} == (n + {k})")
            };
            assert!(
                losses.iter().any(|note| note.line == 5 + count + k
                    && note
                        .message()
                        .contains(&format!(": {expected} [contract.proof-diagnostic]"))),
                "missing {expected}: {d}"
            );
        }
    }
}

#[test]
fn reestablished_assignment_equalities_are_not_reported_as_lost() {
    for guard in ["x != 0", "k != 0"] {
        let source = format!(
            "@expects(n != 0)\nfn nonzero(n: i32) -> i32 {{ return n }}\nfn caller(x: i32, flag: bool) -> i32 {{\nvar k = x\nif {guard} {{\nif flag {{ k = 5 }} else {{ k = x }}\nreturn nonzero(k)\n}}\nreturn 0\n}}\nfn main() -> u8 {{ return 0 }}"
        );
        let d = error(&source, "contract.expects");
        let losses: Vec<_> = d
            .related
            .iter()
            .filter(|n| n.message().contains("invalidated") && n.message().contains("x == k"))
            .collect();
        assert_eq!(losses.len(), 1, "{d}");
        assert_eq!((losses[0].line, losses[0].column), (6, 11), "{d}");
    }
    let source = "fn get(a: .[i32], i: i64, flag: bool) -> i32 {\nvar j = i\nif 0 <= i < len a {\nif flag { j = 99 } else { j = i }\nreturn a.[j]\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "array.access-handler");
    let losses: Vec<_> = d
        .related
        .iter()
        .filter(|n| n.message().contains("invalidated") && n.message().contains("i == j"))
        .collect();
    assert_eq!(losses.len(), 1, "{d}");
    assert_eq!((losses[0].line, losses[0].column), (4, 11), "{d}");
}

#[test]
fn dimensions_and_mutable_method_losses_use_the_actual_receiver() {
    let source = "@expects(i < n)\nfn pick(a: .[i32; n], i: len_t) -> i32 { return a.[i] }\nfn caller(xs: .[i32], j: len_t) -> i32 { return pick(xs, j) }\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        notes(&d).contains("dimension n maps to length of axis 1 of argument xs"),
        "{d}"
    );
    assert!(notes(&d).contains("j < len xs"), "{d}");

    let source = "struct Box { active: bool }\nfn Box#clear() -> void { self#active = false }\n@expects(b.active)\nfn ready(b: Box) -> i32 { return 1 }\nfn caller(input: Box) -> i32 {\nvar b = input\nif b.active {\nb#clear()\nreturn ready(b)\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 8 && n.message().contains("invalidated")),
        "{d}"
    );
}

#[test]
fn indirect_store_records_loss_but_array_length_survives() {
    let source = "@expects(.p != 0)\nfn nonzero(p: mut i32) -> i32 { return .p }\nfn caller(p: mut i32) -> i32 {\nif .p != 0 {\n#p = 0\nreturn nonzero(p)\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 5 && n.message().contains("invalidated")),
        "{d}"
    );
    let source = "fn pick(a: #[i32], i: len_t) -> i32 {\nif i < len a {\na#[i] = 0\nreturn a.[i]\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    suz::compile(source.as_bytes()).unwrap();
}

#[test]
fn argument_side_effects_and_reference_capture_calls_are_reported() {
    let source = "@expects(.p != 0)\nfn nonzero(p: mut i32, ignored: i32) -> i32 { return .p }\nfn change(p: mut i32) -> i32 { #p = 0\nreturn 0 }\nfn caller(p: mut i32) -> i32 {\nif .p != 0 { return nonzero(p, change(p)) }\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 6 && n.message().contains("invalidated")),
        "{d}"
    );
    let source = "@expects(n != 0)\nfn nonzero(n: i32) -> i32 { return n }\nfnshape Action() -> void\nfn run(action: fn Action) -> void { action() }\nfn caller(x: i32) -> i32 {\nvar k = x\nif k != 0 {\nrun(fn [var k]() -> void { k = 0 })\nreturn nonzero(k)\n}\nreturn 0\n}\nfn main() -> u8 { return 0 }";
    let d = error(source, "contract.expects");
    assert!(
        d.related
            .iter()
            .any(|n| n.line == 8 && n.message().contains("invalidated")),
        "{d}"
    );
}
