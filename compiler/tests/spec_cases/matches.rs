use crate::{integer_bounds::INTEGER_BOUNDS, support::batch::Batch, test_util::TemporaryDirectory};
use std::fs;

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn match_preserves_integer_patterns_and_loop_control() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!(
            r#"{{
    fix low: {ty} = {min}
    fix high: {ty} = {max}
    var result: u8 = 0
    match low {{
        {max} => {{ return 1 }}
        {min} => {{ result = 1 }}
        _ => {{ return 2 }}
    }}
    match high {{
        {min} => {{ return 3 }}
        {max} => {{ result +%= 1 }}
        _ => {{ return 4 }}
    }}
    if result != 2 {{ return 5 }}
    fix selected: u8 = matchexpr high {{
        {min} => 1
        {max} => {{ 2 }}
        _ => 3
    }}
    if selected != 2 {{ return 11 }}
}}
"#
        ));
    }
    source.push_str(
        r#"var count: u8 = 0
    for i in 0..<4 {
        match i {
            0 => { continue }
            2 => { break }
            _ => { count +%= 1 }
        }
        count +%= 1
    }
    if count != 2 { return 6 }
    loop {
        match true {
            false => { return 7 }
            true => { break }
        }
    }
    var target: u8 = 0
    match target {
        0 => { target = 1 }
        1 => { return 8 }
        _ => { return 9 }
    }
    fix inferred = matchexpr true {
        true => 7
        false => target
    }
    fix proof: u8 = inferred
    if proof != 7 { return 12 }
    fix float_value = matchexpr true {
        true => 1
        false => 2.5
    }
    if float_value != 1.0 { return 13 }
    var tick: u8 = 0
    while matchexpr tick {
        3 => false
        _ => true
    } {
        tick +%= 1
    }
    if tick != 3 { return 14 }
    fix nested: u8 = matchexpr (matchexpr true { true => 2
        false => 1 }) {
        1 => 1
        2 => matchexpr false { false => 3
            true => 4 }
        _ => 5
    }
    if nested != 3 { return 15 }
    match target == 1 {
        false => { return 10 }
        true => { return 0 }
    }
}
"#,
    );
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("match.c");
    fs::write(&path, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let batch = Batch::build(&directory.0, &[(0, path)], 1).unwrap();
    let output = batch.run(0).unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn discarded_expressions_and_match_targets_keep_panics_and_branch_selection() {
    let sources = [
        "fn run(zero: u8) -> u8 {\nmatch 1 / zero { _ => {} }\nreturn 0 }",
        "fn run(zero: u8) -> u8 {\nmatch true { true => 1 / zero\nfalse => 0 }\nreturn 0 }",
        "fn run(zero: u8) -> u8 {\nreturn matchexpr 1 / zero { _ => 0 } }",
        "fn run(zero: u8) -> u8 {\nreturn matchexpr true { true => 1 / zero\nfalse => 0 } }",
        "fn run(zero: u8) -> u8 {\nmatch false { true => 1 / zero\nfalse => false }\nif false { 1 / zero }\nreturn 0 }",
        "fn run(zero: u8) -> u8 {\nreturn matchexpr false { true => 1 / zero\nfalse => matchexpr 123 { _ => 0 } } }",
    ];
    let directory = TemporaryDirectory::new();
    let inputs: Vec<_> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let path = directory.0.join(format!("{index}.c"));
            // Pass zero at runtime so these cases exercise evaluation, not static rejection.
            let source = format!("{source}\nfn main() -> u8 {{ return run(0) }}");
            fs::write(&path, suz::compile(source.as_bytes()).unwrap()).unwrap();
            (index, path)
        })
        .collect();
    let batch = Batch::build(&directory.0, &inputs, 3).unwrap();
    for index in 0..sources.len() {
        let output = batch.run(index).unwrap();
        assert!(output.stdout.is_empty());
        assert_eq!(output.status.code(), Some(if index < 4 { 101 } else { 0 }));
        if index < 4 {
            assert!(
                String::from_utf8(output.stderr)
                    .unwrap()
                    .ends_with("[rt.div-zero]\n")
            );
        } else {
            assert!(output.stderr.is_empty());
        }
    }
}

#[test]
fn match_patterns_check_constant_forms_types_and_arithmetic_diagnostics() {
    for (body, rule) in [
        (
            "fix n = matchexpr true { true => 1\nfalse => false }\nreturn 0",
            "type.expected",
        ),
        (
            "return matchexpr true { true => {}\nfalse => 0 }",
            "block.value",
        ),
        (
            "return matchexpr true { true => break\nfalse => 0 }",
            "expr.jump-prohibited",
        ),
        (
            "fix n: u16 = 2\nreturn matchexpr (n as u8 or return 1) { _ => 0 }",
            "expr.jump-prohibited",
        ),
        (
            "fix n: u16 = 2\nreturn matchexpr true { true => n as u8 or return 1\nfalse => 0 }",
            "expr.jump-prohibited",
        ),
        (
            "var n = 2\nfor i in 0..<(matchexpr n { _ => 3 }) {}\nn = 1\nreturn 0",
            "for.bound-reference",
        ),
        ("1 2\nreturn 0", "src.statement-end"),
        (
            "1 match true { true => 1\nfalse => 2 }\nreturn 0",
            "src.statement-end",
        ),
        ("match 1.0 { _ => {} }\nreturn 0", "match.target"),
        (
            "match true { 1 => {}\nfalse => {} }\nreturn 0",
            "type.expected",
        ),
        (
            "fix flag = true\nmatch true { true || flag => {}\nfalse => {} }\nreturn 0",
            "const.expression",
        ),
        (
            "match 0 { 1 / 0 => {}\n_ => {} }\nreturn 0",
            "arith.div-zero-always",
        ),
        (
            "fix n: u8 = 0\nmatch n { 256 => {}\n_ => {} }\nreturn 0",
            "lit.range",
        ),
        (
            "match true { true => {}\nfalse => { return 0 } }",
            "fn.fallthrough",
        ),
        (
            "fix n: u16 = 1\nmatch (n as u8 or return 2) { _ => {} }\nreturn 0",
            "expr.or-return-position",
        ),
        (
            "fix n: u16 = 1\nn as u8 or return 2\nreturn 0",
            "expr.or-return-position",
        ),
    ] {
        let source = format!("fn main() -> u8 {{\n{body}\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource);
        assert!(error.message().contains(rule), "{source}: {error:?}");
    }
    let source = br#"fix SELECTED: i64 = 1 + 1
fn main() -> u8 {
    match SELECTED {
        SELECTED => 1 + 1
        1 + 2 => 0
        _ => 0
    }
    return 0
}
"#;
    let warnings = suz::compile_with_mode(source, suz::ArithmeticMode::Warn)
        .unwrap()
        .warnings;
    assert_eq!(
        warnings.iter().map(|w| w.line).collect::<Vec<_>>(),
        [1, 4, 5]
    );
    let error = suz::compile_with_mode(source, suz::ArithmeticMode::Deny)
        .err()
        .unwrap();
    assert_eq!(error.line, 1);
    let source = br#"fn main() -> u8 {
    return matchexpr 1 + 1 {
        1 + 1 => 2 + 2
        _ => 0
    }
}
"#;
    let warnings = suz::compile_with_mode(source, suz::ArithmeticMode::Warn)
        .unwrap()
        .warnings;
    assert_eq!(
        warnings.iter().map(|w| w.line).collect::<Vec<_>>(),
        [2, 3, 3]
    );
    let source =
        b"fix VALUE = matchexpr true { true => 1\nfalse => 2 }\nfn main() -> u8 { return 0 }";
    assert!(
        suz::compile(source)
            .unwrap_err()
            .message()
            .contains("const.expression")
    );
}

#[test]
fn migrated_match_error_derivatives() {
    for (id, source, rule, line, column) in [
        (
            "flow-022",
            r##"enum Wave: u8 { Sine, Saw }

fn main() -> u8 {
    match Wave.Sine {
        Wave.Sine => {}
        Wave.Saw => {}
        _ => {}
    }
    return 0
}
"##
            .as_bytes(),
            "match.pattern",
            7,
            9,
        ),
        (
            "text-023",
            r##"fix STATE: symbol = "ready"
fn main() -> u8 {
    match STATE {
        "ready" => { return 0 }
    }
    return 1
}
"##
            .as_bytes(),
            "match.exhaustive",
            3,
            5,
        ),
    ] {
        let error = suz::compile(source).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource, "{id}: {error}");
        assert_eq!(error.rule(), rule, "{id}: {error}");
        assert_eq!((error.line, error.column), (line, column), "{id}: {error}");
    }
}

#[test]
fn match_range_patterns_cover_types_and_execute() {
    let source = r#"
range Note: u8 = 0..=127
fix SPLIT: Note = 60
fix PLAIN_HI: u16 = 128

fn classify_note(n: Note) -> u8 {
    return matchexpr n {
        0..<SPLIT => 1
        SPLIT..<PLAIN_HI => 2
    }
}

fn classify_u8(x: u8) -> u8 {
    return matchexpr x {
        0..=0 => 1
        1..<128 => 2
        128..<256 => 3
    }
}

fn classify_i8(x: i8) -> u8 {
    return matchexpr x {
        -128..<0 => 1
        0..=0 => 2
        1..=127 => 3
    }
}

fn classify_u64_full(x: u64) -> u8 {
    return matchexpr x {
        0..<18446744073709551616 => 7
    }
}

fn classify_u64_split(x: u64) -> u8 {
    return matchexpr x {
        0..<18446744073709551615 => 1
        18446744073709551615..=18446744073709551615 => 2
    }
}

fn classify_len(n: len_t) -> u8 {
    return matchexpr n {
        0..<10 => 1
        10..=2147483647 => 2
    }
}

fn classify_char(c: char) -> u8 {
    return matchexpr c {
        \a..=\z => 1
        \u{d7ff}..<\u{e000} => 2
        \u{e000}..=\u{e000} => 3
        _ => 4
    }
}

fn classify_char_full(c: char) -> u8 {
    return matchexpr c {
        \u{0}..=\u{d7ff} => 1
        \u{e000}..=\u{10ffff} => 2
    }
}

fn classify_c_int(x: _int) -> u8 {
    return matchexpr x {
        -10..<0 => 1
        0..=10 => 2
        _ => 3
    }
}

fn classify_generic(x: int) -> u8 {
    return matchexpr x {
        0..=127 => 1
        128..=255 => 2
        _ => 3
    }
}

fn main() -> u8 {
    fix n1: Note = 0
    fix n2: Note = 59
    fix n3: Note = 60
    fix n4: Note = 127
    if classify_note(n1) != 1 || classify_note(n2) != 1 || classify_note(n3) != 2 || classify_note(n4) != 2 {
        return 1
    }
    if classify_u8(0) != 1 || classify_u8(127) != 2 || classify_u8(255) != 3 {
        return 2
    }
    if classify_i8(-128) != 1 || classify_i8(0) != 2 || classify_i8(127) != 3 {
        return 3
    }
    if classify_u64_full(0) != 7 || classify_u64_full(18446744073709551615) != 7 {
        return 4
    }
    if classify_u64_split(0) != 1 || classify_u64_split(18446744073709551615) != 2 {
        return 5
    }
    fix l0: len_t = 0
    fix l1: len_t = 2147483647
    if classify_len(l0) != 1 || classify_len(l1) != 2 {
        return 6
    }
    if classify_char(\m) != 1 || classify_char(\u{d7ff}) != 2 || classify_char(\u{e000}) != 3 || classify_char(\A) != 4 {
        return 7
    }
    if classify_char_full(\u{0}) != 1 || classify_char_full(\u{d7ff}) != 1 || classify_char_full(\u{e000}) != 2 || classify_char_full(\u{10ffff}) != 2 {
        return 8
    }
    fix c1: _int = -1
    fix c2: _int = 10
    fix c3: _int = 11
    if classify_c_int(c1) != 1 || classify_c_int(c2) != 2 || classify_c_int(c3) != 3 {
        return 9
    }
    fix a: u8 = 200
    fix b: u8 = 100
    fix exact_res = matchexpr a + b {
        0..<300 => 1
        300..=510 => 2
        _ => 3
    }
    if exact_res != 2 {
        return 10
    }
    fix g_u8: u8 = 200
    fix g_u16: u16 = 300
    if classify_generic(g_u8) != 2 || classify_generic(g_u16) != 3 {
        return 11
    }
    return 0
}
"#;
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("match_ranges.c");
    fs::write(&path, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let batch = Batch::build(&directory.0, &[(0, path)], 1).unwrap();
    let output = batch.run(0).unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
fn match_range_patterns_diagnostics_and_rejections() {
    for (name, source, rule, must_contain) in [
        (
            "redundant wildcard on u8",
            "fn main() -> u8 {\n    fix x: u8 = 0\n    match x {\n        0..=127 => {}\n        128..=255 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.exhaustive",
            "unreachable",
        ),
        (
            "redundant wildcard on char",
            "fn main() -> u8 {\n    fix c: char = \\a\n    match c {\n        \\u{0}..=\\u{d7ff} => {}\n        \\u{e000}..=\\u{10ffff} => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.exhaustive",
            "unreachable",
        ),
        (
            "missing interval reported",
            "range Note: u8 = 0..=127\nfn main() -> u8 {\n    fix n: Note = 0\n    match n {\n        0..<60 => {}\n        70..=127 => {}\n    }\n    return 0\n}\n",
            "match.exhaustive",
            "60..=69",
        ),
        (
            "prior if narrowing does not omit wildcard",
            "fn main() -> u8 {\n    fix x: u8 = 0\n    if x < 10 {\n        match x {\n            0..<10 => {}\n        }\n    }\n    return 0\n}\n",
            "match.exhaustive",
            "10..=255",
        ),
        (
            "empty int range",
            "fn main() -> u8 {\n    fix x: u8 = 0\n    match x {\n        5..<5 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "empty or reversed",
        ),
        (
            "reversed int range",
            "fn main() -> u8 {\n    fix x: u8 = 0\n    match x {\n        10..=5 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "empty or reversed",
        ),
        (
            "empty char range",
            "fn main() -> u8 {\n    fix c: char = \\a\n    match c {\n        \\a..<\\a => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "empty or reversed",
        ),
        (
            "reversed char range",
            "fn main() -> u8 {\n    fix c: char = \\a\n    match c {\n        \\z..=\\a => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "empty or reversed",
        ),
        (
            "out of domain int range reports domain and excess",
            "range Note: u8 = 0..=127\nfn main() -> u8 {\n    fix n: Note = 0\n    match n {\n        100..=128 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "0..=127",
        ),
        (
            "different named range constant endpoint",
            "range NoteA: u8 = 0..=10\nrange NoteB: u8 = 0..=10\nfix BV: NoteB = 5\nfn main() -> u8 {\n    fix a: NoteA = 0\n    match a {\n        BV..=10 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "expected NoteA, found NoteB",
        ),
        (
            "symbol range pattern rejected",
            "fn main() -> u8 {\n    fix s: symbol = \"a\"\n    match s {\n        \"a\"..=\"z\" => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "integer and char",
        ),
        (
            "bool range pattern rejected",
            "fn main() -> u8 {\n    match true {\n        false..=true => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "integer and char",
        ),
        (
            "enum range pattern rejected",
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\n    match Wave.Sine {\n        Wave.Sine..=Wave.Saw => {}\n    }\n    return 0\n}\n",
            "match.pattern",
            "integer and char",
        ),
        (
            "range spacing enforced",
            "fn main() -> u8 {\n    fix x: u8 = 0\n    match x {\n        0 ..= 10 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "for.range-spacing",
            "for.range-spacing",
        ),
        (
            "exact arith match requires wildcard",
            "fn main() -> u8 {\n    fix a: u8 = 1\n    fix b: u8 = 2\n    match a + b {\n        0..=510 => {}\n    }\n    return 0\n}\n",
            "match.exhaustive",
            "match.exhaustive",
        ),
        (
            "_int match requires wildcard",
            "fn f(x: _int) -> u8 {\n    match x {\n        -2147483648..=2147483647 => { return 1 }\n    }\n}\nfn main() -> u8 { return 0 }\n",
            "match.exhaustive",
            "match.exhaustive",
        ),
        (
            "generic int match requires wildcard",
            "fn f(x: int) -> u8 {\n    match x {\n        0..=255 => { return 1 }\n    }\n}\nfn main() -> u8 { return f(1) }\n",
            "match.exhaustive",
            "match.exhaustive",
        ),
        (
            "concrete u8 inside generic function still rejects redundant wildcard",
            "fn f(x: int) -> u8 {\n    fix y: u8 = 0\n    match y {\n        0..=255 => { return 1 }\n        _ => { return 2 }\n    }\n}\nfn main() -> u8 { return f(1) }\n",
            "match.exhaustive",
            "unreachable",
        ),
    ] {
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), rule, "{name}: {error}");
        assert!(
            error.message().contains(must_contain),
            "{name}: expected {must_contain:?} in {error}"
        );
    }

    // Overlap diagnostics must report both locations (via related) and the shared interval.
    for (name, source, shared) in [
        (
            "int range overlap",
            "fn main() -> u8 {\n    fix x: u8 = 7\n    match x {\n        0..=7 => {}\n        7..<10 => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "7",
        ),
        (
            "char range and single overlap",
            "fn main() -> u8 {\n    fix c: char = \\m\n    match c {\n        \\a..=\\z => {}\n        \\m => {}\n        _ => {}\n    }\n    return 0\n}\n",
            "\\u{6d}",
        ),
    ] {
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.rule(), "match.pattern", "{name}: {error}");
        assert!(error.message().contains(shared), "{name}: {error}");
        assert_eq!(error.line, 5, "{name}: {error}");
        assert_eq!(error.related.len(), 1, "{name}: {error}");
        assert_eq!(error.related[0].line, 4, "{name}: {error}");
    }
}

#[test]
fn match_range_patterns_codegen_omits_domain_bounds_and_final_condition() {
    let note_c = suz::compile(
        br#"range Note: u8 = 0..=127
fn classify(n: Note) -> u8 {
    match n {
        0..<60 => { return 1 }
        60..=127 => { return 2 }
    }
}
fn main() -> u8 {
    fix n: Note = 10
    return classify(n)
}
"#,
    )
    .unwrap();
    assert!(
        note_c.contains("if (suz_match_1 < 60)"),
        "expected omitted lower bound on 0..<60:\n{note_c}"
    );
    assert!(
        !note_c.contains("suz_match_1 >= 0"),
        "unexpected redundant lower bound:\n{note_c}"
    );
    assert!(
        note_c.contains("else {\n"),
        "expected unconditional final else arm:\n{note_c}"
    );

    let u8_c = suz::compile(
        br#"fn classify(x: u8) -> u8 {
    match x {
        128..<256 => { return 1 }
        0..<128 => { return 2 }
    }
}
fn main() -> u8 { return classify(0) }
"#,
    )
    .unwrap();
    assert!(
        u8_c.contains("if (suz_match_1 >= 128)"),
        "expected omitted upper bound on 128..<256:\n{u8_c}"
    );
    assert!(
        !u8_c.contains("256"),
        "upper exclusive bound 256 must not appear in C:\n{u8_c}"
    );

    let u64_c = suz::compile(
        br#"fn classify(x: u64) -> u8 {
    return matchexpr x {
        0..<18446744073709551616 => 1
    }
}
fn main() -> u8 { return classify(0) }
"#,
    )
    .unwrap();
    assert!(
        !u64_c.contains("18446744073709551616"),
        "2^64 must not appear in generated C:\n{u64_c}"
    );

    let cint_c = suz::compile(
        br#"fn classify(x: _int) -> u8 {
    match x {
        0..<10 => { return 1 }
        _ => { return 2 }
    }
}
fn main() -> u8 {
    fix v: _int = 5
    return classify(v)
}
"#,
    )
    .unwrap();
    assert!(
        cint_c.contains("UINT64_C(9)"),
        "half-open _int 0..<10 must check inclusive max 9:\n{cint_c}"
    );
    assert!(
        !cint_c.contains("UINT64_C(10)"),
        "half-open _int 0..<10 must not check exclusive bound 10:\n{cint_c}"
    );

    let chain_c = suz::compile(
        br#"range Note: u8 = 0..=127
fn classify(n: Note) -> u8 {
    return matchexpr n {
        0..<60 => 1
        60..<100 => 2
        100..=127 => 3
    }
}
fn main() -> u8 {
    fix n: Note = 70
    return classify(n)
}
"#,
    )
    .unwrap();
    assert!(
        chain_c.contains("< 60 ? 1 : (suz_cmp_0 < 100 ? 2 : 3)"),
        "expected lower bound >= 60 to be omitted when covered by preceding arm:\n{chain_c}"
    );
    assert!(
        !chain_c.contains(">= 60"),
        "unexpected redundant >= 60 comparison:\n{chain_c}"
    );

    // 前の腕が続けて覆って生成Cで下端比較を省く腕でも、[array.bounds-proof] は下端を記憶する。
    let bounds_c = suz::compile(
        br#"fn g(a: .[u8], i: i32) -> u8 {
    if len a < 4 { return 0 }
    match i {
        -2147483648..<0 => { return 0 }
        0..<4 => { return a.[i] }
        _ => { return 9 }
    }
}
fn main() -> u8 {
    fix a: #[u8] = new #[10, 20, 30, 40]
    return g(a, 2)
}
"#,
    )
    .unwrap();
    assert!(
        bounds_c.contains("else if (suz_match_2 < 4)"),
        "expected lower bound >= 0 to be omitted in C while still proving a.[i]:\n{bounds_c}"
    );
}
