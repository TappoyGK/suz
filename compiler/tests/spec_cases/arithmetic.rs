use crate::integer_bounds::INTEGER_BOUNDS;
use crate::test_util::{TemporaryDirectory, build_and_run_c};
use std::{fs, process::Command};

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn integer_arithmetic_and_compound_assignments_preserve_type_boundaries() {
    let mut source = String::from("fn main() -> u8 {\n");
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!("{{\nfix lo: {ty} = {min}\nfix hi: {ty} = {max}\nif lo + 1 != {} || hi - 1 != {} {{ return 1 }}\nif lo * 1 != lo || hi * 1 != hi {{ return 2 }}\nvar value: {ty} = 2\nvalue += 3\nvalue *= 4\nvalue -= 1\nif value != 19 {{ return 3 }}\n}}\n", min+1, max-1));
    }
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!("{{\nfix lo: {ty} = {min}\nfix hi: {ty} = {max}\nif (hi + 1 or 7) != 7 || (lo - 1 or 7) != 7 || (hi * 2 or 7) != 7 {{ return 8 }}\nif (hi + 0 or (hi + 1)) != hi {{ return 9 }}\n}}\n"));
    }
    for (ty, min, max) in INTEGER_BOUNDS {
        source.push_str(&format!("{{\nfix lo: {ty} = {min}\nfix hi: {ty} = {max}\nif hi / 3 != {} || hi % 3 != {} {{ return 10 }}\nif lo / 3 != {} || lo % 3 != {} {{ return 11 }}\nif (hi / 0 or 7) != 7 || (hi % 0 or 7) != 7 {{ return 12 }}\nvar value: {ty} = 23\nvalue /= 3\nvalue %= 4\nif value != 3 {{ return 13 }}\n", max / 3, max % 3, min / 3, min % 3));
        if min < 0 {
            source.push_str("if (lo / -1 or 7) != 7 || (lo % -1 or 7) != 0 { return 14 }\nif 7 / -3 != -2 || 7 % -3 != 1 || -7 / -3 != 2 || -7 % -3 != -1 { return 15 }\n");
        }
        source.push_str("}\n");
    }
    for (ty, min, max) in INTEGER_BOUNDS.into_iter().filter(|(_, min, _)| *min < 0) {
        source.push_str(&format!("{{\nfix lo: {ty} = {min}\nfix hi: {ty} = {max}\nfix zero: {ty} = 0\nif -hi != {} || -(lo + 1) != hi || --hi != hi || -zero != 0 {{ return 16 }}\nif (-lo or 7) != 7 {{ return 17 }}\nfix literal: {ty} = {min} or (-lo)\nif literal != lo || -(1) != -1 {{ return 18 }}\n}}\n", -max));
    }
    source.push_str(
        r#"var count: u8 = 0
    while count < 3 { count += 1 }
    fix condition = true || ((255 as u8) + 1 == 0)
    if not condition { return 4 }
    fix selected: u8 = ifexpr true { 7 } else { (255 as u8) + 1 }
    if selected != 7 { return 5 }
    fix raw: i64 = 4
    count += raw as u8 or return 9
    return ifexpr count == 7 { 0 } else { 6 }
}
"#,
    );
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("arithmetic.c");
    fs::write(&path, suz::compile(source.as_bytes()).unwrap()).unwrap();
    let result = build_and_run_c(&path, &directory.0.join("arithmetic"));
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn integer_arithmetic_failures_panic_at_the_suz_operator_even_when_optimized() {
    let directory = TemporaryDirectory::new();
    let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime");
    for (index, (body, line, column, reason)) in [
        (
            "fix a: u8 = 1\nfix value = a << 8",
            3,
            15,
            "shift count out of range [rt.shift-count]",
        ),
        (
            "fix a: i64 = 1\nfix value = a >> -1",
            3,
            15,
            "shift count out of range [rt.shift-count]",
        ),
        (
            "fix a: i64 = 1\nfix value = a << 63",
            3,
            15,
            "integer left shift overflow [rt.shift-overflow]",
        ),
        (
            "var count: u8 = 128\ncount <<= 1",
            3,
            7,
            "integer left shift overflow [rt.shift-overflow]",
        ),
        (
            "var count: u8 = 1\ncount >>= 8",
            3,
            7,
            "shift count out of range [rt.shift-count]",
        ),
        (
            "fix a: i8 = -128\nfix value = -a",
            3,
            13,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "fix a: i64 = -9223372036854775808\nfix value = -a",
            3,
            13,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "fix a: u8 = 255\nfix value = a + 1",
            3,
            15,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "fix a: i64 = -9223372036854775808\nfix value = a - 1",
            3,
            15,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "fix a: u64 = 18446744073709551615\nfix value = a * 2",
            3,
            15,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "var count: u8 = 255\ncount += 1",
            3,
            7,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "fix a: u8 = zero\nfix value = 7 / a",
            3,
            15,
            "integer division by zero [rt.div-zero]",
        ),
        (
            "fix a: u64 = zero\nfix value = 7 % a",
            3,
            15,
            "integer division by zero [rt.div-zero]",
        ),
        (
            "fix a: i64 = -9223372036854775808\nfix value = a / -1",
            3,
            15,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
        (
            "var count: u8 = 7\ncount /= zero",
            3,
            7,
            "integer division by zero [rt.div-zero]",
        ),
        (
            "var count: u8 = 255\ncount += (1 / 1) or 0",
            3,
            7,
            "integer arithmetic overflow [rt.int-overflow]",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        // Keep the zero divisor unknown to static equality proofs.
        let source = format!(
            "fn run(zero: u8) -> u8 {{\n{body}\nreturn 0\n}}\nfn main() -> u8 {{ return run(0) }}"
        );
        let name = "dir/日本語\"\\name.suz";
        let compiled =
            suz::compile_with_source_name(source.as_bytes(), suz::ArithmeticMode::Default, name)
                .unwrap();
        let path = directory.0.join(format!("panic-{index}.c"));
        fs::write(&path, compiled.c).unwrap();
        for optimization in ["-O0", "-O2"] {
            let executable = directory.0.join(format!("panic-{index}{optimization}"));
            let built = Command::new(std::env::var("CC").unwrap_or_else(|_| "clang".into()))
                .args([
                    "-std=c23",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-fsanitize=undefined",
                    "-fno-sanitize-recover=all",
                    optimization,
                ])
                .arg("-I")
                .arg(&runtime)
                .arg(&path)
                .arg(runtime.join("suz_runtime.c"))
                .arg("-lm")
                .arg(runtime.join("suz_env.c"))
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{}",
                String::from_utf8_lossy(&built.stderr)
            );
            let result = Command::new(executable).output().unwrap();
            assert_eq!(result.status.code(), Some(101));
            assert!(result.stdout.is_empty());
            assert_eq!(
                String::from_utf8(result.stderr).unwrap(),
                format!("panic {name}:{line}:{column}: {reason}\n")
            );
        }
    }
}

#[test]
fn constant_arithmetic_checks_only_evaluated_operations() {
    let source = br#"fix MAX: u8 = 255
fix SUM: u8 = BASE + 2
fix BASE: u8 = 3
fix PRODUCT = SUM * 3
fix DIFFERENCE = PRODUCT - 1
fix SHORT = true || (MAX + 1 == 0)
fix CHAIN = 2 < 1 < (MAX + 1)
fix FALLBACK: u8 = 1 as u8 or (MAX + 1)
fix CONVERTED = (1 + 2) as u8
fix HANDLED: u8 = 255 + 1 or 255 * 2 or 7
fix LAZY: u8 = 1 + 2 or (255 + 1)
fix MINIMUM: i8 = -128 or 0
fix NEGATED = -MINIMUM or 7
fix DIRECT: i8 = -(1)
fix CONSTANT_LAZY: i8 = -128 or (1 / (0 as u8))
fix QUOTIENT: i8 = -7 / 3
fix REMAINDER: i8 = -7 % 3
fix DIVISION_FALLBACK: u8 = 7 / 0 or 8
fix REMAINDER_FALLBACK: i8 = -128 % -1 or 9
fix LAZY_DIVISION: u8 = 1 + 2 or (1 / (0 as u8))
fix NARROWED = (9223372036854775807 + 1 or 7) as u8
fn main() -> u8 {
    return ifexpr DIFFERENCE == 14 && SHORT && not CHAIN && FALLBACK == 1 && CONVERTED == 3 && HANDLED == 7 && LAZY == 3 && NARROWED == 7 && QUOTIENT == -2 && REMAINDER == -1 && DIVISION_FALLBACK == 8 && REMAINDER_FALLBACK == 0 && LAZY_DIVISION == 3 && NEGATED == 7 && DIRECT == -1 && CONSTANT_LAZY == MINIMUM { 0 } else { 1 }
}
"#;
    let directory = TemporaryDirectory::new();
    let path = directory.0.join("constants.c");
    fs::write(&path, suz::compile(source).unwrap()).unwrap();
    assert_eq!(
        build_and_run_c(&path, &directory.0.join("constants"))
            .status
            .code(),
        Some(0)
    );
    for source in [
        "fix LO: i8 = -128\nfix BAD = -LO\nfn main() -> u8 { return 0 }",
        "fix BAD: u8 = 1 / 0\nfn main() -> u8 { return 0 }",
        "fix BAD: u8 = 1 % 0\nfn main() -> u8 { return 0 }",
        "fix BAD: i8 = -128 / -1\nfn main() -> u8 { return 0 }",
        "fix BAD: u8 = 255 + 1 or (255 + 1)\nfn main() -> u8 { return 0 }",
        "fix BAD: u8 = 255 + 1\nfn main() -> u8 { return 0 }",
        "fix BAD: u8 = 0 - 1\nfn main() -> u8 { return 0 }",
        "fix BAD: u64 = 18446744073709551615 * 2\nfn main() -> u8 { return 0 }",
        "fix BAD: u8 = 300 as u8 or (255 + 1)\nfn main() -> u8 { return 0 }",
    ] {
        let error = suz::compile(source.as_bytes()).unwrap_err();
        assert_eq!(error.kind, suz::ErrorKind::InvalidSource);
        assert!(
            error
                .message()
                .contains(if source.contains(" / 0") || source.contains(" % 0") {
                    "arith.div-zero-always"
                } else {
                    "const.evaluation"
                }),
            "{source}: {error:?}"
        );
    }
    let source = b"fn main() -> u8 {\nvar x: u8 = 1\nx += 1\nfix y = x * 2 - 1\nreturn y\n}";
    let warnings = suz::compile_with_mode(source, suz::ArithmeticMode::Warn)
        .unwrap()
        .warnings;
    assert_eq!(
        warnings
            .iter()
            .map(|w| (w.line, w.column))
            .collect::<Vec<_>>(),
        [(3, 3), (4, 15)]
    );
    let error = suz::compile_with_mode(source, suz::ArithmeticMode::Deny)
        .err()
        .unwrap();
    assert_eq!((error.line, error.column), (3, 3));
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn integer_operands_are_evaluated_once_left_to_right_and_stop_at_a_panic() {
    let directory = TemporaryDirectory::new();
    for (index, (value, expression, expected, trace)) in [
        (2, "a * b", 6, "12\n"),
        (255, "(a + 1) + b", 101, "12\n"),
        (255, "((a + 1) * b) or 7", 7, "12\n"),
        (2, "a * b or (a + b)", 6, "12\n"),
        (255, "a + b or (a - b)", 252, "1212\n"),
    ]
    .into_iter()
    .enumerate()
    {
        let source = format!(
            "fn main() -> u8 {{\nfix a: u8 = {value}\nfix b: u8 = 3\nreturn {expression}\n}}"
        );
        let generated = suz::compile(source.as_bytes()).unwrap();
        let marker = "return (suz_cmp_";
        assert_eq!(generated.matches(marker).count(), 1);
        let generated = generated.replace(marker, "#define suz_local_0 probe(1, suz_local_0)\n#define suz_local_1 probe(2, suz_local_1)\nreturn (suz_cmp_");
        let c = format!(
            r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
static int trace;
static uint8_t probe(int id, uint8_t value) {{ trace = trace * 10 + id; return value; }}
static void report(void) {{ printf("%d\n", trace); }}
#define main generated_main
{generated}
#undef main
int main(void) {{ atexit(report); return generated_main(); }}
"#
        );
        let path = directory.0.join(format!("order-{index}.c"));
        fs::write(&path, c).unwrap();
        let result = build_and_run_c(&path, &directory.0.join(format!("order-{index}")));
        assert_eq!(result.status.code(), Some(expected));
        assert_eq!(String::from_utf8(result.stdout).unwrap(), trace);
        if expected != 101 {
            assert!(result.stderr.is_empty());
        }
    }
}

#[test]
fn proven_nonzero_divisor_omits_div_zero_check_while_keeping_unproven_and_overflow() {
    let proven = r#"
@expects(n != 0)
fn dv(x: i32, n: i32) -> i32 {
    return x / n
}
fn rem_guarded(x: i32, n: i32) -> i32 {
    if n != 0 {
        return x % n
    }
    return 0
}
fn main() -> u8 {
    fix a = dv(10, 2)
    fix b = rem_guarded(10, 3)
    if a == 5 && b == 1 { return 0 }
    return 1
}
"#;
    let c_proven = suz::compile(proven.as_bytes()).unwrap();
    assert!(
        !c_proven.contains("suz_exact_divrem") && !c_proven.contains("rt.div-zero"),
        "expected no division-by-zero check when divisor is proven non-zero:\n{c_proven}"
    );

    // 証明できない形ではゼロ除算検査が残る。
    for (name, source) in [
        (
            "unguarded",
            "fn f(x: i32, n: i32) -> i32 { return x / n }\nfn main() -> u8 { return f(10, 2) as u8 or 0 }",
        ),
        (
            "reassigned_after_guard",
            "fn f(x: i32, n: i32, k: i32) -> i32 { var d = n\n if d != 0 { d = k\n return x / d }\n return 0 }\nfn main() -> u8 { return f(10, 2, 1) as u8 or 0 }",
        ),
        (
            "or_flag",
            "fn f(x: i32, n: i32, flag: bool) -> i32 { if n != 0 || flag { return x / n }\n return 0 }\nfn main() -> u8 { return f(10, 2, false) as u8 or 0 }",
        ),
        (
            "n_minus_1",
            "fn f(x: i32, n: i32) -> i32 { if n != 0 { return x / (n - 1) }\n return 0 }\nfn main() -> u8 { return f(10, 3) as u8 or 0 }",
        ),
        (
            "mutated_in_loop",
            "fn f(x: i32, n: i32) -> i32 { var d = n\n if d != 0 { for i in 0..<2 { d -= 1 }\n return x / d }\n return 0 }\nfn main() -> u8 { return f(10, 4) as u8 or 0 }",
        ),
    ] {
        let c = suz::compile(source.as_bytes()).unwrap();
        assert!(
            c.contains("rt.div-zero"),
            "expected division-by-zero check for {name}:\n{c}"
        );
    }

    // ゼロ除算検査を省いても INT_MIN / -1 の桁あふれ検査は残る（i8・i32・i64）。
    for (name, ty, min_lit) in [
        ("i8", "i8", "-128"),
        ("i32", "i32", "-2147483648"),
        ("i64", "i64", "-9223372036854775808"),
    ] {
        let overflow_src = format!(
            r#"
@expects(n != 0)
fn dv(x: {ty}, n: {ty}) -> {ty} {{
    return x / n
}}
fn main() -> u8 {{
    fix lo: {ty} = {min_lit}
    fix r = dv(lo, -1)
    return r as u8 or 0
}}
"#
        );
        let out = crate::test_util::compile_and_run_c23(
            &overflow_src,
            &format!("div-proven-overflow-{name}.suz"),
        );
        assert_eq!(out.status.code(), Some(101), "{name}: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("[rt.int-overflow]"),
            "expected int-overflow panic for {name} INT_MIN / -1, got: {stderr}"
        );
    }

    // ゼロ除算検査を省いた % で、INT_MIN % -1 が 0 を返す（i8・i32・i64）。
    let rem_min_src = r#"
fn rem_i8(x: i8, n: i8) -> i8 {
    if n != 0 { return x % n }
    return 1
}
fn rem_i32(x: i32, n: i32) -> i32 {
    if n != 0 { return x % n }
    return 1
}
fn rem_i64(x: i64, n: i64) -> i64 {
    if n != 0 { return x % n }
    return 1
}
fn main() -> u8 {
    fix lo8: i8 = -128
    fix lo32: i32 = -2147483648
    fix lo64: i64 = -9223372036854775808
    if rem_i8(lo8, -1) != 0 { return 1 }
    if rem_i32(lo32, -1) != 0 { return 2 }
    if rem_i64(lo64, -1) != 0 { return 3 }
    return 0
}
"#;
    let c_rem = suz::compile(rem_min_src.as_bytes()).unwrap();
    assert!(
        !c_rem.contains("suz_cmp_1.magnitude == 0"),
        "expected no zero-divisor branch for guarded rem:\n{c_rem}"
    );
    let out_rem = crate::test_util::compile_and_run_c23(rem_min_src, "rem-proven-int-min.suz");
    assert_eq!(out_rem.status.code(), Some(0), "{out_rem:?}");
}
