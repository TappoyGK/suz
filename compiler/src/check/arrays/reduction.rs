//! 配列のリダクション（`sum`・`min`・`max`・`all`・`any`）を検査する。
//!
//! 利用元: [`crate::check::expression`]、[`crate::check::exact`]。
//! 主な対象規則: `[array.reduction]`、`[array.bulk-ops]`、`[array.bulk-mask]`、`[arith.exact]`、`[arith.width]`。

use super::{
    bounds, bulk,
    bulk_init::{self, BulkLocalsGuard, LoweredUnindexed},
    bulk_init_axes::{self, PreparedAxes},
    facts::Affine,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        ArrayReductionKind, BinaryOperator, BulkInitAxis, Expression, ExpressionKind,
        FailureHandler, IntegerType, Location, Type, arrays::ArrayIndexType,
    },
    check::{
        constants, exact, expression,
        ir::{
            BulkInput, CheckedArrayReduction, CheckedBulkInitKind, CheckedExpression,
            CheckedHandler, Value,
        },
        scope::Scope,
    },
    numeric::{Int, Range},
};

#[inline(never)]
pub(in crate::check) fn infer_type(
    kind: ArrayReductionKind,
    axes: &[BulkInitAxis],
    value: &Expression,
    scope: &Scope,
) -> Option<Type> {
    if kind.is_boolean() {
        return Some(Type::Bool);
    }
    bulk_init::infer_element_type(axes, value, scope)
}

#[inline(never)]
pub(in crate::check) fn check(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::ArrayReduction(red) = &expr.kind else {
        unreachable!("array reduction checker requires ArrayReduction")
    };
    let kind = red.kind;
    let axes = &red.axes;
    let value = &red.value;
    let fallback = &red.fallback;

    if kind.is_boolean() {
        return check_boolean(expr, kind, axes, value, scope);
    }

    // 浮動小数点か整数かを要素式の型ヒントから判定する。
    // 整数の場合は exact::check へ委譲し、[arith.exact]・[arith.store] の統一経路で検査する。
    let elem_hint = bulk_init::infer_element_type(axes, value, scope);
    let is_float = elem_hint.is_some_and(Type::is_float);
    if !is_float && elem_hint.is_none_or(Type::is_integer) {
        return exact::check(expr, expected, scope, false);
    }

    check_float_or_reject(expr, kind, axes, value, fallback.as_ref(), scope)
}

/// `exact::build` から呼ばれ、整数リダクションを `Exact` の葉として構築する。
#[inline(never)]
pub(in crate::check) fn build_exact(
    expr: &Expression,
    scope: &Scope,
) -> Result<exact::Exact, Diagnostic> {
    let ExpressionKind::ArrayReduction(red) = &expr.kind else {
        unreachable!("build_exact requires ArrayReduction")
    };
    let kind = &red.kind;
    let axes = &red.axes;
    let value = &red.value;
    let bracket_location = &red.bracket_location;
    let fallback = &red.fallback;
    let fallback_location = &red.fallback_location;

    if kind.is_boolean() {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "expr.operator-types",
                "integer arithmetic requires integer operands"
            ),
        ));
    }

    let mut guard = BulkLocalsGuard::new(scope);
    let PreparedReduction {
        init_kind,
        dims,
        lowered_rhs,
        dim_ranges,
        all_axes_nonempty,
        proof_origins,
        pre_facts,
    } = prepare_reduction(*bracket_location, axes, value, false, &mut guard, scope)?;

    scope.program_loops_used.set(true);
    let elem_result = check_numeric_element(&lowered_rhs, true, scope);
    restore_facts(pre_facts, scope);
    drop(guard);

    let element_value = elem_result?;
    check_no_return_in_element(&element_value, value.location)?;

    if matches!(element_value.ty, Type::Float(_)) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "arith.exact",
                "integer arithmetic requires an integer operand"
            ),
        ));
    }
    if element_value.ty != Type::Exact && !element_value.ty.is_integer() {
        return Err(value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.reduction",
                "{} requires an integer or floating-point element expression",
                kind.name()
            ),
        ));
    }

    let (elem_range, mut operand_ty) = match &element_value.value {
        Value::Exact(e) => (e.range, infer_exact_operand_ty(e)),
        _ => {
            let (min, max) = element_value.ty.integer_bounds().unwrap();
            let base = match element_value.ty {
                Type::Range(r) => Type::Integer(r.base),
                ty => ty,
            };
            (Some(Range::bounds(min, max)), base)
        }
    };

    let (checked_fallback, fb_range, fb_operand_ty) = if kind.is_extremum() {
        check_extremum_handler(
            *kind,
            fallback.as_ref(),
            *fallback_location,
            all_axes_nonempty,
            &proof_origins,
            &init_kind,
            &dims,
            expr.location,
            None,
            scope,
        )?
    } else {
        (None, None, None)
    };

    if let Some(fb_ty) = fb_operand_ty
        && let Some(joined) = exact::join(operand_ty, fb_ty)
    {
        operand_ty = joined;
    }

    let total_range = match kind {
        ArrayReductionKind::Sum => {
            let n_range = product_of_dim_ranges(&dim_ranges, expr.location)?;
            match elem_range {
                Some(er) => {
                    let mut r = n_range
                        .binary(BinaryOperator::Multiply, er)
                        .map_err(|_| width_error(expr.location))?
                        .ok_or_else(|| width_error(expr.location))?;
                    if !all_axes_nonempty {
                        r = Range {
                            min: r.min.min(Int::ZERO),
                            max: r.max.max(Int::ZERO),
                        };
                    }
                    if !r.fits() {
                        return Err(width_error(expr.location));
                    }
                    Some(r)
                }
                None => (!all_axes_nonempty).then_some(Range::point(Int::ZERO)),
            }
        }
        ArrayReductionKind::Min | ArrayReductionKind::Max => match (elem_range, fb_range) {
            (Some(er), Some(fr)) => {
                let r = Range {
                    min: er.min.min(fr.min),
                    max: er.max.max(fr.max),
                };
                if !r.fits() {
                    return Err(width_error(expr.location));
                }
                Some(r)
            }
            (Some(er), None) => Some(er),
            (None, Some(fr)) => (!all_axes_nonempty).then_some(fr),
            (None, None) => None,
        },
        ArrayReductionKind::All | ArrayReductionKind::Any => unreachable!(),
    };

    let acc_range = match kind {
        ArrayReductionKind::Sum => total_range,
        ArrayReductionKind::Min | ArrayReductionKind::Max => elem_range,
        _ => None,
    };
    let integer_acc_ty = Some(select_integer_acc_ty(acc_range));

    let checked = CheckedExpression {
        proof: 0,
        ty: Type::Exact,
        value: Value::ArrayReduction(Box::new(CheckedArrayReduction {
            kind: *kind,
            init_kind,
            dims,
            element_value,
            operand_ty,
            integer_acc_ty,
            all_axes_nonempty,
            fallback: checked_fallback,
            location: expr.location,
        })),
    };

    let proven_nonzero = total_range.is_some_and(|r| r.min > Int::ZERO || r.max < Int::ZERO);
    Ok(exact::Exact {
        arithmetic: true,
        kind: exact::ExactKind::Leaf(Box::new(checked)),
        range: total_range,
        domains: None,
        location: expr.location,
        proven_nonzero,
    })
}

fn check_boolean(
    expr: &Expression,
    kind: ArrayReductionKind,
    axes: &[BulkInitAxis],
    value: &Expression,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::ArrayReduction(red) = &expr.kind else {
        unreachable!()
    };
    let bracket_location = &red.bracket_location;

    let mut guard = BulkLocalsGuard::new(scope);
    let PreparedReduction {
        init_kind,
        dims,
        lowered_rhs,
        all_axes_nonempty,
        pre_facts,
        ..
    } = prepare_reduction(*bracket_location, axes, value, true, &mut guard, scope)?;

    scope.program_loops_used.set(true);
    let elem_result = expression::coerced(&lowered_rhs, Some(Type::Bool), scope);
    restore_facts(pre_facts, scope);
    drop(guard);

    let element_value = elem_result?;
    if element_value.ty != Type::Bool {
        return Err(value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.reduction",
                "{} requires a bool element expression",
                kind.name()
            ),
        ));
    }
    check_no_return_in_element(&element_value, value.location)?;

    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Bool,
        value: Value::ArrayReduction(Box::new(CheckedArrayReduction {
            kind,
            init_kind,
            dims,
            element_value,
            operand_ty: Type::Bool,
            integer_acc_ty: None,
            all_axes_nonempty,
            fallback: None,
            location: expr.location,
        })),
    })
}

fn check_float_or_reject(
    expr: &Expression,
    kind: ArrayReductionKind,
    axes: &[BulkInitAxis],
    value: &Expression,
    fallback: Option<&FailureHandler>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::ArrayReduction(red) = &expr.kind else {
        unreachable!()
    };
    let bracket_location = &red.bracket_location;
    let fallback_location = &red.fallback_location;

    let mut guard = BulkLocalsGuard::new(scope);
    let PreparedReduction {
        init_kind,
        dims,
        lowered_rhs,
        all_axes_nonempty,
        proof_origins,
        pre_facts,
        ..
    } = prepare_reduction(*bracket_location, axes, value, false, &mut guard, scope)?;

    scope.program_loops_used.set(true);
    let elem_result = check_numeric_element(&lowered_rhs, false, scope);
    restore_facts(pre_facts, scope);
    drop(guard);

    let element_value = elem_result?;
    check_no_return_in_element(&element_value, value.location)?;

    if !element_value.ty.is_float() {
        return Err(value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.reduction",
                "{} requires an integer or floating-point element expression",
                kind.name()
            ),
        ));
    }

    let float_ty = element_value.ty;
    let (checked_fallback, _, _) = if kind.is_extremum() {
        check_extremum_handler(
            kind,
            fallback,
            *fallback_location,
            all_axes_nonempty,
            &proof_origins,
            &init_kind,
            &dims,
            expr.location,
            Some(float_ty),
            scope,
        )?
    } else {
        (None, None, None)
    };

    Ok(CheckedExpression {
        proof: 0,
        ty: float_ty,
        value: Value::ArrayReduction(Box::new(CheckedArrayReduction {
            kind,
            init_kind,
            dims,
            element_value,
            operand_ty: float_ty,
            integer_acc_ty: None,
            all_axes_nonempty,
            fallback: checked_fallback,
            location: expr.location,
        })),
    })
}

struct PreparedReduction {
    init_kind: CheckedBulkInitKind,
    dims: Vec<Option<ArrayIndexType>>,
    lowered_rhs: Expression,
    dim_ranges: Vec<Range>,
    all_axes_nonempty: bool,
    proof_origins: Vec<Location>,
    /// 軸指定のときのみ `Some(saved_facts)` を持ち、要素式検査後に復元する。軸なしは `None`（事実を変更しない）。
    pre_facts: Option<Option<super::facts::Facts>>,
}

fn prepare_reduction<'a>(
    bracket_location: Location,
    axes: &[BulkInitAxis],
    value: &Expression,
    allow_mask: bool,
    guard: &mut BulkLocalsGuard<'a>,
    scope: &'a Scope,
) -> Result<PreparedReduction, Diagnostic> {
    if axes.is_empty() {
        let LoweredUnindexed {
            lowered,
            dims,
            inputs,
        } = bulk_init::lower_unindexed(
            bracket_location,
            value,
            allow_mask.then_some(Type::Bool),
            allow_mask,
            guard,
            scope,
        )?;
        let first_arr = inputs.iter().find_map(|i| match i {
            BulkInput::Array { expr, .. } => Some(expr),
            BulkInput::Scalar { .. } => None,
        });
        let facts = scope.array_bounds.facts.borrow();
        let mut dim_ranges = Vec::with_capacity(dims.len());
        let mut all_nonempty = true;
        let mut proof_origins = Vec::new();
        for (d, dim_enum) in dims.iter().enumerate() {
            let (r, ne, locs) = unindexed_dim_range(*dim_enum, first_arr, d, &facts, scope);
            dim_ranges.push(r);
            all_nonempty &= ne;
            for loc in locs {
                if !proof_origins.contains(&loc) {
                    proof_origins.push(loc);
                }
            }
        }
        drop(facts);
        Ok(PreparedReduction {
            init_kind: CheckedBulkInitKind::Unindexed { inputs },
            dims,
            lowered_rhs: lowered,
            dim_ranges,
            all_axes_nonempty: all_nonempty,
            proof_origins,
            pre_facts: None,
        })
    } else {
        let PreparedAxes {
            lowered_rhs,
            resolved_dims,
            axis_affines,
            checked_axes,
            inputs,
            pre_facts,
        } = bulk_init_axes::prepare_axes(bracket_location, axes, value, guard, scope)?;

        let empty_facts = super::facts::Facts::default();
        let outer_facts = pre_facts.as_ref().unwrap_or(&empty_facts);
        let mut dim_ranges = Vec::with_capacity(resolved_dims.len());
        let mut all_nonempty = true;
        let mut proof_origins = Vec::new();
        for (d, dim_enum) in resolved_dims.iter().enumerate() {
            let (r, ne, locs) = axis_dim_range(
                *dim_enum,
                &checked_axes[d],
                axis_affines[d].as_ref(),
                &inputs,
                outer_facts,
                scope,
            )?;
            dim_ranges.push(r);
            all_nonempty &= ne;
            for loc in locs {
                if !proof_origins.contains(&loc) {
                    proof_origins.push(loc);
                }
            }
        }
        Ok(PreparedReduction {
            init_kind: CheckedBulkInitKind::Axes {
                axes: checked_axes,
                inputs,
            },
            dims: resolved_dims,
            lowered_rhs,
            dim_ranges,
            all_axes_nonempty: all_nonempty,
            proof_origins,
            pre_facts: Some(pre_facts),
        })
    }
}

fn unindexed_dim_range(
    dim_ty: Option<ArrayIndexType>,
    first_arr: Option<&CheckedExpression>,
    dim_idx: usize,
    facts: &super::facts::Facts,
    scope: &Scope,
) -> (Range, bool, Vec<Location>) {
    if let Some(dim_ty) = dim_ty {
        // 型引数の次元は、有効な添字の型として要素数が1以上である（[generic.needs-index]）。
        if dim_ty.is_parameter() {
            return (Range::bounds(1, i32::MAX as i128), true, Vec::new());
        }
        let count = dim_ty.count_i128();
        return (Range::bounds(count, count), count >= 1, Vec::new());
    }
    if let Some(arr) = first_arr {
        let (known, affine) = bounds::target_dim_info(arr, dim_idx, scope);
        if let Some(k) = known
            && k >= 0
        {
            return (Range::bounds(k, k), k >= 1, Vec::new());
        }
        if let Some(affine) = affine {
            if matches!(affine.term, super::facts::Term::Zero) && affine.offset >= 0 {
                let k = affine.offset;
                return (Range::bounds(k, k), k >= 1, Vec::new());
            }
            if let Some(origins) = facts.proves_le(&Affine::constant(1), &affine) {
                return (Range::bounds(1, i32::MAX as i128), true, origins);
            }
        }
    }
    (Range::bounds(0, i32::MAX as i128), false, Vec::new())
}

fn axis_dim_range(
    dim_ty: Option<ArrayIndexType>,
    axis: &crate::check::ir::CheckedBulkInitAxis,
    axis_affine: Option<&Affine>,
    inputs: &[crate::check::ir::AxisBulkInput],
    facts: &super::facts::Facts,
    scope: &Scope,
) -> Result<(Range, bool, Vec<Location>), Diagnostic> {
    if let Some(dim_ty) = dim_ty {
        if dim_ty.is_parameter() {
            return Ok((Range::bounds(1, i32::MAX as i128), true, Vec::new()));
        }
        let count = dim_ty.count_i128();
        return Ok((Range::bounds(count, count), count >= 1, Vec::new()));
    }
    if let Some((_, len_expr, _)) = &axis.explicit_length {
        if let Some(k) = constants::constant_integer(len_expr)? {
            return Ok((Range::bounds(k, k), k >= 1, Vec::new()));
        }
        let (mut lo, mut hi) = (0_i128, i32::MAX as i128);
        if let Some((tlo, thi)) = len_expr.ty.integer_bounds() {
            lo = lo.max(tlo);
            hi = hi.min(thi);
        }
        let mut origins = Vec::new();
        if let Some(affine) = axis_affine
            && let Some(locs) = facts.proves_le(&Affine::constant(1), affine)
        {
            lo = lo.max(1);
            origins = locs;
        }
        return Ok((Range::bounds(lo, hi.max(lo)), lo >= 1, origins));
    }
    if let Some((input_idx, dim_idx)) = axis.inferred_from {
        return Ok(unindexed_dim_range(
            None,
            Some(&inputs[input_idx].expr),
            dim_idx,
            facts,
            scope,
        ));
    }
    Ok((Range::bounds(0, i32::MAX as i128), false, Vec::new()))
}

fn product_of_dim_ranges(dim_ranges: &[Range], location: Location) -> Result<Range, Diagnostic> {
    let mut acc = Range::point(Int::new(false, 1));
    for &dr in dim_ranges {
        acc = acc
            .binary(BinaryOperator::Multiply, dr)
            .map_err(|_| width_error(location))?
            .ok_or_else(|| width_error(location))?;
        if !acc.fits() {
            return Err(width_error(location));
        }
    }
    Ok(acc)
}

fn check_numeric_element(
    lowered_rhs: &Expression,
    prefer_exact: bool,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if prefer_exact && exact::integer(lowered_rhs, scope) {
        return exact::check(lowered_rhs, Some(Type::Exact), scope, false);
    }
    expression::coerced(lowered_rhs, None, scope)
}

fn check_no_return_in_element(
    element_value: &CheckedExpression,
    location: Location,
) -> Result<(), Diagnostic> {
    if bulk::contains_return_handler_ir(element_value) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.bulk-handler",
                "or return is not allowed inside a bulk write, bulk array initialization, or array reduction element expression"
            ),
        ));
    }
    Ok(())
}

fn restore_facts(pre_facts: Option<Option<super::facts::Facts>>, scope: &Scope) {
    let Some(saved) = pre_facts else {
        return;
    };
    if let Some(facts) = saved {
        *scope.array_bounds.facts.borrow_mut() = facts;
    } else {
        *scope.array_bounds.facts.borrow_mut() = super::facts::Facts::default();
    }
}

type ExtremumHandlerResult = (Option<CheckedHandler>, Option<Range>, Option<Type>);

/// 既に判定した非空条件のうち、最初の未証明の軸を診断のためだけに選ぶ。
fn unproven_length(
    init: &CheckedBulkInitKind,
    dims: &[Option<ArrayIndexType>],
    scope: &Scope,
) -> Result<(String, Option<super::facts::PredExpr>), Diagnostic> {
    use super::super::proof_diagnostics;
    use super::facts::PredExpr;
    let facts = scope.array_bounds.facts.borrow();
    for (axis, dim) in dims.iter().enumerate() {
        let (nonempty, value, length_axis) = match init {
            CheckedBulkInitKind::Unindexed { inputs } => {
                let array = inputs.iter().find_map(|input| match input {
                    BulkInput::Array { expr, .. } => Some(expr),
                    _ => None,
                });
                (
                    unindexed_dim_range(*dim, array, axis, &facts, scope).1,
                    array,
                    Some(axis),
                )
            }
            CheckedBulkInitKind::Axes { axes, inputs } => {
                let info = &axes[axis];
                let affine = info
                    .explicit_length
                    .as_ref()
                    .and_then(|(_, e, _)| bounds::affine(e, scope));
                let nonempty =
                    axis_dim_range(*dim, info, affine.as_ref(), inputs, &facts, scope)?.1;
                if let Some((_, value, _)) = &info.explicit_length {
                    (nonempty, Some(value), None)
                } else if let Some((input, dimension)) = info.inferred_from {
                    (nonempty, Some(&inputs[input].expr), Some(dimension))
                } else {
                    (nonempty, None, None)
                }
            }
        };
        if nonempty {
            continue;
        }
        let pred = value.and_then(bounds::pred_expr_from_checked).map(|p| {
            if let Some(axis) = length_axis {
                PredExpr::Len(Box::new(p), axis)
            } else {
                p
            }
        });
        let text = pred
            .as_ref()
            .and_then(|p| proof_diagnostics::predicate(p, scope))
            .unwrap_or_else(|| format!("length of reduction axis {}", axis + 1));
        return Ok((format!("0 < {text}"), pred));
    }
    Ok(("0 < length of every reduction axis".into(), None))
}

#[allow(clippy::too_many_arguments)]
fn check_extremum_handler(
    kind: ArrayReductionKind,
    fallback: Option<&FailureHandler>,
    fallback_location: Option<Location>,
    all_axes_nonempty: bool,
    proof_origins: &[Location],
    init_kind: &CheckedBulkInitKind,
    dims: &[Option<ArrayIndexType>],
    location: Location,
    float_ty: Option<Type>,
    scope: &Scope,
) -> Result<ExtremumHandlerResult, Diagnostic> {
    let Some(handler) = fallback else {
        if !all_axes_nonempty {
            let (condition, predicate) = unproven_length(init_kind, dims, scope)?;
            let mut error = location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.access-handler",
                    "{} requires an or handler; cannot prove {condition}",
                    kind.name()
                ),
            );
            if let Some(predicate) = predicate {
                super::super::proof_diagnostics::facts(&mut error, &predicate, scope);
            }
            crate::diagnostics::advise(
                &mut error,
                "an or fallback for empty input, or an if guard only if the intended behavior permits it",
            );
            return Err(error);
        }
        return Ok((None, None, None));
    };

    let checked = match handler {
        FailureHandler::Value(fb_expr) => {
            if matches!(fb_expr.kind, ExpressionKind::Panic(_)) {
                let checked = expression::expression(fb_expr, None, scope)?;
                (Some(CheckedHandler::Value(Box::new(checked))), None, None)
            } else if let Some(fty) = float_ty {
                let checked = expression::coerced(fb_expr, Some(fty), scope)?;
                (Some(CheckedHandler::Value(Box::new(checked))), None, None)
            } else {
                let checked = exact::check(fb_expr, Some(Type::Exact), scope, false)?;
                let (fb_range, fb_ty) = match &checked.value {
                    Value::Exact(e) => (e.range, Some(infer_exact_operand_ty(e))),
                    _ => (None, None),
                };
                (
                    Some(CheckedHandler::Value(Box::new(checked))),
                    fb_range,
                    fb_ty,
                )
            }
        }
        FailureHandler::Return {
            value: ret_expr,
            location: ret_loc,
        } => {
            let checked = check_return_value(ret_expr, *ret_loc, scope)?;
            (
                Some(CheckedHandler::Return {
                    value: Box::new(checked),
                    location: *ret_loc,
                }),
                None,
                None,
            )
        }
        FailureHandler::Ignore(_) | FailureHandler::Errors(_) | FailureHandler::Fail { .. } => {
            return Err(fallback_location.unwrap_or(location).error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.access-handler",
                    "{} empty handler must be 'or value', 'or return', or 'or panic'",
                    kind.name()
                ),
            ));
        }
    };
    if all_axes_nonempty {
        let warn_loc = fallback_location.unwrap_or(location);
        let related: Vec<Diagnostic> = proof_origins
            .iter()
            .map(|loc| {
                loc.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.bounds-proof", "proven by condition checked here"),
                )
            })
            .collect();
        scope
            .outputs
            .redundant_array_handlers
            .borrow_mut()
            .entry((warn_loc.line, warn_loc.column))
            .or_insert(related);
        return Ok((None, None, None));
    }
    Ok(checked)
}

fn check_return_value(
    value: &Expression,
    location: Location,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if scope.result == Type::Void {
        if matches!(value.kind, ExpressionKind::Void) {
            return Ok(CheckedExpression {
                proof: 0,
                ty: Type::Void,
                value: Value::Void,
            });
        }
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("fn.return-type", "void function cannot return a value"),
        ));
    }
    if matches!(value.kind, ExpressionKind::Void) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("fn.return-type", "return requires a value"),
        ));
    }
    expression::coerced(value, Some(scope.result), scope)
}

fn infer_exact_operand_ty(e: &exact::Exact) -> Type {
    let mut known: Option<Type> = None;
    e.leaves(&mut |v| {
        let leaf_ty = match &v.value {
            Value::ArrayReduction(r) => r.operand_ty,
            _ => match v.ty {
                Type::Range(r) => Type::Integer(r.base),
                ty => ty,
            },
        };
        if leaf_ty.is_integer() {
            known = match known {
                None => Some(leaf_ty),
                Some(a) => exact::join(a, leaf_ty).or(Some(a)),
            };
        }
    });
    known.unwrap_or(Type::Integer(IntegerType::I64))
}

fn select_integer_acc_ty(range: Option<Range>) -> Type {
    let Some(r) = range else {
        return Type::Exact;
    };
    let (i64_lo, i64_hi) = IntegerType::I64.bounds();
    if r.contained(i64_lo, i64_hi) {
        return Type::Integer(IntegerType::I64);
    }
    let (u64_lo, u64_hi) = IntegerType::U64.bounds();
    if r.contained(u64_lo, u64_hi) {
        return Type::Integer(IntegerType::U64);
    }
    Type::Exact
}

fn width_error(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "arith.width",
            "exact integer expression exceeds 128 bits; store an intermediate value or use as"
        ),
    )
}
