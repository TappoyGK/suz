//! メソッドを暗黙のself引数を持つ関数へ接続する。受け手の更新許可は呼び出し位置で検査する。
use super::{
    expression, functions,
    ir::{CheckedExpression, Value},
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FailureHandler, Type},
};

fn name(ty: Type, member: &str, scope: &Scope) -> Option<String> {
    match ty.pointee().unwrap_or(ty) {
        Type::Struct(_) => Some(format!("{}.{member}", scope.method_owner_name(ty))),
        Type::Enum(e) if !e.is_error => Some(format!("{}.{member}", scope.method_owner_name(ty))),
        Type::Range(_) => Some(format!("{}.{member}", scope.method_owner_name(ty))),
        _ => None,
    }
}

fn arguments(target: &Expression, mutable: bool, arguments: &[Expression]) -> Vec<Expression> {
    let mut result = Vec::with_capacity(arguments.len() + 1);
    result.push(Expression {
        kind: ExpressionKind::Receiver {
            target: Box::new(target.clone()),
            mutable,
        },
        location: target.location,
        height: target.height,
    });
    result.extend_from_slice(arguments);
    result
}

pub(super) fn hint(
    target: &Expression,
    member: &str,
    args: &[Expression],
    scope: &Scope,
) -> Option<Type> {
    let ty = expression::operand_type(target, scope)?;
    let name = name(ty, member, scope)?;
    let Some(signature) = scope.functions.get(&name) else {
        let Type::Struct(id) = ty.pointee().unwrap_or(ty) else {
            return None;
        };
        let declaration = scope.structs.get(id);
        let field = declaration.fields.iter().find(|f| f.name == member)?;
        let (Type::StaticFunction(shape) | Type::Function(shape)) = field.ty else {
            return None;
        };
        return Some(scope.function_types.borrow()[shape].result);
    };
    if signature.type_parameters != 0 {
        return scope
            .substitute(
                signature.result,
                &scope.method_arguments(ty),
                target.location,
            )
            .ok();
    }
    // 一時的に作るself引数のアドレスを、元のASTのヒントキャッシュへ残さない。
    let mut hints = scope.clone();
    hints.type_hints = Default::default();
    hints.float_hints = Default::default();
    super::generic::call_operand_type(
        &name,
        &arguments(target, signature.method?.mutable, args),
        &hints,
    )
}

pub(super) fn generic_result(expr: &Expression, scope: &Scope) -> bool {
    let ExpressionKind::MethodCall {
        target,
        name: member,
        ..
    } = &expr.kind
    else {
        return false;
    };
    expression::operand_type(target, scope)
        .and_then(|ty| name(ty, member, scope))
        .and_then(|name| scope.functions.get(&name))
        .is_some_and(|f| f.result.generic())
}

pub(super) fn call(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
    handler: Option<&FailureHandler>,
) -> Result<CheckedExpression, Diagnostic> {
    // self引数や関数値フィールドの一時ASTは、この呼び出しの検査中だけ生存する。
    // アドレスを鍵にした型ヒントを、次の呼び出しへ持ち越さない。
    scope.type_hints.borrow_mut().clear();
    scope.float_hints.borrow_mut().clear();
    let result = call_inner(expr, expected, scope, handler);
    if result.is_ok() {
        if let ExpressionKind::MethodCall {
            target,
            mutable: true,
            ..
        } = &expr.kind
        {
            super::arrays::bounds::forget_mutable_receiver(target, scope, expr.location);
        }
        super::arrays::bounds::forget_call(scope, expr.location);
    }
    scope.type_hints.borrow_mut().clear();
    scope.float_hints.borrow_mut().clear();
    result
}

fn call_inner(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
    handler: Option<&FailureHandler>,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::MethodCall {
        target,
        name: member,
        mutable,
        arguments: args,
        ..
    } = &expr.kind
    else {
        unreachable!()
    };
    let mutable = *mutable;
    if let Some(result) = super::atomic::operation(expr, target, member, mutable, args, scope) {
        return result;
    }
    let ty = match expression::operand_type(target, scope) {
        Some(ty) => ty,
        None => expression::expression(target, None, scope)?.ty,
    };
    let resolved = name(ty, member, scope);
    if let Some(name) = resolved
        .as_ref()
        .filter(|name| scope.functions.contains_key(*name))
    {
        let method = scope.functions[name].method.expect("method signature");
        if method.mutable != mutable {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "method.call",
                    "method receiver symbol does not match its declaration"
                ),
            ));
        }
        return functions::call(
            expr,
            name,
            &arguments(target, mutable, args),
            expected,
            scope,
            handler,
        );
    }
    // フィールドに格納した関数値は従来の呼び出しを使う。名前衝突は宣言時に拒否する。
    if !mutable
        && let Type::Struct(id) = ty.pointee().unwrap_or(ty)
        && scope
            .structs
            .get(id)
            .fields
            .iter()
            .any(|f| f.name == *member)
    {
        let field = Expression {
            kind: ExpressionKind::Field {
                target: target.clone(),
                name: member.into(),
            },
            location: expr.location,
            height: target.height + 1,
        };
        return super::function_values::invoke(expr, &field, args, scope, handler);
    }
    Err(expr.location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("method.call", "unknown method '{member}'"),
    ))
}

/// メンバーの経路を構成する名前。ポインタの参照先を通るかは型検査後に判定する。
pub(super) fn path(expr: &Expression) -> Option<(&str, Vec<String>)> {
    match &expr.kind {
        ExpressionKind::Name(name) => Some((name, vec![])),
        ExpressionKind::Group(inner) => path(inner),
        ExpressionKind::Field { target, name } => {
            let (root, mut fields) = path(target)?;
            fields.push(name.clone());
            Some((root, fields))
        }
        _ => None,
    }
}

pub(super) fn receiver(
    target: &Expression,
    mutable: bool,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    // 要素や、要素からたどったフィールドがmutポインタなら、受け手はその参照先である。
    if mutable
        && let Some(array) = element_array(target)
        && !through_pointer(target, scope)
    {
        return element_receiver(target, array, scope);
    }
    // `#` メソッドは受け手の場所を使い、値を複製しないので、セルを含む値を受け手にできる
    // （[atomic.copy]）。`.` メソッドは受け手を値で受け取るので、複製として扱う。
    if mutable {
        scope.cells.slot.set(true);
    }
    let mut value = expression::expression(target, None, scope)?;
    let receiver_type = value.ty;
    if value.ty.pointee().is_some() {
        value = super::arena::deref(value, target.location)?;
    }
    if mutable {
        fn indirect_pointer(value: &Value) -> Option<Type> {
            match value {
                Value::Deref(pointer) => Some(pointer.ty),
                Value::Field { target, .. } => indirect_pointer(&target.value),
                _ => None,
            }
        }
        match indirect_pointer(&value.value) {
            Some(ty) if ty.is_readonly_pointer() => {
                return Err(super::diagnostic_help::receiver(
                    target.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "method.write-target",
                            "cannot call a # method through a readonly pointer"
                        ),
                    ),
                    target,
                    receiver_type,
                    scope,
                ));
            }
            Some(_) => {}
            None => {
                let binding = path(target).and_then(|(name, _)| scope.locals.get(name));
                if !binding.is_some_and(|binding| binding.mutable) {
                    return Err(super::diagnostic_help::receiver(
                        target.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "method.write-target",
                                "a # method requires a writable variable, field or pointee"
                            ),
                        ),
                        target,
                        receiver_type,
                        scope,
                    ));
                }
                binding.unwrap().assigned.set(true);
            }
        }
    }
    Ok(CheckedExpression {
        proof: 0,
        ty: value.ty,
        value: Value::Receiver {
            target: Box::new(value),
            mutable,
        },
    })
}

/// 配列要素（またはそのフィールド）を受け手にする式の、要素を持つ配列の式。
fn element_array(expr: &Expression) -> Option<&Expression> {
    match &expr.kind {
        ExpressionKind::Group(inner) | ExpressionKind::Field { target: inner, .. } => {
            element_array(inner)
        }
        ExpressionKind::Slice {
            target,
            fallback: None,
            ..
        } => Some(target),
        _ => None,
    }
}

/// 受け手の式から配列の要素までのどこかがポインタの値か。
fn through_pointer(expr: &Expression, scope: &Scope) -> bool {
    if expression::operand_type(expr, scope).is_some_and(|ty| ty.pointee().is_some()) {
        return true;
    }
    match &expr.kind {
        ExpressionKind::Group(inner) | ExpressionKind::Field { target: inner, .. } => {
            through_pointer(inner, scope)
        }
        _ => false,
    }
}

/// `#`メソッドの受け手にした配列要素は、代入先の要素と同じく住所として確定する。
/// 添字は書き込みと同じく実行時に検査し、読み取り専用の配列の要素は受け手にしない。
fn element_receiver(
    target: &Expression,
    array: &Expression,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if let Some(ty) = expression::operand_type(array, scope) {
        if ty.is_readonly_array() {
            return Err(super::diagnostic_help::element_receiver(
                target.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "method.write-target",
                        "cannot call a # method on an element of a readonly array"
                    ),
                ),
                array,
                ty,
                "a writable array #[T] when mutation is intended; elements of a readonly array .[T] cannot receive a # method",
                scope,
            ));
        }
        // SoA配列の要素は連続した構造体の保存場所を持たないため、受け手にしない。
        if let Some(id) = ty.array_id()
            && scope.structs.arrays.borrow().get(id).soa
        {
            return Err(super::diagnostic_help::element_receiver(
                target.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "method.write-target",
                        "cannot call a # method on an element of a soa array"
                    ),
                ),
                array,
                ty,
                "an ordinary array #[T] for elements that receive a # method; assign soa fields directly",
                scope,
            ));
        }
    }
    let value = super::arrays::write_target(target, scope)?;
    Ok(CheckedExpression {
        proof: 0,
        ty: value.ty,
        value: Value::Receiver {
            target: Box::new(value),
            mutable: true,
        },
    })
}

/// 受け手の型とメンバーの名前から、メソッドの内部名を決める（[`call`] と同じ）。
pub(super) fn resolved_name(ty: Type, member: &str, scope: &Scope) -> Option<String> {
    name(ty, member, scope)
}
