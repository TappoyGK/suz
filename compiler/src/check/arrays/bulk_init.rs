//! 一括演算による新しい配列の確保と初期化（`new #[=> 式]`、`new #[y, x => 式]` 等）を検査する。
//!
//! 利用元: [`crate::check::arena`]。
//! 主な対象規則: `[array.bulk]`、`[array.bulk-ops]`、`[array.bulk-axes]`、`[array.initializer-type]`。

use super::{bounds, bulk};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FailureHandler, Location, Type, arrays::ArrayIndexType},
    check::{
        expression,
        ir::{BulkInput, CheckedArrayBulkInit, CheckedBulkInitKind, CheckedExpression, Value},
        scope::Scope,
        statements::Binding,
    },
};

pub(super) fn infer_element_type(
    axes: &[crate::ast::BulkInitAxis],
    value: &Expression,
    scope: &Scope,
) -> Option<Type> {
    if axes.is_empty() {
        let (_, elem) = infer_unindexed_shape_and_elem(value, scope)?;
        return (elem != Type::Void).then_some(elem);
    }
    let mut guard = BulkLocalsGuard::new(scope);
    for axis in axes {
        let enum_ty = axis.length.as_ref().and_then(|len_expr| {
            if let ExpressionKind::Name(name) = &len_expr.kind
                && crate::parser::names::is_type_spelling(name)
            {
                scope
                    .enum_names
                    .get(name.as_str())
                    .map(|&id| &scope.enums[id])
                    .filter(|d| !d.ty.is_error)
                    .map(|d| d.ty)
            } else {
                None
            }
        });
        let ty = enum_ty
            .map(Type::Enum)
            .unwrap_or(Type::Integer(crate::ast::IntegerType::Len));
        guard.insert(
            axis.name.clone(),
            Binding::local(0, ty, false, true, axis.location),
        );
    }
    let elem = expression::operand_type(value, scope)
        .unwrap_or_else(|| expression::default_type(value, scope));
    drop(guard);
    (elem != Type::Void).then_some(elem)
}

pub(in crate::check) fn infer_type(
    axes: &[crate::ast::BulkInitAxis],
    value: &Expression,
    soa: bool,
    scope: &Scope,
) -> Option<Type> {
    if axes.is_empty() {
        let (dims, elem) = infer_unindexed_shape_and_elem(value, scope)?;
        if elem == Type::Void {
            return None;
        }
        return Some(
            scope
                .structs
                .arrays
                .borrow_mut()
                .intern_dims(elem, dims, soa)
                .array_reference(true),
        );
    }
    let mut dims: Vec<Option<ArrayIndexType>> = Vec::with_capacity(axes.len());
    let mut guard = BulkLocalsGuard::new(scope);
    for axis in axes {
        let dim_ty = axis.length.as_ref().and_then(|len_expr| {
            if let ExpressionKind::Name(name) = &len_expr.kind
                && crate::parser::names::is_type_spelling(name)
            {
                scope
                    .enum_names
                    .get(name.as_str())
                    .map(|&id| &scope.enums[id])
                    .filter(|d| !d.ty.is_error)
                    .map(|d| ArrayIndexType::Enum(d.ty))
                    .or_else(|| {
                        scope
                            .range_names
                            .get(name.as_str())
                            .map(|&id| ArrayIndexType::Range(scope.ranges[id].ty))
                    })
            } else {
                None
            }
        });
        dims.push(dim_ty);
        let ty = dim_ty
            .map(ArrayIndexType::ty)
            .unwrap_or(Type::Integer(crate::ast::IntegerType::Len));
        guard.insert(
            axis.name.clone(),
            Binding::local(0, ty, false, true, axis.location),
        );
    }
    let elem = expression::operand_type(value, scope)
        .unwrap_or_else(|| expression::default_type(value, scope));
    drop(guard);
    if elem == Type::Void {
        return None;
    }
    Some(
        scope
            .structs
            .arrays
            .borrow_mut()
            .intern_dims(elem, dims, soa)
            .array_reference(true),
    )
}

fn infer_unindexed_shape_and_elem(
    expr: &Expression,
    scope: &Scope,
) -> Option<(Vec<Option<ArrayIndexType>>, Type)> {
    fn first_array_dims(expr: &Expression, scope: &Scope) -> Option<Vec<Option<ArrayIndexType>>> {
        if let Some(ty) = expression::operand_type(expr, scope)
            && !ty.is_nilable()
            && let Some(id) = ty.array_id()
        {
            return Some(scope.structs.arrays.borrow().get(id).dims.clone());
        }
        match &expr.kind {
            ExpressionKind::Group(inner)
            | ExpressionKind::Negate(inner)
            | ExpressionKind::WrapNegate(inner)
            | ExpressionKind::SaturatingNegate(inner)
            | ExpressionKind::BitNot(inner)
            | ExpressionKind::Not(inner)
            | ExpressionKind::Cast { operand: inner, .. }
            | ExpressionKind::ArithmeticHandler { operand: inner, .. } => {
                first_array_dims(inner, scope)
            }
            ExpressionKind::Binary { left, right, .. } => {
                first_array_dims(left, scope).or_else(|| first_array_dims(right, scope))
            }
            _ => None,
        }
    }
    fn elem_type(expr: &Expression, scope: &Scope) -> Option<Type> {
        match &expr.kind {
            ExpressionKind::Group(inner)
            | ExpressionKind::Negate(inner)
            | ExpressionKind::WrapNegate(inner)
            | ExpressionKind::SaturatingNegate(inner)
            | ExpressionKind::BitNot(inner)
            | ExpressionKind::Not(inner)
            | ExpressionKind::ArithmeticHandler { operand: inner, .. } => elem_type(inner, scope),
            ExpressionKind::Cast { target, .. } => Some(*target),
            ExpressionKind::Binary {
                operator,
                left,
                right,
            } => {
                let lt = elem_type(left, scope);
                let rt = elem_type(right, scope);
                if scope.has_operator_methods
                    && let Some(owner) = lt
                    && matches!(owner, Type::Struct(_))
                {
                    let prefix =
                        format!("{}.{}@", scope.method_owner_name(owner), operator.symbol());
                    let exact_name = rt.map(|r| format!("{prefix}{r:?}"));
                    if let Some(sig) = exact_name
                        .as_deref()
                        .and_then(|n| scope.functions.get(n))
                        .or_else(|| {
                            scope
                                .functions
                                .iter()
                                .find(|(n, f)| n.starts_with(&prefix) && f.parameters.len() == 2)
                                .map(|(_, f)| f)
                        })
                    {
                        return Some(sig.result);
                    }
                }
                lt.or(rt)
            }
            _ => {
                let ty = expression::operand_type(expr, scope)?;
                if !ty.is_nilable()
                    && let Some(id) = ty.array_id()
                {
                    Some(scope.structs.arrays.borrow().get(id).element)
                } else {
                    Some(ty)
                }
            }
        }
    }
    let dims = first_array_dims(expr, scope)?;
    let elem = elem_type(expr, scope)?;
    Some((dims, elem))
}

pub(in crate::check) fn check(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::ArrayBulkInit {
        axes,
        value,
        readonly: _,
        soa,
    } = &expr.kind
    else {
        unreachable!("array bulk init checker requires ArrayBulkInit")
    };

    let expected_array = expected.and_then(|ty| {
        ty.array_id().map(|id| {
            let arrays = scope.structs.arrays.borrow();
            let arr = arrays.get(id);
            (arr.element, arr.dims.clone(), arr.soa)
        })
    });
    if let Some((_, _, exp_soa)) = &expected_array
        && *exp_soa != *soa
    {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.initializer-type",
                "cannot convert between soa and normal array layouts"
            ),
        ));
    }

    if !axes.is_empty() {
        return super::bulk_init_axes::check(
            expr.location,
            axes,
            value,
            *soa,
            expected_array,
            scope,
        );
    }

    check_unindexed(expr.location, value, *soa, expected_array, scope)
}

pub(super) struct BulkLocalsGuard<'a> {
    scope: &'a Scope,
    saved: Vec<(String, Option<Binding>)>,
}

impl<'a> BulkLocalsGuard<'a> {
    pub(super) fn new(scope: &'a Scope) -> Self {
        Self {
            scope,
            saved: Vec::new(),
        }
    }

    pub(super) fn insert(&mut self, name: String, binding: Binding) {
        let prev = self
            .scope
            .bulk_scope
            .borrow_mut()
            .locals
            .insert(name.clone(), binding);
        self.saved.push((name, prev));
    }
}

impl Drop for BulkLocalsGuard<'_> {
    fn drop(&mut self) {
        let mut bulk = self.scope.bulk_scope.borrow_mut();
        for (name, prev) in self.saved.drain(..).rev() {
            if let Some(binding) = prev {
                bulk.locals.insert(name, binding);
            } else {
                bulk.locals.remove(&name);
            }
        }
    }
}

pub(super) struct LoweredUnindexed {
    pub lowered: Expression,
    pub dims: Vec<Option<ArrayIndexType>>,
    pub inputs: Vec<BulkInput>,
}

pub(super) fn lower_unindexed<'a>(
    location: Location,
    value: &Expression,
    expected_elem: Option<Type>,
    allow_mask: bool,
    guard: &mut BulkLocalsGuard<'a>,
    scope: &'a Scope,
) -> Result<LoweredUnindexed, Diagnostic> {
    let mut lowerer = UnindexedInitLowerer {
        scope,
        guard,
        allow_mask,
        first_dims: None,
        first_dims_affine: Vec::new(),
        inputs: Vec::new(),
    };
    let lowered = lowerer.lower_expr(value, false, expected_elem)?;
    let Some(dims) = lowerer.first_dims.take() else {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.bulk",
                "bulk array operation without axes requires at least one array reference"
            ),
        ));
    };
    let inputs = std::mem::take(&mut lowerer.inputs);
    Ok(LoweredUnindexed {
        lowered,
        dims,
        inputs,
    })
}

fn check_unindexed(
    location: Location,
    value: &Expression,
    soa: bool,
    expected_array: Option<(Type, Vec<Option<ArrayIndexType>>, bool)>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let expected_elem = expected_array.as_ref().map(|(e, _, _)| *e);
    let mut guard = BulkLocalsGuard::new(scope);

    let LoweredUnindexed {
        lowered: lowered_rhs,
        dims,
        inputs,
    } = lower_unindexed(location, value, expected_elem, false, &mut guard, scope)?;

    if let Some((_, exp_dims, _)) = &expected_array
        && *exp_dims != dims
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.initializer-type",
                "bulk array initialization shape or index kind does not match expected array type"
            ),
        ));
    }

    let element_value = expression::coerced(&lowered_rhs, expected_elem, scope)?;
    drop(guard);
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

    let array_ty = scope
        .structs
        .arrays
        .borrow_mut()
        .intern_dims(element_value.ty, dims, soa);
    Ok(CheckedExpression {
        proof: 0,
        ty: array_ty,
        value: Value::ArrayBulkInit(Box::new(CheckedArrayBulkInit {
            kind: CheckedBulkInitKind::Unindexed { inputs },
            element_value,
            location,
        })),
    })
}

struct UnindexedInitLowerer<'a, 'b> {
    scope: &'a Scope,
    guard: &'b mut BulkLocalsGuard<'a>,
    allow_mask: bool,
    first_dims: Option<Vec<Option<ArrayIndexType>>>,
    first_dims_affine: Vec<Option<super::facts::Affine>>,
    inputs: Vec<BulkInput>,
}

impl UnindexedInitLowerer<'_, '_> {
    fn lower_expr(
        &mut self,
        expr: &Expression,
        in_fallback: bool,
        expected_scalar: Option<Type>,
    ) -> Result<Expression, Diagnostic> {
        let has_array = bulk::contains_array_expr(expr, self.scope);
        match &expr.kind {
            ExpressionKind::Group(inner) => {
                let lowered = self.lower_expr(inner, in_fallback, expected_scalar)?;
                Ok(Expression {
                    height: lowered.height + 1,
                    location: expr.location,
                    kind: ExpressionKind::Group(Box::new(lowered)),
                })
            }
            ExpressionKind::Binary {
                operator,
                left,
                right,
            } if has_array => {
                let l = self.lower_expr(left, in_fallback, None)?;
                let r = self.lower_expr(right, in_fallback, None)?;
                Ok(Expression {
                    height: l.height.max(r.height) + 1,
                    location: expr.location,
                    kind: ExpressionKind::Binary {
                        operator: *operator,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                })
            }
            ExpressionKind::Negate(inner) if has_array => {
                let inner = self.lower_expr(inner, in_fallback, None)?;
                Ok(Expression {
                    height: inner.height + 1,
                    location: expr.location,
                    kind: ExpressionKind::Negate(Box::new(inner)),
                })
            }
            ExpressionKind::WrapNegate(inner) if has_array => {
                let inner = self.lower_expr(inner, in_fallback, None)?;
                Ok(Expression {
                    height: inner.height + 1,
                    location: expr.location,
                    kind: ExpressionKind::WrapNegate(Box::new(inner)),
                })
            }
            ExpressionKind::SaturatingNegate(inner) if has_array => {
                let inner = self.lower_expr(inner, in_fallback, None)?;
                Ok(Expression {
                    height: inner.height + 1,
                    location: expr.location,
                    kind: ExpressionKind::SaturatingNegate(Box::new(inner)),
                })
            }
            ExpressionKind::BitNot(inner) if has_array => {
                let inner = self.lower_expr(inner, in_fallback, None)?;
                Ok(Expression {
                    height: inner.height + 1,
                    location: expr.location,
                    kind: ExpressionKind::BitNot(Box::new(inner)),
                })
            }
            ExpressionKind::Not(inner) if has_array => {
                let inner = self.lower_expr(inner, in_fallback, None)?;
                Ok(Expression {
                    height: inner.height + 1,
                    location: expr.location,
                    kind: ExpressionKind::Not(Box::new(inner)),
                })
            }
            ExpressionKind::Logical {
                operator,
                left,
                right,
            } if self.allow_mask && has_array => {
                let l = self.lower_expr(left, in_fallback, Some(Type::Bool))?;
                let r = self.lower_expr(right, in_fallback, Some(Type::Bool))?;
                Ok(Expression {
                    height: l.height.max(r.height) + 1,
                    location: expr.location,
                    kind: ExpressionKind::Logical {
                        operator: *operator,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                })
            }
            ExpressionKind::Comparison {
                locations,
                operators,
                operands,
            } if self.allow_mask && has_array => {
                let mut lowered_ops = Vec::with_capacity(operands.len());
                let mut max_h = 0;
                for op in operands {
                    let l = self.lower_expr(op, in_fallback, None)?;
                    max_h = max_h.max(l.height);
                    lowered_ops.push(l);
                }
                Ok(Expression {
                    height: max_h + 1,
                    location: expr.location,
                    kind: ExpressionKind::Comparison {
                        locations: locations.clone(),
                        operators: operators.clone(),
                        operands: lowered_ops,
                    },
                })
            }
            ExpressionKind::Cast {
                kind,
                operand,
                target,
                fallback,
            } if has_array => {
                bulk::check_no_return_handler(fallback.as_ref())?;
                let lowered_op = self.lower_expr(operand, in_fallback, None)?;
                let lowered_fb = self.lower_handler(fallback.as_ref())?;
                Ok(Expression {
                    height: expr.height,
                    location: expr.location,
                    kind: ExpressionKind::Cast {
                        kind: *kind,
                        operand: Box::new(lowered_op),
                        target: *target,
                        fallback: lowered_fb,
                    },
                })
            }
            ExpressionKind::ArithmeticHandler { operand, fallback } if has_array => {
                bulk::check_no_return_handler(fallback.as_ref())?;
                let lowered_op = self.lower_expr(operand, in_fallback, expected_scalar)?;
                let lowered_fb = self.lower_handler(fallback.as_ref())?;
                Ok(Expression {
                    height: expr.height,
                    location: expr.location,
                    kind: ExpressionKind::ArithmeticHandler {
                        operand: Box::new(lowered_op),
                        fallback: lowered_fb,
                    },
                })
            }
            _ => {
                if has_array {
                    self.lower_array_leaf(expr)
                } else if in_fallback {
                    Ok(expr.clone())
                } else {
                    self.lower_scalar(expr, expected_scalar)
                }
            }
        }
    }

    fn lower_handler(
        &mut self,
        handler: Option<&FailureHandler>,
    ) -> Result<Option<FailureHandler>, Diagnostic> {
        let Some(handler) = handler else {
            return Ok(None);
        };
        match handler {
            FailureHandler::Value(expr) => {
                if bulk::contains_array_expr(expr, self.scope) {
                    let lowered = self.lower_expr(expr, true, None)?;
                    Ok(Some(FailureHandler::Value(Box::new(lowered))))
                } else {
                    Ok(Some(FailureHandler::Value(expr.clone())))
                }
            }
            other => Ok(Some(other.clone())),
        }
    }

    fn lower_array_leaf(&mut self, expr: &Expression) -> Result<Expression, Diagnostic> {
        let checked = expression::expression(expr, None, self.scope)?;
        let Some(in_array_id) = checked.ty.array_id() else {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.bulk-ops",
                    "expected array reference in bulk expression"
                ),
            ));
        };
        if checked.ty.is_nilable() {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.value", "use let before accessing a nilable array"),
            ));
        }
        let (in_dims, elem_ty) = {
            let arrays = self.scope.structs.arrays.borrow();
            let array = arrays.get(in_array_id);
            (array.dims.clone(), array.element)
        };

        let lengths_proven: Vec<bool> = if let Some(first_dims) = &self.first_dims {
            if in_dims.len() != first_dims.len() {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.bulk",
                        "all arrays in bulk initialization must have the same rank"
                    ),
                ));
            }
            if in_dims != *first_dims {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.bulk",
                        "cannot mix index-typed arrays with integer-indexed or differently-indexed arrays in bulk initialization"
                    ),
                ));
            }
            (0..in_dims.len())
                .map(|axis| {
                    first_dims[axis].is_some()
                        || self.first_dims_affine[axis].as_ref().is_some_and(|len| {
                            bounds::proves_same_dim_length(len, &checked, axis, self.scope)
                        })
                })
                .collect()
        } else {
            let rank = in_dims.len();
            self.first_dims_affine = (0..rank)
                .map(|axis| bounds::target_dim_affine(&checked, axis, self.scope))
                .collect();
            self.first_dims = Some(in_dims);
            vec![true; rank]
        };

        let array_id = self.scope.alloc_bulk_id();
        let elem_id = self.scope.alloc_bulk_id();
        let name = format!("$bulk_elem_{elem_id}");
        self.guard.insert(
            name.clone(),
            Binding::local(elem_id, elem_ty, false, true, expr.location),
        );
        self.inputs.push(BulkInput::Array {
            array_id,
            elem_id,
            expr: checked,
            lengths_proven,
            location: expr.location,
        });
        Ok(Expression {
            height: 1,
            location: expr.location,
            kind: ExpressionKind::Name(name),
        })
    }

    fn lower_scalar(
        &mut self,
        expr: &Expression,
        expected: Option<Type>,
    ) -> Result<Expression, Diagnostic> {
        if bulk::is_untyped_literal_expr(expr) {
            return Ok(expr.clone());
        }
        let checked = if let Some(ty) = expected {
            expression::coerced(expr, Some(ty), self.scope)?
        } else {
            expression::expression(expr, None, self.scope)?
        };
        let local_id = self.scope.alloc_bulk_id();
        let name = format!("$bulk_scalar_{local_id}");
        self.guard.insert(
            name.clone(),
            Binding::local(local_id, checked.ty, false, true, expr.location),
        );
        self.inputs.push(BulkInput::Scalar {
            local_id,
            expr: checked,
        });
        Ok(Expression {
            height: 1,
            location: expr.location,
            kind: ExpressionKind::Name(name),
        })
    }
}
