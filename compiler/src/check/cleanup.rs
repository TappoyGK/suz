//! `defer`・`errdefer` の位置・本体の制御移動・証明に使う条件を検査する。
//!
//! 本体は宣言位置の字句スコープで検査するが、実行は出口で行う。宣言位置で成り立っていた
//! 書き換えうる値の条件は本体の検査に使わず、出口では本体が書き換えうる値の条件を忘れる。
//!
//! 利用元: [`crate::check::statements`]、[`crate::check::functions`]。
//! 主な対象規則: `[defer.decl]`、`[defer.errdefer]`、`[defer.escape]`、`[defer.proof]`。

use super::{
    arrays::bounds::writes::forget_loop_writes, ir::CheckedStatement, scope::Scope,
    statements::StatementContext,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Expression, ExpressionKind, FailureHandler, Location, Statement,
        visit::{self, Visitor},
    },
};
use std::rc::Rc;

pub(super) fn statement(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let Statement::Defer {
        error,
        location,
        body,
    } = statement
    else {
        unreachable!("matching statement handler")
    };
    if *error {
        if context.bindings.in_cleanup {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "defer.errdefer",
                    "errdefer cannot appear inside a defer or errdefer body"
                ),
            ));
        }
        if context.bindings.errors.is_empty() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "defer.errdefer",
                    "errdefer requires an enclosing function with declared errors"
                ),
            ));
        }
    }
    escapes(body)?;
    let saved_facts = context.bindings.array_bounds.facts.borrow().clone();
    {
        // 本体の実行までに書き換えうる値の条件は使わない。不変の束縛の条件だけを残す。
        let mutable = context
            .bindings
            .locals
            .values()
            .filter(|binding| binding.mutable)
            .map(|binding| binding.id)
            .collect();
        let mut facts = context.bindings.array_bounds.facts.borrow_mut();
        facts.forget_shared();
        facts.forget_locals(&mutable);
    }
    let saved_recovery = context.bindings.recovery.take();
    let saved_cleanup = std::mem::replace(&mut context.bindings.in_cleanup, true);
    let saved_loop_breaks = context.bindings.array_bounds.loop_breaks.take();
    let result = super::statements::block(body, context.bindings, context.next_id, 0);
    *context.bindings.array_bounds.loop_breaks.borrow_mut() = saved_loop_breaks;
    context.bindings.in_cleanup = saved_cleanup;
    context.bindings.recovery = saved_recovery;
    *context.bindings.array_bounds.facts.borrow_mut() = saved_facts;
    let body_checked = result?;
    context
        .bindings
        .cleanups
        .push((Rc::new(body.clone()), *error));
    context.output.push(CheckedStatement::Defer {
        error: *error,
        body: body_checked,
    });
    Ok(())
}

/// 出口で実行する後始末が書き換えうる値の条件を忘れる。`error` が偽なら `errdefer` を除く。
pub(super) fn forget_writes(scope: &Scope, from: usize, error: bool) {
    for (body, error_only) in scope.cleanups[from..].iter().rev() {
        if *error_only && !error {
            continue;
        }
        forget_loop_writes(body, None, scope);
        // 呼び出しの書き換えは、宣言位置より後の参照の捕捉も含めて忘れる。
        let mut facts = scope.array_bounds.facts.borrow_mut();
        facts.forget_shared();
    }
}

/// `return` の値は後始末の前に保持する。`@ensures` が参照できる値のうち、後始末が書き換えうるのは
/// 参照で受け取った仮引数の参照先だけなので、その条件と共有参照先の条件を忘れる。
pub(super) fn forget_for_return(scope: &Scope) {
    if !scope.cleanups.iter().any(|(_, error_only)| !error_only) {
        return;
    }
    let references = scope
        .locals
        .values()
        .filter(|binding| binding.parameter && binding.ty.is_reference())
        .map(|binding| binding.id)
        .collect();
    let mut facts = scope.array_bounds.facts.borrow_mut();
    facts.forget_shared();
    facts.forget_locals(&references);
}

/// 後始末の本体から、本体の外へ抜ける制御移動を探す。
/// break・continue・recoverは、本体の中で開いたループ・error腕の深さで検査する。
fn escapes(body: &[Statement]) -> Result<(), Diagnostic> {
    struct Escapes;
    fn escape(location: Location, what: &str) -> Diagnostic {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "defer.escape",
                "{what} cannot leave a defer or errdefer body"
            ),
        )
    }
    impl<'ast> Visitor<'ast> for Escapes {
        fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
            match statement {
                Statement::Return(value) => return Err(escape(value.location, "return")),
                Statement::Fail(value) => return Err(escape(value.location, "fail")),
                // 入れ子の後始末の本体は、その文の検査で調べる。
                Statement::Defer { .. } => return Ok(()),
                _ => {}
            }
            visit::walk_statement(self, statement)
        }
        fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
            if matches!(expr.kind, ExpressionKind::Closure(_)) {
                return Ok(()); // クロージャー自身のreturnは、その関数に属する。
            }
            let fallback = match &expr.kind {
                ExpressionKind::ArithmeticHandler { fallback, .. }
                | ExpressionKind::Cast { fallback, .. }
                | ExpressionKind::Slice { fallback, .. }
                | ExpressionKind::MultiIndex { fallback, .. } => fallback.as_ref(),
                ExpressionKind::ArrayReduction(reduction) => reduction.fallback.as_ref(),
                _ => None,
            };
            {
                match fallback {
                    Some(FailureHandler::Return { location, .. }) => {
                        return Err(escape(*location, "or return"));
                    }
                    Some(FailureHandler::Fail { location, .. }) => {
                        return Err(escape(*location, "or fail"));
                    }
                    _ => {}
                }
            }
            visit::walk_expression(self, expr)
        }
    }
    Escapes.scope(body, None)
}
