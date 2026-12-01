//! 軸指定の一括配列生成（`new #[y, x => 式]`、`new #[i: n => 式]`、`new #[w: Wave => 式]` 等）を検査する。
//!
//! 利用元: [`super::bulk_init`]。
//! 主な対象規則: `[array.bulk]`、`[array.bulk-axes]`、`[array.bulk-eval]`、`[array.bulk-bounds]`、`[array.bulk-handler]`。

use std::collections::HashMap;

use super::{bounds, bulk, bulk_init::BulkLocalsGuard};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        BulkInitAxis, EnumType, Expression, ExpressionKind, FailureHandler, FieldInitializer,
        IntegerType, Location, MatchArm, Statement, TemplatePart, Type,
        visit::{Visitor, walk_expression},
    },
    check::{
        constants, expression,
        ir::{
            AxisBulkInput, AxisIndexSlot, CheckedArrayBulkInit, CheckedBulkInitAxis,
            CheckedBulkInitKind, CheckedExpression, Value,
        },
        scope::Scope,
        statements::Binding,
    },
};

pub(super) struct PreparedAxes {
    pub lowered_rhs: Expression,
    pub resolved_dims: Vec<Option<EnumType>>,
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

    // 1. 明示長（`軸: 長さ` または `軸: 列挙型`）を左から右へ検査する（[array.layout] に従い定数の不正を拒否）。
    let mut axis_dims: Vec<Option<Option<EnumType>>> = vec![None; axes.len()];
    let mut axis_affines: Vec<Option<super::facts::Affine>> = vec![None; axes.len()];
    let mut explicit_lengths: Vec<Option<(usize, CheckedExpression, Location)>> =
        vec![None; axes.len()];
    let inferred_from: Vec<Option<(usize, usize)>> = vec![None; axes.len()];

    for (d, axis) in axes.iter().enumerate() {
        let Some(len_expr) = &axis.length else {
            continue;
        };
        if let ExpressionKind::Name(type_name) = &len_expr.kind
            && crate::parser::names::is_type_spelling(type_name)
        {
            let Some(decl) = scope
                .enum_names
                .get(type_name.as_str())
                .map(|&id| &scope.enums[id])
                .filter(|decl| !decl.ty.is_error)
            else {
                return Err(len_expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.enum-dimension",
                        "unknown enum type '{type_name}' in array dimension"
                    ),
                ));
            };
            axis_dims[d] = Some(Some(decl.ty));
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
    let mut resolved_dims: Vec<Option<EnumType>> = Vec::with_capacity(axes.len());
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
            .map(Type::Enum)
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
    expected_array: Option<(Type, Vec<Option<EnumType>>, bool)>,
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
    if element_value.ty == Type::Void {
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
        let dim_const = if let Some(enum_ty) = resolved_dims[d] {
            Some(enum_ty.count as i128)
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

struct AxisInitLowerer<'a, 'b> {
    scope: &'a Scope,
    guard: &'b mut BulkLocalsGuard<'a>,
    axis_map: HashMap<String, usize>,
    axis_dims: Vec<Option<Option<EnumType>>>,
    axis_affines: Vec<Option<super::facts::Affine>>,
    inferred_from: Vec<Option<(usize, usize)>>,
    inputs: Vec<AxisBulkInput>,
}

impl AxisInitLowerer<'_, '_> {
    fn bare_axis(&self, expr: &Expression) -> Option<usize> {
        match &expr.kind {
            ExpressionKind::Name(name) => self.axis_map.get(name).copied(),
            ExpressionKind::Group(inner) => self.bare_axis(inner),
            _ => None,
        }
    }

    fn uses_any_axis(&self, expr: &Expression) -> bool {
        struct Finder<'a> {
            axes: &'a HashMap<String, usize>,
            found: bool,
        }
        impl Visitor for Finder<'_> {
            fn expression(&mut self, expr: &Expression) -> Result<(), Diagnostic> {
                if self.found {
                    return Ok(());
                }
                if let ExpressionKind::Name(name) = &expr.kind
                    && self.axes.contains_key(name)
                {
                    self.found = true;
                    return Ok(());
                }
                walk_expression(self, expr)
            }
        }
        let mut finder = Finder {
            axes: &self.axis_map,
            found: false,
        };
        let _ = finder.expression(expr);
        finder.found
    }

    fn pre_evaluate_access(
        &mut self,
        target: &Expression,
        indices: &[Expression],
        fallback: &Option<FailureHandler>,
        location: Location,
    ) -> Result<Expression, Diagnostic> {
        if fallback.is_some() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.bulk-handler",
                    "pre-evaluated axis-indexed access cannot use 'or'"
                ),
            ));
        }
        if self.uses_any_axis(target) {
            return Err(target.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.index",
                    "array target of a pre-evaluated axis access cannot depend on axis variables"
                ),
            ));
        }

        let checked_target = expression::expression(target, None, self.scope)?;
        let Some(in_array_id) = checked_target.ty.array_id() else {
            return Err(target.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.index", "array indexing requires an array reference"),
            ));
        };
        if checked_target.ty.is_nilable() {
            return Err(target.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.value", "use let before accessing a nilable array"),
            ));
        }
        let (in_dims, in_elem_ty) = {
            let arrays = self.scope.structs.arrays.borrow();
            let arr = arrays.get(in_array_id);
            (arr.dims.clone(), arr.element)
        };
        if indices.len() != in_dims.len() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.index",
                    "index count ({}) does not match array rank ({})",
                    indices.len(),
                    in_dims.len()
                ),
            ));
        }

        let input_idx = self.inputs.len();
        let mut slots = Vec::with_capacity(indices.len());
        for (dim, idx) in indices.iter().enumerate() {
            if let Some(axis_index) = self.bare_axis(idx) {
                let length_proven = if let Some(existing_dim) = self.axis_dims[axis_index] {
                    if in_dims[dim] != existing_dim {
                        return Err(idx.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.enum-index",
                                "axis index kind does not match array dimension"
                            ),
                        ));
                    }
                    existing_dim.is_some()
                        || self.axis_affines[axis_index].as_ref().is_some_and(|len| {
                            bounds::proves_same_dim_length(len, &checked_target, dim, self.scope)
                        })
                } else {
                    self.axis_dims[axis_index] = Some(in_dims[dim]);
                    if in_dims[dim].is_none() {
                        self.inferred_from[axis_index] = Some((input_idx, dim));
                        self.axis_affines[axis_index] =
                            bounds::target_dim_affine(&checked_target, dim, self.scope);
                    }
                    true
                };
                slots.push(AxisIndexSlot::Axis {
                    axis_index,
                    length_proven,
                });
            } else if let Some(enum_ty) = in_dims[dim] {
                let checked_idx =
                    expression::expression(idx, Some(Type::Enum(enum_ty)), self.scope)?;
                if checked_idx.ty != Type::Enum(enum_ty) {
                    return Err(idx.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.enum-index",
                            "enum-indexed array requires an index of type '{}'",
                            self.scope.enums[enum_ty.id].name
                        ),
                    ));
                }
                let local_id = self.scope.alloc_bulk_id();
                slots.push(AxisIndexSlot::Fixed {
                    local_id,
                    expr: checked_idx,
                    bounds_proven: true,
                    location: idx.location,
                });
            } else {
                let mut checked_idx = super::bound(idx, self.scope)?;
                if checked_target.ty.is_readonly_array()
                    && bounds::invalid_constant_index(
                        &checked_target,
                        &checked_idx,
                        dim,
                        self.scope,
                    )
                {
                    return Err(idx.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.constant-index",
                            "constant array index is out of bounds"
                        ),
                    ));
                }
                let step_proof =
                    bounds::index(&checked_target, &checked_idx, dim, false, self.scope);
                let bounds_proven = step_proof.is_some();
                if bounds_proven {
                    bounds::narrow(&mut checked_idx, self.scope);
                }
                let local_id = self.scope.alloc_bulk_id();
                slots.push(AxisIndexSlot::Fixed {
                    local_id,
                    expr: checked_idx,
                    bounds_proven,
                    location: idx.location,
                });
            }
        }

        let array_id = self.scope.alloc_bulk_id();
        let elem_id = self.scope.alloc_bulk_id();
        let temp_name = format!("$axis_elem_{elem_id}");
        self.guard.insert(
            temp_name.clone(),
            Binding::local(elem_id, in_elem_ty, false, true, location),
        );
        self.inputs.push(AxisBulkInput {
            array_id,
            elem_id,
            expr: checked_target,
            slots,
            location,
        });
        Ok(Expression {
            kind: ExpressionKind::Name(temp_name),
            location,
            height: 0,
        })
    }

    fn rewrite_handler(
        &mut self,
        handler: &Option<FailureHandler>,
    ) -> Result<Option<FailureHandler>, Diagnostic> {
        let Some(handler) = handler else {
            return Ok(None);
        };
        Ok(Some(match handler {
            FailureHandler::Value(expr) => {
                FailureHandler::Value(Box::new(self.rewrite_expr(expr, false)?))
            }
            FailureHandler::Return { value, location } => FailureHandler::Return {
                value: Box::new(self.rewrite_expr(value, false)?),
                location: *location,
            },
            FailureHandler::Fail { value, location } => FailureHandler::Fail {
                value: value
                    .as_deref()
                    .map(|v| self.rewrite_expr(v, false).map(Box::new))
                    .transpose()?,
                location: *location,
            },
            FailureHandler::Ignore(ignore) => FailureHandler::Ignore(ignore.clone()),
            FailureHandler::Errors(err_handler) => {
                let mut cloned = err_handler.clone();
                for arm in &mut cloned.arms {
                    arm.pattern = arm
                        .pattern
                        .as_ref()
                        .map(|p| self.rewrite_expr(p, false))
                        .transpose()?;
                    match &mut arm.body {
                        crate::ast::ErrorArmBody::Value(e) => {
                            **e = self.rewrite_expr(e, false)?;
                        }
                        crate::ast::ErrorArmBody::Statements { body, .. } => {
                            *body = body
                                .iter()
                                .map(|s| self.rewrite_statement(s))
                                .collect::<Result<Vec<_>, _>>()?;
                        }
                    }
                }
                FailureHandler::Errors(cloned)
            }
        }))
    }

    fn rewrite_template_parts(
        &mut self,
        parts: &[TemplatePart<Expression>],
        must_eval: bool,
    ) -> Result<Vec<TemplatePart<Expression>>, Diagnostic> {
        parts
            .iter()
            .map(|part| match part {
                TemplatePart::Text(s) => Ok(TemplatePart::Text(s.clone())),
                TemplatePart::Value(e) => Ok(TemplatePart::Value(self.rewrite_expr(e, must_eval)?)),
            })
            .collect()
    }

    fn rewrite_fields(
        &mut self,
        fields: &[FieldInitializer],
        must_eval: bool,
    ) -> Result<Vec<FieldInitializer>, Diagnostic> {
        fields
            .iter()
            .map(|f| {
                Ok(FieldInitializer {
                    name: f.name.clone(),
                    value: self.rewrite_expr(&f.value, must_eval)?,
                    location: f.location,
                })
            })
            .collect()
    }

    fn rewrite_expr(
        &mut self,
        expr: &Expression,
        must_eval: bool,
    ) -> Result<Expression, Diagnostic> {
        let kind = match &expr.kind {
            ExpressionKind::MultiIndex {
                target,
                indices,
                fallback,
                fallback_location,
            } => {
                let mut axis_count = 0usize;
                for idx in indices {
                    if self.bare_axis(idx).is_some() {
                        axis_count += 1;
                    } else if self.uses_any_axis(idx) {
                        return Err(idx.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.index",
                                "axis variable cannot be used in an index expression; use a bare axis variable or a for loop"
                            ),
                        ));
                    }
                }
                if axis_count == 0 {
                    return Err(expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.index",
                            "comma-separated indexing must include at least one axis variable"
                        ),
                    ));
                }
                if must_eval {
                    return self.pre_evaluate_access(target, indices, fallback, expr.location);
                }
                let mut cur = self.rewrite_expr(target, false)?;
                let mut lowered_fallback = self.rewrite_handler(fallback)?;
                let last = indices.len() - 1;
                for (pos, idx) in indices.iter().enumerate() {
                    let lowered_idx = self.rewrite_expr(idx, false)?;
                    let is_last = pos == last;
                    cur = Expression {
                        kind: ExpressionKind::Slice {
                            target: Box::new(cur),
                            start: Some(Box::new(lowered_idx)),
                            end: None,
                            index: true,
                            fallback: if is_last {
                                lowered_fallback.take()
                            } else {
                                None
                            },
                            fallback_location: if is_last { *fallback_location } else { None },
                        },
                        location: expr.location,
                        height: expr.height,
                    };
                }
                return Ok(cur);
            }
            ExpressionKind::Slice {
                target,
                start,
                end,
                index,
                fallback,
                fallback_location,
            } => {
                if *index && let Some(idx) = start.as_deref() {
                    if self.bare_axis(idx).is_some() {
                        let is_1d_array = expression::operand_type(target, self.scope)
                            .and_then(|ty| (!ty.is_nilable()).then(|| ty.array_id()).flatten())
                            .is_some_and(|id| {
                                self.scope.structs.arrays.borrow().get(id).rank() == 1
                            });
                        if must_eval && is_1d_array {
                            return self.pre_evaluate_access(
                                target,
                                std::slice::from_ref(idx),
                                fallback,
                                expr.location,
                            );
                        }
                    } else if self.uses_any_axis(idx) {
                        let is_array = expression::operand_type(target, self.scope)
                            .and_then(Type::array_id)
                            .is_some();
                        if is_array {
                            return Err(idx.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.index",
                                    "axis variable cannot be used in an index expression; use a bare axis variable or a for loop"
                                ),
                            ));
                        }
                    }
                }
                ExpressionKind::Slice {
                    target: Box::new(self.rewrite_expr(target, must_eval)?),
                    start: start
                        .as_deref()
                        .map(|s| self.rewrite_expr(s, must_eval).map(Box::new))
                        .transpose()?,
                    end: end
                        .as_deref()
                        .map(|e| self.rewrite_expr(e, must_eval).map(Box::new))
                        .transpose()?,
                    index: *index,
                    fallback: self.rewrite_handler(fallback)?,
                    fallback_location: *fallback_location,
                }
            }
            ExpressionKind::Logical {
                operator,
                left,
                right,
            } => ExpressionKind::Logical {
                operator: *operator,
                left: Box::new(self.rewrite_expr(left, must_eval)?),
                right: Box::new(self.rewrite_expr(right, false)?),
            },
            ExpressionKind::Comparison {
                locations,
                operators,
                operands,
            } => {
                let mut rewritten = Vec::with_capacity(operands.len());
                for (i, op) in operands.iter().enumerate() {
                    rewritten.push(self.rewrite_expr(op, must_eval && i < 2)?);
                }
                ExpressionKind::Comparison {
                    locations: locations.clone(),
                    operators: operators.clone(),
                    operands: rewritten,
                }
            }
            ExpressionKind::If {
                branches,
                otherwise,
            } => {
                let mut rewritten_branches = Vec::with_capacity(branches.len());
                for (i, (cond, body)) in branches.iter().enumerate() {
                    let c = self.rewrite_expr(cond, must_eval && i == 0)?;
                    let b = self.rewrite_expr(body, false)?;
                    rewritten_branches.push((c, b));
                }
                let o = Box::new(self.rewrite_expr(otherwise, false)?);
                ExpressionKind::If {
                    branches: rewritten_branches,
                    otherwise: o,
                }
            }
            ExpressionKind::Match { target, arms } => {
                let t = Box::new(self.rewrite_expr(target, must_eval)?);
                let mut rewritten_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let pattern = arm
                        .pattern
                        .as_ref()
                        .map(|p| self.rewrite_expr(p, false))
                        .transpose()?;
                    let body = self.rewrite_expr(&arm.body, false)?;
                    rewritten_arms.push(MatchArm {
                        pattern,
                        body,
                        location: arm.location,
                    });
                }
                ExpressionKind::Match {
                    target: t,
                    arms: rewritten_arms,
                }
            }
            ExpressionKind::Block { statements, value } => {
                let rewritten_stmts = statements
                    .iter()
                    .map(|s| self.rewrite_statement(s))
                    .collect::<Result<Vec<_>, _>>()?;
                let rewritten_val = Box::new(self.rewrite_expr(value, false)?);
                ExpressionKind::Block {
                    statements: rewritten_stmts,
                    value: rewritten_val,
                }
            }
            ExpressionKind::ArithmeticHandler { operand, fallback } => {
                ExpressionKind::ArithmeticHandler {
                    operand: Box::new(self.rewrite_expr(operand, must_eval)?),
                    fallback: self.rewrite_handler(fallback)?,
                }
            }
            ExpressionKind::Cast {
                kind,
                operand,
                target,
                fallback,
            } => ExpressionKind::Cast {
                kind: *kind,
                operand: Box::new(self.rewrite_expr(operand, must_eval)?),
                target: *target,
                fallback: self.rewrite_handler(fallback)?,
            },
            ExpressionKind::Binary {
                operator,
                left,
                right,
            } => ExpressionKind::Binary {
                operator: *operator,
                left: Box::new(self.rewrite_expr(left, must_eval)?),
                right: Box::new(self.rewrite_expr(right, must_eval)?),
            },
            ExpressionKind::Call {
                type_arguments,
                name,
                arguments,
            } => ExpressionKind::Call {
                type_arguments: type_arguments.clone(),
                name: name.clone(),
                arguments: arguments
                    .iter()
                    .map(|a| self.rewrite_expr(a, must_eval))
                    .collect::<Result<Vec<_>, _>>()?,
            },
            ExpressionKind::MethodCall {
                target,
                name,
                mutable,
                arguments,
            } => ExpressionKind::MethodCall {
                target: Box::new(self.rewrite_expr(target, must_eval)?),
                name: name.clone(),
                mutable: *mutable,
                arguments: arguments
                    .iter()
                    .map(|a| self.rewrite_expr(a, must_eval))
                    .collect::<Result<Vec<_>, _>>()?,
            },
            ExpressionKind::Receiver { target, mutable } => ExpressionKind::Receiver {
                target: Box::new(self.rewrite_expr(target, must_eval)?),
                mutable: *mutable,
            },
            ExpressionKind::Invoke { target, arguments } => ExpressionKind::Invoke {
                target: Box::new(self.rewrite_expr(target, must_eval)?),
                arguments: arguments
                    .iter()
                    .map(|a| self.rewrite_expr(a, must_eval))
                    .collect::<Result<Vec<_>, _>>()?,
            },
            ExpressionKind::Field { target, name } => ExpressionKind::Field {
                target: Box::new(self.rewrite_expr(target, must_eval)?),
                name: name.clone(),
            },
            ExpressionKind::Struct { ty, fields } => ExpressionKind::Struct {
                ty: *ty,
                fields: self.rewrite_fields(fields, must_eval)?,
            },
            ExpressionKind::With { target, fields } => ExpressionKind::With {
                target: Box::new(self.rewrite_expr(target, must_eval)?),
                fields: self.rewrite_fields(fields, must_eval)?,
            },
            ExpressionKind::ArrayInit {
                values,
                lengths,
                key_groups,
                repeated,
                readonly,
                soa,
            } => ExpressionKind::ArrayInit {
                values: values
                    .iter()
                    .map(|v| self.rewrite_expr(v, must_eval))
                    .collect::<Result<Vec<_>, _>>()?,
                lengths: lengths
                    .iter()
                    .map(|l| self.rewrite_expr(l, must_eval))
                    .collect::<Result<Vec<_>, _>>()?,
                key_groups: key_groups
                    .iter()
                    .map(|g| {
                        g.as_ref()
                            .map(|rows| {
                                rows.iter()
                                    .map(|row| {
                                        row.iter()
                                            .map(|k| self.rewrite_expr(k, must_eval))
                                            .collect::<Result<Vec<_>, _>>()
                                    })
                                    .collect::<Result<Vec<_>, _>>()
                            })
                            .transpose()
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                repeated: *repeated,
                readonly: *readonly,
                soa: *soa,
            },
            ExpressionKind::ArrayBulkInit {
                axes,
                value,
                readonly,
                soa,
            } => ExpressionKind::ArrayBulkInit {
                axes: axes
                    .iter()
                    .map(|a| {
                        Ok(BulkInitAxis {
                            name: a.name.clone(),
                            location: a.location,
                            length: a
                                .length
                                .as_ref()
                                .map(|l| self.rewrite_expr(l, must_eval))
                                .transpose()?,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                value: Box::new(self.rewrite_expr(value, false)?),
                readonly: *readonly,
                soa: *soa,
            },
            ExpressionKind::ArrayReduction(red) => {
                ExpressionKind::ArrayReduction(Box::new(crate::ast::ArrayReduction {
                    kind: red.kind,
                    axes: red
                        .axes
                        .iter()
                        .map(|a| {
                            Ok(BulkInitAxis {
                                name: a.name.clone(),
                                location: a.location,
                                length: a
                                    .length
                                    .as_ref()
                                    .map(|l| self.rewrite_expr(l, must_eval))
                                    .transpose()?,
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    value: Box::new(self.rewrite_expr(&red.value, false)?),
                    bracket_location: red.bracket_location,
                    fallback: self.rewrite_handler(&red.fallback)?,
                    fallback_location: red.fallback_location,
                }))
            }
            ExpressionKind::New(inner) => {
                ExpressionKind::New(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::TextAppend { left, right } => ExpressionKind::TextAppend {
                left: Box::new(self.rewrite_expr(left, must_eval)?),
                right: Box::new(self.rewrite_expr(right, must_eval)?),
            },
            ExpressionKind::TextBuffer { capacity, value } => ExpressionKind::TextBuffer {
                capacity: capacity
                    .as_deref()
                    .map(|c| self.rewrite_expr(c, must_eval).map(Box::new))
                    .transpose()?,
                value: Box::new(self.rewrite_expr(value, must_eval)?),
            },
            ExpressionKind::Deref(inner) => {
                ExpressionKind::Deref(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::Panic(parts) => {
                ExpressionKind::Panic(self.rewrite_template_parts(parts, must_eval)?)
            }
            ExpressionKind::Template(parts) => {
                ExpressionKind::Template(self.rewrite_template_parts(parts, must_eval)?)
            }
            ExpressionKind::Closure(closure) => {
                let mut cloned = closure.clone();
                cloned.function.statements = cloned
                    .function
                    .statements
                    .iter()
                    .map(|s| self.rewrite_statement(s))
                    .collect::<Result<Vec<_>, _>>()?;
                ExpressionKind::Closure(cloned)
            }
            ExpressionKind::CBytes(inner) => {
                ExpressionKind::CBytes(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::CByteLen(inner) => {
                ExpressionKind::CByteLen(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::Len(inner) => {
                ExpressionKind::Len(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::Negate(inner) => {
                ExpressionKind::Negate(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::BitNot(inner) => {
                ExpressionKind::BitNot(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::WrapNegate(inner) => {
                ExpressionKind::WrapNegate(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::SaturatingNegate(inner) => {
                ExpressionKind::SaturatingNegate(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::Not(inner) => {
                ExpressionKind::Not(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::Group(inner) => {
                ExpressionKind::Group(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::Nil
            | ExpressionKind::FunctionValue { .. }
            | ExpressionKind::Char(_)
            | ExpressionKind::Variant { .. }
            | ExpressionKind::Void
            | ExpressionKind::Float(_)
            | ExpressionKind::Integer { .. }
            | ExpressionKind::Bool(_)
            | ExpressionKind::Name(_) => expr.kind.clone(),
        };
        Ok(Expression {
            kind,
            location: expr.location,
            height: expr.height,
        })
    }

    fn rewrite_statement(&mut self, stmt: &Statement) -> Result<Statement, Diagnostic> {
        match stmt {
            Statement::Binding {
                location,
                mutable,
                name,
                annotation,
                dimensions,
                initializer,
            } => Ok(Statement::Binding {
                location: *location,
                mutable: *mutable,
                name: name.clone(),
                annotation: *annotation,
                dimensions: dimensions.clone(),
                initializer: Box::new(self.rewrite_expr(initializer, false)?),
            }),
            Statement::Assign {
                location,
                compound,
                name,
                fields,
                value,
            } => Ok(Statement::Assign {
                location: *location,
                compound: *compound,
                name: name.clone(),
                fields: fields.clone(),
                value: self.rewrite_expr(value, false)?,
            }),
            Statement::Store {
                location,
                operator,
                target,
                value,
            } => Ok(Statement::Store {
                location: *location,
                operator: *operator,
                target: Box::new(self.rewrite_expr(target, false)?),
                value: Box::new(self.rewrite_expr(value, false)?),
            }),
            Statement::Expression(expr) => {
                Ok(Statement::Expression(self.rewrite_expr(expr, false)?))
            }
            Statement::Return(value) => Ok(Statement::Return(self.rewrite_expr(value, false)?)),
            Statement::If {
                branches,
                otherwise,
            } => Ok(Statement::If {
                branches: branches
                    .iter()
                    .map(|(c, b)| {
                        Ok((
                            self.rewrite_expr(c, false)?,
                            b.iter()
                                .map(|s| self.rewrite_statement(s))
                                .collect::<Result<Vec<_>, _>>()?,
                        ))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                otherwise: otherwise
                    .as_ref()
                    .map(|b| {
                        b.iter()
                            .map(|s| self.rewrite_statement(s))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?,
            }),
            Statement::Block(stmts) => Ok(Statement::Block(
                stmts
                    .iter()
                    .map(|s| self.rewrite_statement(s))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Statement::Objection(stmts) => Ok(Statement::Objection(
                stmts
                    .iter()
                    .map(|s| self.rewrite_statement(s))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Statement::Fail(e) => Ok(Statement::Fail(self.rewrite_expr(e, false)?)),
            Statement::Recover(e) => Ok(Statement::Recover(self.rewrite_expr(e, false)?)),
            Statement::Log {
                level,
                parts,
                location,
            } => Ok(Statement::Log {
                level: *level,
                parts: self.rewrite_template_parts(parts, false)?,
                location: *location,
            }),
            Statement::Break(_) | Statement::Continue(_) | Statement::Ignore(_) => Ok(stmt.clone()),
            _ => Ok(stmt.clone()),
        }
    }
}
