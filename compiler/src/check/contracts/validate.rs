//! 関数の契約（`@expects`・`@ensures`）のAST検証・型検査・関数本体での仮定登録を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[contract.decl]`、`[contract.expr]`、`[contract.return]`。
use super::super::{
    arrays::bounds::{affine, eval_condition, pred_expr_from_checked},
    exact::{Exact, ExactKind},
    ir::{CheckedExpression, IntegerOperation, Value},
    scope::Scope,
    statements::Binding,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        BinaryOperator, Contract, ContractKind, Expression, ExpressionKind, Location,
        LogicalOperator, Type,
    },
    numeric::Int,
};

fn expr_error(location: Location, message: &str) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("contract.expr", "{message}"),
    )
}

/// 契約式の AST が許可された純粋・組み込み操作のみで構成されているかを検査する。
fn validate_ast(expr: &Expression, allow_return: bool, scope: &Scope) -> Result<(), Diagnostic> {
    match &expr.kind {
        ExpressionKind::Integer { .. }
        | ExpressionKind::Float(_)
        | ExpressionKind::Bool(_)
        | ExpressionKind::Char(_)
        | ExpressionKind::Nil
        | ExpressionKind::Variant { .. } => Ok(()),
        ExpressionKind::Template(parts) => {
            if parts
                .iter()
                .all(|p| matches!(p, crate::ast::TemplatePart::Text(_)))
            {
                Ok(())
            } else {
                Err(expr_error(
                    expr.location,
                    "template interpolation is not allowed in contract expressions",
                ))
            }
        }
        ExpressionKind::Name(name) => {
            if name == "return" && !allow_return {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "contract.return",
                        "return can only be referenced in @ensures"
                    ),
                ));
            }
            if name == "return" && scope.result == Type::Void {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "contract.return",
                        "void functions cannot reference return in @ensures"
                    ),
                ));
            }
            Ok(())
        }
        ExpressionKind::Group(inner)
        | ExpressionKind::Field { target: inner, .. }
        | ExpressionKind::Deref(inner)
        | ExpressionKind::Len(inner)
        | ExpressionKind::Negate(inner)
        | ExpressionKind::Not(inner) => validate_ast(inner, allow_return, scope),
        ExpressionKind::Binary {
            operator,
            left,
            right,
        } => {
            if !matches!(
                operator,
                BinaryOperator::Add
                    | BinaryOperator::Subtract
                    | BinaryOperator::Multiply
                    | BinaryOperator::Divide
                    | BinaryOperator::Remainder
                    | BinaryOperator::EuclideanRemainder
            ) {
                return Err(expr_error(
                    expr.location,
                    "this operator is not allowed in contract expressions",
                ));
            }
            validate_ast(left, allow_return, scope)?;
            validate_ast(right, allow_return, scope)
        }
        ExpressionKind::Disjoint(left, right) | ExpressionKind::Logical { left, right, .. } => {
            validate_ast(left, allow_return, scope)?;
            validate_ast(right, allow_return, scope)
        }
        ExpressionKind::Comparison { operands, .. } => {
            for op in operands {
                validate_ast(op, allow_return, scope)?;
            }
            Ok(())
        }
        ExpressionKind::Cast {
            kind,
            operand,
            fallback,
            ..
        } => {
            if *kind != crate::ast::CastKind::Checked || fallback.is_some() {
                return Err(expr_error(
                    expr.location,
                    "only infallible as casts without or are allowed in contract expressions",
                ));
            }
            validate_ast(operand, allow_return, scope)
        }
        ExpressionKind::Slice {
            target,
            start,
            end,
            index,
            fallback,
            ..
        } => {
            if !*index || fallback.is_some() || end.is_some() {
                return Err(expr_error(
                    expr.location,
                    "only statically proven array indexing without or is allowed in contract expressions",
                ));
            }
            validate_ast(target, allow_return, scope)?;
            if let Some(s) = start {
                validate_ast(s, allow_return, scope)?;
            }
            Ok(())
        }
        _ => Err(expr_error(
            expr.location,
            "this expression is not allowed in contract expressions",
        )),
    }
}

fn validate_exact(exact: &Exact, location: Location, scope: &Scope) -> Result<(), Diagnostic> {
    match &exact.kind {
        ExactKind::Literal(_) => Ok(()),
        ExactKind::Leaf(value) => validate_checked(value, location, scope),
        ExactKind::Negate(inner) => validate_exact(inner, location, scope),
        ExactKind::Binary(op, left, right) => {
            validate_exact(left, location, scope)?;
            validate_exact(right, location, scope)?;
            if matches!(
                op,
                BinaryOperator::Divide
                    | BinaryOperator::Remainder
                    | BinaryOperator::EuclideanRemainder
            ) {
                let nonzero = right.proven_nonzero
                    || right
                        .range
                        .is_some_and(|r| r.min > Int::from_i128(0) || r.max < Int::from_i128(0))
                    || exact_leaf_nonzero(right, scope);
                if !nonzero {
                    return Err(expr_error(
                        exact.location,
                        "division or remainder in a contract requires a statically non-zero divisor",
                    ));
                }
            }
            Ok(())
        }
    }
}

fn exact_leaf_nonzero(exact: &Exact, scope: &Scope) -> bool {
    let ExactKind::Leaf(value) = &exact.kind else {
        return false;
    };
    let Some(a) = affine(value, scope) else {
        return false;
    };
    scope.array_bounds.facts.borrow().proves_nonzero(&a)
}

/// 検査済み IR が失敗しうる操作やユーザー定義呼び出しを含まないことを確認する。
fn validate_checked(
    expr: &CheckedExpression,
    location: Location,
    scope: &Scope,
) -> Result<(), Diagnostic> {
    match &expr.value {
        // 契約式は生成Cに出ないため、範囲の検査（[ffi.literal-range]）を宣言と同じ経路で生成Cへ置く。
        Value::CIntegerLiteral { .. } => {
            scope
                .outputs
                .c_integer_constants
                .borrow_mut()
                .push(expr.clone());
            Ok(())
        }
        Value::Bool(_)
        | Value::Integer { .. }
        | Value::Float(_)
        | Value::Text { .. }
        | Value::Embed { .. }
        | Value::Nil
        | Value::Local(_)
        | Value::Void => Ok(()),
        Value::Field { target, .. }
        | Value::SoaColumn { target, .. }
        | Value::Deref(target)
        | Value::Receiver { target, .. }
        | Value::Len(target)
        | Value::ArrayLength { target, .. }
        | Value::Not(target)
        | Value::Cast(target) => validate_checked(target, location, scope),
        Value::Negate(target) => {
            if expr.ty.is_float() {
                return Err(expr_error(
                    location,
                    "floating-point arithmetic is not allowed in contract expressions",
                ));
            }
            validate_checked(target, location, scope)
        }
        Value::Disjoint { left, right } => {
            validate_checked(left, location, scope)?;
            validate_checked(right, location, scope)
        }
        Value::Exact(e) => validate_exact(e, location, scope),
        Value::IntegerArithmetic {
            operation: IntegerOperation::Exact(e),
            handler: None,
            ..
        } => validate_exact(e, location, scope),
        Value::Binary { left, right, .. } => {
            if expr.ty.is_float() {
                return Err(expr_error(
                    location,
                    "floating-point arithmetic is not allowed in contract expressions",
                ));
            }
            validate_checked(left, location, scope)?;
            validate_checked(right, location, scope)
        }
        Value::Logical {
            operator,
            left,
            right,
        } => {
            validate_checked(left, location, scope)?;
            if matches!(*operator, LogicalOperator::And) {
                let saved = scope.array_bounds.facts.borrow().clone();
                if let Some(pred) = pred_expr_from_checked(left) {
                    scope
                        .array_bounds
                        .facts
                        .borrow_mut()
                        .add_predicate(pred, location);
                }
                let res = validate_checked(right, location, scope);
                *scope.array_bounds.facts.borrow_mut() = saved;
                res
            } else {
                validate_checked(right, location, scope)
            }
        }
        Value::Comparison { operands, .. } => {
            for op in operands {
                validate_checked(op, location, scope)?;
            }
            Ok(())
        }
        Value::ArrayRead { address, .. } => {
            let Value::ArrayElement { target, indices } = &address.value else {
                return Err(expr_error(
                    location,
                    "this array operation is not allowed in contract expressions",
                ));
            };
            validate_checked(target, location, scope)?;
            for (idx, _, _) in indices {
                validate_checked(idx, location, scope)?;
            }
            Ok(())
        }
        Value::ArrayView {
            target,
            start: Some(index),
            end: None,
            index: true,
            proven: true,
            handler: None,
            ..
        } if matches!(index.ty, Type::Enum(_)) => {
            validate_checked(target, location, scope)?;
            validate_checked(index, location, scope)
        }
        _ => Err(expr_error(
            location,
            "calls, operator methods, and fallible operations are not allowed in contract expressions",
        )),
    }
}

/// 関数定義の入口で全契約式を検証し、`@expects` の条件を本体スコープへ記憶する。
pub(in crate::check) fn validate_and_assume(
    contracts: &[Contract],
    scope: &mut Scope,
) -> Result<(), Diagnostic> {
    if contracts.is_empty() {
        return Ok(());
    }
    // 1. @expects を記述順に検証し、成立した条件を後続と本体スコープへ記憶する。
    for contract in contracts.iter().filter(|c| c.kind == ContractKind::Expects) {
        validate_ast(&contract.condition, false, scope)?;
        let (checked, true_facts, _) = eval_condition(&contract.condition, scope)?;
        if checked.ty != Type::Bool {
            return Err(expr_error(
                contract.location,
                "contract condition must have type bool",
            ));
        }
        validate_checked(&checked, contract.location, scope)?;
        *scope.array_bounds.facts.borrow_mut() = true_facts;
    }

    // 2. @ensures を @expects 成立済みスコープ（+ return 束縛）で検証する。
    let mut ensures_scope = scope.clone();
    if scope.result != Type::Void {
        let return_id = super::super::value_facts::fresh(&ensures_scope);
        ensures_scope.insert_local(
            "return".into(),
            Binding {
                constant: None,
                id: return_id,
                ty: scope.result,
                mutable: false,
                parameter: true,
                loop_variable: false,
                assigned: Default::default(),
                location: contracts[0].location,
            },
        );
        super::super::arrays::bounds::register(
            return_id,
            scope.result,
            false,
            Vec::new(),
            &mut ensures_scope,
        );
    }
    for contract in contracts.iter().filter(|c| c.kind == ContractKind::Ensures) {
        validate_ast(&contract.condition, true, &ensures_scope)?;
        let (checked, true_facts, _) = eval_condition(&contract.condition, &ensures_scope)?;
        if checked.ty != Type::Bool {
            return Err(expr_error(
                contract.location,
                "contract condition must have type bool",
            ));
        }
        validate_checked(&checked, contract.location, &ensures_scope)?;
        *ensures_scope.array_bounds.facts.borrow_mut() = true_facts;
    }
    Ok(())
}
