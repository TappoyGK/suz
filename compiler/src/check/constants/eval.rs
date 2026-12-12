//! 定数の整数・浮動小数点・真偽値・構造体・配列アクセスの評価を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[const.evaluation]`。
use super::super::ir::{CheckedExpression, CheckedHandler, IntegerOperation, Value};
use super::{evaluate_raw, slice_value, text_cast};
use crate::{
    ast::{BinaryOperator, FloatType, IntegerType, Type},
    numeric::Int,
};

// Suzのすべての整数型の値域はi128の範囲の内側に収まる。
pub(in crate::check) fn float_to_integer_bounds(value: f64, min: i128, max: i128) -> Option<i128> {
    let integer = value.trunc() as i128;
    (value.is_finite() && (min..=max).contains(&integer)).then_some(integer)
}

pub(in crate::check) fn float_to_integer(value: f64, ty: IntegerType) -> Option<i128> {
    let (min, max) = ty.bounds();
    float_to_integer_bounds(value, min, max)
}

pub(in crate::check) fn float_to_integer_sat_bounds(value: f64, min: i128, max: i128) -> i128 {
    if value.is_nan() {
        return 0;
    }
    (value.trunc() as i128).clamp(min, max)
}

fn integer_result(operator: BinaryOperator, a: i128, b: i128, ty: IntegerType) -> Option<i128> {
    if matches!(operator, BinaryOperator::Divide | BinaryOperator::Remainder)
        && (b == 0 || (a == ty.bounds().0 && b == -1))
    {
        return None;
    }
    if matches!(operator, BinaryOperator::EuclideanRemainder) && b == 0 {
        return None;
    }
    if operator.is_shift() {
        if matches!(operator, BinaryOperator::SaturatingShiftLeft) {
            if b < 0 {
                return None;
            }
            let (min, max) = ty.bounds();
            if a == 0 || b == 0 {
                return Some(a);
            }
            if b >= i128::from(ty.bits()) {
                return Some(if a > 0 { max } else { min });
            }
            let shifted = a.checked_mul(1_i128 << b);
            return Some(match shifted {
                Some(v) => v.clamp(min, max),
                None => {
                    if a > 0 {
                        max
                    } else {
                        min
                    }
                }
            });
        }
        if !(0..i128::from(ty.bits())).contains(&b) {
            return None;
        }
    }
    let value = match operator {
        BinaryOperator::Add => a.checked_add(b),
        BinaryOperator::Subtract => a.checked_sub(b),
        BinaryOperator::Multiply => a.checked_mul(b),
        BinaryOperator::Divide => a.checked_div(b),
        BinaryOperator::Remainder => a.checked_rem(b),
        BinaryOperator::EuclideanRemainder => Int::from_i128(a)
            .rem_euclid(Int::from_i128(b))
            .and_then(Int::to_i128),
        BinaryOperator::ShiftLeft => a.checked_mul(1_i128 << b),
        BinaryOperator::ShiftRight => Some(a >> b),
        BinaryOperator::LogicalShiftRight => {
            let bits = ty.bits();
            let mask = (1_u128 << bits) - 1;
            let shifted = ((a as u128) & mask) >> (b as u32);
            let (min, max) = ty.bounds();
            let value = if min < 0 && shifted > (max as u128) {
                (shifted as i128) - (1_i128 << bits)
            } else {
                shifted as i128
            };
            Some(value)
        }
        _ => unreachable!(),
    }?;
    let (min, max) = ty.bounds();
    (min..=max).contains(&value).then_some(value)
}

pub(super) fn operation_result(operation: &IntegerOperation, ty: IntegerType) -> Option<i128> {
    match operation {
        IntegerOperation::Exact(e) => {
            let value = super::super::exact::evaluate(e)?.ok()?;
            let n = value.to_i128()?;
            let (lo, hi) = ty.bounds();
            (lo..=hi).contains(&n).then_some(n)
        }
        IntegerOperation::Binary {
            operator,
            left,
            right,
        } => integer_result(
            *operator,
            constant_integer_raw(left)?,
            constant_integer_raw(right)?,
            ty,
        ),
        IntegerOperation::Negate(operand) => {
            let value = constant_integer_raw(operand)?.checked_neg()?;
            let (min, max) = ty.bounds();
            (min..=max).contains(&value).then_some(value)
        }
        IntegerOperation::NegatedLiteral(value) => Some(*value),
    }
}

// 検査器が受理する整数の定数式を評価する。ローカル束縛と値ブロックは定数式に含めない。
pub(super) fn constant_integer_raw(expr: &CheckedExpression) -> Option<i128> {
    if expr.ty == Type::Exact {
        return super::super::exact::constant(expr)?.to_i128();
    }
    if let Value::Field { target, index } = &expr.value {
        return constant_integer_raw(&constant_field(target, *index)?);
    }
    if let Value::Slice { .. } = &expr.value {
        return constant_integer_raw(&slice_value(expr)?);
    }
    let ty = expr.ty.integer_storage()?;
    let wrap = |value: i128| {
        let (min, max) = ty.bounds();
        (value - min).rem_euclid(max - min + 1) + min
    };
    match &expr.value {
        Value::IntegerArithmetic {
            operation, handler, ..
        } => operation_result(operation, ty)
            .filter(|&v| {
                expr.ty
                    .integer_bounds()
                    .is_none_or(|(lo, hi)| v >= lo && v <= hi)
            })
            .or_else(|| match handler {
                Some(CheckedHandler::Value(fallback)) => constant_integer_raw(fallback),
                _ => None,
            }),
        Value::Integer { value, .. } => Some(*value),
        Value::Cast(inner) => match inner.ty {
            Type::Exact => super::super::exact::constant(inner)?.to_i128(),
            Type::Float(_) => {
                let (min, max) = expr.ty.integer_bounds()?;
                float_to_integer_bounds(constant_float_raw(inner)?, min, max)
            }
            _ => constant_integer_raw(inner),
        },
        Value::CheckedCast {
            operand,
            fallback,
            kind,
            ..
        } => {
            if operand.ty.is_text() {
                return text_cast(operand, expr.ty, *kind)
                    .and_then(|value| constant_integer_raw(&value))
                    .or_else(|| constant_integer_raw(fallback));
            }
            // 両辺とも定数式の文法に従っていなければならない。
            if matches!(operand.ty, Type::Float(_)) {
                let value = constant_float_raw(operand)?;
                let (min, max) = expr.ty.integer_bounds()?;
                if *kind == crate::ast::CastKind::Saturating {
                    return if value.is_nan() {
                        constant_integer_raw(fallback)
                    } else {
                        Some(float_to_integer_sat_bounds(value, min, max))
                    };
                }
                return float_to_integer_bounds(value, min, max)
                    .or_else(|| constant_integer_raw(fallback));
            }
            if operand.ty == Type::Exact {
                let value = super::super::exact::constant(operand)?;
                return if crate::numeric::Range::point(value).fits_type(expr.ty) {
                    value.to_i128()
                } else {
                    constant_integer_raw(fallback)
                };
            }
            let value = constant_integer_raw(operand)?;
            if crate::numeric::Range::point(Int::from_i128(value)).fits_type(expr.ty) {
                Some(value)
            } else {
                constant_integer_raw(fallback)
            }
        }
        Value::SaturatingCast(inner) => {
            let (min, max) = expr.ty.integer_bounds()?;
            if inner.ty == Type::Exact {
                let n = super::super::exact::constant(inner)?;
                if n < Int::from_i128(min) {
                    Some(min)
                } else if n > Int::from_i128(max) {
                    Some(max)
                } else {
                    n.to_i128()
                }
            } else if matches!(inner.ty, Type::Float(_)) {
                Some(float_to_integer_sat_bounds(
                    constant_float_raw(inner)?,
                    min,
                    max,
                ))
            } else {
                Some(constant_integer_raw(inner)?.clamp(min, max))
            }
        }
        Value::Truncate(inner) => {
            if inner.ty == Type::Exact {
                let n = super::super::exact::constant(inner)?;
                let bits = ty.bits();
                let mask = (1u128 << bits) - 1;
                let low = if n.negative {
                    0u128.wrapping_sub(n.magnitude)
                } else {
                    n.magnitude
                } & mask;
                let value = low as i128;
                Some(if ty.bounds().0 < 0 && low & (1u128 << (bits - 1)) != 0 {
                    value - (1i128 << bits)
                } else {
                    value
                })
            } else {
                Some(wrap(constant_integer_raw(inner)?))
            }
        }
        Value::Len(inner) => match evaluate_raw(inner)?.value {
            Value::Text { text } => Some(text.chars().count() as i128),
            Value::Embed {
                text: true, file, ..
            } => file.chars().map(i128::from),
            Value::Embed { start, end, .. } => Some(i128::from(end - start)),
            Value::Array { lengths, .. } => constant_integer_raw(&lengths[0]),
            _ => None,
        },
        Value::BitNot(inner) => Some(wrap(!constant_integer_raw(inner)?)),
        Value::WrapNegate(inner) => Some(wrap(-constant_integer_raw(inner)?)),
        Value::SaturatingNegate(inner) => {
            let (min, max) = ty.bounds();
            Some((-constant_integer_raw(inner)?).clamp(min, max))
        }
        Value::Binary {
            operator,
            left,
            right,
        } => {
            let left = constant_integer_raw(left)?;
            let right = constant_integer_raw(right)?;
            let (min, max) = ty.bounds();
            match operator {
                BinaryOperator::SaturatingAdd => return Some((left + right).clamp(min, max)),
                BinaryOperator::SaturatingSubtract => return Some((left - right).clamp(min, max)),
                BinaryOperator::SaturatingMultiply => {
                    return Some(match left.checked_mul(right) {
                        Some(v) => v.clamp(min, max),
                        None => {
                            if (left < 0) != (right < 0) {
                                min
                            } else {
                                max
                            }
                        }
                    });
                }
                BinaryOperator::SaturatingShiftLeft => {
                    return integer_result(BinaryOperator::SaturatingShiftLeft, left, right, ty);
                }
                _ => {}
            }
            Some(wrap(match operator {
                BinaryOperator::WrapAdd => left + right,
                BinaryOperator::WrapSubtract => left - right,
                // 整数のラップ変換の結果に影響するのは下位64ビットだけ。
                BinaryOperator::WrapMultiply => (left as u64).wrapping_mul(right as u64) as i128,
                BinaryOperator::WrapShiftLeft => {
                    let shift = (right as u64) as u32 & (ty.bits() - 1);
                    ((left as u64) << shift) as i128
                }
                BinaryOperator::WrapShiftRight => {
                    let shift = (right as u64) as u32 & (ty.bits() - 1);
                    if ty.bounds().0 < 0 {
                        left >> shift
                    } else {
                        ((left as u64) >> shift) as i128
                    }
                }
                BinaryOperator::WrapLogicalShiftRight => {
                    let shift = (right as u64) as u32 & (ty.bits() - 1);
                    let mask = (1_u128 << ty.bits()) - 1;
                    (((left as u128) & mask) >> shift) as i128
                }
                BinaryOperator::And => left & right,
                BinaryOperator::Or => left | right,
                BinaryOperator::Xor => left ^ right,
                _ => return None,
            }))
        }
        _ => None,
    }
}

fn integer_as_float(value: i128, ty: FloatType) -> f64 {
    // f64を経由した二重丸めを避け、直接f32へ変換する。
    match ty {
        FloatType::F32 => (value as f32) as f64,
        FloatType::F64 => value as f64,
    }
}

pub(super) fn constant_float_raw(expr: &CheckedExpression) -> Option<f64> {
    if let Value::Field { target, index } = &expr.value {
        return constant_float_raw(&constant_field(target, *index)?);
    }
    let Type::Float(ty) = expr.ty else {
        return None;
    };
    let value = match &expr.value {
        Value::IntegerArithmetic {
            operation: IntegerOperation::Exact(e),
            handler,
            ..
        } => match super::super::exact::evaluate(e)? {
            Ok(n) => n.float(ty == FloatType::F32),
            Err(_) => match handler {
                Some(CheckedHandler::Value(v)) => constant_float_raw(v)?,
                _ => return None,
            },
        },
        Value::Float(bits) => {
            return Some(match ty {
                FloatType::F32 => f32::from_bits(*bits as u32) as f64,
                FloatType::F64 => f64::from_bits(*bits),
            });
        }
        Value::Negate(inner) => -constant_float_raw(inner)?,
        Value::Cast(inner) => match inner.ty {
            Type::Exact => super::super::exact::constant(inner)?.float(ty == FloatType::F32),
            Type::Integer(_) => {
                let integer = constant_integer_raw(inner)?;
                return Some(integer_as_float(integer, ty));
            }
            Type::Float(_) => constant_float_raw(inner)?,
            _ => return None,
        },
        Value::CheckedCast {
            operand,
            fallback,
            kind,
            ..
        } => {
            debug_assert_eq!(*kind, crate::ast::CastKind::Checked);
            if operand.ty.is_text() {
                return text_cast(operand, expr.ty, *kind)
                    .and_then(|value| constant_float_raw(&value))
                    .or_else(|| constant_float_raw(fallback));
            }
            if operand.ty == Type::Exact {
                return Some(super::super::exact::constant(operand)?.float(ty == FloatType::F32));
            }
            if matches!(operand.ty, Type::Integer(_)) {
                let integer = constant_integer_raw(operand)?;
                return Some(integer_as_float(integer, ty));
            }
            let value = constant_float_raw(operand)?;
            if ty == FloatType::F32 && value.is_finite() && (value as f32).is_infinite() {
                constant_float_raw(fallback)?
            } else {
                value
            }
        }
        Value::Binary {
            operator,
            left,
            right,
        } => {
            let left = constant_float_raw(left)?;
            let right = constant_float_raw(right)?;
            // f32の演算はその精度で評価する。特に除算で、途中にf64の丸めを挟まない。
            match ty {
                FloatType::F32 => {
                    let (left, right) = (left as f32, right as f32);
                    return Some(match operator {
                        BinaryOperator::Add => left + right,
                        BinaryOperator::Subtract => left - right,
                        BinaryOperator::Multiply => left * right,
                        BinaryOperator::Divide => left / right,
                        BinaryOperator::Remainder => left % right,
                        BinaryOperator::EuclideanRemainder => {
                            if !right.is_finite() {
                                f32::NAN
                            } else {
                                let r = left % right;
                                let abs_b = right.abs();
                                if r < 0.0 {
                                    let adjusted = r + abs_b;
                                    if adjusted >= abs_b { 0.0 } else { adjusted }
                                } else if r == 0.0 {
                                    0.0
                                } else {
                                    r
                                }
                            }
                        }
                        _ => return None,
                    } as f64);
                }
                FloatType::F64 => match operator {
                    BinaryOperator::Add => left + right,
                    BinaryOperator::Subtract => left - right,
                    BinaryOperator::Multiply => left * right,
                    BinaryOperator::Divide => left / right,
                    BinaryOperator::Remainder => left % right,
                    BinaryOperator::EuclideanRemainder => {
                        if !right.is_finite() {
                            f64::NAN
                        } else {
                            let r = left % right;
                            let abs_b = right.abs();
                            if r < 0.0 {
                                let adjusted = r + abs_b;
                                if adjusted >= abs_b { 0.0 } else { adjusted }
                            } else if r == 0.0 {
                                0.0
                            } else {
                                r
                            }
                        }
                    }
                    _ => return None,
                },
            }
        }
        _ => return None,
    };
    Some(match ty {
        FloatType::F32 => (value as f32) as f64,
        FloatType::F64 => value,
    })
}

pub(super) fn constant_bool_raw(expr: &CheckedExpression) -> Option<bool> {
    if let Value::Field { target, index } = &expr.value {
        return constant_bool_raw(&constant_field(target, *index)?);
    }
    use crate::ast::{ComparisonOperator as Op, LogicalOperator};
    use std::cmp::Ordering::{Equal, Greater, Less};
    match &expr.value {
        Value::Bool(value) => Some(*value),
        Value::CheckedCast {
            operand,
            fallback,
            kind,
            ..
        } if operand.ty.is_text() => text_cast(operand, Type::Bool, *kind)
            .and_then(|value| constant_bool_raw(&value))
            .or_else(|| constant_bool_raw(fallback)),
        Value::Not(inner) => Some(!constant_bool_raw(inner)?),
        Value::Logical {
            operator,
            left,
            right,
        } => {
            let left = constant_bool_raw(left)?;
            Some(match operator {
                LogicalOperator::And => left && constant_bool_raw(right)?,
                LogicalOperator::Or => left || constant_bool_raw(right)?,
            })
        }
        Value::Comparison {
            operators,
            operands,
            methods,
            ..
        } => {
            if methods.iter().any(Option::is_some) {
                return None;
            }
            let mut left = evaluate_raw(operands.first()?)?;
            for (operator, operand) in operators.iter().zip(operands.iter().skip(1)) {
                let right = evaluate_raw(operand)?;
                let numeric = matches!(left.ty, Type::Integer(_) | Type::Float(_) | Type::Exact)
                    && matches!(right.ty, Type::Integer(_) | Type::Float(_) | Type::Exact);
                let order = if numeric {
                    match (left.ty, right.ty) {
                        (Type::Float(_), Type::Float(_)) => {
                            constant_float_raw(&left)?.partial_cmp(&constant_float_raw(&right)?)
                        }
                        (Type::Float(_), _) => super::super::exact::constant(&right)?
                            .compare_float(constant_float_raw(&left)?)
                            .map(|o| o.reverse()),
                        (_, Type::Float(_)) => super::super::exact::constant(&left)?
                            .compare_float(constant_float_raw(&right)?),
                        _ => Some(
                            super::super::exact::constant(&left)?
                                .cmp(&super::super::exact::constant(&right)?),
                        ),
                    }
                } else {
                    match left.ty {
                        Type::Unresolved => unreachable!("unresolved type escaped parsing"),
                        Type::StaticFunction(_) | Type::Function(_) | Type::Interrupt(..) => {
                            return None;
                        }
                        Type::ArrayRef { .. }
                        | Type::Array(_)
                        | Type::Pointer { .. }
                        | Type::CPointer
                        | Type::CInteger(_)
                        | Type::Application(_)
                        | Type::StaticOf(_)
                        | Type::StaticShape(_)
                        | Type::InterruptShape(..)
                        | Type::CData(_)
                        | Type::Atomic(_)
                        | Type::Knob(_)
                        | Type::Shape(_)
                        | Type::Parameter(_)
                        | Type::GenericInt
                        | Type::GenericFloat
                        | Type::Numeric(_) => return None,
                        Type::Symbol | Type::Text => {
                            let a = left.value.constant_text()?;
                            let b = right.value.constant_text()?;
                            Some(a.cmp(&b))
                        }
                        Type::Struct(_) => {
                            let equal = equal_structs(&left, &right)?;
                            let matches = match operator {
                                Op::Equal => equal,
                                Op::NotEqual => !equal,
                                _ => return None,
                            };
                            if !matches {
                                return Some(false);
                            }
                            left = right;
                            continue;
                        }
                        Type::Void | Type::Exact => return None,
                        Type::Integer(_) | Type::Range(_) | Type::Enum(_) | Type::Char => {
                            Some(constant_integer_raw(&left)?.cmp(&constant_integer_raw(&right)?))
                        }
                        Type::Float(_) => {
                            constant_float_raw(&left)?.partial_cmp(&constant_float_raw(&right)?)
                        }
                        Type::Bool => {
                            Some(constant_bool_raw(&left)?.cmp(&constant_bool_raw(&right)?))
                        }
                    }
                };
                let matches = match operator {
                    Op::Equal => order == Some(Equal),
                    Op::NotEqual => order != Some(Equal),
                    Op::Less => order == Some(Less),
                    Op::LessEqual => matches!(order, Some(Less | Equal)),
                    Op::Greater => order == Some(Greater),
                    Op::GreaterEqual => matches!(order, Some(Greater | Equal)),
                };
                if !matches {
                    return Some(false);
                }
                left = right;
            }
            Some(true)
        }
        _ => None,
    }
}

pub(super) fn constant_field(
    target: &CheckedExpression,
    index: usize,
) -> Option<CheckedExpression> {
    let Value::Struct { fields } = evaluate_raw(target)?.value else {
        return None;
    };
    fields
        .into_iter()
        .find(|(id, _)| *id == index)
        .map(|(_, value)| value)
}

fn equal_structs(left: &CheckedExpression, right: &CheckedExpression) -> Option<bool> {
    let (Value::Struct { fields: left }, Value::Struct { fields: right }) =
        (&left.value, &right.value)
    else {
        return None;
    };
    for (index, left) in left {
        let right = &right.iter().find(|(id, _)| id == index)?.1;
        let equal = constant_bool_raw(&CheckedExpression {
            proof: 0,
            ty: Type::Bool,
            value: Value::Comparison {
                locations: Vec::new(),
                methods: Vec::new(),
                operators: vec![crate::ast::ComparisonOperator::Equal],
                operands: vec![left.clone(), right.clone()],
            },
        })?;
        if !equal {
            return Some(false);
        }
    }
    Some(true)
}

// 連続する添字・切り出しの1段の結果。orのない途中の段の範囲外は、外側の段のorへ伝える。
enum ArrayStep {
    Value(CheckedExpression),
    OutOfRange,
}

pub(super) fn array_access(expr: &CheckedExpression) -> Option<CheckedExpression> {
    match array_step(expr)? {
        ArrayStep::Value(value) => Some(value),
        ArrayStep::OutOfRange => None,
    }
}

fn chain_target(target: &CheckedExpression) -> Option<ArrayStep> {
    if matches!(
        target.value,
        Value::ArrayRead { handler: None, .. } | Value::ArrayView { handler: None, .. }
    ) {
        array_step(target)
    } else {
        evaluate_raw(target).map(ArrayStep::Value)
    }
}

fn chain_fallback(handler: &Option<CheckedHandler>) -> Option<ArrayStep> {
    match handler {
        Some(CheckedHandler::Value(v)) => evaluate_raw(v).map(ArrayStep::Value),
        None => Some(ArrayStep::OutOfRange),
        _ => None,
    }
}

// 定数配列の部分参照を求める。反復初期化は展開せず、一つの初期値と寸法を保つ。
fn array_step(expr: &CheckedExpression) -> Option<ArrayStep> {
    if let Value::ArrayView {
        target,
        start,
        end,
        index,
        handler,
        location,
        ..
    } = &expr.value
    {
        // 対象がすでに配列の値なら、全要素を評価し直さず、取り出す範囲だけを評価する。
        let owned;
        let array = if matches!(target.value, Value::Array { .. }) {
            target.as_ref()
        } else {
            owned = match chain_target(target)? {
                ArrayStep::Value(value) => value,
                ArrayStep::OutOfRange => return chain_fallback(handler),
            };
            &owned
        };
        if let Value::Embed { .. } = &array.value {
            return embed_view(array, expr.ty, start, end, *index, *location, handler);
        }
        let Value::Array {
            metadata,
            values,
            lengths,
            repeated,
        } = &array.value
        else {
            return None;
        };
        let repeated = *repeated;
        let mut lengths = lengths
            .iter()
            .map(evaluate_raw)
            .collect::<Option<Vec<_>>>()?;
        let mut origins = metadata.origins.clone();
        let mut dim_offsets = metadata.dim_offsets.clone();
        let length = constant_integer_raw(&lengths[0])?;
        let first_offset = if *index {
            dim_offsets.first().copied().unwrap_or(0)
        } else {
            0
        };
        let first = start
            .as_ref()
            .map_or(Some(0), |v| constant_integer_raw(v))?
            .checked_sub(first_offset)?;
        let last = if *index {
            first.checked_add(1)?
        } else {
            end.as_ref()
                .map_or(Some(length), |v| constant_integer_raw(v))?
        };
        if first < 0 || last < first || last > length {
            return chain_fallback(handler);
        }
        let stride = lengths[1..].iter().try_fold(1usize, |n, v| {
            n.checked_mul(constant_integer_raw(v)? as usize)
        })?;
        let values = if repeated {
            values.as_slice()
        } else {
            values.get(first as usize * stride..last as usize * stride)?
        };
        let values = values
            .iter()
            .map(evaluate_raw)
            .collect::<Option<Vec<_>>>()?;
        if *index {
            origins.remove(0);
            lengths.remove(0);
            if !dim_offsets.is_empty() {
                dim_offsets.remove(0);
            }
        } else {
            if start.is_some() || end.is_some() {
                origins[0] = (*location, 0);
            }
            lengths[0] = CheckedExpression {
                proof: 0,
                ty: Type::Integer(IntegerType::Len),
                value: Value::Integer {
                    value: last - first,
                    minus: None,
                },
            };
        }
        let mut count = 1u64;
        let mut constant_counts = Vec::new();
        for length in lengths.iter().rev() {
            count = count.checked_mul(constant_integer_raw(length)? as u64)?;
            constant_counts.push(count);
        }
        return Some(ArrayStep::Value(CheckedExpression {
            proof: 0,
            ty: expr.ty,
            value: Value::Array {
                metadata: Box::new(super::super::ir::ArrayMetadata {
                    origins,
                    constant_counts,
                    slots: Vec::new(),
                    dim_offsets,
                }),
                values,
                lengths,
                repeated,
            },
        }));
    }
    if let Value::ArrayRead { address, handler } = &expr.value {
        let Value::ArrayElement { target, indices } = &address.value else {
            return None;
        };
        let owned;
        let array = if matches!(target.value, Value::Array { .. }) {
            target.as_ref()
        } else {
            owned = match chain_target(target)? {
                ArrayStep::Value(value) => value,
                ArrayStep::OutOfRange => return chain_fallback(handler),
            };
            &owned
        };
        if let Value::Embed {
            file, start, end, ..
        } = &array.value
        {
            let [(index, _, _)] = indices.as_slice() else {
                return None;
            };
            let index = constant_integer_raw(index)?;
            if !(0..i128::from(end - start)).contains(&index) {
                return chain_fallback(handler);
            }
            return Some(ArrayStep::Value(CheckedExpression {
                proof: 0,
                ty: expr.ty,
                value: Value::Integer {
                    value: i128::from(file.bytes()[(*start + index as u64) as usize]),
                    minus: None,
                },
            }));
        }
        let Value::Array {
            metadata,
            values,
            lengths,
            repeated,
        } = &array.value
        else {
            return None;
        };
        let mut offset = 0usize;
        for (axis, ((index, _, _), length)) in indices.iter().zip(lengths).enumerate() {
            let dim_offset = metadata.dim_offsets.get(axis).copied().unwrap_or(0);
            let index = constant_integer_raw(index)?.checked_sub(dim_offset)?;
            let length = constant_integer_raw(&evaluate_raw(length)?)?;
            if !(0..length).contains(&index) {
                return chain_fallback(handler);
            }
            offset = offset
                .checked_mul(length as usize)?
                .checked_add(index as usize)?;
        }
        return values
            .get(if *repeated { 0 } else { offset })
            .and_then(evaluate_raw)
            .map(ArrayStep::Value);
    }
    None
}

/// 埋め込んだバイト列の切り出しは、内容を複製せず範囲だけを狭める。
fn embed_view(
    array: &CheckedExpression,
    ty: Type,
    start: &Option<Box<CheckedExpression>>,
    end: &Option<Box<CheckedExpression>>,
    index: bool,
    location: crate::ast::Location,
    handler: &Option<CheckedHandler>,
) -> Option<ArrayStep> {
    let Value::Embed {
        file,
        text,
        start: from,
        end: to,
        ..
    } = &array.value
    else {
        return None;
    };
    let length = i128::from(to - from);
    let first = start
        .as_ref()
        .map_or(Some(0), |v| constant_integer_raw(v))?;
    if index {
        if !(0..length).contains(&first) {
            return chain_fallback(handler);
        }
        return Some(ArrayStep::Value(CheckedExpression {
            proof: 0,
            ty,
            value: Value::Integer {
                value: i128::from(file.bytes()[(*from + first as u64) as usize]),
                minus: None,
            },
        }));
    }
    let last = end
        .as_ref()
        .map_or(Some(length), |v| constant_integer_raw(v))?;
    if first < 0 || last < first || last > length {
        return chain_fallback(handler);
    }
    Some(ArrayStep::Value(CheckedExpression {
        proof: 0,
        ty,
        value: Value::Embed {
            file: file.clone(),
            text: *text,
            location,
            start: from + first as u64,
            end: from + last as u64,
        },
    }))
}
