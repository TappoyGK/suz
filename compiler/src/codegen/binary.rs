//! バイナリ分解の照合をCへ出力する。
//!
//! 未アラインの型付き読み出しをせず、符号なし整数へバイトを合成してから、符号付き値と浮動小数点数を復元する。
//! 各読み取りの前に残りのバイト数を検査し、先読みをしない（[runtime.binary]）。

use super::{ExpressionContext, expressions::expression};
use crate::check::ir::{BinaryRead, CheckedBinaryMatch};
use std::fmt::Write;

fn mask(width: u32) -> String {
    if width == 64 {
        "UINT64_MAX".into()
    } else {
        format!("UINT64_C({:#x})", (1u64 << width) - 1)
    }
}

/// 符号なしの `width` ビットの値 `raw` を、2の補数として `int64_t` に復元する式。
fn signed(raw: &str, width: u32) -> String {
    format!(
        "((({raw} >> {}) & 1u) ? -(int64_t)((~{raw}) & {}) - 1 : (int64_t){raw})",
        width - 1,
        mask(width)
    )
}

fn c_bytes(bytes: &[u8]) -> String {
    let mut text = String::from("\"");
    for byte in bytes {
        // 16進のエスケープは後続の文字を取り込むため、3桁の8進で書く。
        write!(text, "\\{byte:03o}").unwrap();
    }
    text.push('"');
    text
}

/// 照合の文を出力し、一致したかを表す変数名を返す。束縛先のローカルは宣言済みである。
pub(super) fn emit(
    c: &mut String,
    binary: &CheckedBinaryMatch,
    indent: &str,
    context: &mut ExpressionContext,
) -> String {
    let n = binary.source;
    let ok = format!("suz_bok_{n}");
    let pos = format!("suz_bpos_{n}");
    let size = format!("suz_bsize_{n}");
    let data = format!("suz_bdata_{n}");
    writeln!(c, "{indent}_Bool {ok} = 1;").unwrap();
    writeln!(c, "{indent}uint64_t {pos} = 0;").unwrap();
    writeln!(
        c,
        "{indent}const uint64_t {size} = (uint64_t)suz_local_{n}.lengths[0];"
    )
    .unwrap();
    writeln!(
        c,
        "{indent}const uint8_t *const {data} = (const uint8_t *)suz_local_{n}.data;"
    )
    .unwrap();
    writeln!(c, "{indent}(void){data};").unwrap();
    writeln!(c, "{indent}(void){pos};").unwrap();
    let view = binary.view.c_name();
    for element in &binary.elements {
        let target = element.bind.map(|(id, ty)| (format!("suz_local_{id}"), ty));
        writeln!(c, "{indent}if ({ok}) {{").unwrap();
        let inner = format!("{indent}    ");
        match &element.read {
            BinaryRead::Bits {
                start,
                width,
                signed: is_signed,
                expected,
            } => {
                let end = start + width;
                let need = end.div_ceil(8);
                writeln!(
                    c,
                    "{inner}if ({size} - {pos} < {need}u) {{ {ok} = 0; }} else {{"
                )
                .unwrap();
                if target.is_some() || expected.is_some() {
                    writeln!(c, "{inner}    uint64_t suz_braw = 0;").unwrap();
                    for byte in 0..need {
                        let first = if byte == 0 { *start } else { 0 };
                        let last = (end - byte * 8).min(8);
                        let take = last - first;
                        writeln!(
                            c,
                            "{inner}    suz_braw = (suz_braw << {take}) | (((uint64_t){data}[{pos} + {byte}u] >> {}) & {});",
                            8 - last,
                            mask(take)
                        )
                        .unwrap();
                    }
                    finish_integer(c, &inner, &ok, *width, *is_signed, *expected, &target);
                }
                writeln!(c, "{inner}    {pos} += {}u;", end / 8).unwrap();
                writeln!(c, "{inner}}}").unwrap();
            }
            BinaryRead::Bytes {
                count,
                big,
                signed: is_signed,
                float,
                expected,
            } => {
                writeln!(
                    c,
                    "{inner}if ({size} - {pos} < {count}u) {{ {ok} = 0; }} else {{"
                )
                .unwrap();
                if target.is_some() || expected.is_some() {
                    writeln!(c, "{inner}    uint64_t suz_braw = 0;").unwrap();
                    for step in 0..*count {
                        let byte = if *big { step } else { count - 1 - step };
                        writeln!(
                            c,
                            "{inner}    suz_braw = (suz_braw << 8) | (uint64_t){data}[{pos} + {byte}u];"
                        )
                        .unwrap();
                    }
                    if *float {
                        let (name, ty, raw) = if *count == 4 {
                            ("float", "uint32_t", "(uint32_t)suz_braw")
                        } else {
                            ("double", "uint64_t", "suz_braw")
                        };
                        let (local, _) = target.as_ref().expect("float fields are bound");
                        writeln!(c, "{inner}    const {ty} suz_bbits = {raw};").unwrap();
                        writeln!(c, "{inner}    {name} suz_bfloat;").unwrap();
                        writeln!(
                            c,
                            "{inner}    memcpy(&suz_bfloat, &suz_bbits, sizeof suz_bfloat);"
                        )
                        .unwrap();
                        writeln!(c, "{inner}    {local} = suz_bfloat;").unwrap();
                    } else {
                        finish_integer(c, &inner, &ok, count * 8, *is_signed, *expected, &target);
                    }
                }
                writeln!(c, "{inner}    {pos} += {count}u;").unwrap();
                writeln!(c, "{inner}}}").unwrap();
            }
            BinaryRead::Text(bytes) => {
                let count = bytes.len();
                writeln!(
                    c,
                    "{inner}if ({size} - {pos} < {count}u || memcmp({data} + {pos}, {}, {count}u) != 0) {{ {ok} = 0; }} else {{ {pos} += {count}u; }}",
                    c_bytes(bytes)
                )
                .unwrap();
            }
            BinaryRead::Slice(length) => {
                let length = expression(length, context);
                writeln!(c, "{inner}const int64_t suz_blen = {length};").unwrap();
                writeln!(
                    c,
                    "{inner}if (suz_blen < 0 || (uint64_t)suz_blen > {size} - {pos}) {{ {ok} = 0; }} else {{"
                )
                .unwrap();
                if let Some((local, _)) = &target {
                    writeln!(
                        c,
                        "{inner}    {local} = ({view}){{ .data = {data} + {pos}, .lengths = {{ suz_blen }} }};"
                    )
                    .unwrap();
                }
                writeln!(c, "{inner}    {pos} += (uint64_t)suz_blen;").unwrap();
                writeln!(c, "{inner}}}").unwrap();
            }
            BinaryRead::Rest => {
                if let Some((local, _)) = &target {
                    writeln!(
                        c,
                        "{inner}{local} = ({view}){{ .data = {data} + {pos}, .lengths = {{ {size} - {pos} }} }};"
                    )
                    .unwrap();
                }
                writeln!(c, "{inner}{pos} = {size};").unwrap();
            }
        }
        writeln!(c, "{indent}}}").unwrap();
    }
    if binary.exact {
        writeln!(c, "{indent}if ({ok} && {pos} != {size}) {{ {ok} = 0; }}").unwrap();
    }
    ok
}

/// 合成した `suz_braw` を定数と比べるか、束縛先へ書く。
fn finish_integer(
    c: &mut String,
    inner: &str,
    ok: &str,
    width: u32,
    is_signed: bool,
    expected: Option<i128>,
    target: &Option<(String, crate::ast::Type)>,
) {
    if let Some(value) = expected {
        // 定数は2の補数のビット列で比べる。
        let bits = (value as u128 as u64)
            & if width == 64 {
                u64::MAX
            } else {
                (1u64 << width) - 1
            };
        writeln!(
            c,
            "{inner}    if (suz_braw != UINT64_C({bits:#x})) {{ {ok} = 0; }}"
        )
        .unwrap();
    }
    if let Some((local, ty)) = target {
        let value = if is_signed {
            signed("suz_braw", width)
        } else {
            "suz_braw".into()
        };
        writeln!(c, "{inner}    {local} = ({}){value};", ty.c_name()).unwrap();
    }
}
