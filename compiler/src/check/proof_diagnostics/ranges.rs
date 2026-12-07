//! 証明に用いた取得値の区間と、配列アクセスに必要な区間を表示する。
use super::*;
use crate::check::{arrays::bounds, ir::Value, value_facts::checked_int_range};

pub(super) fn array(
    error: &mut Diagnostic,
    target: &CheckedExpression,
    start: Option<&CheckedExpression>,
    end: Option<&CheckedExpression>,
    index: bool,
    axis: usize,
    scope: &Scope,
) -> Option<PredExpr> {
    let at = Location {
        line: error.line,
        column: error.column,
    };
    let mut seen = std::collections::BTreeSet::new();
    fn variables(
        value: &CheckedExpression,
        scope: &Scope,
        error: &mut Diagnostic,
        seen: &mut std::collections::BTreeSet<(usize, usize)>,
        at: Location,
    ) {
        if let Value::Local(id) = value.value
            && seen.insert((id, value.proof))
            && let Some((name, _)) = local(id, scope, None)
            && let Some(range) = checked_int_range(value, scope)
        {
            note(
                error,
                at,
                format!(
                    "known range of {name} at evaluation: {}..={}",
                    range.min, range.max
                ),
            );
        }
        value
            .value
            .visit_constant_children(&mut |child| variables(child, scope, error, seen, at));
    }
    for value in [start, end].into_iter().flatten() {
        variables(value, scope, error, &mut seen, at);
        if let Some(range) = checked_int_range(value, scope) {
            let text = checked(value, scope).unwrap_or_else(|| "index expression".into());
            note(
                error,
                at,
                format!("calculated range of {text}: {}..={}", range.min, range.max),
            );
        }
    }
    let (known, affine) = bounds::target_dim_info(target, axis, scope);
    let known = known.or_else(|| {
        let affine = affine?;
        let (lo, hi) = scope
            .array_bounds
            .facts
            .borrow()
            .proven_bounds(&affine.term);
        lo.filter(|lo| Some(*lo) == hi)?.checked_add(affine.offset)
    });
    if let Some(length) = known {
        let name = checked(target, scope).unwrap_or_else(|| "array".into());
        let requirement = if index {
            if length == 0 {
                "no valid index (the axis is empty)".into()
            } else {
                format!("index in 0..={}", length - 1)
            }
        } else {
            format!("0 <= start <= end <= {length}")
        };
        note(
            error,
            at,
            format!(
                "axis {} of {name} has length {length}; required: {requirement}",
                axis + 1
            ),
        );
        return Some(PredExpr::compare(
            crate::ast::ComparisonOperator::Equal,
            PredExpr::Len(Box::new(display_predicate(target)?), axis),
            PredExpr::Int(length),
            true,
        ));
    }
    None
}
