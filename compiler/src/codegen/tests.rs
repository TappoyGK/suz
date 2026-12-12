#[path = "../../tests/support/runtime_link.rs"]
mod runtime_link;
use super::{ExpressionContext, expressions::expression, generate};
use crate::ast::Type;
use crate::check::{CheckedExpression, CheckedProgram, CheckedStatement, Value};
use std::{fs, process::Command};

#[test]
fn emitted_float_constants_preserve_ieee_bits() {
    use crate::ast::FloatType;
    use std::fmt::Write;
    // Cコンパイラによる再丸めや符号・非正規数の欠落を、元のビット列と比較する。
    let directory = std::env::temp_dir().join(format!("suz-float-bits-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    let mut context = ExpressionContext::default();
    let mut body = String::from("int main(void) {\n");
    let mut seed = 0x51a7_u64;
    for (ty, width, fraction, exponent) in
        [(FloatType::F32, 32, 23, 8), (FloatType::F64, 64, 52, 11)]
    {
        let mut values = vec![
            0,
            1,
            (1_u64 << fraction) - 1,
            1 << fraction,
            (((1_u64 << exponent) - 1) << fraction) - 1,
            ((1_u64 << exponent) - 1) << fraction,
            (((1_u64 << exponent) - 1) << fraction) | 0x1234,
        ];
        for _ in 0..128 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            values.push(if width == 32 {
                seed & 0xffff_ffff
            } else {
                seed
            });
        }
        for bits in values {
            for bits in [bits, bits | (1 << (width - 1))] {
                let value = expression(
                    &CheckedExpression {
                        proof: 0,
                        ty: Type::Float(ty),
                        value: Value::Float(bits),
                    },
                    &mut context,
                );
                writeln!(body, "{{ {} value = {value}; uint{width}_t bits; memcpy(&bits, &value, sizeof(bits)); if (bits != UINT64_C({bits})) return 1; }}", ty.c_name()).unwrap();
            }
        }
    }
    body.push_str("return 0; }\n");
    let mut c = String::from("#include <stdint.h>\n#include <string.h>\n");
    super::helpers::emit(&mut c, &context);
    c.push_str(&body);
    let source = directory.join("bits.c");
    fs::write(&source, c).unwrap();
    for optimization in ["-O0", "-O2"] {
        let executable = directory.join("bits");
        let built = runtime_link::compiler()
            .args(["-std=c23", optimization, "-Wall", "-Wextra", "-Werror"])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        assert!(Command::new(&executable).status().unwrap().success());
    }
}

fn boolean(value: Value) -> CheckedExpression {
    CheckedExpression {
        proof: 0,
        ty: Type::Bool,
        value,
    }
}
fn not(value: Value) -> Value {
    Value::Not(Box::new(boolean(value)))
}

#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn generated_bool_values_preserve_negation_and_copies() {
    // C生成を直接テストする。Suzにboolから整数への変換を追加せず、
    // Cの入口の終了コードとしてboolの値を観測する。
    let directory = std::env::temp_dir().join(format!("suz-bool-codegen-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    for (index, (value, expected)) in [
        (Value::Bool(false), 0),
        (Value::Bool(true), 1),
        (not(Value::Bool(false)), 1),
        (not(Value::Bool(true)), 0),
        (not(not(Value::Bool(true))), 1),
        (Value::Local(0), 0),
        (Value::Local(1), 1),
        (not(Value::Local(1)), 0),
    ]
    .into_iter()
    .enumerate()
    {
        let program = CheckedProgram {
            source_files: Vec::new(),
            arrays: Default::default(),
            arena_warnings: Vec::new(),
            array_handler_warnings: Vec::new(),
            externs: Vec::new(),
            external_base: 0,
            interrupts: Vec::new(),
            knobs: Default::default(),
            function_types: Vec::new(),
            constant_texts: Default::default(),
            c_integer_constants: Default::default(),
            embeds: Vec::new(),
            main_location: crate::ast::Location { line: 1, column: 1 },
            enums: Vec::new(),
            structs: Vec::new(),
            unhandled_arithmetic: Vec::new(),
            comparison_warnings: Vec::new(),
            division_warnings: Vec::new(),
            float_sat_nan_warnings: Vec::new(),
            main_id: 0,
            functions: vec![crate::check::ir::CheckedFunction {
                location: crate::ast::Location { line: 1, column: 1 },
                name: String::new(),
                lifetime: None,
                mutable_receiver: false,
                fallible: false,
                builtin: None,
                id: 0,
                parameters: Vec::new(),
                result: Type::Bool,
                statements: vec![
                    CheckedStatement::Binding {
                        location: crate::ast::Location { line: 1, column: 1 },
                        mutable: true,
                        id: 0,
                        ty: Type::Bool,
                        initializer: Box::new(boolean(Value::Bool(true))),
                    },
                    CheckedStatement::Binding {
                        location: crate::ast::Location { line: 1, column: 1 },
                        mutable: false,
                        id: 1,
                        ty: Type::Bool,
                        initializer: Box::new(boolean(Value::Local(0))),
                    },
                    CheckedStatement::Assign {
                        root_type: Type::Bool,
                        location: crate::ast::Location { line: 1, column: 1 },
                        fields: Vec::new(),
                        id: 0,
                        ty: Type::Bool,
                        value: Box::new(boolean(not(Value::Local(0)))),
                    },
                    CheckedStatement::Return {
                        value: boolean(value),
                        location: crate::ast::Location { line: 1, column: 1 },
                    },
                ],
            }],
        };
        let c_file = directory.join(format!("{index}.c"));
        let executable = directory.join(format!("{index}"));
        fs::write(
            &c_file,
            generate(
                &program,
                "test.suz",
                crate::SymbolPoolLimit::default(),
                crate::ArenaOptions::default(),
                crate::LogLevel::default(),
                false,
                None,
            ),
        )
        .unwrap();
        let output = runtime_link::compiler()
            .args(["-std=c23", "-Wall", "-Wextra", "-Werror"])
            .arg(&c_file)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result = Command::new(&executable).output().unwrap();
        assert_eq!(result.status.code(), Some(expected));
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
}
#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn logical_codegen_evaluates_operands_once_and_short_circuits() {
    use crate::ast::LogicalOperator;
    let directory =
        std::env::temp_dir().join(format!("suz-logical-codegen-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    for (index, (operator, left, right, expected, trace)) in [
        (LogicalOperator::And, 0, 1, 0, 1),
        (LogicalOperator::And, 1, 0, 0, 12),
        (LogicalOperator::And, 1, 1, 1, 12),
        (LogicalOperator::Or, 1, 0, 1, 1),
        (LogicalOperator::Or, 0, 0, 0, 12),
        (LogicalOperator::Or, 0, 1, 1, 12),
    ]
    .into_iter()
    .enumerate()
    {
        let expr = boolean(Value::Logical {
            operator,
            left: Box::new(boolean(Value::Local(0))),
            right: Box::new(boolean(Value::Local(1))),
        });
        // Cのテスト用コードでローカルの読み取りを記録し、評価順と回数を確認する。
        // 評価を省略すべきオペランドも含める。
        let c = format!(
            r#"static int trace;
static _Bool probe(int id, _Bool value) {{ trace = trace * 10 + id; return value; }}
#define suz_local_0 probe(1, {left})
#define suz_local_1 probe(2, {right})
int main(void) {{
_Bool result = {};
return result != {expected} || trace != {trace};
}}
"#,
            expression(&expr, &mut ExpressionContext::default())
        );
        let source = directory.join(format!("{index}.c"));
        let executable = directory.join(format!("{index}"));
        fs::write(&source, c).unwrap();
        let output = runtime_link::compiler()
            .args(["-std=c23", "-Wall", "-Wextra", "-Werror"])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result = Command::new(executable).output().unwrap();
        assert_eq!(result.status.code(), Some(0));
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
}
#[test]
#[ignore = "release check: run scripts/test-release.sh"]
fn comparison_codegen_sequences_and_reuses_operands() {
    use crate::ast::{ComparisonOperator as Op, IntegerType, LogicalOperator};
    let directory = std::env::temp_dir().join(format!("suz-chain-codegen-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    for (index, (values, operators, expected, trace, skip)) in [
        ([1, 2, 3], vec![Op::Less, Op::Less], 1, 123, false),
        ([3, 2, 4], vec![Op::Less, Op::Less], 0, 12, false),
        ([1, 3, 2], vec![Op::Less, Op::Less], 0, 123, false),
        ([2, 2, 2], vec![Op::Equal, Op::Equal], 1, 123, false),
        (
            [3, 3, 1],
            vec![Op::GreaterEqual, Op::Greater],
            1,
            123,
            false,
        ),
        ([1, 1, 9], vec![Op::Equal], 1, 12, false),
        ([1, 2, 3], vec![Op::Less, Op::Less], 0, 0, true),
    ]
    .into_iter()
    .enumerate()
    {
        let operands = (0..operators.len() + 1)
            .map(|id| CheckedExpression {
                proof: 0,
                ty: Type::Integer(IntegerType::I64),
                value: Value::Local(id),
            })
            .collect();
        let mut expr = boolean(Value::Comparison {
            locations: Vec::new(),
            methods: Vec::new(),
            operators,
            operands,
        });
        if skip {
            expr = boolean(Value::Logical {
                operator: LogicalOperator::And,
                left: Box::new(boolean(Value::Bool(false))),
                right: Box::new(expr),
            });
        }
        let program = CheckedProgram {
            source_files: Vec::new(),
            arrays: Default::default(),
            arena_warnings: Vec::new(),
            array_handler_warnings: Vec::new(),
            externs: Vec::new(),
            external_base: 0,
            interrupts: Vec::new(),
            knobs: Default::default(),
            function_types: Vec::new(),
            constant_texts: Default::default(),
            c_integer_constants: Default::default(),
            embeds: Vec::new(),
            main_location: crate::ast::Location { line: 1, column: 1 },
            enums: Vec::new(),
            structs: Vec::new(),
            unhandled_arithmetic: Vec::new(),
            comparison_warnings: Vec::new(),
            division_warnings: Vec::new(),
            float_sat_nan_warnings: Vec::new(),
            main_id: 0,
            functions: vec![crate::check::ir::CheckedFunction {
                location: crate::ast::Location { line: 1, column: 1 },
                name: String::new(),
                lifetime: None,
                mutable_receiver: false,
                fallible: false,
                builtin: None,
                id: 0,
                parameters: Vec::new(),
                result: Type::Bool,
                statements: vec![CheckedStatement::Return {
                    value: expr,
                    location: crate::ast::Location { line: 1, column: 1 },
                }],
            }],
        };
        // ローカルの読み取りの記録は、C生成のテスト用コードだけに入れる。
        let c = format!(
            r#"static int trace;
static int probe(int id, int value) {{ trace = trace * 10 + id; return value; }}
#define suz_local_0 probe(1, {})
#define suz_local_1 probe(2, {})
#define suz_local_2 probe(3, {})
#define main generated_main
{}
#undef main
int main(void) {{
int result = generated_main();
return result != {expected} || trace != {trace};
}}
"#,
            values[0],
            values[1],
            values[2],
            generate(
                &program,
                "test.suz",
                crate::SymbolPoolLimit::default(),
                crate::ArenaOptions::default(),
                crate::LogLevel::default(),
                false,
                None
            )
        );
        let source = directory.join(format!("{index}.c"));
        let executable = directory.join(format!("{index}"));
        fs::write(&source, c).unwrap();
        let built = runtime_link::compiler()
            .args(["-std=c23", "-Wall", "-Wextra", "-Werror"])
            .arg(&source)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let result = Command::new(&executable).output().unwrap();
        assert_eq!(result.status.code(), Some(0));
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
}

#[test]
fn exact_expressions_avoid_suz_exact_require_and_use_native_path() {
    let generate_c = |source: &str| {
        let (program, _) =
            crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
        generate(
            &program,
            "exact.suz",
            crate::SymbolPoolLimit::default(),
            crate::ArenaOptions::default(),
            crate::LogLevel::default(),
            false,
            None,
        )
    };

    // 64ビットネイティブ演算に収まる式はsuz_exactもsuz_exact_requireも経由しない。
    let native_c = generate_c(
        r#"
fn sat(x: i16) -> i16 { return ((x as i32) * 3) as| i16 }
fn wrap(x: i16) -> i16 { return ((x as i32) * 3) as% i16 }
fn checked(x: i16) -> i16 { return ((x as i32) * 3) as i16 or 0 }
fn cmp(x: i16) -> bool { return (x as i32) * 3 > 1000 }
fn widen(x: i16) -> f64 { return ((x as i32) * 3) as f64 }
fn main() -> u8 {
    if cmp(sat(10) +| wrap(20) +| checked(30)) && widen(1) > 0.0 { return 0 }
    return 1
}
"#,
    );
    assert!(
        !native_c.contains("suz_exact"),
        "expected native 64-bit path without suz_exact:\n{native_c}"
    );

    // 64ビットを超えるがゼロ除算がない式はsuz_exact_requireを省く。
    let wide_c = generate_c(
        r#"
fn wide(x: i64, y: i64) -> i64 { return (x * y) as| i64 }
fn main() -> u8 { return ifexpr wide(2, 3) == 6 { 0 } else { 1 } }
"#,
    );
    assert!(
        !wide_c.contains("suz_exact_require"),
        "expected infallible wide exact expression to omit suz_exact_require:\n{wide_c}"
    );

    // ゼロ除算の可能性がある式はsuz_exact_requireを残す。
    let div_c = generate_c(
        r#"
fn div_cmp(x: i32, d: i32) -> bool { return x / d > 0 }
fn main() -> u8 { return ifexpr div_cmp(6, 2) { 0 } else { 1 } }
"#,
    );
    assert!(
        div_c.contains("suz_exact_require"),
        "expected fallible division exact expression to keep suz_exact_require:\n{div_c}"
    );
}

#[test]
fn enum_indexed_arrays_omit_bounds_checks_in_generated_c() {
    let source = r#"
enum Wave: u8 { Saw, Square, Triangle }
fnshape Shape(f32) -> f32
fn saw(p: f32) -> f32 { return p * 2.0 - 1.0 }
fn square(p: f32) -> f32 { if p < 0.5 { return 1.0 } else { return -1.0 } }
fn triangle(p: f32) -> f32 { if p < 0.5 { return p * 4.0 - 1.0 } else { return 3.0 - p * 4.0 } }
fix SHAPES: .[static fn Shape; Wave] = .[
    Wave.Triangle: fn triangle,
    Wave.Saw: fn saw,
    Wave.Square: fn square,
]
fn render(shapes: .[static fn Shape; Wave], levels: #[f32; Wave], wave: Wave, phase: f32) -> f32 {
    levels#[wave] = levels.[wave] + 0.25
    return shapes.[wave](phase) * levels.[wave]
}
fn main() -> u8 {
    fix levels: #[f32; Wave] = new #[0.5; Wave]
    fix w = 2 as Wave or return 1
    fix v = render(SHAPES, levels, w, 0.25)
    return ifexpr v == 0.0 { 0 } else { 1 }
}
"#;
    let (program, _) =
        crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
    let c = generate(
        &program,
        "enum-array.suz",
        crate::SymbolPoolLimit::default(),
        crate::ArenaOptions::default(),
        crate::LogLevel::default(),
        false,
        None,
    );
    assert!(
        !c.contains("suz_array_bounds"),
        "expected no runtime bounds check for enum-indexed array:\n{c}"
    );
    assert!(
        c.contains("static suz_fntype_"),
        "expected static constant function table:\n{c}"
    );
}

#[test]
fn multidimensional_enum_indexed_arrays_use_constant_strides_and_omit_enum_lengths() {
    let source = r#"
enum Wave: u8 { Sine, Saw, Square }
enum Ch: u8 { Left, Right }

fn read_stereo(buf: .[f32; _, Ch], i: len_t, ch: Ch) -> f32 {
    if i < len buf {
        return buf.[i].[ch]
    }
    return 0.0
}

fn read_gain(gains: .[f32; Wave, Ch], w: Wave, c: Ch) -> f32 {
    return gains.[w].[c]
}

fn main() -> u8 {
    fix stereo: #[f32; _, Ch] = new #[0.0; 4, Ch]
    fix gains: .[f32; Wave, Ch] = .[0.5; Wave, Ch]
    fix a = read_stereo(stereo, 1, Ch.Right)
    fix b = read_gain(gains, Wave.Saw, Ch.Left)
    return ifexpr a == 0.0 && b == 0.5 { 0 } else { 1 }
}
"#;
    let (program, _) =
        crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
    let c = generate(
        &program,
        "multi-enum-array.suz",
        crate::SymbolPoolLimit::default(),
        crate::ArenaOptions::default(),
        crate::LogLevel::default(),
        false,
        None,
    );
    assert!(
        !c.contains("suz_array_bounds"),
        "expected no runtime bounds checks:\n{c}"
    );
    assert!(
        c.contains("typedef struct { const void *data; int32_t lengths[1]; }"),
        "expected #[f32; _, Ch] to store only 1 runtime length:\n{c}"
    );
    assert!(
        c.contains("typedef struct { const void *data; }"),
        "expected .[f32; Wave, Ch] to store no runtime lengths:\n{c}"
    );
    assert!(
        c.contains("* (size_t)2"),
        "expected constant stride 2 for inner Ch dimension:\n{c}"
    );
}

#[test]
fn nonzero_range_divisor_omits_division_by_zero_check_in_generated_c() {
    let source = r#"
range Divisor: u16 = 1..=1000

fn divide(x: u16, d: Divisor) -> u16 {
    return x / d
}

fn main() -> u8 {
    fix d: Divisor = 5
    return divide(100, d) as u8 or 0
}
"#;
    let (program, _) =
        crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
    let c = generate(
        &program,
        "nonzero-divisor.suz",
        crate::SymbolPoolLimit::default(),
        crate::ArenaOptions::default(),
        crate::LogLevel::default(),
        false,
        None,
    );
    assert!(
        !c.contains("suz_exact_div") && !c.contains("rt.div-zero"),
        "expected no runtime division-by-zero check for nonzero range divisor:\n{c}"
    );
}

#[test]
fn subrange_index_omits_bounds_check_for_known_length_array() {
    let source = r#"
range Channel: u8 = 0..<16

struct Voice {
    ch: Channel,
}

fix TABLE: .[u8] = .[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]

fn lookup_param(c: Channel) -> u8 {
    return TABLE.[c]
}

fn lookup_field(v: Voice) -> u8 {
    return TABLE.[v.ch]
}

fn main() -> u8 {
    fix c: Channel = 15
    fix v = Voice { ch: 0 }
    return lookup_param(c) - lookup_field(v)
}
"#;
    let (program, _) =
        crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
    let c = generate(
        &program,
        "range-index.suz",
        crate::SymbolPoolLimit::default(),
        crate::ArenaOptions::default(),
        crate::LogLevel::default(),
        false,
        None,
    );
    assert!(
        !c.contains("suz_array_bounds") && !c.contains("rt.array-bounds"),
        "expected no runtime bounds check for subrange index on known-length array:\n{c}"
    );
}

/// `_` と書いたループ変数の位置では、要素の読み出しと値のローカル変数を作らない（[for.variable]）。
#[test]
fn discarded_loop_variables_are_not_materialized() {
    let generate_c = |source: &str| {
        let (program, _) =
            crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
        generate(
            &program,
            "loops.suz",
            crate::SymbolPoolLimit::default(),
            crate::ArenaOptions::default(),
            crate::LogLevel::default(),
            false,
            None,
        )
    };
    let wrap = |loop_text: &str| {
        format!(
            "fn count(a: .[i64], s: text) -> i64 {{\n    var n: i64 = 0\n    {loop_text}\n    return n\n}}\nfn main() -> u8 {{\n    fix a: .[i64] = .[1, 2, 3]\n    return count(a, \"ab\") as u8 or 0\n}}\n"
        )
    };
    // 要素を読み出さない。添字のローカル変数は残す。
    for loop_text in [
        "for i, _ in a { n += i as| i64 }",
        "rev i, _ in a { n += i as| i64 }",
        "for _ in a { n += 1 }",
    ] {
        let c = generate_c(&wrap(loop_text));
        assert!(!c.contains("[suz_pos_"), "{loop_text}:\n{c}");
    }
    // 添字のローカル変数を作らない。要素は読む。
    for loop_text in ["for _, v in a { n += v }", "rev _, v in a { n += v }"] {
        let c = generate_c(&wrap(loop_text));
        assert!(!c.contains("(int32_t)(suz_pos_"), "{loop_text}:\n{c}");
        assert!(c.contains("[suz_pos_"), "{loop_text}:\n{c}");
    }
    // 範囲と文字列では、ループ変数のローカル変数を作らない。文字列は復号して進む。
    for loop_text in ["for _ in 0..<3 { n += 1 }", "rev _ in 0..=2 { n += 1 }"] {
        let c = generate_c(&wrap(loop_text));
        assert!(
            !c.lines()
                .any(|line| line.contains("suz_local_") && line.contains("= suz_cursor_")),
            "{loop_text}:\n{c}"
        );
    }
    for loop_text in ["for _ in s { n += 1 }", "rev _ in s { n += 1 }"] {
        let c = generate_c(&wrap(loop_text));
        assert!(
            !c.lines()
                .any(|line| line.contains("suz_local_") && line.contains("= suz_scalar_")),
            "{loop_text}:\n{c}"
        );
        // 順方向は次の文字へ進むために復号し、逆順は位置を戻すだけで復号しない。
        assert_eq!(
            c.contains("suz_char_decode(suz_bytes_"),
            loop_text.starts_with("for"),
            "{loop_text}:\n{c}"
        );
    }
}

/// 同じ型を複数のフィールドに持つ構造体の入れ子は、型の数に比例する時間で検査・生成する。
/// 型をたどり直すと 3^40 回の探索になり、終わらない。
#[test]
fn nested_struct_types_are_visited_once_per_type() {
    let mut source = String::from("struct Sa0 { a: i32 }\n");
    for depth in 1..=40 {
        let inner = depth - 1;
        source.push_str(&format!(
            "struct Sa{depth} {{ a: Sa{inner}, b: Sa{inner}, c: Sa{inner} }}\n"
        ));
    }
    source.push_str(
        "fn keep(x: Sa40) -> Sa40 {\n    fix y = x\n    fix z = y.a.b\n    return y\n}\nfn main() -> u8 { return 0 }\n",
    );
    let (program, _) =
        crate::analyze(source.as_bytes(), &crate::CompilationOptions::default()).unwrap();
    let c = generate(
        &program,
        "nested.suz",
        crate::SymbolPoolLimit::default(),
        crate::ArenaOptions::default(),
        crate::LogLevel::default(),
        false,
        None,
    );
    // 16バイトを超える構造体の値仮引数は、読み取り専用ポインタで受け取る。
    assert!(c.contains("const suz_struct_40 *restrict"), "{c}");
}

#[path = "tests/array_bounds.rs"]
mod array_bounds;
#[path = "tests/struct_params.rs"]
mod struct_params;
