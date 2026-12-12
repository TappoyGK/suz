//! 軸指定の一括配列生成（`new #[y, x => 式]`、`new #[i: n => 式]`、`new #[w: Wave => 式]` 等）を検査する。
//!
//! 利用元: [`super::bulk_init`]。
//! 主な対象規則: `[array.bulk]`、`[array.bulk-axes]`、`[array.bulk-eval]`、`[array.bulk-bounds]`、`[array.bulk-handler]`。

mod lowerer;
use lowerer::AxisInitLowerer;
use std::collections::HashMap;

use super::{bounds, bulk, bulk_init::BulkLocalsGuard};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        BulkInitAxis, Expression, ExpressionKind, IntegerType, Location, Type,
        arrays::ArrayIndexType,
    },
    check::{
        constants, expression,
        ir::{
            AxisBulkInput, CheckedArrayBulkInit, CheckedBulkInitAxis, CheckedBulkInitKind,
            CheckedExpression, Value,
        },
        scope::Scope,
        statements::Binding,
    },
};

pub(super) struct PreparedAxes {
    pub lowered_rhs: Expression,
    pub resolved_dims: Vec<Option<ArrayIndexType>>,
    pub axis_affines: Vec<Option<super::facts::Affine>>,
    pub checked_axes: Vec<CheckedBulkInitAxis>,
    pub inputs: Vec<AxisBulkInput>,
    pub pre_facts: Option<super::facts::Facts>,
}

pub(super) fn prepare_axes<'a>(
    location: Location,
    axes: &[BulkInitAxis],
    value: &Expression,
    guard: &mut BulkLocalsGuard<'a>,
    scope: &'a Scope,
) -> Result<PreparedAxes, Diagnostic> {
    let mut axis_map: HashMap<String, usize> = HashMap::with_capacity(axes.len());
    for (idx, axis) in axes.iter().enumerate() {
        if axis_map.contains_key(&axis.name) {
            return Err(axis.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.duplicate", "duplicate axis variable '{}'", axis.name),
            ));
        }
        if scope.functions.contains_key(&axis.name)
            || scope.is_type_name(&axis.name)
            || scope.contains_key(&axis.name)
        {
            return Err(axis.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.shadowing", "axis variable shadows an existing name"),
            ));
        }
        axis_map.insert(axis.name.clone(), idx);
    }

    // 1. 明示長（`軸: 長さ` または `軸: 列挙型/値域制限型`）を左から右へ検査する（[array.layout] に従い定数の不正を拒否）。
    let mut axis_dims: Vec<Option<Option<ArrayIndexType>>> = vec![None; axes.len()];
    let mut axis_affines: Vec<Option<super::facts::Affine>> = vec![None; axes.len()];
    let mut explicit_lengths: Vec<Option<(usize, CheckedExpression, Location)>> =
        vec![None; axes.len()];
    let inferred_from: Vec<Option<(usize, usize)>> = vec![None; axes.len()];

    for (d, axis) in axes.iter().enumerate() {
        let Some(len_expr) = &axis.length else {
            continue;
        };
        if let ExpressionKind::Name(type_name) = &len_expr.kind
            && super::index_type_spelling(type_name, scope)
        {
            let dim = super::resolve_index_type(type_name, len_expr.location, scope)?;
            axis_dims[d] = Some(Some(dim));
            continue;
        }
        let checked_len = expression::expression(len_expr, None, scope)?;
        if !checked_len.ty.is_integer() {
            return Err(len_expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.layout", "array dimensions require integers"),
            ));
        }
        if constants::constant_integer(&checked_len)?
            .is_some_and(|n| !(0..=i32::MAX as i128).contains(&n))
        {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.layout", "array dimension is outside len_t"),
            ));
        }
        let len_id = scope.alloc_bulk_id();
        axis_affines[d] = bounds::affine(&checked_len, scope);
        axis_dims[d] = Some(None);
        explicit_lengths[d] = Some((len_id, checked_len, len_expr.location));
    }

    // 2. AST を走査し、準備評価対象の軸付きアクセスから軸の型・長さを推論・照合する。
    let mut lowerer = AxisInitLowerer {
        scope,
        guard,
        axis_map,
        axis_dims,
        axis_affines,
        inferred_from,
        inputs: Vec::new(),
    };
    let lowered_rhs = lowerer.rewrite_expr(value, true)?;

    let AxisInitLowerer {
        axis_dims,
        axis_affines,
        inferred_from,
        inputs,
        ..
    } = lowerer;

    // 3. すべての軸で長さと添字種別が確定していることを検証する。
    let mut resolved_dims: Vec<Option<ArrayIndexType>> = Vec::with_capacity(axes.len());
    for (d, axis) in axes.iter().enumerate() {
        let Some(dim_kind) = axis_dims[d] else {
            return Err(axis.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.bulk",
                    "cannot infer length of axis '{}'; specify an explicit length or use it in an unconditionally evaluated array access",
                    axis.name
                ),
            ));
        };
        resolved_dims.push(dim_kind);
    }

    // 4. 軸変数を束縛し、[array.bounds-proof] を設定する。
    let pre_facts = if scope.array_bounds.facts.borrow().is_empty() {
        None
    } else {
        Some(scope.array_bounds.facts.borrow().clone())
    };
    let mut checked_axes = Vec::with_capacity(axes.len());
    for (d, axis) in axes.iter().enumerate() {
        let local_id = scope.alloc_bulk_id();
        let ty = resolved_dims[d]
            .map(ArrayIndexType::ty)
            .unwrap_or(Type::Integer(IntegerType::Len));
        guard.insert(
            axis.name.clone(),
            Binding::local(local_id, ty, false, true, axis.location),
        );
        bounds::register_nonneg(local_id, ty, scope);
        if resolved_dims[d].is_none()
            && let Some(len_affine) = &axis_affines[d]
        {
            bounds::axis_affine_bound(local_id, len_affine, axis.location, scope);
        }
        checked_axes.push(CheckedBulkInitAxis {
            local_id,
            ty,
            explicit_length: explicit_lengths[d].take(),
            inferred_from: inferred_from[d],
        });
    }

    Ok(PreparedAxes {
        lowered_rhs,
        resolved_dims,
        axis_affines,
        checked_axes,
        inputs,
        pre_facts,
    })
}

pub(super) fn check(
    location: Location,
    axes: &[BulkInitAxis],
    value: &Expression,
    soa: bool,
    expected_array: Option<(Type, Vec<Option<ArrayIndexType>>, bool)>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if let Some((_, exp_dims, _)) = &expected_array
        && axes.len() != exp_dims.len()
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.initializer-type",
                "axis count ({}) does not match expected array rank ({})",
                axes.len(),
                exp_dims.len()
            ),
        ));
    }

    let mut guard = BulkLocalsGuard::new(scope);
    let PreparedAxes {
        lowered_rhs,
        resolved_dims,
        checked_axes,
        inputs,
        pre_facts,
        ..
    } = prepare_axes(location, axes, value, &mut guard, scope)?;

    if let Some((_, exp_dims, _)) = &expected_array
        && *exp_dims != resolved_dims
    {
        if let Some(facts) = pre_facts {
            *scope.array_bounds.facts.borrow_mut() = facts;
        } else {
            *scope.array_bounds.facts.borrow_mut() = super::facts::Facts::default();
        }
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.initializer-type",
                "bulk array initialization shape or index kind does not match expected array type"
            ),
        ));
    }

    scope.program_loops_used.set(true);

    let expected_elem = expected_array.as_ref().map(|(e, _, _)| *e);
    let element_result = expression::coerced(&lowered_rhs, expected_elem, scope);

    // 共有の array_bounds.facts と bulk_locals を必ず復元する。
    if let Some(facts) = pre_facts {
        *scope.array_bounds.facts.borrow_mut() = facts;
    } else {
        *scope.array_bounds.facts.borrow_mut() = super::facts::Facts::default();
    }
    drop(guard);

    let element_value = element_result?;
    if element_value.ty == Type::Void
        || matches!(element_value.ty, Type::Interrupt(..) | Type::CData(_))
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("array.type", "array elements require a stored value type"),
        ));
    }
    if soa && !matches!(element_value.ty, Type::Struct(_)) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("array.soa-type", "soa array elements must be structs"),
        ));
    }
    if bulk::contains_return_handler_ir(&element_value) {
        return Err(value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.bulk-handler",
                "or return is not allowed inside a bulk write or bulk array initialization element expression"
            ),
        ));
    }

    // 定数で判定できる内側次元積・バイトサイズあふれを [array.layout] で検査する。
    let mut count = Some(1_u64);
    let minimum = super::minimum_size(element_value.ty, scope);
    for (d, axis) in checked_axes.iter().enumerate().rev() {
        let dim_const = if let Some(dim_ty) = resolved_dims[d] {
            // 型引数の次元の要素数は具体化まで決まらない。
            (!dim_ty.is_parameter()).then(|| dim_ty.count_i128())
        } else if let Some((_, expr, _)) = &axis.explicit_length {
            constants::constant_integer(expr)?
        } else {
            None
        };
        count = match (count, dim_const) {
            (Some(n), Some(m)) => Some(n.checked_mul(m as u64).ok_or_else(|| {
                location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.layout", "array element count overflows size_t"),
                )
            })?),
            _ => None,
        };
        if let Some(c) = count
            && c.checked_mul(minimum).is_none()
        {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.layout", "array byte size overflows size_t"),
            ));
        }
    }

    let array_ty =
        scope
            .structs
            .arrays
            .borrow_mut()
            .intern_dims(element_value.ty, resolved_dims, soa);
    Ok(CheckedExpression {
        proof: 0,
        ty: array_ty,
        value: Value::ArrayBulkInit(Box::new(CheckedArrayBulkInit {
            kind: CheckedBulkInitKind::Axes {
                axes: checked_axes,
                inputs,
            },
            element_value,
            location,
        })),
    })
}
