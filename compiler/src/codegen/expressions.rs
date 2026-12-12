//! 検査済みの式をCへ変換し、短絡評価やオペランドの評価順を保つ。
//!
//! 利用元: [`crate::codegen::statements`]、[`crate::codegen::functions`]。

mod ops;
use super::{ExpressionContext, arithmetic::integer_parts, casts::cast_parts};
use crate::check::{CheckedExpression, CheckedHandler, IntegerOperation, Value};
use std::fmt::Write;

pub(super) fn c_string(text: &str) -> String {
    let mut result = String::from("\"");
    // ?もエスケープし、三文字表記によるCコンパイラの警告や文字の置換を防ぐ。
    for byte in text.bytes() {
        if (32..=126).contains(&byte) && !matches!(byte, b'"' | b'\\' | b'?') {
            result.push(char::from(byte));
        } else {
            write!(result, "\\{byte:03o}").unwrap();
        }
    }
    result.push('"');
    result
}

/// 両辺とも保存や呼び出し、失敗がなければ、Cの評価順でも読み取り結果は変わらない。
/// それ以外は従来どおり一時変数へ左から保存する。
fn unordered_read(expr: &CheckedExpression, context: &mut ExpressionContext) -> bool {
    match &expr.value {
        Value::Local(_) | Value::Float(_) | Value::Integer { .. } => true,
        Value::Binary { left, right, .. } if expr.ty.is_float() => {
            unordered_read(left, context) && unordered_read(right, context)
        }
        Value::Negate(value) => unordered_read(value, context),
        Value::ArrayRead {
            address,
            handler: None,
        } => {
            let Value::ArrayElement { target, indices } = &address.value else {
                return false;
            };
            matches!(target.value, Value::Local(id) if context.immutable_locals.contains(&id))
                && indices.iter().all(|(index, _, proven)| {
                    *proven && super::arrays::proven_index(index, context).is_some()
                })
        }
        _ => false,
    }
}

/// 有限のIEEE値は丸めを挟まない16進Cリテラルにする。NaNのペイロードは従来のビットコピーで保つ。
fn float_literal(bits: u64, ty: crate::ast::FloatType) -> Option<String> {
    use crate::ast::FloatType;
    let (fraction_bits, exponent_bits, bias, suffix) = match ty {
        FloatType::F32 => (23, 8, 127, "f"),
        FloatType::F64 => (52, 11, 1023, ""),
    };
    let exponent = (bits >> fraction_bits) & ((1 << exponent_bits) - 1);
    if exponent == (1 << exponent_bits) - 1 {
        return None;
    }
    let sign = if bits >> (fraction_bits + exponent_bits) != 0 {
        "-"
    } else {
        ""
    };
    let fraction = bits & ((1 << fraction_bits) - 1);
    let significand = fraction | if exponent == 0 { 0 } else { 1 << fraction_bits };
    let power = exponent.max(1) as i32 - bias - fraction_bits;
    Some(format!("({sign}0x{significand:x}p{power}{suffix})"))
}

pub(super) fn expression(expr: &CheckedExpression, context: &mut ExpressionContext) -> String {
    context.uses_c_pointer |= matches!(expr.ty, crate::ast::Type::CPointer);
    context.uses_c_integer |= matches!(expr.ty, crate::ast::Type::CInteger(_));
    if matches!(
        expr.value,
        Value::IntegerArithmetic {
            operation: IntegerOperation::Exact(_),
            ..
        }
    ) {
        return super::exact::stored(expr, context);
    }
    match expr.value {
        Value::BinaryMatch(_) => unreachable!("a binary match is emitted by its if statement"),
        Value::BinaryView(ref source) => format!(
            "({}){{ .data = (const uint8_t *)({}).data, .lengths = {{ 0 }} }}",
            expr.ty.c_name(),
            expression(source, context)
        ),
        Value::Array { .. } => super::arrays::constant(expr, context),
        Value::ArrayBulkInit(_) => unreachable!("ArrayBulkInit is allocated via Value::New"),
        Value::ArrayReduction(ref red) => super::arrays::emit_reduction(red, expr.ty, context),
        Value::ArrayElement { .. } => super::arrays::address(expr, context),
        Value::ArrayView { ref handler, .. } | Value::ArrayRead { ref handler, .. } => {
            let (setup, condition, value) = super::arrays::read_parts(expr, context);
            if handler.is_none() {
                return format!("({setup}, (void)({condition}), {value})");
            }
            let Some(CheckedHandler::Value(fallback)) = handler else {
                unreachable!("array return handlers are lowered")
            };
            format!(
                "({setup}, {condition} ? {value} : ({}))",
                expression(fallback, context)
            )
        }
        Value::SoaColumn {
            ref target,
            leaf_offset,
            leaf_count,
            ..
        } => super::soa::column(target, leaf_offset, leaf_count, expr.ty, context),
        Value::Receiver { ref target, .. } => expression(target, context),
        Value::Atomic {
            op,
            ref target,
            ref value,
        } => super::atomic::operation(op, target, value.as_deref(), expr.ty, context),
        Value::TextAppend {
            ref left,
            ref right,
            location,
        } => super::text::append(left, right, location, context),
        Value::TextBuffer {
            ref capacity,
            ref value,
            location,
        } => super::text::buffer(capacity.as_deref(), value, location, context),
        Value::New {
            ref value,
            location,
        } => super::arena::allocate(value, expr.ty, location, context),
        Value::Deref(ref value) => format!("(*({}))", expression(value, context)),
        Value::NonNil(ref value) if value.ty.array_id().is_some() => {
            let array = context.arrays.get(value.ty.array_id().unwrap());
            if array.soa {
                format!("(({}).cols[0] != NULL)", expression(value, context))
            } else {
                format!("(({}).data != NULL)", expression(value, context))
            }
        }
        Value::Nil if expr.ty.array_id().is_some() => format!("({}){{0}}", expr.ty.c_name()),
        Value::NonNil(ref value) => format!("({} != NULL)", expression(value, context)),
        Value::Nil => "NULL".into(),
        Value::CBytes(ref operand) => super::ffi::bytes(operand, context),
        Value::ArrayData(ref operand) => super::ffi::array_data(operand, expr.ty, context),
        Value::CByteLen {
            ref operand,
            location,
        } => super::ffi::byte_len(operand, location, context),
        Value::CIntegerLiteral { value, location } => {
            super::ffi::literal(value, expr.ty, location, context)
        }
        Value::Panic {
            ref parts,
            location,
        } => super::logs::panic_expression(parts, location, expr.ty, context),
        Value::HandledCall {
            ref call,
            ref handler,
        } => super::errors::expression(call, handler, context),
        Value::Closure(ref closure) => super::closures::emit(closure, expr.ty, context),
        Value::Function { id, .. } if matches!(expr.ty, crate::ast::Type::Interrupt(..)) => {
            format!("suz_interrupt_{id}")
        }
        Value::Function { id, .. } => format!("suz_fn_{id}"),
        Value::FunctionBorrow(ref value) => super::functions::borrow(value, context),
        Value::Invoke {
            ref target,
            ref arguments,
            ..
        } => super::functions::invoke(target, arguments, context, None),
        Value::GenericNumericLiteral { .. } => {
            unreachable!("generic values are substituted before code generation")
        }
        Value::Exact(ref e) => {
            let tree = super::exact::tree(e, context);
            if super::exact::can_fail(e) {
                format!(
                    "suz_exact_require({tree}, {})",
                    c_string(&context.source_name)
                )
            } else {
                tree
            }
        }
        Value::TextView(ref inner) => format!("suz_text_as_view({})", expression(inner, context)),
        Value::Intern {
            ref operand,
            location,
            ref constant,
        } => {
            if let Some(text) = constant {
                return super::text::shared_constant(text, context);
            }
            context.uses_text = true;
            let id = context.temporaries.len();
            context.temporaries.push(operand.ty);
            let value = expression(operand, context);
            format!(
                "(suz_cmp_{id} = {value}, suz_text_intern(suz_cmp_{id}.bytes, suz_cmp_{id}.length, false, {}))",
                super::text::position(location, context)
            )
        }
        Value::Slice {
            ref target,
            ref start,
            ref end,
            ref handler,
            index,
        } => {
            if !index && start.is_none() && end.is_none() {
                return expression(target, context);
            }
            let (setup, condition, converted) = super::slices::parts(expr, context);
            let Some(CheckedHandler::Value(fallback)) = handler else {
                unreachable!("slice returns are lowered")
            };
            format!(
                "({setup}, {condition} ? {converted} : ({}))",
                expression(fallback, context)
            )
        }
        Value::Embed {
            ref file,
            text,
            start,
            end,
            ..
        } => super::embed::expression(file, text, start, end, expr.ty, context),
        Value::Text { ref text, .. } => {
            if expr.ty == crate::ast::Type::Text {
                super::text::static_view(text, context)
            } else {
                super::text::constant(text, context)
            }
        }
        Value::Template {
            ref parts,
            location,
            ref constant,
        } => match constant {
            // 埋め込みだけのテンプレートは、埋め込みをそのまま使う場合と同じ配列を指す。
            Some(_)
                if expr.ty == crate::ast::Type::Text
                    && let Some(embed) = only_embed(parts) =>
            {
                expression(embed, context)
            }
            Some(text) if expr.ty == crate::ast::Type::Text => {
                super::text::static_view(text, context)
            }
            Some(text) => super::text::shared_constant(text, context),
            None => super::text::template(parts, location, context),
        },
        Value::With {
            ref target,
            ref fields,
        } => super::structs::with(target, fields, context),
        Value::Struct { ref fields } => {
            let crate::ast::Type::Struct(id) = expr.ty else {
                unreachable!()
            };
            super::structs::literal(id, fields, context)
        }
        Value::Field { ref target, index } => {
            if let Some(direct) = super::soa::try_direct_field_read(expr, context) {
                return direct;
            }
            let name = super::structs::field_name(target.ty, index, context);
            format!("({}).{name}", expression(target, context))
        }
        Value::Void => String::new(),
        Value::Call {
            id, ref arguments, ..
        } => super::functions::call(id, arguments, expr.ty, context, None),
        Value::Block {
            ref statements,
            ref value,
            ref captures,
        } => super::blocks::emit(statements, value, captures, context),
        Value::IntegerArithmetic {
            ref operation,
            location,
            ref handler,
        } => {
            let right_index = context.temporaries.len() + 1;
            let (setup, condition, converted) = integer_parts(expr, context);
            if condition == "true" {
                return format!("({setup}, {converted})");
            }
            let fallback = match handler {
                Some(CheckedHandler::Value(value)) => expression(value, context),
                Some(CheckedHandler::Return { .. }) => {
                    unreachable!("failure returns must be lowered to statements")
                }
                None => {
                    use crate::ast::BinaryOperator;
                    let name = match operation {
                        IntegerOperation::Binary { operator, .. } => match operator {
                            BinaryOperator::Add => "addition",
                            BinaryOperator::Subtract => "subtraction",
                            BinaryOperator::Multiply => "multiplication",
                            BinaryOperator::Divide => "division",
                            BinaryOperator::Remainder => "remainder",
                            BinaryOperator::ShiftLeft => "left shift",
                            BinaryOperator::ShiftRight => "right shift",
                            BinaryOperator::LogicalShiftRight => "logical right shift",
                            BinaryOperator::SaturatingShiftLeft => "saturating left shift",
                            _ => unreachable!(),
                        },
                        IntegerOperation::Exact(_) => unreachable!(),
                        IntegerOperation::Negate(_) => "negation",
                        IntegerOperation::NegatedLiteral(_) => {
                            unreachable!("literal negation cannot fail")
                        }
                    };
                    let reason = if matches!(
                        operation,
                        IntegerOperation::Binary {
                            operator: BinaryOperator::Divide | BinaryOperator::Remainder,
                            ..
                        }
                    ) {
                        format!(
                            "suz_cmp_{right_index} == 0 ? \"integer {name} by zero [rt.div-zero]\" : \"integer {name} overflow [rt.int-overflow]\""
                        )
                    } else if let IntegerOperation::Binary { operator, .. } = operation
                        && operator.is_shift()
                    {
                        if matches!(operator, BinaryOperator::ShiftLeft) {
                            let crate::ast::Type::Integer(ty) = expr.ty else {
                                unreachable!()
                            };
                            let IntegerOperation::Binary { right, .. } = operation else {
                                unreachable!()
                            };
                            let invalid = if right.ty == crate::ast::Type::Exact {
                                format!(
                                    "suz_cmp_{right_index}.negative || suz_cmp_{right_index}.magnitude >= {}",
                                    ty.bits()
                                )
                            } else {
                                format!("(uint64_t)suz_cmp_{right_index} >= {}", ty.bits())
                            };
                            format!(
                                "({invalid}) ? \"shift count out of range [rt.shift-count]\" : \"integer {name} overflow [rt.shift-overflow]\""
                            )
                        } else {
                            "\"shift count out of range [rt.shift-count]\"".into()
                        }
                    } else {
                        c_string(&format!("integer {name} overflow [rt.int-overflow]"))
                    };
                    format!(
                        "(suz_panic({}, {}, {}, {reason}), ({})0)",
                        c_string(context.file_name(location.line)),
                        context.file_line(location.line),
                        location.column,
                        expr.ty.c_name()
                    )
                }
            };
            format!("({setup}, {condition} ? {converted} : ({fallback}))")
        }
        Value::CastReturn { .. } => unreachable!("cast returns must be lowered to statements"),
        Value::CArray { .. } => unreachable!("c_array appears only as a cast operand"),
        Value::CheckedCast {
            ref constant_struct,
            location,
            kind,
            ref operand,
            ref fallback,
            ..
        } => {
            if let Some(value) = constant_struct {
                return expression(value, context);
            }
            if kind == crate::ast::CastKind::Saturating
                && let (crate::ast::Type::Float(from), crate::ast::Type::Integer(to)) =
                    (operand.ty, expr.ty)
                && unordered_read(fallback, context)
            {
                context.float_types.insert(from);
                context.float_sat_casts.insert((from, to));
                if unordered_read(operand, context) {
                    return format!(
                        "suz_sat_f2i_{}_{}({}, ({})({}))",
                        from.name(),
                        to.name(),
                        expression(operand, context),
                        to.c_name(),
                        expression(fallback, context)
                    );
                }
                let index = context.temporaries.len();
                context.temporaries.push(operand.ty);
                let op_code = expression(operand, context);
                let fb_code = expression(fallback, context);
                return format!(
                    "(suz_cmp_{index} = {op_code}, suz_sat_f2i_{}_{}(suz_cmp_{index}, ({})({fb_code})))",
                    from.name(),
                    to.name(),
                    to.c_name(),
                );
            }
            let (setup, condition, converted) =
                cast_parts(operand, expr.ty, kind, location, context);
            let fallback = expression(fallback, context);
            format!("({setup}, {condition} ? {converted} : ({fallback}))")
        }
        Value::Cast(ref inner) => {
            if expr.ty.is_readonly_array() && !inner.ty.is_readonly_array() {
                return super::arrays::readonly(inner, context);
            }
            if expr.ty.array_id().is_some() {
                return expression(inner, context);
            }
            if let Some((_, value)) = super::exact::native_value(inner, context) {
                if let crate::ast::Type::Float(ty) = expr.ty {
                    context.float_types.insert(ty);
                }
                return format!("({})({value})", expr.ty.c_name());
            }
            if inner.ty == crate::ast::Type::Exact {
                let value = expression(inner, context);
                return super::exact::converted(expr.ty, &value, context);
            }
            if inner.ty == crate::ast::Type::Float(crate::ast::FloatType::F64)
                && expr.ty == crate::ast::Type::Float(crate::ast::FloatType::F32)
            {
                context.narrow_float = true;
                context
                    .float_types
                    .extend([crate::ast::FloatType::F32, crate::ast::FloatType::F64]);
                return format!("suz_narrow_f32({})", expression(inner, context));
            }
            if let crate::ast::Type::Float(ty) = expr.ty {
                context.float_types.insert(ty);
            }
            format!("({})({})", expr.ty.c_name(), expression(inner, context))
        }

        Value::ArrayLength {
            ref target,
            dimension,
        } => {
            let value = expression(target, context);
            let array = context.arrays.get(target.ty.array_id().unwrap());
            if let Some(dim_ty) = array.dims[dimension] {
                format!("((void)({value}), (int32_t){})", dim_ty.count_i128())
            } else {
                let ridx = array.runtime_dim_index(dimension).unwrap();
                format!("({value}).lengths[{ridx}]")
            }
        }
        Value::ArrayDimensionGuard {
            ref name,
            ref left,
            ref right,
            location,
        } => {
            context.uses_arena = true;
            let left = expression(left, context);
            let right = expression(right, context);
            format!(
                "(({left}) == ({right}) ? (void)0 : suz_array_dimensions({}, {}, {}, {}, {left}, {right}))",
                c_string(context.file_name(location.line)),
                context.file_line(location.line),
                location.column,
                c_string(name)
            )
        }
        Value::Len(ref inner) => {
            let value = expression(inner, context);
            // 実体またはビューが保持する個数、または列挙型次元の定数個数を使う。オペランドは一度だけ評価する。
            if let Some(id) = inner.ty.array_id() {
                let array = context.arrays.get(id);
                if let Some(dim_ty) = array.first_index_type() {
                    format!("((void)({value}), (int32_t){})", dim_ty.count_i128())
                } else {
                    format!("({value}).lengths[0]")
                }
            } else if inner.ty == crate::ast::Type::Symbol {
                format!("suz_text_count({value})")
            } else {
                format!("((int32_t)({value}).scalars)")
            }
        }
        Value::Disjoint {
            ref left,
            ref right,
        } => super::arrays::disjoint(left, right, context),
        Value::Negate(ref inner) => format!("(-({}))", expression(inner, context)),
        Value::Float(bits) => {
            let crate::ast::Type::Float(ty) = expr.ty else {
                unreachable!()
            };
            context.float_types.insert(ty);
            if let Some(literal) = float_literal(bits, ty) {
                return literal;
            }
            context.float_helpers.insert(ty);
            format!("suz_{}(UINT64_C({bits}))", ty.name())
        }
        Value::Match {
            ref target,
            ref arms,
            ..
        } => {
            if arms.len() == 1 {
                return format!(
                    "((void)({}), {})",
                    expression(target, context),
                    expression(&arms[0].1, context)
                );
            }
            let index = context.temporaries.len();
            context.temporaries.push(target.ty);
            let name = format!("suz_cmp_{index}");
            let ty = target.ty;
            let target = expression(target, context);
            let mut result = String::new();
            write!(result, "({name} = {target}, ").unwrap();
            for (pattern, value) in &arms[..arms.len() - 1] {
                let condition = match_condition(ty, &name, pattern, context);
                let arm_value = expression(value, context);
                write!(result, "({condition} ? {arm_value} : ").unwrap();
            }
            result.push_str(&expression(&arms.last().unwrap().1, context));
            for _ in 0..arms.len() - 1 {
                result.push(')');
            }
            result.push(')');
            result
        }
        Value::If {
            ref branches,
            ref otherwise,
        } => {
            let mut result = String::new();
            for (condition, value) in branches {
                let cond = expression(condition, context);
                let val = expression(value, context);
                write!(result, "({cond} ? {val} : ").unwrap();
            }
            result.push_str(&expression(otherwise, context));
            for _ in 0..branches.len() {
                result.push(')');
            }
            result
        }
        Value::Truncate(ref inner) => {
            if matches!(expr.ty, crate::ast::Type::CInteger(_)) {
                return super::ffi::truncate(inner, expr.ty, context);
            }
            let crate::ast::Type::Integer(ty) = expr.ty else {
                unreachable!()
            };
            context.bit_helpers.insert(ty);
            format!(
                "suz_bits_{}((uint64_t)({}))",
                ty.name(),
                if let Some((_, value)) = super::exact::native_value(inner, context) {
                    value
                } else if inner.ty == crate::ast::Type::Exact {
                    format!("suz_exact_bits({})", expression(inner, context))
                } else {
                    expression(inner, context)
                }
            )
        }
        Value::SaturatingCast(ref inner) => ops::emit_saturating_cast(expr, inner, context),
        Value::BitNot(ref inner) => {
            let crate::ast::Type::Integer(ty) = expr.ty else {
                unreachable!()
            };
            context.bit_helpers.insert(ty);
            format!(
                "suz_bits_{}(~(uint64_t)({}))",
                ty.name(),
                expression(inner, context)
            )
        }
        Value::WrapNegate(ref inner) => {
            let crate::ast::Type::Integer(ty) = expr.ty else {
                unreachable!()
            };
            context.bit_helpers.insert(ty);
            format!(
                "suz_bits_{}(UINT64_C(0) - (uint64_t)({}))",
                ty.name(),
                expression(inner, context)
            )
        }
        Value::SaturatingNegate(ref inner) => {
            let crate::ast::Type::Integer(ty) = expr.ty else {
                unreachable!()
            };
            context.saturating_helpers.insert(("neg", ty));
            format!("suz_sat_neg_{}({})", ty.name(), expression(inner, context))
        }
        Value::Binary {
            operator,
            ref left,
            ref right,
        } => ops::emit_binary(expr, operator, left, right, context),
        Value::Bool(value) => if value { "1" } else { "0" }.into(),
        Value::Not(ref inner) => format!("(!({}))", expression(inner, context)),
        Value::Logical {
            operator,
            ref left,
            ref right,
        } => format!(
            "({} {} {})",
            expression(left, context),
            operator.symbol(),
            expression(right, context)
        ),
        Value::Comparison {
            ref methods,
            ref operators,
            ref operands,
            ..
        } => ops::emit_comparison(methods, operators, operands, context),
        Value::Local(id) => context.local(id),
        Value::Integer { value, .. } if value == i64::MIN as i128 => {
            "(-INT64_C(9223372036854775807) - INT64_C(1))".into()
        }
        Value::Integer { value, .. } if value > i64::MAX as i128 => format!("UINT64_C({value})"),
        Value::Integer { value, .. } if value > i32::MAX as i128 => format!("INT64_C({value})"),
        Value::Integer { value, .. } if value < -(i32::MAX as i128) => {
            format!("(-INT64_C({}))", -value)
        }
        Value::Integer { value, .. } => value.to_string(),
    }
}

pub(super) fn match_condition(
    ty: crate::ast::Type,
    target: &str,
    pattern: &crate::check::ir::CheckedMatchPattern,
    context: &mut ExpressionContext,
) -> String {
    use crate::ast::Type;
    use crate::check::ir::CheckedMatchPattern;
    match pattern {
        CheckedMatchPattern::Value(pat) => {
            let pat = expression(pat, context);
            equality(ty, target, &pat)
        }
        CheckedMatchPattern::Range {
            start,
            end,
            inclusive,
            omit_start,
            omit_end,
        } => {
            let lo = (!*omit_start).then(|| {
                let s = expression(start, context);
                if ty == Type::Exact {
                    format!("suz_exact_compare({target}, {s}) >= 0")
                } else {
                    format!("{target} >= {s}")
                }
            });
            let hi = (!*omit_end).then(|| {
                let e = expression(end, context);
                let op = if *inclusive { "<=" } else { "<" };
                if ty == Type::Exact {
                    format!("suz_exact_compare({target}, {e}) {op} 0")
                } else {
                    format!("{target} {op} {e}")
                }
            });
            match (lo, hi) {
                (Some(a), Some(b)) => format!("({a} && {b})"),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => "1".into(),
            }
        }
        CheckedMatchPattern::Wildcard => unreachable!("wildcard match arm is always final"),
    }
}

pub(super) fn equality(ty: crate::ast::Type, left: &str, right: &str) -> String {
    use crate::ast::Type;
    match ty {
        Type::Exact => format!("suz_exact_compare({left}, {right}) == 0"),
        Type::Text => format!("suz_text_view_equal({left}, {right})"),
        Type::Struct(id) => format!("suz_equal_{id}({left}, {right})"),
        _ => format!("{left} == {right}"),
    }
}

/// 空でない断片が`text`の埋め込み1つだけなら、その式を返す。
fn only_embed(parts: &[crate::ast::TemplatePart<CheckedExpression>]) -> Option<&CheckedExpression> {
    let mut found = None;
    for part in parts {
        match part {
            crate::ast::TemplatePart::Text(text) if text.is_empty() => {}
            crate::ast::TemplatePart::Value(value)
                if found.is_none()
                    && value.ty == crate::ast::Type::Text
                    && matches!(value.value, Value::Embed { .. }) =>
            {
                found = Some(value);
            }
            _ => return None,
        }
    }
    found
}
