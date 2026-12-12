//! 検査済みの定数式を評価し、整数・浮動小数点・文字列の値と評価失敗を求める。
//!
//! 利用元: [`crate::check::declarations`]、[`crate::check::expression`]。
//! 主な対象規則: `[const.evaluation]`。

pub(super) mod generic;
use super::ir::{CheckedExpression, CheckedHandler, IntegerOperation, Value};
use crate::ast::{FloatType, Type};
use crate::numeric::Int;
use crate::{Diagnostic, ErrorKind};

// Rustの飽和するfloatからi128への変換は値域の確認だけに使う。
mod eval;
use eval::{
    array_access, constant_bool_raw, constant_field, constant_float_raw, constant_integer_raw,
    operation_result,
};
pub(super) use eval::{float_to_integer, float_to_integer_bounds};

fn evaluate_raw(expr: &CheckedExpression) -> Option<CheckedExpression> {
    if matches!(
        expr.value,
        Value::ArrayRead { .. } | Value::ArrayView { .. }
    ) {
        return array_access(expr);
    }
    if let Value::With { target, fields } = &expr.value {
        let mut result = evaluate_raw(target)?;
        let Value::Struct { fields: saved } = &mut result.value else {
            return None;
        };
        // 差し替え前の値も含めて左辺を評価した後、記述順に初期値を評価する。
        for (index, value) in fields {
            let value = evaluate_raw(value)?;
            saved.iter_mut().find(|(field, _)| field == index)?.1 = value;
        }
        return Some(result);
    }
    if let Value::Field { target, index } = &expr.value {
        return constant_field(target, *index);
    }
    if let Value::SoaColumn {
        target,
        field_index,
        ..
    } = &expr.value
    {
        let evaluated = evaluate_raw(target)?;
        let Value::Array {
            values,
            lengths,
            repeated,
            metadata,
        } = evaluated.value
        else {
            return None;
        };
        let mut col_values = Vec::with_capacity(values.len());
        for item in values {
            let Value::Struct { fields } = item.value else {
                return None;
            };
            let (_, val) = fields.into_iter().find(|(i, _)| *i == *field_index)?;
            col_values.push(val);
        }
        return Some(CheckedExpression {
            proof: 0,
            ty: expr.ty,
            value: Value::Array {
                values: col_values,
                lengths,
                repeated,
                metadata,
            },
        });
    }
    if let Value::TextView(inner) | Value::Intern { operand: inner, .. } = &expr.value {
        let mut value = evaluate_raw(inner)?;
        value.ty = expr.ty;
        return Some(value);
    }
    if let Value::Slice { .. } = &expr.value {
        return slice_value(expr);
    }
    let value = match expr.ty {
        Type::Unresolved | Type::StaticOf(_) => {
            unreachable!("unresolved type escaped parsing")
        }
        Type::StaticFunction(_) | Type::Function(_) | Type::Interrupt(..) => match expr.value {
            Value::Function { .. } | Value::Nil => expr.value.clone(),
            _ => return None,
        },
        Type::ArrayRef { mutable: false, .. } => match &expr.value {
            Value::Nil => Value::Nil,
            Value::Embed { .. } => expr.value.clone(),
            Value::Cast(inner) => {
                let mut value = evaluate_raw(inner)?;
                value.ty = expr.ty;
                return Some(value);
            }
            Value::Array {
                metadata,
                values,
                lengths,
                repeated,
            } => {
                let mut evaluated: Vec<_> =
                    values.iter().map(evaluate_raw).collect::<Option<_>>()?;
                let mut metadata = metadata.clone();
                if !metadata.slots.is_empty() {
                    let mut ordered = vec![None; evaluated.len()];
                    for (value, &slot) in evaluated.into_iter().zip(&metadata.slots) {
                        ordered[slot] = Some(value);
                    }
                    evaluated = ordered.into_iter().map(Option::unwrap).collect();
                    metadata.slots.clear();
                }
                Value::Array {
                    metadata,
                    values: evaluated,
                    lengths: lengths.iter().map(evaluate_raw).collect::<Option<_>>()?,
                    repeated: *repeated,
                }
            }
            _ => return None,
        },
        Type::ArrayRef {
            mutable: true,
            nilable: true,
            ..
        } => match &expr.value {
            Value::Nil => Value::Nil,
            Value::Cast(inner) => {
                let mut value = evaluate_raw(inner)?;
                value.ty = expr.ty;
                return Some(value);
            }
            _ => return None,
        },
        Type::Pointer { .. } if expr.ty.is_nilable() => match &expr.value {
            Value::Nil => Value::Nil,
            Value::Cast(inner) => {
                let mut value = evaluate_raw(inner)?;
                value.ty = expr.ty;
                return Some(value);
            }
            _ => return None,
        },
        Type::ArrayRef { .. }
        | Type::Array(_)
        | Type::Pointer { .. }
        | Type::CPointer
        | Type::CInteger(_)
        | Type::Application(_)
        | Type::StaticShape(_)
        | Type::InterruptShape(..)
        | Type::CData(_)
        | Type::Atomic(_)
        | Type::Knob(_)
        | Type::Shape(_)
        | Type::Parameter(_)
        | Type::GenericInt
        | Type::GenericFloat
        | Type::Numeric(_) => {
            return None;
        }
        Type::Symbol | Type::Text => match &expr.value {
            Value::Text { .. } | Value::Embed { .. } => expr.value.clone(),
            Value::Template {
                constant: Some(text),
                parts,
                ..
            } => {
                // 埋め込みだけのテンプレートは、内容を複製せず埋め込みの値として評価する。
                let mut values = parts.iter().filter(
                    |part| !matches!(part, crate::ast::TemplatePart::Text(text) if text.is_empty()),
                );
                if let (Some(crate::ast::TemplatePart::Value(value)), None) =
                    (values.next(), values.next())
                    && let Some(evaluated) = evaluate(value).ok().flatten()
                    && let Value::Embed { text: true, .. } = evaluated.value
                {
                    evaluated.value
                } else {
                    Value::Text {
                        text: text.to_string(),
                    }
                }
            }
            _ => return None,
        },
        Type::Struct(_) => {
            if let Value::CheckedCast {
                constant_struct,
                fallback,
                ..
            } = &expr.value
            {
                return constant_struct
                    .as_deref()
                    .cloned()
                    .or_else(|| evaluate_raw(fallback));
            }
            let Value::Struct { fields } = &expr.value else {
                return None;
            };
            Value::Struct {
                fields: fields
                    .iter()
                    .map(|(index, value)| Some((*index, evaluate_raw(value)?)))
                    .collect::<Option<_>>()?,
            }
        }
        Type::Exact => {
            let Value::Exact(e) = &expr.value else {
                return None;
            };
            let n = super::exact::evaluate(e)?.ok()?;
            Value::Exact(Box::new(super::exact::Exact {
                domains: None,
                arithmetic: false,
                kind: super::exact::ExactKind::Literal(n),
                range: Some(crate::numeric::Range::point(n)),
                location: e.location,
                proven_nonzero: n != crate::numeric::Int::ZERO,
            }))
        }
        Type::Void => return None,
        Type::Integer(_) | Type::Range(_) | Type::Enum(_) | Type::Char => Value::Integer {
            value: constant_integer_raw(expr)?,
            minus: None,
        },
        Type::Float(ty) => {
            let value = constant_float_raw(expr)?;
            Value::Float(match ty {
                FloatType::F32 => u64::from((value as f32).to_bits()),
                FloatType::F64 => value.to_bits(),
            })
        }
        Type::Bool => Value::Bool(constant_bool_raw(expr)?),
    };
    Some(CheckedExpression {
        proof: 0,
        ty: expr.ty,
        value,
    })
}

// 文法と型は選択されないオペランドも検査する。以下の評価は選択された経路だけをたどり、
// 最初に失敗した演算を報告する。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ConstantKind {
    Nonconstant,
    Scalar,
    Generic,
}

// 定数性と型への依存を同時に分類する。通常の定数評価では各ノードを一度だけ訪問し、
// 汎用型を調べるための再走査をしない。
fn constant_kind(expr: &CheckedExpression) -> ConstantKind {
    let mut kind = if expr.ty.symbolic() || expr.value.symbolic_range() {
        ConstantKind::Generic
    } else {
        ConstantKind::Scalar
    };
    let admitted = expr.value.visit_constant_children(&mut |child| {
        if kind == ConstantKind::Nonconstant {
            return;
        }
        match constant_kind(child) {
            ConstantKind::Nonconstant => kind = ConstantKind::Nonconstant,
            ConstantKind::Generic => kind = ConstantKind::Generic,
            ConstantKind::Scalar => {}
        }
    });
    if admitted {
        kind
    } else {
        ConstantKind::Nonconstant
    }
}

pub(super) fn is_constant(expr: &CheckedExpression) -> bool {
    constant_kind(expr) != ConstantKind::Nonconstant
}

// 結果の型・値域または定数の部分式を通じて、値は汎用型に依存する。途中の具体型への変換では依存は消えない。
// 型・値域の直接検査は、引数やそれを含む正確な整数式などの非定数にも適用する。
// constant_kindは、型が代入に依存していても、これらを意図的にNonconstantへ分類する。
pub(super) fn depends_on_generic(expr: &CheckedExpression) -> bool {
    expr.ty.symbolic()
        || expr.value.symbolic_range()
        || constant_kind(expr) == ConstantKind::Generic
}

fn cast_succeeds(operand: &CheckedExpression, target: Type, kind: crate::ast::CastKind) -> bool {
    if operand.ty == Type::Exact {
        return super::exact::constant(operand).is_some_and(|n| {
            if matches!(target, Type::Float(_)) {
                return true;
            }
            crate::numeric::Range::point(n).fits_type(target)
        });
    }

    if operand.ty.is_text() {
        return text_cast(operand, target, kind).is_some();
    }
    if operand.ty.integer_bounds().is_some() && target.integer_bounds().is_some() {
        let value = constant_integer_raw(operand).unwrap();
        return crate::numeric::Range::point(Int::from_i128(value)).fits_type(target);
    }
    match (operand.ty, target) {
        (Type::Float(_), Type::Integer(_) | Type::Range(_)) => {
            let value = constant_float_raw(operand).unwrap();
            if kind == crate::ast::CastKind::Saturating {
                !value.is_nan()
            } else {
                let (min, max) = target.integer_bounds().unwrap();
                float_to_integer_bounds(value, min, max).is_some()
            }
        }
        (Type::Float(_), Type::Float(FloatType::F32)) => {
            let value = constant_float_raw(operand).unwrap();
            !value.is_finite() || (value as f32).is_finite()
        }
        _ => true,
    }
}

// 演算失敗のハンドラーは、格納済みオペランド内の失敗を捕捉しない。
// 正確な整数式が既に失敗していれば、それ以上たどらない。
fn validate_exact_leaves(e: &super::exact::Exact) -> Result<(), Diagnostic> {
    use super::exact::ExactKind;
    match &e.kind {
        ExactKind::Leaf(v) => validate_evaluation(v)?,
        ExactKind::Negate(v) => validate_exact_leaves(v)?,
        ExactKind::Binary(_, a, b) => {
            validate_exact_leaves(a)?;
            if !matches!(super::exact::evaluate(a), Some(Err(_))) {
                validate_exact_leaves(b)?;
            }
        }
        ExactKind::Literal(_) => {}
    }
    Ok(())
}

fn validate_evaluation(expr: &CheckedExpression) -> Result<(), Diagnostic> {
    if let Value::Exact(e)
    | Value::IntegerArithmetic {
        operation: IntegerOperation::Exact(e),
        ..
    } = &expr.value
    {
        validate_exact_leaves(e)?;
        let failed = match super::exact::evaluate(e) {
            Some(Err(l)) => Some(l),
            Some(Ok(n)) => {
                if let Some((lo, hi)) = expr.ty.integer_bounds() {
                    (!crate::numeric::Range::point(n).contained(lo, hi)).then_some(e.location)
                } else {
                    None
                }
            }
            None => None,
        };
        if let Some(location) = failed {
            if let Value::IntegerArithmetic {
                handler: Some(CheckedHandler::Value(v)),
                ..
            } = &expr.value
            {
                return validate_evaluation(v);
            }
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.evaluation", "constant integer arithmetic failed"),
            ));
        }
        return Ok(());
    }

    match &expr.value {
        Value::Len(inner) | Value::TextView(inner) | Value::Intern { operand: inner, .. } => {
            validate_evaluation(inner)?
        }
        Value::Slice {
            target,
            start,
            end,
            handler,
            ..
        } => {
            validate_evaluation(target)?;
            for bound in [start, end].into_iter().flatten() {
                validate_evaluation(bound)?;
            }
            if slice_result(expr).is_none()
                && let Some(CheckedHandler::Value(value)) = handler
            {
                validate_evaluation(value)?;
            }
        }
        Value::Template { parts, .. } => {
            for part in parts {
                if let crate::ast::TemplatePart::Value(value) = part {
                    validate_evaluation(value)?;
                }
            }
        }
        Value::With { target, fields } => {
            validate_evaluation(target)?;
            for (_, value) in fields {
                validate_evaluation(value)?;
            }
        }
        Value::Struct { fields } => {
            for (_, value) in fields {
                validate_evaluation(value)?;
            }
        }
        Value::Field { target, .. } => validate_evaluation(target)?,
        Value::IntegerArithmetic {
            operation,
            location,
            handler,
        } => {
            for operand in operation.operands() {
                validate_evaluation(operand)?;
            }
            let Type::Integer(ty) = expr.ty else {
                unreachable!()
            };
            if operation_result(operation, ty).is_none() {
                if let Some(CheckedHandler::Value(fallback)) = handler {
                    return validate_evaluation(fallback);
                }
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("const.evaluation", "constant integer arithmetic failed"),
                ));
            }
        }
        Value::Cast(inner)
        | Value::Negate(inner)
        | Value::Truncate(inner)
        | Value::SaturatingCast(inner)
        | Value::BitNot(inner)
        | Value::WrapNegate(inner)
        | Value::SaturatingNegate(inner)
        | Value::Not(inner) => validate_evaluation(inner)?,
        Value::CheckedCast {
            operand,
            fallback,
            kind,
            ..
        } => {
            validate_evaluation(operand)?;
            let succeeds = if matches!(expr.ty, Type::Struct(_)) {
                let Value::CheckedCast {
                    constant_struct, ..
                } = &expr.value
                else {
                    unreachable!()
                };
                constant_struct.is_some()
            } else {
                cast_succeeds(operand, expr.ty, *kind)
            };
            if !succeeds {
                validate_evaluation(fallback)?;
            }
        }
        Value::Binary { left, right, .. } => {
            validate_evaluation(left)?;
            validate_evaluation(right)?;
        }
        Value::Logical {
            operator,
            left,
            right,
        } => {
            validate_evaluation(left)?;
            let left = constant_bool_raw(left).unwrap();
            if matches!(operator, crate::ast::LogicalOperator::And) == left {
                validate_evaluation(right)?;
            }
        }
        Value::Comparison {
            operators,
            operands,
            ..
        } => {
            validate_evaluation(&operands[0])?;
            for (operator, pair) in operators.iter().zip(operands.windows(2)) {
                validate_evaluation(&pair[1])?;
                let pair = CheckedExpression {
                    proof: 0,
                    ty: Type::Bool,
                    value: Value::Comparison {
                        locations: Vec::new(),
                        methods: Vec::new(),
                        operators: vec![*operator],
                        operands: pair.to_vec(),
                    },
                };
                if constant_bool_raw(&pair) == Some(false) {
                    break;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn evaluate(expr: &CheckedExpression) -> Result<Option<CheckedExpression>, Diagnostic> {
    // 記号的な定数は通常の評価前に具体化する。結果が具体型でも、子に記号的な値がある場合を含む。
    if constant_kind(expr) != ConstantKind::Scalar {
        return Ok(None);
    }
    validate_evaluation(expr)?;
    Ok(evaluate_raw(expr))
}

pub(super) fn constant_integer(expr: &CheckedExpression) -> Result<Option<i128>, Diagnostic> {
    Ok(evaluate(expr)?.and_then(|value| constant_integer_raw(&value)))
}
pub(super) fn constant_float(expr: &CheckedExpression) -> Result<Option<f64>, Diagnostic> {
    Ok(evaluate(expr)?.and_then(|value| constant_float_raw(&value)))
}

fn text_cast(
    operand: &CheckedExpression,
    target: Type,
    kind: crate::ast::CastKind,
) -> Option<CheckedExpression> {
    let value = evaluate_raw(operand)?.value;
    super::text_parse::parse(&value.constant_text()?, target, kind)
}

fn slice_result(expr: &CheckedExpression) -> Option<CheckedExpression> {
    let Value::Slice {
        target,
        start,
        end,
        index,
        ..
    } = &expr.value
    else {
        unreachable!()
    };
    let target = evaluate_raw(target)?.value;
    let text = target.constant_text()?;
    let positions: Vec<_> = text
        .char_indices()
        .map(|(pos, _)| pos)
        .chain(std::iter::once(text.len()))
        .collect();
    let bound = |value: &Option<Box<CheckedExpression>>, default: usize| -> Option<usize> {
        match value {
            Some(value) => usize::try_from(constant_integer_raw(value)?).ok(),
            None => Some(default),
        }
    };
    let first = bound(start, 0)?;
    let value = if *index {
        let byte = *positions.get(first)?;
        Value::Integer {
            value: i128::from(text[byte..].chars().next()? as u32),
            minus: None,
        }
    } else {
        let last = bound(end, positions.len() - 1)?;
        if first > last {
            return None;
        }
        Value::Text {
            text: text[*positions.get(first)?..*positions.get(last)?].to_owned(),
        }
    };
    Some(CheckedExpression {
        proof: 0,
        ty: expr.ty,
        value,
    })
}
fn slice_value(expr: &CheckedExpression) -> Option<CheckedExpression> {
    slice_result(expr).or_else(|| {
        let Value::Slice {
            handler: Some(CheckedHandler::Value(value)),
            ..
        } = &expr.value
        else {
            return None;
        };
        evaluate_raw(value)
    })
}
