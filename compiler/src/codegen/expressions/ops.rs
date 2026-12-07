//! 飽和キャスト・二項演算・比較連鎖のC23コード生成を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[expr.as-sat]`、`[arith.exact]`、`[conv.compare]`。
use super::{equality, expression, unordered_read};
use crate::{
    ast::{BinaryOperator, ComparisonOperator},
    check::{CheckedExpression, Value},
    codegen::ExpressionContext,
};
use std::fmt::Write;

pub(super) fn emit_saturating_cast(
    expr: &CheckedExpression,
    inner: &CheckedExpression,
    context: &mut ExpressionContext,
) -> String {
    use crate::ast::Type;
    if matches!(expr.ty, Type::CInteger(_)) || matches!(inner.ty, Type::CInteger(_)) {
        return super::super::ffi::saturating_cast(inner, expr.ty, context);
    }
    let (to, to_min, to_max) = match expr.ty {
        Type::Integer(to) => {
            let (lo, hi) = to.bounds();
            (to, lo, hi)
        }
        Type::Range(r) => {
            let (lo, hi) = r.bounds();
            (r.base, lo, hi)
        }
        _ => unreachable!(),
    };
    let c_to = to.c_name();
    let to_signed = to.bounds().0 < 0;
    let c_bound = |v: i128| {
        if !to_signed {
            format!("({c_to})UINT64_C({})", v as u64)
        } else if v == i64::MIN as i128 {
            format!("({c_to})INT64_MIN")
        } else {
            format!("({c_to})INT64_C({v})")
        }
    };
    let min_expr = c_bound(to_min);
    let max_expr = c_bound(to_max);
    let native_ty = super::super::exact::native_type(inner);
    if inner.ty == Type::Exact && native_ty.is_none() {
        let id = context.temporaries.len();
        context.temporaries.push(Type::Exact);
        let val = expression(inner, context);
        let neg_branch = if to_min >= 0 {
            min_expr.clone()
        } else {
            let abs_min = to_min.unsigned_abs();
            if to_max < 0 {
                let abs_max = to_max.unsigned_abs();
                format!(
                    "(suz_cmp_{id}.magnitude >= {abs_min}ULL ? {min_expr} : (suz_cmp_{id}.magnitude <= {abs_max}ULL ? {max_expr} : ({c_to})-(int64_t)suz_cmp_{id}.magnitude))"
                )
            } else {
                format!(
                    "(suz_cmp_{id}.magnitude >= {abs_min}ULL ? {min_expr} : ({c_to})-(int64_t)suz_cmp_{id}.magnitude)"
                )
            }
        };
        let pos_branch = if to_max < 0 {
            max_expr.clone()
        } else if to_min > 0 {
            format!(
                "(suz_cmp_{id}.magnitude <= {}ULL ? {min_expr} : (suz_cmp_{id}.magnitude >= {}ULL ? {max_expr} : ({c_to})suz_cmp_{id}.magnitude))",
                to_min as u64, to_max as u64
            )
        } else {
            format!(
                "(suz_cmp_{id}.magnitude >= {}ULL ? {max_expr} : ({c_to})suz_cmp_{id}.magnitude)",
                to_max as u64
            )
        };
        return format!(
            "(suz_cmp_{id} = {val}, suz_cmp_{id}.negative ? {neg_branch} : {pos_branch})"
        );
    }
    let inner_ty = native_ty.unwrap_or(inner.ty);
    if let Type::Float(from) = inner_ty {
        context.float_types.insert(from);
        context.float_sat_casts.insert((from, to));
        let base_sat = format!(
            "suz_sat_f2i_{}_{}({}, ({c_to})0)",
            from.name(),
            to.name(),
            expression(inner, context)
        );
        if matches!(expr.ty, Type::Range(_)) {
            let (base_min, base_max) = to.bounds();
            if to_min > base_min || to_max < base_max {
                let id = context.temporaries.len();
                context.temporaries.push(Type::Integer(to));
                let local = format!("suz_cmp_{id}");
                let mut body = local.clone();
                if to_max < base_max {
                    body = format!("({local} > {max_expr} ? {max_expr} : {body})");
                }
                if to_min > base_min {
                    body = format!("({local} < {min_expr} ? {min_expr} : {body})");
                }
                return format!("({local} = {base_sat}, {body})");
            }
        }
        return base_sat;
    }
    let (from_min, from_max) = inner_ty.integer_bounds().unwrap();
    let from_signed = inner_ty.integer_storage().unwrap().c_signed();
    if from_min >= to_min && from_max <= to_max {
        let val = if let Some(ty) = native_ty {
            super::super::exact::emit_native(inner, ty, context)
        } else {
            expression(inner, context)
        };
        return format!("({c_to})({val})");
    }
    let id = context.temporaries.len();
    context.temporaries.push(inner_ty);
    let val = if let Some(ty) = native_ty {
        super::super::exact::emit_native(inner, ty, context)
    } else {
        expression(inner, context)
    };
    let local = format!("suz_cmp_{id}");
    let mut body = format!("({c_to}){local}");
    if from_max > to_max {
        let prefix = if from_signed { "INT64_C" } else { "UINT64_C" };
        let hi_cmp = if to_max == i64::MIN as i128 {
            "INT64_MIN".into()
        } else {
            format!("{prefix}({to_max})")
        };
        body = format!("({local} > {hi_cmp} ? {max_expr} : {body})");
    }
    if from_min < to_min {
        let prefix = if from_signed { "INT64_C" } else { "UINT64_C" };
        let lo_cmp = if to_min == i64::MIN as i128 {
            "INT64_MIN".into()
        } else {
            format!("{prefix}({to_min})")
        };
        body = format!("({local} < {lo_cmp} ? {min_expr} : {body})");
    }
    format!("({local} = {val}, {body})")
}

pub(super) fn emit_binary(
    expr: &CheckedExpression,
    operator: BinaryOperator,
    left: &CheckedExpression,
    right: &CheckedExpression,
    context: &mut ExpressionContext,
) -> String {
    if expr.ty.is_float() && unordered_read(left, context) && unordered_read(right, context) {
        let crate::ast::Type::Float(ty) = expr.ty else {
            unreachable!()
        };
        return match operator {
            crate::ast::BinaryOperator::Remainder => {
                context.uses_float_rem = true;
                let fmod_fn = match ty {
                    crate::ast::FloatType::F32 => "fmodf",
                    crate::ast::FloatType::F64 => "fmod",
                };
                format!(
                    "{fmod_fn}(({}), ({}))",
                    expression(left, context),
                    expression(right, context)
                )
            }
            crate::ast::BinaryOperator::EuclideanRemainder => {
                context.float_euclid.insert(ty);
                format!(
                    "suz_euclid_{}(({}), ({}))",
                    ty.name(),
                    expression(left, context),
                    expression(right, context)
                )
            }
            _ => format!(
                "({})(({}) {} ({}))",
                expr.ty.c_name(),
                expression(left, context),
                operator.c_symbol(),
                expression(right, context)
            ),
        };
    }
    let right_native = super::super::exact::native_type(right);
    let right_ty = right_native.unwrap_or(right.ty);
    let index = context.temporaries.len();
    context.temporaries.extend([left.ty, right_ty]);
    let right_is_exact = right_ty == crate::ast::Type::Exact;
    let left = expression(left, context);
    let right = if let Some(ty) = right_native {
        super::super::exact::emit_native(right, ty, context)
    } else {
        expression(right, context)
    };
    let result = match expr.ty {
        crate::ast::Type::Integer(ty) => {
            use crate::ast::BinaryOperator;
            let bits = ty.bits();
            let shift_mask = bits - 1;
            let shift_count = if right_is_exact {
                format!("(suz_exact_bits(suz_cmp_{}) & {shift_mask})", index + 1)
            } else {
                format!("((uint64_t)suz_cmp_{} & {shift_mask})", index + 1)
            };
            match operator {
                BinaryOperator::WrapShiftLeft => {
                    context.bit_helpers.insert(ty);
                    format!(
                        "suz_bits_{}((uint64_t)suz_cmp_{index} << {shift_count})",
                        ty.name()
                    )
                }
                BinaryOperator::WrapShiftRight => {
                    if ty.bounds().0 < 0 {
                        format!(
                            "(suz_cmp_{index} < 0 ? ({})(-INT64_C(1) - (int64_t)((uint64_t)(-(int64_t)(suz_cmp_{index} + 1)) >> {shift_count})) : ({})((uint64_t)(int64_t)suz_cmp_{index} >> {shift_count}))",
                            ty.c_name(),
                            ty.c_name(),
                        )
                    } else {
                        context.bit_helpers.insert(ty);
                        format!(
                            "suz_bits_{}((uint64_t)suz_cmp_{index} >> {shift_count})",
                            ty.name()
                        )
                    }
                }
                BinaryOperator::WrapLogicalShiftRight => {
                    context.bit_helpers.insert(ty);
                    let value_mask = u64::MAX >> (64 - bits);
                    format!(
                        "suz_bits_{}(((uint64_t)suz_cmp_{index} & UINT64_C({value_mask})) >> {shift_count})",
                        ty.name()
                    )
                }
                BinaryOperator::SaturatingAdd => {
                    context.saturating_helpers.insert(("add", ty));
                    format!(
                        "suz_sat_add_{}(suz_cmp_{index}, suz_cmp_{})",
                        ty.name(),
                        index + 1
                    )
                }
                BinaryOperator::SaturatingSubtract => {
                    context.saturating_helpers.insert(("sub", ty));
                    format!(
                        "suz_sat_sub_{}(suz_cmp_{index}, suz_cmp_{})",
                        ty.name(),
                        index + 1
                    )
                }
                BinaryOperator::SaturatingMultiply => {
                    context.saturating_helpers.insert(("mul", ty));
                    format!(
                        "suz_sat_mul_{}(suz_cmp_{index}, suz_cmp_{})",
                        ty.name(),
                        index + 1
                    )
                }
                BinaryOperator::SaturatingShiftLeft => {
                    context.saturating_helpers.insert(("shl", ty));
                    format!(
                        "suz_sat_shl_{}(suz_cmp_{index}, (uint64_t)suz_cmp_{})",
                        ty.name(),
                        index + 1
                    )
                }
                _ => {
                    context.bit_helpers.insert(ty);
                    format!(
                        "suz_bits_{}((uint64_t)suz_cmp_{index} {} (uint64_t)suz_cmp_{})",
                        ty.name(),
                        operator.c_symbol(),
                        index + 1
                    )
                }
            }
        }
        crate::ast::Type::Float(ty) => match operator {
            crate::ast::BinaryOperator::Remainder => {
                context.uses_float_rem = true;
                let fmod_fn = match ty {
                    crate::ast::FloatType::F32 => "fmodf",
                    crate::ast::FloatType::F64 => "fmod",
                };
                format!("{fmod_fn}(suz_cmp_{index}, suz_cmp_{})", index + 1)
            }
            crate::ast::BinaryOperator::EuclideanRemainder => {
                context.float_euclid.insert(ty);
                format!(
                    "suz_euclid_{}(suz_cmp_{index}, suz_cmp_{})",
                    ty.name(),
                    index + 1
                )
            }
            _ => format!(
                "({})(suz_cmp_{index} {} suz_cmp_{})",
                ty.c_name(),
                operator.c_symbol(),
                index + 1
            ),
        },
        _ => unreachable!(),
    };
    format!(
        "(suz_cmp_{index} = {left}, suz_cmp_{} = {right}, {result})",
        index + 1
    )
}

pub(super) fn emit_comparison(
    methods: &[Option<usize>],
    operators: &[ComparisonOperator],
    operands: &[CheckedExpression],
    context: &mut ExpressionContext,
) -> String {
    use crate::ast::{IntegerType, Type};
    let operands: Vec<_> = operands
        .iter()
        .map(|operand| {
            if let Value::Exact(e) = &operand.value
                && let crate::check::exact::ExactKind::Literal(n) = &e.kind
                && let Some(value) = n.to_i128()
            {
                let ty = if i64::try_from(value).is_ok() {
                    Some(IntegerType::I64)
                } else if u64::try_from(value).is_ok() {
                    Some(IntegerType::U64)
                } else {
                    None
                };
                if let Some(ty) = ty {
                    return CheckedExpression {
                        proof: 0,
                        ty: Type::Integer(ty),
                        value: Value::Integer { value, minus: None },
                    };
                }
            }
            operand.clone()
        })
        .collect();
    // 宣言には評価の副作用がない。代入は式の中に残し、論理演算の短絡評価とループの再評価を保つ。
    // 演算子メソッドへポインタ渡しする不変の構造体は一時変数へコピーせず、直接アドレスを渡す。
    let pointer_struct: Vec<bool> = operands
        .iter()
        .map(|operand| super::super::functions::pass_struct_by_pointer(operand.ty, context))
        .collect();
    let direct_struct: Vec<bool> = operands
        .iter()
        .enumerate()
        .map(|(index, operand)| {
            if !pointer_struct[index]
                || !super::super::functions::immutable_struct_place(operand, context)
            {
                return false;
            }
            let left_method = index == 0 || methods.get(index - 1).is_some_and(Option::is_some);
            let right_method =
                index >= operators.len() || methods.get(index).is_some_and(Option::is_some);
            left_method && right_method
        })
        .collect();
    let native_types: Vec<_> = operands
        .iter()
        .map(super::super::exact::native_type)
        .collect();
    let operand_types: Vec<_> = operands
        .iter()
        .enumerate()
        .map(|(i, operand)| native_types[i].unwrap_or(operand.ty))
        .collect();
    let names: Vec<_> = operands
        .iter()
        .enumerate()
        .map(|(i, _)| {
            if direct_struct[i] {
                String::new()
            } else {
                let index = context.temporaries.len();
                context.temporaries.push(operand_types[i]);
                format!("suz_cmp_{index}")
            }
        })
        .collect();
    let values: Vec<_> = operands
        .iter()
        .enumerate()
        .map(|(i, operand)| {
            if let Some(ty) = native_types[i] {
                super::super::exact::emit_native(operand, ty, context)
            } else {
                expression(operand, context)
            }
        })
        .collect();
    let method_argument = |i: usize| -> String {
        if direct_struct[i] {
            format!("&({})", values[i])
        } else if pointer_struct[i] {
            format!("&{}", names[i])
        } else {
            names[i].clone()
        }
    };
    let mut compare = |index: usize| {
        if let Some(Some(id)) = methods.get(index) {
            return format!(
                "suz_fn_{id}({}, {})",
                method_argument(index),
                method_argument(index + 1)
            );
        }
        let ty = operand_types[index];
        let unsigned = ty.integer_storage().is_some_and(|ty| ty.bounds().0 == 0);
        let text = ty.is_text();
        let view = ty == Type::Text;
        let floating = matches!(ty, Type::Float(_));
        let structure = if let Type::Struct(id) = ty {
            context.struct_equals.insert(id);
            Some(id)
        } else {
            None
        };
        if !floating
            && !text
            && structure.is_none()
            && !matches!(
                ty,
                Type::Integer(_) | Type::Range(_) | Type::Exact | Type::CInteger(_)
            )
        {
            context.helpers.insert(unsigned);
        }

        if let Some(id) = structure {
            return format!(
                "{}suz_equal_{id}({}, {})",
                if matches!(operators[index], crate::ast::ComparisonOperator::NotEqual) {
                    "!"
                } else {
                    ""
                },
                names[index],
                names[index + 1]
            );
        }
        if text {
            if operators[index].is_equality() {
                let equal = equality(ty, &names[index], &names[index + 1]);
                return if matches!(operators[index], crate::ast::ComparisonOperator::NotEqual) {
                    format!("!({equal})")
                } else {
                    equal
                };
            }
            let function = if view {
                "suz_text_view_compare"
            } else {
                "suz_text_compare"
            };
            return format!(
                "{function}({}, {}) {} 0",
                names[index],
                names[index + 1],
                operators[index].symbol()
            );
        }
        if matches!(
            ty,
            Type::Exact | Type::Integer(_) | Type::Range(_) | Type::Float(_)
        ) {
            return super::super::exact::compare(
                ty,
                &names[index],
                operand_types[index + 1],
                &names[index + 1],
                operators[index],
            );
        }
        if matches!(ty, Type::CInteger(_)) {
            // 同じC型同士なので、その型の符号と幅のまま比較する。
            // int64_tの比較ヘルパーへ渡すとsize_tなどの上半分を負数にしてしまう。
            return format!(
                "{} {} {}",
                names[index],
                operators[index].symbol(),
                names[index + 1]
            );
        }
        format!(
            "suz_compare_{}({}, {}) {} 0",
            if unsigned { "unsigned" } else { "signed" },
            names[index],
            names[index + 1],
            operators[index].symbol()
        )
    };
    let mut first = Vec::new();
    if !direct_struct[0] {
        first.push(format!("{} = {}", names[0], values[0]));
    }
    if !direct_struct[1] {
        first.push(format!("{} = {}", names[1], values[1]));
    }
    first.push(compare(0));
    let mut result = format!("({}", first.join(", "));
    for index in 1..operators.len() {
        if direct_struct[index + 1] {
            write!(result, " && ({})", compare(index)).unwrap();
        } else {
            write!(
                result,
                " && ({} = {}, {})",
                names[index + 1],
                values[index + 1],
                compare(index)
            )
            .unwrap();
        }
    }
    result.push(')');
    result
}
