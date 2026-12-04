//! 軸束縛による多次元配列の一括書き込み（`out#[y, x] = 式`、複合代入）を検査する。
//!
//! 利用元: [`super::bulk`]。
//! 主な対象規則: `[array.bulk]`、`[array.bulk-eval]`、`[array.bulk-bounds]`、`[array.bulk-handler]`。

mod lowerer;
use lowerer::AxisLowerer;
use std::collections::HashMap;

use super::bounds;
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        ArrayBulkWrite, AssignmentOperator, Expression, ExpressionKind, IntegerType, Location,
        Type, arrays::ArrayIndexType,
    },
    check::{
        control::lower_return_handler,
        expression,
        ir::{
            AxisIndexSlot, CheckedAxisBulkWrite, CheckedBulkAxis, CheckedExpression,
            CheckedStatement,
        },
        statements::{Binding, StatementContext},
    },
};

pub(super) fn check(
    bulk: &ArrayBulkWrite,
    axes: &[(String, Location)],
    mut target: CheckedExpression,
    target_dims: Vec<Option<ArrayIndexType>>,
    out_elem_ty: Type,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    if axes.len() != target_dims.len() {
        return Err(bulk.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.write",
                "axis count ({}) does not match array rank ({})",
                axes.len(),
                target_dims.len()
            ),
        ));
    }

    let mut axis_map: HashMap<String, usize> = HashMap::with_capacity(axes.len());
    for (idx, (name, loc)) in axes.iter().enumerate() {
        if axis_map.contains_key(name) {
            return Err(loc.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.duplicate", "duplicate axis variable '{name}'"),
            ));
        }
        if context.bindings.functions.contains_key(name)
            || context.bindings.is_type_name(name)
            || context.bindings.contains_key(name)
        {
            return Err(loc.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.shadowing", "axis variable shadows an existing name"),
            ));
        }
        axis_map.insert(name.clone(), idx);
    }

    lower_return_handler(
        &mut target,
        &mut context.output,
        context.next_id,
        bulk.target.location,
    );

    let mut out_dims_affine = Vec::with_capacity(target_dims.len());
    for axis in 0..target_dims.len() {
        out_dims_affine.push(bounds::target_dim_affine(&target, axis, context.bindings));
    }

    let pre_loop_facts = if context.bindings.array_bounds.facts.borrow().is_empty() {
        None
    } else {
        Some(context.bindings.array_bounds.facts.borrow().clone())
    };

    let mut checked_axes = Vec::with_capacity(axes.len());
    for (d, (name, loc)) in axes.iter().enumerate() {
        let local_id = *context.next_id;
        *context.next_id += 1;
        let is_typed = target_dims[d].is_some();
        let ty = target_dims[d]
            .map(ArrayIndexType::ty)
            .unwrap_or(Type::Integer(IntegerType::Len));
        context.bindings.insert_local(
            name.clone(),
            Binding::local(local_id, ty, false, true, *loc),
        );
        bounds::register_nonneg(local_id, ty, context.bindings);
        if !is_typed {
            bounds::axis_index_bound(local_id, &target, d, *loc, context.bindings);
        }
        checked_axes.push(CheckedBulkAxis { local_id, ty });
    }

    context.bindings.program_loops_used.set(true);
    let saved_loop_depth = context.bindings.loop_depth;
    context.bindings.loop_depth = saved_loop_depth + 1;

    let mut lowerer = AxisLowerer {
        context,
        axis_map,
        out_dims_affine,
        target_dims,
        inputs: Vec::new(),
        temp_names: Vec::new(),
    };

    let lowered_rhs = lowerer.rewrite_expr(&bulk.value, true);

    let (out_elem_id, element_result) = match lowered_rhs {
        Ok(rhs) => {
            if let Some(AssignmentOperator::Binary(bin_op)) = bulk.operator {
                let id = *lowerer.context.next_id;
                *lowerer.context.next_id += 1;
                let temp_name = format!("$axis_out_{id}");
                lowerer.context.bindings.insert_local(
                    temp_name.clone(),
                    Binding::local(id, out_elem_ty, false, true, bulk.location),
                );
                lowerer.temp_names.push(temp_name.clone());
                let compound_expr = Expression {
                    kind: ExpressionKind::Binary {
                        operator: bin_op,
                        left: Box::new(Expression {
                            kind: ExpressionKind::Name(temp_name),
                            location: bulk.location,
                            height: 0,
                        }),
                        right: Box::new(rhs),
                    },
                    location: bulk.location,
                    height: 0,
                };
                let checked = crate::check::operator_methods::compound(
                    &compound_expr,
                    out_elem_ty,
                    lowerer.context.bindings,
                );
                (Some(id), checked)
            } else {
                let checked =
                    expression::coerced(&rhs, Some(out_elem_ty), lowerer.context.bindings);
                (None, checked)
            }
        }
        Err(err) => (None, Err(err)),
    };

    let inputs = std::mem::take(&mut lowerer.inputs);
    lowerer.cleanup(axes, saved_loop_depth, pre_loop_facts);

    let element_value = element_result?;
    if super::bulk::contains_return_handler_ir(&element_value) {
        return Err(bulk.value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.bulk-handler",
                "or return is not allowed inside a bulk write element expression"
            ),
        ));
    }

    let mut lowered_inputs = Vec::with_capacity(inputs.len());
    for mut input in inputs {
        lower_return_handler(
            &mut input.expr,
            &mut context.output,
            context.next_id,
            input.location,
        );
        for slot in &mut input.slots {
            if let AxisIndexSlot::Fixed { expr, location, .. } = slot {
                lower_return_handler(expr, &mut context.output, context.next_id, *location);
            }
        }
        lowered_inputs.push(input);
    }

    context
        .bindings
        .array_bounds
        .facts
        .borrow_mut()
        .change_at(bulk.location, |facts| facts.forget_shared());
    context
        .output
        .push(CheckedStatement::ArrayAxisBulkWrite(Box::new(
            CheckedAxisBulkWrite {
                iteration_location: bulk.target.location,
                target,
                axes: checked_axes,
                inputs: lowered_inputs,
                out_elem_id,
                element_value,
                location: bulk.location,
            },
        )));
    Ok(())
}
