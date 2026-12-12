//! 文字列から構造体へ変換するためのスキーマとCの補助関数を生成する。
//!
//! 利用元: [`crate::codegen`]、[`crate::codegen::casts`]。

use super::{ExpressionContext, expressions::c_string};
use crate::ast::{FloatType, Type};
use std::{collections::BTreeMap, fmt::Write};

fn key(ty: Type) -> String {
    match ty {
        Type::Struct(id) => format!("struct_{id}"),
        Type::Enum(ty) => format!("enum_{}", ty.id),
        Type::Range(ty) => format!("range_{}", ty.id),
        _ => ty.name().into(),
    }
}

pub(super) fn has_text(ty: Type, context: &ExpressionContext) -> bool {
    match ty {
        Type::Text => true,
        Type::Struct(id) => context.structs[id]
            .fields
            .iter()
            .any(|f| has_text(f.ty, context)),
        _ => false,
    }
}

pub(super) fn prepare(context: &mut ExpressionContext) {
    fn visit(
        ty: Type,
        structs: &[crate::ast::StructDeclaration],
        bits: &mut std::collections::BTreeSet<crate::ast::IntegerType>,
    ) {
        match ty {
            Type::Integer(ty) => {
                bits.insert(ty);
            }
            Type::Range(ty) => {
                bits.insert(ty.base);
            }
            Type::Struct(id) => {
                for field in &structs[id].fields {
                    visit(field.ty, structs, bits);
                }
            }
            _ => {}
        }
    }
    for id in &context.struct_parsers {
        visit(
            Type::Struct(*id),
            &context.structs,
            &mut context.bit_helpers,
        );
    }
}

pub(super) fn emit(c: &mut String, context: &ExpressionContext) {
    fn schema(
        c: &mut String,
        ty: Type,
        context: &ExpressionContext,
        emitted: &mut BTreeMap<String, usize>,
    ) -> usize {
        let key = key(ty);
        if let Some(slots) = emitted.get(&key) {
            return *slots;
        }
        let (kind, bits, signed, name, fields, count, slots, range_min, range_max) = match ty {
            Type::Unresolved | Type::StaticOf(_) => {
                unreachable!("unresolved type escaped parsing")
            }
            Type::Integer(ty) => (
                "SUZ_PARSE_INTEGER",
                ty.bits(),
                ty.bounds().0 < 0,
                "NULL".into(),
                "NULL".into(),
                0,
                1,
                0u64,
                0u64,
            ),
            Type::Range(ty) => {
                let (lo, hi) = ty.bounds();
                let signed = ty.base.bounds().0 < 0;
                let (min_bits, max_bits) = if signed {
                    ((lo as i64) as u64, (hi as i64) as u64)
                } else {
                    (lo as u64, hi as u64)
                };
                (
                    "SUZ_PARSE_RANGE",
                    64,
                    signed,
                    "NULL".into(),
                    "NULL".into(),
                    0,
                    1,
                    min_bits,
                    max_bits,
                )
            }
            Type::Float(ty) => (
                "SUZ_PARSE_FLOAT",
                if ty == FloatType::F32 { 32 } else { 64 },
                false,
                "NULL".into(),
                "NULL".into(),
                0,
                1,
                0,
                0,
            ),
            Type::Char => (
                "SUZ_PARSE_CHAR",
                0,
                false,
                "NULL".into(),
                "NULL".into(),
                0,
                1,
                0,
                0,
            ),
            Type::Bool => (
                "SUZ_PARSE_BOOL",
                0,
                false,
                "NULL".into(),
                "NULL".into(),
                0,
                1,
                0,
                0,
            ),
            Type::Symbol | Type::Text => (
                "SUZ_PARSE_TEXT",
                0,
                false,
                "NULL".into(),
                "NULL".into(),
                0,
                1,
                0,
                0,
            ),
            Type::Enum(ty) => {
                let decl = &context.enums[ty.id];
                writeln!(
                    c,
                    "static const suz_parse_field suz_schema_{key}_fields[] = {{"
                )
                .unwrap();
                for name in &decl.variants {
                    writeln!(c, "    {{{}, NULL, 0}},", c_string(name)).unwrap();
                }
                c.push_str("};\n");
                (
                    "SUZ_PARSE_ENUM",
                    0,
                    false,
                    c_string(crate::modules::local_name(&decl.name)),
                    format!("suz_schema_{key}_fields"),
                    decl.variants.len(),
                    1,
                    0,
                    0,
                )
            }
            Type::Struct(id) => {
                let decl = &context.structs[id];
                let mut slots = 0;
                let mut fields = String::new();
                for field in &decl.fields {
                    let child_slots = schema(c, field.ty, context, emitted);
                    writeln!(
                        fields,
                        "    {{{}, &suz_schema_{}, {slots}}},",
                        c_string(&field.name),
                        self::key(field.ty)
                    )
                    .unwrap();
                    slots += child_slots;
                }
                writeln!(
                    c,
                    "static const suz_parse_field suz_schema_{key}_fields[] = {{\n{fields}}};"
                )
                .unwrap();
                (
                    "SUZ_PARSE_STRUCT",
                    0,
                    false,
                    c_string(&crate::modules::type_name(&decl.name)),
                    format!("suz_schema_{key}_fields"),
                    decl.fields.len(),
                    slots,
                    0,
                    0,
                )
            }
            Type::ArrayRef { .. }
            | Type::Array(_)
            | Type::Pointer { .. }
            | Type::CPointer
            | Type::CInteger(_)
            | Type::StaticFunction(_)
            | Type::Function(_)
            | Type::Interrupt(..)
            | Type::InterruptShape(..)
            | Type::CData(_)
            | Type::Atomic(_)
            | Type::Knob(_)
            | Type::Application(_)
            | Type::StaticShape(_)
            | Type::Shape(_)
            | Type::Parameter(_)
            | Type::GenericInt
            | Type::GenericFloat
            | Type::Numeric(_)
            | Type::Exact
            | Type::Void => {
                unreachable!("text conversions only receive resolved, storable types")
            }
        };
        writeln!(c, "static const suz_parse_type suz_schema_{key} = {{{kind}, {bits}, {}, {name}, {fields}, {count}, {slots}, UINT64_C({range_min}), UINT64_C({range_max})}};", u8::from(signed)).unwrap();
        emitted.insert(key, slots);
        slots
    }
    fn assign(c: &mut String, ty: Type, path: &str, slot: &mut usize, context: &ExpressionContext) {
        if let Type::Struct(id) = ty {
            for (index, field) in context.structs[id].fields.iter().enumerate() {
                assign(
                    c,
                    field.ty,
                    &format!("{path}.{}", super::structs::field_name(ty, index, context)),
                    slot,
                    context,
                );
            }
            return;
        }
        let index = *slot;
        *slot += 1;
        let value = match ty {
            Type::Integer(ty) => format!("suz_bits_{}(values[{index}].bits)", ty.name()),
            Type::Range(ty) => format!("suz_bits_{}(values[{index}].bits)", ty.base.name()),
            Type::Enum(_) | Type::Bool | Type::Char => {
                format!("({})(values[{index}].bits)", ty.c_name())
            }
            Type::Float(ty) => format!("suz_parsed_{}(values[{index}].bits)", ty.name()),
            Type::Text => format!(
                "suz_textbuf_from_parsed(bytes + values[{index}].start, values[{index}].length, values[{index}].decoded_length, values[{index}].scalars, location)"
            ),
            Type::Symbol => format!(
                "suz_text_from_parsed(bytes + values[{index}].start, values[{index}].length, location)"
            ),
            _ => unreachable!(),
        };
        writeln!(c, "    {path} = {value};").unwrap();
    }
    let mut emitted = BTreeMap::new();
    for id in &context.struct_parsers {
        let ty = Type::Struct(*id);
        let slots = schema(c, ty, context, &mut emitted);
        writeln!(c, "static inline _Bool suz_parse_struct_{id}(suz_text_view input, suz_struct_{id} *output, suz_text_location location) {{\n    const char *bytes = suz_view_bytes(input);\n    suz_parsed_value values[{slots}];\n    if (!suz_parse_struct(bytes, suz_view_length(input), &suz_schema_struct_{id}, values)) return 0;\n    suz_struct_{id} result;").unwrap();
        // 文字列フィールドを持たない構造体でも、同じ変換補助関数のシグネチャを使う。
        c.push_str("    (void)location;\n");
        assign(c, ty, "result", &mut 0, context);
        c.push_str("    *output = result;\n    return 1;\n}\n\n");
    }
}
