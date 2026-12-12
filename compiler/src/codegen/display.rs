//! テンプレートへ埋め込んだ配列・構造体を、確認用の決定的な形式で書き出すCの関数を生成する。
//!
//! 表示関数は書き出し先（ログの断片、作業バッファ）を関数ポインタで受け取り、
//! 全要素・全フィールドを順に書き出す。配列の要素全体を複製しない。
//!
//! 利用元: [`crate::codegen::logs`]、[`crate::codegen::text`]。

use super::{ExpressionContext, expressions::c_string};
use crate::ast::{Type, arrays::ArrayIndexType};
use std::fmt::Write;

const PRELUDE: &str = r#"typedef void (*suz_display_write)(void *state, const char *bytes, size_t length);

typedef struct {
    suz_text_buffer *buffer;
    suz_text_location location;
} suz_display_buffer_state;

/* ログへの表示は固定長の領域に溜め、満杯のときと表示の終わりにまとめて書き出す。
   書き出しは出力のロックの中で行うため、領域を共有できる。 */
[[maybe_unused]] static char suz_display_log_data[4096];
[[maybe_unused]] static size_t suz_display_log_used;

[[maybe_unused]] static void suz_display_log_flush(void) {
    suz_log_text(suz_display_log_data, suz_display_log_used);
    suz_display_log_used = 0;
}

[[maybe_unused]] static void suz_display_to_log(void *state, const char *bytes, size_t length) {
    (void)state;
    if (length > sizeof(suz_display_log_data) - suz_display_log_used) {
        suz_display_log_flush();
        if (length >= sizeof(suz_display_log_data)) {
            suz_log_text(bytes, length);
            return;
        }
    }
    for (size_t i = 0; i < length; ++i) suz_display_log_data[suz_display_log_used++] = bytes[i];
}

[[maybe_unused]] static void suz_display_to_buffer(void *state, const char *bytes, size_t length) {
    suz_display_buffer_state *target = state;
    suz_text_buffer_append(target->buffer, bytes, length, target->location);
}

/* UTF-8のバイト列に含まれるUnicodeスカラー値の個数。 */
[[maybe_unused]] static uint64_t suz_display_scalars(const char *bytes, uint64_t length) {
    uint64_t count = 0;
    for (uint64_t i = 0; i < length; ++i) count += ((unsigned char)bytes[i] & 0xC0) != 0x80;
    return count;
}

[[maybe_unused]] static void suz_display_hex(suz_display_write write, void *state, uint32_t value) {
    char digits[8];
    size_t start = sizeof(digits);
    do {
        digits[--start] = "0123456789ABCDEF"[value % 16];
        value /= 16;
    } while (value != 0);
    write(state, "\\u{", 3);
    write(state, digits + start, sizeof(digits) - start);
    write(state, "}", 1);
}

/* 入れ子の中の文字列は、テンプレートのエスケープ（どれも2バイト）で二重引用符の中に書く。 */
[[maybe_unused]] static void suz_display_quoted(suz_display_write write, void *state, const char *bytes, uint64_t length) {
    write(state, "\"", 1);
    uint64_t start = 0;
    for (uint64_t i = 0; i < length; ++i) {
        unsigned char byte = (unsigned char)bytes[i];
        const char *escape = NULL;
        switch (byte) {
            case '"': escape = "\\\""; break;
            case '\\': escape = "\\\\"; break;
            case '\n': escape = "\\n"; break;
            case '\r': escape = "\\r"; break;
            case '\t': escape = "\\t"; break;
            case 0: escape = "\\0"; break;
            case '$': if (i + 1 < length && bytes[i + 1] == '{') escape = "\\$"; break;
            default: break;
        }
        if (escape == NULL && (byte < 0x20 || byte == 0x7F)) {
            write(state, bytes + start, (size_t)(i - start));
            suz_display_hex(write, state, byte);
            start = i + 1;
            continue;
        }
        if (escape == NULL) continue;
        write(state, bytes + start, (size_t)(i - start));
        write(state, escape, 2);
        start = i + 1;
    }
    write(state, bytes + start, (size_t)(length - start));
    write(state, "\"", 1);
}

/* 入れ子の中の文字は文字リテラルで書く。表示できるASCII以外は\u{H}にする。 */
[[maybe_unused]] static void suz_display_char(suz_display_write write, void *state, uint32_t value) {
    if (value > 0x20 && value < 0x7F) {
        char text[2] = { '\\', (char)value };
        write(state, text, 2);
    } else {
        suz_display_hex(write, state, value);
    }
}

"#;

/// 書き出し先と値を受け取る表示関数の名前。初回に依存する関数を先に生成する。
pub(super) fn function(ty: Type, context: &mut ExpressionContext) -> String {
    context.uses_text = true;
    if context.displays.insert(String::new()) {
        context.functions.push_str(PRELUDE);
    }
    let (name, parameter) = match ty {
        Type::Struct(id) => (
            format!("suz_display_struct_{id}"),
            format!("suz_struct_{id}"),
        ),
        Type::ArrayRef { .. } => {
            let parameter = ty.with_nilable(false).c_name();
            (
                format!("suz_display_{}", parameter.trim_start_matches("suz_")),
                parameter,
            )
        }
        _ => unreachable!("only aggregates have display functions"),
    };
    if context.displays.contains(&name) {
        return name;
    }
    context.displays.insert(name.clone());
    let body = match ty {
        Type::Struct(id) => structure(id, context),
        Type::ArrayRef { id, .. } => array(id, context),
        _ => unreachable!(),
    };
    writeln!(
        context.functions,
        "static void {name}(suz_display_write write, void *state, {parameter} value) {{\n{body}}}\n"
    )
    .unwrap();
    name
}

/// 最上位の埋め込みを書き出すCの式。`nil`の配列参照は`nil`と書く。
pub(super) fn top(
    ty: Type,
    value: &str,
    write: &str,
    state: &str,
    context: &mut ExpressionContext,
) -> String {
    let name = function(ty, context);
    let call = format!("{name}({write}, {state}, {value})");
    match nil_test(ty, value, context) {
        Some(test) => format!("({test} ? {write}({state}, \"nil\", 3) : {call})"),
        None => call,
    }
}

fn nil_test(ty: Type, value: &str, context: &ExpressionContext) -> Option<String> {
    match ty {
        Type::ArrayRef {
            id, nilable: true, ..
        } => Some(if context.arrays.get(id).soa {
            format!("(({value}).cols[0] == NULL)")
        } else {
            format!("(({value}).data == NULL)")
        }),
        _ => None,
    }
}

fn literal(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!("    write(state, {}, {});\n", c_string(text), text.len())
    }
}

/// 入れ子の中の値を書き出す文。
fn nested(ty: Type, value: &str, context: &mut ExpressionContext) -> String {
    match ty {
        Type::Integer(ty) => signed(ty.bounds().0 < 0, value),
        Type::Range(ty) => signed(ty.base.bounds().0 < 0, value),
        Type::Exact => format!(
            "    {{ char digits[40]; size_t length = suz_format_exact({value}, digits); write(state, digits, length); }}\n"
        ),
        Type::Float(ty) => {
            context.float_types.insert(ty);
            format!(
                "    {{ char digits[32]; size_t length = suz_format_{}({value}, digits); write(state, digits, length); }}\n",
                ty.name()
            )
        }
        Type::Bool => format!(
            "    if ({value}) write(state, \"true\", 4); else write(state, \"false\", 5);\n"
        ),
        Type::Char => format!("    suz_display_char(write, state, {value});\n"),
        Type::Symbol => format!(
            "    suz_display_quoted(write, state, suz_text_bytes({value}), suz_text_length({value}));\n"
        ),
        Type::Text => format!(
            "    suz_display_quoted(write, state, suz_view_bytes({value}), suz_view_length({value}));\n"
        ),
        Type::Enum(ty) => {
            context.enum_logs.insert(ty.id);
            let prefix = format!(
                "{}.",
                crate::modules::local_name(&context.enums[ty.id].name)
            );
            format!(
                "{}    write(state, suz_enum_{id}_names[{value}], suz_enum_{id}_lengths[{value}]);\n",
                literal(&prefix),
                id = ty.id
            )
        }
        Type::Struct(_) | Type::ArrayRef { .. } => {
            let call = top(ty, value, "write", "state", context);
            format!("    {call};\n")
        }
        _ => unreachable!("display types are checked"),
    }
}

fn signed(signed: bool, value: &str) -> String {
    let (function, ty) = if signed {
        ("suz_text_format_i64", "int64_t")
    } else {
        ("suz_text_format_u64", "uint64_t")
    };
    format!(
        "    {{ char digits[20]; size_t length = {function}(({ty})({value}), digits); write(state, digits, length); }}\n"
    )
}

fn structure(id: usize, context: &mut ExpressionContext) -> String {
    let declaration = context.structs[id].clone();
    let mut body = literal(&format!(
        "{} {{",
        crate::modules::type_name(&declaration.name)
    ));
    for (index, field) in declaration.fields.iter().enumerate() {
        body.push_str(&literal(&format!(
            "{}{}: ",
            if index == 0 { " " } else { ", " },
            field.name
        )));
        body.push_str(&nested(
            field.ty,
            &format!("value.suz_field_{index}"),
            context,
        ));
    }
    body.push_str(&literal(if declaration.fields.is_empty() {
        "}"
    } else {
        " }"
    }));
    body
}

fn array(id: usize, context: &mut ExpressionContext) -> String {
    let array = context.arrays.get(id).clone();
    let mut body = String::new();
    // 各次元の長さ。実行時の次元は値から読み、型で決まる次元は定数にする。
    let mut runtime = 0;
    for (axis, dim) in array.dims.iter().enumerate() {
        let length = match dim {
            None => {
                runtime += 1;
                format!("(size_t)value.lengths[{}]", runtime - 1)
            }
            Some(ArrayIndexType::Enum(ty)) => context.enums[ty.id].variants.len().to_string(),
            Some(ArrayIndexType::Range(ty)) => {
                let (lo, hi) = ty.bounds();
                (hi - lo + 1).to_string()
            }
            Some(ArrayIndexType::Parameter(_)) => {
                unreachable!("type parameter dimensions are resolved before code generation")
            }
        };
        writeln!(body, "    const size_t length_{axis} = {length};").unwrap();
    }
    body.push_str("    size_t index = 0;\n    (void)index;\n");
    body.push_str(&literal(".["));
    let element = if array.soa {
        let Type::Struct(struct_id) = array.element else {
            unreachable!("soa elements are structs")
        };
        let fields = context.structs[struct_id]
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                format!(
                    ".suz_field_{index} = (({} *)value.cols[{index}])[index]",
                    field.ty.c_name()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("((suz_struct_{struct_id}){{ {fields} }})")
    } else {
        format!("(({} *)value.data)[index]", array.element.c_name())
    };
    let mut leaf = format!(
        "    {{ const {} element = {element};\n",
        array.element.c_name()
    );
    leaf.push_str(&nested(array.element, "element", context));
    leaf.push_str("    }\n    ++index;\n");
    // 最初の次元から順に入れ子の繰り返しを作る。内側の次元は角括弧だけで囲む。
    let mut inner = leaf;
    for axis in (0..array.rank()).rev() {
        let mut code = format!(
            "    for (size_t i_{axis} = 0; i_{axis} < length_{axis}; ++i_{axis}) {{\n        if (i_{axis} != 0) write(state, \", \", 2);\n"
        );
        if axis + 1 < array.rank() {
            code.push_str("        write(state, \"[\", 1);\n");
            code.push_str(&inner);
            code.push_str("        write(state, \"]\", 1);\n");
        } else {
            code.push_str(&inner);
        }
        code.push_str("    }\n");
        inner = code;
    }
    body.push_str(&inner);
    body.push_str(&literal("]"));
    body
}
