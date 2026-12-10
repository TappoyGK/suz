//! 待たずに値を受け渡す原子セル `atomic T` の初期化・コピーの禁止・操作を検査する。
//!
//! 利用元: [`crate::check::expression`]、[`crate::check::methods`]。
//! 主な対象規則: `[atomic.type]`、`[atomic.init]`、`[atomic.copy]`、`[atomic.ops]`。

use super::{
    expression,
    ir::{CheckedExpression, Value},
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{AtomicLeaf, Expression, ExpressionKind, Location, Type},
};

/// 型が値として原子セルを含むか。参照の先は含めない。構造体はフィールドを再帰的に調べる。
pub(crate) fn holds(ty: Type, scope: &Scope) -> bool {
    let mut stack = vec![ty];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(ty) = stack.pop() {
        match ty {
            Type::Atomic(_) => return true,
            Type::Struct(id) if seen.insert(id) => {
                stack.extend(scope.structs.get(id).fields.iter().map(|f| f.ty));
            }
            _ => {}
        }
    }
    false
}

/// 参照・配列の要素・構造体のフィールドをたどって、原子セルに届くか。
pub(crate) fn reaches(ty: Type, scope: &Scope) -> bool {
    let mut stack = vec![ty];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(ty) = stack.pop() {
        match ty {
            Type::Atomic(_) => return true,
            Type::Pointer { .. } => stack.extend(ty.pointee()),
            Type::ArrayRef { id, .. } | Type::Array(id) => {
                stack.push(scope.structs.arrays.borrow().get(id).element);
            }
            Type::Struct(id) if seen.insert(id) => {
                stack.extend(scope.structs.get(id).fields.iter().map(|f| f.ty));
            }
            _ => {}
        }
    }
    false
}

/// 原子セルを直接初期化する式（構造体リテラルか `atomic 式`。括弧を含む）か。
pub(crate) fn initializer(expr: &Expression) -> bool {
    match &expr.kind {
        ExpressionKind::Group(inner) => initializer(inner),
        ExpressionKind::Struct { .. } | ExpressionKind::AtomicInit(_) => true,
        _ => false,
    }
}

pub(super) fn copy_error(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "atomic.copy",
            "atomic cells cannot be copied; initialize them in place with new and share them through mut references"
        ),
    )
}

/// `atomic 式`。値の型は期待する型、なければ式の型から決める。
pub(super) fn init(
    expr: &Expression,
    value: &Expression,
    required: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let expected = match required {
        Some(Type::Atomic(leaf)) => Some(leaf.ty()),
        _ => expression::operand_type(value, scope)
            .filter(|ty| !ty.generic())
            .or_else(|| Some(expression::default_type(value, scope))),
    };
    let checked = expression::coerced(value, expected, scope)?;
    let Some(leaf) = AtomicLeaf::from_type(checked.ty) else {
        return Err(value.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "atomic.type",
                "atomic requires a fixed-width integer, f32, f64, bool, char, enum or range type of at most 64 bits"
            ),
        ));
    };
    let _ = expr;
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Atomic(leaf),
        value: Value::Cast(Box::new(checked)),
    })
}

/// 受け手の型が原子セルなら、`load`・`#store` を検査する。原子セルでなければNone。
pub(super) fn operation(
    expr: &Expression,
    target: &Expression,
    member: &str,
    mutable: bool,
    arguments: &[Expression],
    scope: &Scope,
) -> Option<Result<CheckedExpression, Diagnostic>> {
    let ty = expression::operand_type(target, scope)?;
    let Type::Atomic(leaf) = ty.pointee().unwrap_or(ty) else {
        return None;
    };
    Some(checked_operation(
        expr, target, leaf, member, mutable, arguments, scope,
    ))
}

fn checked_operation(
    expr: &Expression,
    target: &Expression,
    leaf: AtomicLeaf,
    member: &str,
    mutable: bool,
    arguments: &[Expression],
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let store = match (member, mutable) {
        ("load", false) => false,
        ("store", true) => true,
        _ => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "atomic.ops",
                    "atomic cells support only .load() and #store(value)"
                ),
            ));
        }
    };
    if arguments.len() != usize::from(store) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "atomic.ops",
                "{} takes {} argument{}",
                if store { "#store" } else { ".load" },
                usize::from(store),
                if store { "" } else { "s" }
            ),
        ));
    }
    // 受け手を先に評価してセルを確定し、その後に値を評価する。
    scope.atomic_slot.set(true);
    let receiver = super::methods::receiver(target, store, scope);
    scope.atomic_slot.set(false);
    let receiver = receiver?;
    let value = if store {
        Some(Box::new(expression::coerced(
            &arguments[0],
            Some(leaf.ty()),
            scope,
        )?))
    } else {
        None
    };
    Ok(CheckedExpression {
        proof: 0,
        ty: if store { Type::Void } else { leaf.ty() },
        value: Value::Atomic {
            target: Box::new(receiver),
            value,
        },
    })
}
