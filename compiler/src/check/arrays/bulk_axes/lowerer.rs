//! 多次元軸束縛一括書き込みの右辺走査と準備評価入力の抽出を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[array.bulk-axes]`、`[array.bulk-handler]`、`[array.index]`、`[array.value]`、`[array.enum-index]`。
use std::collections::HashMap;

use super::super::bounds;
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Expression, ExpressionKind, FailureHandler, FieldInitializer, Location, MatchArm,
        Statement, TemplatePart, Type,
        arrays::ArrayIndexType,
        visit::{Visitor, walk_expression},
    },
    check::{
        expression,
        ir::{AxisBulkInput, AxisIndexSlot},
        statements::{Binding, StatementContext},
    },
};

pub(super) struct AxisLowerer<'a, 'b> {
    pub(super) context: &'a mut StatementContext<'b>,
    pub(super) axis_map: HashMap<String, usize>,
    pub(super) out_dims_affine: Vec<Option<super::super::facts::Affine>>,
    pub(super) target_dims: Vec<Option<ArrayIndexType>>,
    pub(super) inputs: Vec<AxisBulkInput>,
    pub(super) temp_names: Vec<String>,
}

impl AxisLowerer<'_, '_> {
    pub(super) fn cleanup(
        &mut self,
        axes: &[(String, Location)],
        saved_loop_depth: usize,
        pre_loop_facts: Option<super::super::facts::Facts>,
    ) {
        for name in self.temp_names.drain(..) {
            self.context.bindings.remove_local(&name);
        }
        for (name, _) in axes {
            self.context.bindings.remove_local(name);
        }
        self.context.bindings.loop_depth = saved_loop_depth;
        if let Some(facts) = pre_loop_facts {
            *self.context.bindings.array_bounds.facts.borrow_mut() = facts;
        } else {
            *self.context.bindings.array_bounds.facts.borrow_mut() =
                super::super::facts::Facts::default();
        }
    }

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
        impl<'ast> Visitor<'ast> for Finder<'_> {
            fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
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

        let checked_target = expression::expression(target, None, self.context.bindings)?;
        let Some(in_array_id) = checked_target.ty.array_id() else {
            return Err(target.start_location().error(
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
            let arrays = self.context.bindings.structs.arrays.borrow();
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

        let mut slots = Vec::with_capacity(indices.len());
        for (dim, idx) in indices.iter().enumerate() {
            if let Some(axis_index) = self.bare_axis(idx) {
                if in_dims[dim] != self.target_dims[axis_index] {
                    return Err(idx.start_location().error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.enum-index",
                            "axis index kind does not match array dimension"
                        ),
                    ));
                }
                let length_proven = in_dims[dim].is_some()
                    || self.out_dims_affine[axis_index]
                        .as_ref()
                        .is_some_and(|len| {
                            bounds::proves_same_dim_length(
                                len,
                                &checked_target,
                                dim,
                                self.context.bindings,
                            )
                        });
                slots.push(AxisIndexSlot::Axis {
                    axis_index,
                    length_proven,
                });
            } else if let Some(dim_ty) = in_dims[dim] {
                let checked_idx =
                    super::super::check_typed_index(idx, dim_ty, self.context.bindings)?;
                let local_id = *self.context.next_id;
                *self.context.next_id += 1;
                slots.push(AxisIndexSlot::Fixed {
                    local_id,
                    expr: checked_idx,
                    bounds_proven: true,
                    location: idx.location,
                });
            } else {
                let mut checked_idx = super::super::bound(idx, self.context.bindings)?;
                if checked_target.ty.is_readonly_array()
                    && bounds::invalid_constant_index(
                        &checked_target,
                        &checked_idx,
                        dim,
                        self.context.bindings,
                    )
                {
                    return Err(idx.start_location().error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.constant-index",
                            "constant array index is out of bounds"
                        ),
                    ));
                }
                let step_proof = bounds::index(
                    &checked_target,
                    &checked_idx,
                    dim,
                    false,
                    self.context.bindings,
                );
                // 空の要素環境は、反復前に実行する固定添字の検査を消す根拠にしない。
                let bounds_proven = step_proof.is_some()
                    && !self
                        .context
                        .bindings
                        .array_bounds
                        .facts
                        .borrow()
                        .infeasible();
                if bounds_proven {
                    bounds::narrow(&mut checked_idx, self.context.bindings);
                }
                let local_id = *self.context.next_id;
                *self.context.next_id += 1;
                slots.push(AxisIndexSlot::Fixed {
                    local_id,
                    expr: checked_idx,
                    bounds_proven,
                    location: idx.location,
                });
            }
        }

        let array_id = *self.context.next_id;
        *self.context.next_id += 1;
        let elem_id = *self.context.next_id;
        *self.context.next_id += 1;
        let temp_name = format!("$axis_elem_{elem_id}");
        self.context.bindings.insert_local(
            temp_name.clone(),
            Binding::local(elem_id, in_elem_ty, false, true, location),
        );
        self.temp_names.push(temp_name.clone());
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

    fn rewrite_pattern(
        &mut self,
        pattern: &crate::ast::MatchPattern,
    ) -> Result<crate::ast::MatchPattern, Diagnostic> {
        Ok(match pattern {
            crate::ast::MatchPattern::Wildcard => crate::ast::MatchPattern::Wildcard,
            crate::ast::MatchPattern::Value(p) => {
                crate::ast::MatchPattern::Value(self.rewrite_expr(p, false)?)
            }
            crate::ast::MatchPattern::Range {
                start,
                end,
                inclusive,
            } => crate::ast::MatchPattern::Range {
                start: Box::new(self.rewrite_expr(start, false)?),
                end: Box::new(self.rewrite_expr(end, false)?),
                inclusive: *inclusive,
            },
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
                    arm.pattern = self.rewrite_pattern(&arm.pattern)?;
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

    pub(super) fn rewrite_expr(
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
                        return Err(idx.start_location().error(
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
                        let is_1d_array = expression::operand_type(target, self.context.bindings)
                            .and_then(|ty| (!ty.is_nilable()).then(|| ty.array_id()).flatten())
                            .is_some_and(|id| {
                                self.context.bindings.structs.arrays.borrow().get(id).rank() == 1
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
                        let is_array = expression::operand_type(target, self.context.bindings)
                            .and_then(Type::array_id)
                            .is_some();
                        if is_array {
                            return Err(idx.start_location().error(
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
                    let pattern = self.rewrite_pattern(&arm.pattern)?;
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
            ExpressionKind::MatchType { subject, arms } => ExpressionKind::MatchType {
                subject: *subject,
                arms: arms
                    .iter()
                    .map(|arm| {
                        Ok(crate::ast::TypeArm {
                            pattern: arm.pattern,
                            bindings: arm.bindings.clone(),
                            first: arm.first,
                            location: arm.location,
                            body: self.rewrite_expr(&arm.body, false)?,
                        })
                    })
                    .collect::<Result<_, Diagnostic>>()?,
            },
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
                type_arguments,
                arguments,
            } => ExpressionKind::MethodCall {
                target: Box::new(self.rewrite_expr(target, must_eval)?),
                name: name.clone(),
                mutable: *mutable,
                type_arguments: type_arguments.clone(),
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
                        Ok(crate::ast::BulkInitAxis {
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
                            Ok(crate::ast::BulkInitAxis {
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
            ExpressionKind::AtomicInit(inner) => {
                ExpressionKind::AtomicInit(Box::new(self.rewrite_expr(inner, must_eval)?))
            }
            ExpressionKind::KnobInit(inner) => {
                ExpressionKind::KnobInit(Box::new(self.rewrite_expr(inner, must_eval)?))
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
            ExpressionKind::Panic(body) => {
                ExpressionKind::Panic(Box::new(self.rewrite_expr(body, must_eval)?))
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
            ExpressionKind::Disjoint(left, right) => ExpressionKind::Disjoint(
                Box::new(self.rewrite_expr(left, must_eval)?),
                Box::new(self.rewrite_expr(right, must_eval)?),
            ),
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
            | ExpressionKind::Embed { .. }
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
            Statement::Return(value, keyword) => Ok(Statement::Return(
                self.rewrite_expr(value, false)?,
                *keyword,
            )),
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
            Statement::Fail(e, keyword) => {
                Ok(Statement::Fail(self.rewrite_expr(e, false)?, *keyword))
            }
            Statement::Recover(e, keyword) => {
                Ok(Statement::Recover(self.rewrite_expr(e, false)?, *keyword))
            }
            Statement::Log {
                level,
                body,
                location,
            } => Ok(Statement::Log {
                level: *level,
                body: self.rewrite_expr(body, false)?,
                location: *location,
            }),
            Statement::Break(_) | Statement::Continue(_) | Statement::Ignore(_) => Ok(stmt.clone()),
            _ => Ok(stmt.clone()),
        }
    }
}
