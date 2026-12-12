//! 関数名を具体型の関数値へ解決し、間接呼び出しの引数を検査する。
//! 汎用関数の具体化は直接呼び出しと同じ登録先を使い、本体の保留した判定も行う。

use super::{
    expression,
    generic::{GenericIntType, GenericTypes},
    ir::{CheckedExpression, Value},
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FunctionType, Type},
};

pub(super) fn value(
    expr: &Expression,
    name: &str,
    explicit: &[Type],
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if scope.contains_key(name) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.value-mark",
                "do not prefix a binding with fn; use {name} directly"
            ),
        ));
    }
    let error = || {
        expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.value-from-name",
                "fn requires a top-level function other than main"
            ),
        )
    };
    // 戻り値型を決められなかった関数は、その違反を報告する（呼び出しと同じ）。
    if let Some(invalid) = scope.invalid_constants.get(name)
        && scope.functions.contains_key(name)
    {
        return Err(invalid.clone());
    }
    let signature = scope
        .functions
        .get(name)
        .filter(|_| name != "main")
        .ok_or_else(error)?;
    if signature.external {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "ffi.function-value",
                "C functions cannot be used as Suz function values"
            ),
        ));
    }
    if !signature.contracts.is_empty() {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "contract.fn-value",
                "functions with contracts cannot be used as function values"
            ),
        ));
    }
    if let Some(Type::Interrupt(id, nilable)) = expected {
        return interrupt_value(expr, name, signature, id, nilable, scope);
    }
    if signature.type_parameters != 0 || !explicit.is_empty() {
        return super::type_parameters::function_value(expr, signature, explicit, expected, scope);
    }
    // 注釈や仮引数の型が既に確定している通常関数は、その署名と直接照合できる。
    // 同じ関数値を保存するたびに署名を複製して型表へ登録し直さない。
    if !signature.is_generic()
        && let Some(Type::StaticFunction(id)) = expected
    {
        let types = scope.function_types.borrow();
        let required = &types[id];
        if signature.parameters == required.parameters
            && signature.result == required.result
            && signature.errors == required.errors
        {
            return Ok(CheckedExpression {
                proof: 0,
                ty: Type::StaticFunction(id),
                value: Value::Function {
                    id: signature.id,
                    location: expr.location,
                },
            });
        }
    }
    let mut types = GenericTypes::default();
    if signature.is_generic() {
        let Some(Type::StaticFunction(id)) = expected else {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "fn.value-generic",
                    "specify a concrete function value type to specialize this generic function"
                ),
            ));
        };
        let required = scope.function_types.borrow()[id].clone();
        let mismatch = || {
            expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "fn.value-generic",
                    "generic function signature does not match the required function value type"
                ),
            )
        };
        if signature.parameters.len() != required.parameters.len() {
            return Err(mismatch());
        }
        for (&from, &to) in signature
            .parameters
            .iter()
            .chain([&signature.result])
            .zip(required.parameters.iter().chain([&required.result]))
        {
            let (mut from, mut to) = (from, to);
            while let (Some(a), Some(b)) = (from.pointee(), to.pointee()) {
                from = a;
                to = b;
            }
            match (from, to) {
                (Type::GenericInt, Type::Integer(ty)) => {
                    let chosen = GenericIntType::Integer(ty);
                    if types.int.is_some_and(|old| old != chosen) {
                        return Err(mismatch());
                    }
                    types.int = Some(chosen);
                }
                (Type::GenericInt, Type::Range(r)) => {
                    let chosen = GenericIntType::Range(r);
                    if types.int.is_some_and(|old| old != chosen) {
                        return Err(mismatch());
                    }
                    types.int = Some(chosen);
                }
                (Type::GenericFloat, Type::Float(ty)) => {
                    if types.float.is_some_and(|old| old != ty) {
                        return Err(mismatch());
                    }
                    types.float = Some(ty);
                }
                _ if from == to => {}
                _ => return Err(mismatch()),
            }
        }
    }
    let ty = scope.intern_function(FunctionType {
        parameters: signature
            .parameters
            .iter()
            .map(|&ty| types.resolve(ty))
            .collect(),
        result: types.resolve(signature.result),
        errors: signature.errors.clone(),
    });
    if expected.is_some_and(|expected| expected != ty) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.value-from-name",
                "function signature does not match the required function value type"
            ),
        ));
    }
    let id = if signature.is_generic() {
        if scope.generic_check() {
            scope.defer_call(
                signature.id,
                types.int.map(GenericIntType::to_type),
                types.float.map(Type::Float),
                expr.location,
                true,
            );
            signature.id
        } else {
            scope.instances.borrow_mut().request(
                signature.id,
                types,
                &scope.generic_calls,
                expr.location,
                true,
            )
        }
    } else {
        signature.id
    };
    Ok(CheckedExpression {
        proof: 0,
        ty,
        value: Value::Function {
            id,
            location: expr.location,
        },
    })
}

/// Cへ渡す関数ポインタは、同じ署名の `interrupt fn` からだけ作る（[interrupt.pass]）。
fn interrupt_value(
    expr: &Expression,
    name: &str,
    signature: &super::scope::Signature,
    id: usize,
    nilable: bool,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if !signature.interrupt {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "interrupt.pass",
                "'{name}' is not an interrupt fn; only interrupt fn can be passed as an interrupt fn type"
            ),
        ));
    }
    let types = scope.function_types.borrow();
    let required = &types[id];
    if signature.parameters != required.parameters
        || signature.result != required.result
        || signature.errors != required.errors
    {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "interrupt.pass",
                "interrupt fn '{name}' does not match the required interrupt fn type"
            ),
        ));
    }
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Interrupt(id, nilable),
        value: Value::Function {
            id: signature.id,
            location: expr.location,
        },
    })
}

pub(super) fn invoke(
    expr: &Expression,
    target: &Expression,
    arguments: &[Expression],
    scope: &Scope,
    handler: Option<&crate::ast::FailureHandler>,
) -> Result<CheckedExpression, Diagnostic> {
    let target = call_target(target, scope)?;
    let (Type::StaticFunction(id) | Type::Function(id)) = target.ty else {
        return Err(expr.start_location().error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("fn.value-call", "call target must be a function value"),
        ));
    };
    let signature = scope.function_types.borrow()[id].clone();
    if arguments.len() != signature.parameters.len() {
        return Err(expr.start_location().error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.call",
                "argument count does not match the function value type"
            ),
        ));
    }
    let arguments = arguments
        .iter()
        .zip(signature.parameters)
        .map(|(a, ty)| argument(a, ty, scope))
        .collect::<Result<_, _>>()?;
    let result = super::errors::finish(
        CheckedExpression {
            proof: 0,
            ty: signature.result,
            value: Value::Invoke {
                location: expr.location,
                target: Box::new(target),
                arguments,
            },
        },
        &signature.errors,
        handler,
        expr,
        scope,
    )?;
    super::arrays::bounds::forget_call(scope, expr.location);
    Ok(result)
}

/// 外側の型要求がない分岐から、兄弟の型を使って汎用関数を具体化しない。
/// 型注釈のある文は独自の要求を持つため、ここでは分岐の結果だけをたどる。
pub(super) fn require_context(expr: &Expression, scope: &Scope) -> Result<(), Diagnostic> {
    match &expr.kind {
        ExpressionKind::FunctionValue {
            name,
            type_arguments,
        } if scope.functions.get(name).is_some_and(|s| s.is_generic()) => {
            value(expr, name, type_arguments, None, scope)?;
        }
        ExpressionKind::Group(v) | ExpressionKind::Block { value: v, .. } => {
            require_context(v, scope)?
        }
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            for (_, v) in branches {
                require_context(v, scope)?;
            }
            require_context(otherwise, scope)?;
        }
        ExpressionKind::Match { arms, .. } => {
            for arm in arms {
                require_context(&arm.body, scope)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// 呼び出し専用の仮引数は、名前をそのまま渡したときだけ転送を認める。
/// 保存可能な関数値は評価時の値を環境へ写し、後続の引数の副作用から切り離す。
pub(super) fn argument(
    expr: &Expression,
    required: Type,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let Type::Function(id) = required else {
        return expression::call_argument(expr, required, scope);
    };
    if let ExpressionKind::Closure(closure) = &expr.kind {
        return super::closures::check(closure, id, scope);
    }
    if let ExpressionKind::Name(name) = &expr.kind
        && let Some(binding) = scope.get(name)
        && matches!(binding.ty, Type::Function(_))
    {
        if binding.ty != required {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "type.expected",
                    "expected {}, found {}",
                    scope.type_name(required),
                    scope.type_name(binding.ty)
                ),
            ));
        }
        return Ok(CheckedExpression {
            proof: 0,
            ty: required,
            value: Value::Local(binding.id),
        });
    }
    let value = expression::coerced(expr, Some(Type::StaticFunction(id)), scope)?;
    Ok(CheckedExpression {
        proof: 0,
        ty: required,
        value: Value::FunctionBorrow(Box::new(value)),
    })
}

/// 呼び出す位置だけで呼び出し専用の名前を読み、一般の式としては取り出さない。
fn call_target(expr: &Expression, scope: &Scope) -> Result<CheckedExpression, Diagnostic> {
    match &expr.kind {
        ExpressionKind::Name(name)
            if scope
                .get(name)
                .is_some_and(|b| matches!(b.ty, Type::Function(_))) =>
        {
            let binding = scope.get(name).unwrap();
            Ok(CheckedExpression {
                proof: 0,
                ty: binding.ty,
                value: Value::Local(binding.id),
            })
        }
        ExpressionKind::Group(inner) => call_target(inner, scope),
        _ => expression::coerced(expr, None, scope),
    }
}
