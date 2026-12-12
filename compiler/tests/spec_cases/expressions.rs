use crate::integer_bounds::INTEGER_BOUNDS;
use crate::test_util::{TemporaryDirectory, build_and_run_c};
use std::fs;

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn logical_operators_follow_truth_tables_and_precedence() {
    let directory = TemporaryDirectory::new();
    for (index, (expression, expected)) in [
        ("false && false", false),
        ("false && true", false),
        ("true && false", false),
        ("true && true", true),
        ("false || false", false),
        ("false || true", true),
        ("true || false", true),
        ("true || true", true),
        ("true || false && false", true),
        ("(true || false) && false", false),
        ("not true && false", false),
        ("not (true && false)", true),
        ("not not false || true && true", true),
        ("true &&\n// continue the expression\nfalse || true", true),
    ]
    .into_iter()
    .enumerate()
    {
        let source = format!(
            "fn main() -> u8 {{\nvar result = {expression}\nresult = not result\nif not result {{ return 1 }} else {{ return 0 }}\n}}"
        );
        let c_file = directory.0.join(format!("logical-{index}.c"));
        fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
        let result = build_and_run_c(&c_file, &directory.0.join(format!("logical-{index}")));
        assert_eq!(result.status.code(), Some(i32::from(expected)), "{source}");
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn comparisons_preserve_integer_boundaries_and_boolean_precedence() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (ty, min, max) in INTEGER_BOUNDS {
        for (left, right) in [(min, max), (max, min), (min, min), (max, max)] {
            source.push_str(&format!(
                "{{\nfix left: {ty} = {left}\nfix right: {ty} = {right}\n"
            ));
            for (operator, expected) in [
                ("==", left == right),
                ("!=", left != right),
                ("<", left < right),
                ("<=", left <= right),
                (">", left > right),
                (">=", left >= right),
            ] {
                source.push_str(&format!(
                    "if (left {operator} right) != {expected} {{ return 1 }}\n"
                ));
            }
            for (operator, expected) in [
                ("==", true),
                ("!=", false),
                ("<", false),
                ("<=", true),
                (">", false),
                (">=", true),
            ] {
                source.push_str(&format!(
                    "if (left {operator} left) != {expected} {{ return 5 }}\n"
                ));
            }
            // リテラルが左右のどちらにあっても、型推論が機能しなければならない。
            source.push_str(&format!("if not (left == {left}) {{ return 2 }}\nif not ({right} == right) {{ return 3 }}\n}}\n"));
        }
    }
    for (expression, expected) in [
        ("true == true", true),
        ("true == false", false),
        ("false != true", true),
        ("false != false", false),
        ("not true == false", true),
        ("1 < 2 && 2 >= 2", true),
        ("2 < 1 || 1 != 2 && false", false),
        ("not (2 < 1)", true),
        ("(1 < 2) == true", true),
        ("not false == true && 3 > 2", true),
    ] {
        source.push_str(&format!("if ({expression}) != {expected} {{ return 4 }}\n"));
    }
    source.push_str("return 0\n}\n");
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("comparisons.c");
    fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&c_file, &directory.0.join("comparisons"));
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn comparison_chains_preserve_values_and_repeat_inside_loops() {
    let mut source = String::from("fn main() -> u8 {\nfix top: u64 = 18446744073709551615\n");
    for (expression, expected) in [
        ("1 < 2 <= 3", true),
        ("3 >= 3 > 1", true),
        ("1 == 1 < 2 == 2 <= 3", true),
        ("3 == 3 >= 2 == 2 > 1", true),
        ("2 == 2 == 2", true),
        ("true == true == true", true),
        ("false == false == false", true),
        ("true == false == true", false),
        ("1 < 3 < 2", false),
        ("3 < 2 < 4", false),
        ("0 < 18446744073709551615 == top", true),
        ("-9223372036854775808 < -1 <= 9223372036854775807", true),
        ("(1 < 2 < 3) == true == (3 > 2 > 1)", true),
        ("(1 != 2) == true == true", true),
        ("false || 1 < 2 == 2 && not false", true),
    ] {
        source.push_str(&format!("if ({expression}) != {expected} {{ return 1 }}\n"));
    }
    source.push_str("var value: u8 = 1\nwhile 0 < value < 3 { value = 3 }\nif value != 3 { return 2 }\nreturn 0\n}\n");
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("chains.c");
    fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&c_file, &directory.0.join("chains"));
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn bitwise_operations_preserve_width_type_and_precedence() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (ty, min, max) in INTEGER_BOUNDS {
        let inverted_zero = if min < 0 { -1 } else { max };
        let inverted_max = if min < 0 { min } else { 0 };
        source.push_str(&format!(
            "fix top_{ty}: {ty} = {max}\nfix bottom_{ty}: {ty} = {min}\nfix all_{ty}: {ty} = ~0\nfix mask_{ty}: {ty} = 1 | 2 ^ 3 & 1\n"
        ));
        for condition in [
            format!("all_{ty} == {inverted_zero}"),
            format!("~top_{ty} == {inverted_max}"),
            format!("~~bottom_{ty} == bottom_{ty}"),
            format!("top_{ty} & all_{ty} == top_{ty}"),
            format!("top_{ty} ^ top_{ty} == 0"),
            format!("mask_{ty} == 3"),
            String::from("(1 | 2) ^ 3 & 1 == 2"),
            format!("~0 & top_{ty} == top_{ty}"),
            format!("bottom_{ty} | top_{ty} == {inverted_zero}"),
        ] {
            source.push_str(&format!("if not ({condition}) {{ return 1 }}\n"));
        }
    }
    source.push_str("fix inferred = ~0 & 18446744073709551615 & top_u64\nif inferred != top_u64 { return 2 }\nvar bits: u8 = 0\nbits = ~bits\nreturn bits & 7\n}\n");
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("bitwise.c");
    fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&c_file, &directory.0.join("bitwise"));
    assert_eq!(result.status.code(), Some(7));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
fn bitwise_operators_reject_invalid_types_and_keep_arithmetic_diagnostics() {
    for (body, rule) in [
        ("fix x = ~true\nreturn 0", "expr.operator-types"),
        ("fix x = false | true\nreturn 0", "expr.operator-types"),
        (
            "fix x: u8 = 1\nfix y: i8 = 1\nfix z = x & y\nreturn 0",
            "width.same-type",
        ),
        ("fix x: u8 = ~256\nreturn 0", "lit.range"),
        (
            "fix x: u8 = 0\nfix y: u16 = x | 1\nreturn 0",
            "width.same-type",
        ),
    ] {
        let source = format!("fn main() -> u8 {{\n{body}\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource);
        assert!(error.message().contains(rule), "{error:?}");
    }
    let safe = b"fn main() -> u8 { return ~0 & 7 | 2 ^ 1 }";
    for mode in [
        suz::ArithmeticMode::Default,
        suz::ArithmeticMode::Warn,
        suz::ArithmeticMode::Deny,
    ] {
        assert!(
            suz::compile_with_mode(safe, mode)
                .unwrap()
                .warnings
                .is_empty()
        );
    }
    let negative = b"fn main() -> u8 { fix x: i8 = ~(-1 & -2)\nreturn 0 }";
    let warned = suz::compile_with_mode(negative, suz::ArithmeticMode::Warn).unwrap();
    assert_eq!(warned.warnings.len(), 2);
    let error = suz::compile_with_mode(negative, suz::ArithmeticMode::Deny)
        .err()
        .unwrap();
    assert!(error.message().contains("diagnostic.arithmetic"));
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn wrapping_arithmetic_preserves_boundaries_and_precedence() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!(
            "fix top_{ty}: {ty} = {max}\nfix bottom_{ty}: {ty} = {min}\n"
        ));
        let doubled_max = if min < 0 { -2 } else { max - 1 };
        for (expression, expected) in [
            (format!("top_{ty} +% 1"), min),
            (format!("1 +% top_{ty}"), min),
            (format!("bottom_{ty} -% 1"), max),
            (format!("top_{ty} *% top_{ty}"), 1),
            (format!("top_{ty} *% 2"), doubled_max),
            (format!("bottom_{ty} *% 2"), 0),
            (format!("top_{ty} +% top_{ty}"), doubled_max),
        ] {
            source.push_str(&format!("if {expression} != {expected} {{ return 1 }}\n"));
        }
    }
    for (expression, expected) in [
        ("2 +% 3 *% 4", 14),
        ("(2 +% 3) *% 4", 20),
        ("10 -% 3 -% 2", 5),
        ("1 -% 2 +% 3", 2),
        ("1 | 2 +% 3", 5),
        ("~0 +% 1", 0),
        ("255 +% 1", 0),
        ("128 *% 2", 0),
    ] {
        source.push_str(&format!(
            "{{\nfix value: u8 = {expression}\nif value != {expected} {{ return 2 }}\n}}\n"
        ));
    }
    source.push_str("fix inferred = 18446744073709551615 +% 1 +% top_u64\nif inferred != top_u64 { return 3 }\nvar count: u8 = 0\nwhile count < 3 { count = count +% 1 }\nreturn count\n}\n");
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("wrapping.c");
    fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&c_file, &directory.0.join("wrapping"));
    assert_eq!(result.status.code(), Some(3));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
fn wrapping_arithmetic_checks_types_but_is_not_an_arithmetic_diagnostic_target() {
    for (body, rule) in [
        ("fix x = true +% false\nreturn 0", "expr.operator-types"),
        ("fix x: u8 = 256 +% 0\nreturn 0", "lit.range"),
        (
            "fix x: u8 = 1\nfix y: i8 = 1\nfix z = x *% y\nreturn 0",
            "width.same-type",
        ),
        (
            "fix x: u8 = 1\nfix y: u16 = x -% 1\nreturn 0",
            "width.same-type",
        ),
    ] {
        let source = format!("fn main() -> u8 {{\n{body}\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource);
        assert!(error.message().contains(rule), "{error:?}");
    }
    let source = b"fn main() -> u8 { return 255 +% 1 -% 2 *% 3 }";
    for mode in [
        suz::ArithmeticMode::Default,
        suz::ArithmeticMode::Warn,
        suz::ArithmeticMode::Deny,
    ] {
        assert!(
            suz::compile_with_mode(source, mode)
                .unwrap()
                .warnings
                .is_empty()
        );
    }
    let source = b"fn main() -> u8 { fix value: i8 = -1 +% -2\nreturn 0 }";
    let warned = suz::compile_with_mode(source, suz::ArithmeticMode::Warn).unwrap();
    assert_eq!(warned.warnings.len(), 2);
    let error = suz::compile_with_mode(source, suz::ArithmeticMode::Deny)
        .err()
        .unwrap();
    assert!(error.message().contains("diagnostic.arithmetic"));
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn truncating_casts_preserve_integer_bits_and_precedence() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (from, min, max) in INTEGER_BOUNDS {
        let mut values = vec![min, max];
        if min < 0 {
            values.push(-1);
        }
        for (to, target_min, target_max) in INTEGER_BOUNDS {
            let modulus = target_max - target_min + 1;
            for value in &values {
                let residue = value.rem_euclid(modulus);
                let expected = if residue > target_max {
                    residue - modulus
                } else {
                    residue
                };
                source.push_str(&format!(
                    "{{\nfix input: {from} = {value}\nfix converted = input as% {to}\nif converted != {expected} {{ return 1 }}\n}}\n"
                ));
            }
        }
    }
    for (expression, expected) in [
        ("255 as% i8 as% u16", 65535),
        ("~0 as% u16", 65535),
        ("(~0 as% u8) as% u16", 255),
        ("257 as% u8 +% 1", 2),
        ("128 as% u8 *% 2", 0),
        ("(257 +% 1) as% u8", 2),
        ("(255 +% 1) as% u16", 256),
    ] {
        source.push_str(&format!("if {expression} != {expected} {{ return 2 }}\n"));
    }
    source.push_str("fix inferred = 1 +% (257 as% u8)\nreturn inferred -% 2\n}\n");
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("truncating.c");
    fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&c_file, &directory.0.join("truncating"));
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
fn truncating_casts_check_source_types_without_propagating_target_types() {
    for (body, rule) in [
        ("return true as% u8", "expr.as-trunc"),
        ("fix x = 1 as% bool\nreturn 0", "expr.as-trunc"),
        ("fix x = 1 as% f32\nreturn 0", "expr.as-trunc"),
        ("fix x = 1 as% void\nreturn 0", "expr.as-trunc"),
        ("return 18446744073709551615 as% u8", "lit.range"),
        ("return 1 as% u16", "type.expected"),
    ] {
        let source = format!("fn main() -> u8 {{\n{body}\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource);
        assert!(error.message().contains(rule), "{error:?}");
    }
    let source = b"fn main() -> u8 { return 257 as% u8 }";
    for mode in [
        suz::ArithmeticMode::Default,
        suz::ArithmeticMode::Warn,
        suz::ArithmeticMode::Deny,
    ] {
        assert!(
            suz::compile_with_mode(source, mode)
                .unwrap()
                .warnings
                .is_empty()
        );
    }
    let source = b"fn main() -> u8 { return -1 as% u8 }";
    let warned = suz::compile_with_mode(source, suz::ArithmeticMode::Warn).unwrap();
    assert_eq!(warned.warnings.len(), 1);
    assert_eq!(
        (warned.warnings[0].line, warned.warnings[0].column),
        (1, 26)
    );
    let error = suz::compile_with_mode(source, suz::ArithmeticMode::Deny)
        .err()
        .unwrap();
    assert!(error.message().contains("diagnostic.arithmetic"));
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn ifexpr_selects_values_and_infers_branch_types() {
    let source = r#"fn main() -> u8 {
    fix narrow: u8 = 7
    fix inferred = ifexpr false { 256 as% u8 } elif false { 2 } else { narrow }
    if inferred != 7 { return 1 }
    fix selected: u8 = ifexpr false { 1 } elif true { 2 } elif true { 3 } else { 4 }
    if selected != 2 { return 2 }
    fix nested = ifexpr true { ifexpr false { false } else { true } } else { false }
    if not nested { return 3 }
    fix top: u64 = 18446744073709551615
    fix wide = ifexpr true { 18446744073709551615 } else { top }
    if wide != top { return 4 }
    fix combined: u8 = (ifexpr false { 255 } else { 7 }) +% 1
    if combined != 8 { return 5 }
    var count: u8 = 0
    while ifexpr count < 3 { true } else { false } {
        count +%= 1
    }
    return ifexpr count == 3 {
        0
    } else {
        6
    }
}
"#;
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("ifexpr.c");
    fs::write(&c_file, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&c_file, &directory.0.join("ifexpr"));
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
fn ifexpr_checks_all_branches_and_requires_values() {
    for (body, rule) in [
        ("return ifexpr true { 0 }", "expr.if-value"),
        ("return ifexpr 1 { 0 } else { 1 }", "if.condition"),
        (
            "return ifexpr true { 0 } elif 1 { 1 } else { 2 }",
            "if.condition",
        ),
        ("return ifexpr true { 0 } else { false }", "type.expected"),
        ("return ifexpr true { 0 } else { 256 }", "lit.range"),
        ("return ifexpr true {} else { 0 }", "block.value"),
        ("return ifexpr true { 0 }\nelse { 1 }", "expr.else-line"),
        (
            "return ifexpr false { return 1 } else { 0 }",
            "expr.jump-prohibited",
        ),
        (
            "return ifexpr false { break } else { 0 }",
            "expr.jump-prohibited",
        ),
        (
            "return ifexpr false { continue } else { 0 }",
            "expr.jump-prohibited",
        ),
    ] {
        let source = format!("fn main() -> u8 {{\n{body}\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource);
        assert!(error.message().contains(rule), "{error:?}");
    }
    let source = b"fn main() -> u8 { fix x = ifexpr true { 0 } else { -1 }\nreturn 0 }";
    let warned = suz::compile_with_mode(source, suz::ArithmeticMode::Warn).unwrap();
    assert_eq!(warned.warnings.len(), 1);
    let error = suz::compile_with_mode(source, suz::ArithmeticMode::Deny)
        .err()
        .unwrap();
    assert!(error.message().contains("diagnostic.arithmetic"));
    let source = b"fn main() -> u8 { return ifexpr true { fix x: u8 = 0\nx } else { 1 } }";
    assert!(suz::compile(source).is_ok());
}

#[test]
fn unary_wrapping_negation_works_at_runtime_and_compile_time() {
    let source = r#"fix C_I8_MIN: i8 = -%(-128 as i8)
fix C_I8_POS: i8 = -%(42 as i8)
fix C_I8_ZERO: i8 = -%(0 as i8)
fix C_U8_ONE: u8 = -%(1 as u8)
fix C_U8_ZERO: u8 = -%(0 as u8)
fix C_I64_MIN: i64 = -%(-9223372036854775808 as i64)
fix C_DOUBLE: i8 = -% -%(17 as i8)

fn main() -> u8 {
    if C_I8_MIN != -128 || C_I8_POS != -42 || C_I8_ZERO != 0 { return 1 }
    if C_U8_ONE != 255 || C_U8_ZERO != 0 { return 2 }
    if C_I64_MIN != (-1 << 63) || C_DOUBLE != 17 { return 3 }

    fix s8: i8 = -128
    if -%s8 != -128 || -%(-%s8) != -128 { return 4 }

    fix u: u8 = 1
    if -%u != 255 || (-%u +% 1) != 0 { return 5 }

    fix s64: i64 = -9223372036854775808
    if -%s64 != s64 { return 6 }

    // 単項 -% は二項 -% と組み合わせて使える
    fix a: u8 = 10
    fix b: u8 = 3
    if a -% -%b != 13 { return 7 }

    return 0
}
"#;
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("wrap-neg.c");
    fs::write(&path, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let output = build_and_run_c(&path, &directory.0.join("wrap-neg"));
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());

    // --deny-unhandled-arithmetic 下でも警告なし
    let no_warn = b"fn main() -> u8 {\n    fix x: u8 = 1\n    fix y = -%x\n    return y\n}\n";
    suz::compile_with_mode(no_warn, suz::ArithmeticMode::Deny).unwrap();

    // 不正な型と or 付与の拒否
    for (body, rule) in [
        (
            "fix n: len_t = 1\nfix y = -%n\nreturn 0",
            "expr.operator-types",
        ),
        (
            "fix x: f64 = 1.0\nfix y = -%x\nreturn 0",
            "expr.operator-types",
        ),
        ("fix x = -%true\nreturn 0", "expr.operator-types"),
        (
            "fix x: u8 = 1\nfix y = (-%x) or 0\nreturn y",
            "expr.arithmetic-handler",
        ),
    ] {
        let bad = format!("fn main() -> u8 {{\n{body}\n}}\n");
        let error = suz::compile(bad.as_bytes()).unwrap_err();
        assert!(error.message().contains(rule), "{body}: {error:?}");
    }
}

#[test]
fn migrated_jump_and_or_return_position_diagnostics() {
    for (id, source, rule, line, column) in [
        (
            "expr-006",
            "fn main() -> u8 {\n    fix raw: i64 = 300\n    fix result: u8 = expr {\n        fix converted = raw as u8 or return 1\n        converted\n    }\n    return result\n}\n",
            "expr.jump-prohibited",
            4,
            38,
        ),
        (
            "expr-008",
            "fn main() -> u8 {\n    fix result: u8 = matchexpr true {\n        true => {\n            return 1\n            2\n        }\n        false => 3\n    }\n    return result\n}\n",
            "expr.jump-prohibited",
            4,
            13,
        ),
        (
            "expr-011",
            "fn main() -> u8 {\n    fix result: u8 = expr {\n        for i in 0..<1 {\n            continue\n        }\n        1\n    }\n    return result\n}\n",
            "expr.jump-prohibited",
            4,
            13,
        ),
        (
            "expr-070",
            "fn main() -> u8 {\n    fix value = expr {\n        rev i in 0..<1 { continue }\n        0\n    }\n    return value\n}\n",
            "expr.jump-prohibited",
            3,
            26,
        ),
        (
            "expr-055",
            "fn put(value: u8) -> void {}\n\nfn main() -> u8 {\n    fix raw: i64 = 300\n    put(raw as u8 or return 1)\n    return 0\n}\n",
            "expr.or-return-position",
            5,
            22,
        ),
        (
            "expr-056",
            "fn main() -> u8 {\n    fix raw: i64 = 300\n    return raw as u8 or return 7\n}\n",
            "expr.or-return-position",
            3,
            25,
        ),
        (
            "expr-057",
            "struct Counter { value: u8 }\n\nfn main() -> u8 {\n    fix raw: i64 = 300\n    fix counter = Counter { value: raw as u8 or return 7 }\n    return counter.value\n}\n",
            "expr.or-return-position",
            5,
            49,
        ),
        (
            "expr-058",
            "fn main() -> u8 {\n    fix first: i64 = 300\n    fix second: i64 = 400\n    fix value = first as u8 or (second as u8 or return 7)\n    return value\n}\n",
            "expr.or-return-position",
            4,
            49,
        ),
        (
            "text-014",
            "fn main() -> u8 {\n    fix value: symbol = \"${\"bad\" as u8 or return 1}\"\n    return 0\n}\n",
            "expr.or-return-position",
            2,
            43,
        ),
    ] {
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource, "{id}");
        assert_eq!(error.rule(), rule, "{id}: {error:?}");
        assert_eq!(
            (error.line, error.column),
            (line, column),
            "{id}: {error:?}"
        );
    }
}

#[test]
fn migrated_expr_error_derivatives() {
    for (id, source, rule, line, column) in [
        (
            "expr-005",
            r##"fn action() -> void {}

fn main() -> u8 {
    matchexpr true {
        true => action()
        false => action()
    }
    return 0
}
"##
            .as_bytes(),
            "branch.expression",
            4,
            5,
        ),
        (
            "expr-087",
            r##"fn main() -> u8 {
    fix a: len_t = 1
    fix b: len_t = a +| a
    return 0
}
"##
            .as_bytes(),
            "expr.operator-types",
            3,
            22,
        ),
    ] {
        let error = suz::compile(source).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource, "{id}: {error}");
        assert_eq!(error.rule(), rule, "{id}: {error}");
        assert_eq!((error.line, error.column), (line, column), "{id}: {error}");
    }
}

#[test]
fn arithmetic_operand_failures_keep_the_name_or_operator_position() {
    for operator in ["+", "-", "*", "/", "%"] {
        for ty in ["u8", "i32"] {
            for (operand, rule, marker) in [
                ("nope", "decl.local-scope", "nope"),
                ("p.nope", "struct.access", "nope"),
                ("true", "expr.operator-types", operator),
            ] {
                for (left, right) in [(operand, "a"), ("a", operand)] {
                    let statement = format!("    fix q: {ty} = {left} {operator} {right}");
                    let source = format!(
                        "struct Pt {{ x: u8 }}\nfn main() -> u8 {{\n    fix p = Pt {{ x: 1 }}\n    fix a: {ty} = 1\n{statement}\n    return 0\n}}"
                    );
                    let error = suz::compile(source.as_bytes()).unwrap_err();
                    assert_eq!(
                        (error.rule(), error.line, error.column),
                        (rule, 5, statement.find(marker).unwrap() + 1),
                        "{source}: {error:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn width_operator_failures_preserve_independent_operand_diagnostics() {
    for operator in ["&", "|", "^", "+%", "-%", "+|", "*|", "<<", ">>"] {
        for (operand, rule, marker) in [
            ("nope", "decl.local-scope", "nope"),
            ("p.nope", "struct.access", "nope"),
        ] {
            for annotation in ["", ": i32"] {
                let statement = format!("    fix q{annotation} = {operand} {operator} true");
                let source = format!(
                    "struct Pt {{ x: u8 }}\nfn main() -> u8 {{\n    fix p = Pt {{ x: 1 }}\n{statement}\n    return 0\n}}"
                );
                let error = suz::compile(source.as_bytes()).unwrap_err();
                assert_eq!(
                    (error.rule(), error.line, error.column),
                    (rule, 4, statement.find(marker).unwrap() + 1),
                    "{source}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn unavailable_values_do_not_hide_independent_arithmetic_type_errors() {
    for branch in [
        "if BAD > 0 { x = 1 }",
        "if BAD > 0 { x = 1 } else { x = 1 }",
    ] {
        for operator in ["+", "-", "*", "/", "%"] {
            for (left, right) in [("x", "true"), ("true", "x")] {
                let statement = format!("    fix q: u8 = {left} {operator} {right}");
                let source = format!(
                    "fn main() -> u8 {{\n    var x: u8 = 0\n    {branch}\n{statement}\n    return x\n}}\nfix BAD: u8 = 300 + 1"
                );
                let error = suz::compile(source.as_bytes()).unwrap_err();
                assert_eq!(
                    (error.rule(), error.line, error.column),
                    (
                        "expr.operator-types",
                        4,
                        statement.find(operator).unwrap() + 1
                    ),
                    "{source}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn unavailable_bool_keeps_its_declared_type_for_operator_checks() {
    for operator in [
        "+", "-", "*", "/", "%", "&", "|", "^", "+%", "-%", "+|", "*|",
    ] {
        for (left, right) in [("x", "1"), ("1", "x")] {
            let statement = format!("    fix q = {left} {operator} {right}");
            let source = format!(
                "fn main() -> u8 {{\n    var x: bool = false\n    if BAD > 0 {{ x = true }}\n{statement}\n    return 0\n}}\nfix BAD: u8 = 300 + 1"
            );
            let error = suz::compile(source.as_bytes()).unwrap_err();
            assert_eq!(
                (error.rule(), error.line, error.column),
                (
                    "expr.operator-types",
                    4,
                    statement.find(operator).unwrap() + 1
                ),
                "{source}: {error:?}"
            );
        }
    }
}

#[test]
fn unavailable_types_keep_comparison_shift_and_not_diagnostics() {
    for condition in ["BAD > 0", "1 > 0"] {
        for branches in ["{ x = 1 }", "{ x = 1 } else { x = 1 }"] {
            for (operand, rule, marker) in [
                ("x == true", "expr.operator-types", "=="),
                ("x != true", "expr.operator-types", "!="),
                ("x << true", "expr.operator-types", "<<"),
                ("x >> true", "expr.operator-types", ">>"),
                ("not x", "expr.not", "not"),
            ] {
                let statement = format!("    fix q = {operand}");
                let source = format!(
                    "fn main() -> u8 {{\n    var x: u8 = 0\n    if {condition} {branches}\n{statement}\n    return x\n}}\nfix BAD: u8 = 300 + 1"
                );
                let error = suz::compile(source.as_bytes()).unwrap_err();
                assert_eq!(
                    (error.rule(), error.line, error.column),
                    (rule, 4, statement.find(marker).unwrap() + 1),
                    "{source}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn width_operator_bool_errors_point_at_the_operator_on_either_side() {
    for operator in ["&", "|", "^", "+%", "-%", "*%", "+|", "-|", "*|"] {
        for ty in ["u8", "i32"] {
            for (left, right) in [("a", "true"), ("true", "a")] {
                let statement = format!("    fix q = {left} {operator} {right}");
                let source = format!(
                    "fn main() -> u8 {{\n    fix a: {ty} = 1\n{statement}\n    return 0\n}}"
                );
                let error = suz::compile(source.as_bytes()).unwrap_err();
                assert_eq!(
                    (error.rule(), error.line, error.column),
                    (
                        "expr.operator-types",
                        3,
                        statement.find(operator).unwrap() + 1
                    ),
                    "{source}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn independent_boolean_ordering_respects_the_comparison_position() {
    for operator in ["<", "<=", ">", ">="] {
        for (left, right, rule, marker) in [
            ("true", "nope", "expr.operator-types", operator),
            ("nope", "true", "decl.local-scope", "nope"),
        ] {
            let statement = format!("    fix q = {left} {operator} {right}");
            let source = format!("fn main() -> u8 {{\n{statement}\n    return 0\n}}");
            let error = suz::compile(source.as_bytes()).unwrap_err();
            assert_eq!(
                (error.rule(), error.line, error.column),
                (rule, 2, statement.find(marker).unwrap() + 1),
                "{source}: {error:?}"
            );
        }
    }
}

#[test]
fn boolean_equality_with_numeric_operands_is_symmetric() {
    for expression in ["true == false", "true != false", "true == true == false"] {
        let source = format!("fn main() -> u8 {{ fix q = {expression}\nreturn 0 }}");
        assert!(suz::compile(source.as_bytes()).is_ok(), "{source}");
    }
    for operand in ["\"x\"", "textbuf \"x\""] {
        let source = format!("fn main() -> u8 {{\n    fix q = true == {operand}\n    return 0\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(
            (error.rule(), error.line, error.column),
            ("expr.operator-types", 2, 18),
            "{source}: {error:?}"
        );
    }
    let source = "fn main() -> u8 {\n    fix q = true == nope\n    return 0\n}";
    let error = suz::compile(source.as_bytes()).unwrap_err();
    assert_eq!(
        (error.rule(), error.line, error.column),
        ("decl.local-scope", 2, 21)
    );

    for operator in ["==", "!="] {
        for ty in ["u8", "i32", "f32", "f64"] {
            for (left, right) in [("true", "a"), ("a", "true"), ("(true)", "(a)")] {
                let statement = format!("    fix q = {left} {operator} {right}");
                let source = format!(
                    "fn main() -> u8 {{\n    fix a: {ty} = 1\n{statement}\n    return 0\n}}"
                );
                let error = suz::compile(source.as_bytes()).unwrap_err();
                assert_eq!(
                    (error.rule(), error.line, error.column),
                    (
                        "expr.operator-types",
                        3,
                        statement.find(operator).unwrap() + 1
                    ),
                    "{source}: {error:?}"
                );
            }
        }
    }
    for operand in ["1", "1.0", "expr { 1 }", "true == true == 1"] {
        let statement = format!("    fix q = true == {operand}");
        let source = format!("fn main() -> u8 {{\n{statement}\n    return 0\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        let column = if operand == "true == true == 1" {
            statement.rfind("==").unwrap() + 1
        } else {
            statement.find("==").unwrap() + 1
        };
        assert_eq!(
            (error.rule(), error.line, error.column),
            ("expr.operator-types", 2, column),
            "{source}: {error:?}"
        );
    }
}

#[test]
fn equality_type_mismatches_report_the_operator_for_all_operand_orders() {
    let declarations = "struct Pt { x: u8 }\nstruct Other { x: u8 }\nenum Mode: u8 { A, B }\nenum OtherMode: u8 { A, B }\n";
    let values = [
        "Pt { x: 1 }",
        "Other { x: 1 }",
        "Mode.A",
        "OtherMode.A",
        "true",
        "\\a",
        "\"a\"",
        "textbuf \"a\"",
        "1",
    ];
    for (i, left) in values.iter().enumerate() {
        for (j, right) in values.iter().enumerate() {
            if i == j || (i == 6 && j == 7) || (i == 7 && j == 6) {
                continue;
            }
            for operator in ["==", "!="] {
                let statement = format!("    fix q = {left} {operator} {right}");
                let source =
                    format!("{declarations}fn main() -> u8 {{\n{statement}\n    return 0\n}}");
                let error = suz::compile(source.as_bytes()).unwrap_err();
                assert_eq!(
                    (error.rule(), error.line, error.column),
                    (
                        "expr.operator-types",
                        6,
                        statement.find(operator).unwrap() + 1
                    ),
                    "{source}: {error:?}"
                );
            }
        }
    }
    for value in values {
        let statement = format!("    fix q = {value} == nope");
        let source = format!("{declarations}fn main() -> u8 {{\n{statement}\n    return 0\n}}");
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(
            (error.rule(), error.line, error.column),
            ("decl.local-scope", 6, statement.find("nope").unwrap() + 1),
            "{source}: {error:?}"
        );
    }
}

#[test]
fn equality_preserves_text_join_and_contextual_c_literals() {
    let source = br#"
struct Pt { x: u8 }
enum Mode: u8 { A, B }
fn main() -> u8 {
    fix s: symbol = "a"
    fix t: text = "a"
    fix p = Pt { x: 1 }
    fix m = Mode.A
    fix c: _int = 1
    if not (s == t == s) { return 1 }
    if not (t == s == t) { return 2 }
    if s != t || t != s { return 3 }
    if not (p == Pt { x: 1 }) || p != p { return 4 }
    if m != Mode.A || m == Mode.B { return 5 }
    if not (c == (1)) || not ((1) == c) { return 6 }
    if c != 1 || 1 != c || not (-1 < c < 2) { return 7 }
    return 0
}
"#;
    let directory = TemporaryDirectory::new();
    let c_file = directory.0.join("equality.c");
    fs::write(&c_file, suz::compile(source).unwrap()).unwrap();
    let output = build_and_run_c(&c_file, &directory.0.join("equality"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}
