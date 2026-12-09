//! 型検査が確定した型・束縛・失敗条件を診断へ渡す。助言のための再型検査は行わない。
//! 利用元: 変換・メソッド・失敗処理の検査。対象規則: `[expr.cast-handler]`・`[method.write-target]`・`[err.must-handle]`。
use super::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, Location, Type},
};

pub(super) fn array(
    mut error: Diagnostic,
    value: &super::ir::CheckedExpression,
    scope: &Scope,
) -> Diagnostic {
    use super::ir::Value;
    fn walk(
        value: &super::ir::CheckedExpression,
        error: &mut Diagnostic,
        scope: &Scope,
        conditions: &mut Vec<String>,
    ) {
        match &value.value {
            Value::ArrayRead { address, .. } => walk(address, error, scope, conditions),
            Value::ArrayElement { target, indices } => {
                walk(target, error, scope, conditions);
                for (axis, (index, location, proven)) in indices.iter().enumerate() {
                    if !proven {
                        let condition = super::proof_diagnostics::array_condition(
                            target,
                            Some(index),
                            None,
                            true,
                            axis,
                            scope,
                            if conditions.is_empty() {
                                Some(&mut *error)
                            } else {
                                None
                            },
                        );
                        conditions.push(condition.clone());
                        error.related.push(location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("array.access-handler", "cannot prove {condition}"),
                        ));
                    }
                }
            }
            Value::ArrayView {
                target,
                proven,
                index,
                location,
                start,
                end,
                ..
            } => {
                walk(target, error, scope, conditions);
                if !proven {
                    let condition = super::proof_diagnostics::array_condition(
                        target,
                        start.as_deref(),
                        end.as_deref(),
                        *index,
                        0,
                        scope,
                        if conditions.is_empty() {
                            Some(&mut *error)
                        } else {
                            None
                        },
                    );
                    conditions.push(condition.clone());
                    error.related.push(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("array.access-handler", "cannot prove {condition}"),
                    ));
                }
            }
            _ => {}
        }
    }
    let mut conditions = Vec::new();
    walk(value, &mut error, scope, &mut conditions);
    if let Some(condition) = conditions.first() {
        let mut primary = Diagnostic::new(
            error.kind,
            error.line,
            error.column,
            "array.access-handler",
            format!("array access requires or; cannot prove {condition}"),
        );
        primary.related = error.related;
        error = primary;
    }
    crate::diagnostics::advise(
        &mut error,
        format!(
            "an or fallback value of type {}, or establish the reported bounds before this access",
            scope.type_name(value.ty)
        ),
    );
    error
}

pub(super) fn cast(mut error: Diagnostic, from: Type, to: Type, scope: &Scope) -> Diagnostic {
    fn describe(ty: Type, scope: &Scope) -> String {
        let name = scope.type_name(ty);
        if let Some((min, max)) = ty.integer_bounds() {
            format!("{name} ({min}..={max})")
        } else {
            name
        }
    }
    let location = Location {
        line: error.line,
        column: error.column,
    };
    let rule = match error.rule() {
        "num.fn-cast" => "num.fn-cast",
        "const.cast-check" => "const.cast-check",
        _ => "expr.cast-handler",
    };
    error.related.push(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            rule,
            "conversion from {} to {} is not proven to succeed",
            describe(from, scope),
            describe(to, scope)
        ),
    ));
    crate::diagnostics::advise(
        &mut error,
        format!(
            "an or fallback value of type {}; choose failure behavior explicitly",
            scope.type_name(to)
        ),
    );
    error
}

pub(super) fn receiver(
    mut error: Diagnostic,
    target: &Expression,
    ty: Type,
    scope: &Scope,
) -> Diagnostic {
    let binding = super::methods::path(target).and_then(|(name, _)| scope.locals.get(name));
    let (location, description) = if let Some(binding) = binding {
        (
            binding.location,
            format!(
                "receiver is declared here as {} with type {}",
                if binding.parameter {
                    "a parameter"
                } else if binding.mutable {
                    "var"
                } else {
                    "fix"
                },
                scope.type_name(binding.ty)
            ),
        )
    } else {
        (
            target.location,
            format!(
                "receiver expression has type {} and does not provide the required writable storage",
                scope.type_name(ty)
            ),
        )
    };
    error.related.push(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("method.write-target", "{description}"),
    ));
    crate::diagnostics::advise(
        &mut error,
        "a writable var or a non-nil mut pointee when mutation is intended; a ref pointer cannot be used to call a # method",
    );
    error
}

/// 配列の要素を受け手にできない場合に、配列の束縛と型を示す。
pub(super) fn element_receiver(
    mut error: Diagnostic,
    array: &Expression,
    ty: Type,
    help: &str,
    scope: &Scope,
) -> Diagnostic {
    let binding = super::methods::path(array).and_then(|(name, _)| scope.locals.get(name));
    let (location, description) = match binding {
        Some(binding) if super::methods::path(array).is_some_and(|(_, f)| f.is_empty()) => (
            binding.location,
            format!(
                "the array is declared here as {} with type {}",
                if binding.parameter {
                    "a parameter"
                } else if binding.mutable {
                    "var"
                } else {
                    "fix"
                },
                scope.type_name(ty)
            ),
        ),
        _ => (
            array.location,
            format!("the array expression has type {}", scope.type_name(ty)),
        ),
    };
    error.related.push(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("method.write-target", "{description}"),
    ));
    crate::diagnostics::advise(&mut error, help);
    error
}

pub(super) fn call(
    mut error: Diagnostic,
    errors: &[crate::ast::ErrorVariant],
    call: &super::ir::CheckedExpression,
    expr: &Expression,
    scope: &Scope,
) -> Diagnostic {
    let mut seen = std::collections::BTreeSet::new();
    for variant in errors {
        if seen.insert(variant.type_id)
            && let Some(decl) = scope.enums.iter().find(|e| e.ty.id == variant.type_id)
        {
            error.related.push(decl.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "err.must-handle",
                    "this call can fail with the declared error type {}",
                    decl.name
                ),
            ));
        }
    }
    if let super::ir::Value::Invoke { target, .. } = &call.value {
        error.related.push(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "err.must-handle",
                "this function value has type {}",
                scope.type_name(target.ty)
            ),
        ));
    }
    let binding = match &expr.kind {
        crate::ast::ExpressionKind::Call { name, .. } => scope.locals.get(name),
        crate::ast::ExpressionKind::Invoke { target, .. } => {
            super::methods::path(target).and_then(|(name, _)| scope.locals.get(name))
        }
        _ => None,
    };
    if let Some(binding) = binding {
        error.related.push(binding.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "err.must-handle",
                "the callee is reached through this binding of type {}",
                scope.type_name(binding.ty)
            ),
        ));
    }
    if call.ty == Type::Void {
        crate::diagnostics::advise(
            &mut error,
            "an or error handler that handles every declared error; a void call has no fallback value",
        );
    } else {
        crate::diagnostics::advise(
            &mut error,
            format!(
                "an or fallback value of type {}, or an error handler that handles every declared error",
                scope.type_name(call.ty)
            ),
        );
    }
    error
}
