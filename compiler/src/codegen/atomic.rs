//! 原子セルの `load`・`#store` を、取得・解放の順序の原子操作として出力する（[runtime.atomic]）。

use super::{ExpressionContext, expressions::expression};
use crate::check::ir::CheckedExpression;

pub(super) fn operation(
    target: &CheckedExpression,
    value: Option<&CheckedExpression>,
    context: &mut ExpressionContext,
) -> String {
    let ty = match target.ty {
        crate::ast::Type::Atomic(leaf) => leaf.ty().c_name(),
        _ => unreachable!("atomic operation on a cell"),
    };
    let place = expression(target, context);
    match value {
        None => format!(
            "({{ {ty} suz_atomic_value; __atomic_load(&({place}), &suz_atomic_value, __ATOMIC_ACQUIRE); suz_atomic_value; }})"
        ),
        Some(value) => {
            let value = expression(value, context);
            format!(
                "({{ {ty} *const suz_atomic_cell = &({place}); {ty} suz_atomic_value = ({value}); __atomic_store(suz_atomic_cell, &suz_atomic_value, __ATOMIC_RELEASE); }})"
            )
        }
    }
}
