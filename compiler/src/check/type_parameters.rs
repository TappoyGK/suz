//! 名前付き型引数を、要求による定義時検査と具体型での通常検査へ接続する。
//! 数値のint・floatとは代入表を分け、演算のASTや格納境界を変更しない。
mod inference;
mod requirements;
mod shapes;
pub(super) mod structs;
use super::{
    functions,
    ir::{CheckedExpression, CheckedFunction, Value},
    scope::{Scope, Signature},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FailureHandler, Location, Program, Type},
};
pub(super) use requirements::{allowed_types, declares_index, hint, operation, struct_equality};
use std::rc::Rc;

/// 具体化待ちの関数。依存経路は型引数が増え続ける再帰を検出するために保持する。
#[derive(Clone)]
pub(super) struct Instance {
    function: usize,
    arguments: Vec<Type>,
    id: usize,
    path: Rc<Vec<(usize, Vec<Type>)>>,
    location: Location,
}

pub(super) fn call(
    expr: &Expression,
    signature: &Signature,
    explicit: &[Type],
    arguments: &[Expression],
    scope: &Scope,
    handler: Option<&FailureHandler>,
) -> Result<CheckedExpression, Diagnostic> {
    // メソッドでは、受け手の型引数を受け手の型から固定する。明示する型引数と推論する型引数は、
    // その後ろのメソッド固有の型引数だけである。
    let receiver_arguments = if signature.method.is_some() {
        let receiver = arguments
            .first()
            .and_then(|a| super::expression::operand_type(a, scope))
            .ok_or_else(|| {
                expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("method.call", "cannot determine receiver type"),
                )
            })?;
        scope.method_arguments(receiver)
    } else {
        Vec::new()
    };
    let own = signature.type_parameters - receiver_arguments.len();
    if !explicit.is_empty() && explicit.len() != own {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "generic.type-arguments",
                "expected {} explicit type arguments, found {}",
                own,
                explicit.len()
            ),
        ));
    }
    let mut template_only = Vec::new();
    let types: Vec<_> = if signature.method.is_some() && own == 0 {
        receiver_arguments
    } else if explicit.is_empty() {
        let inferred = inference::resolve_after(
            signature,
            arguments,
            scope,
            expr.location,
            true,
            &receiver_arguments,
        )?;
        template_only = inferred.template_only;
        inferred.types
    } else if signature.method.is_some() {
        let mut types = receiver_arguments;
        for ty in explicit {
            types.push(scope.resolve_type_at(*ty, expr.location)?);
        }
        types
    } else {
        explicit
            .iter()
            .map(|t| scope.resolve_type_at(*t, expr.location))
            .collect::<Result<_, _>>()?
    };
    check_requirements(signature, &types, scope, expr.location)?;
    let result = scope.substitute(signature.result, &types, expr.location)?;
    if matches!(result, Type::Function(_)) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.type-call",
                "call-only function values cannot be returned"
            ),
        ));
    }
    for &ty in signature.parameters.iter().chain([&signature.result]) {
        let ty = scope.substitute(ty, &types, expr.location)?;
        if ty.pointee().is_some() && matches!(ty.leaf(), Type::Function(_)) {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arena.ptr-type", "pointer requires a stored value type"),
            ));
        }
    }
    // 型引数が `interrupt fn` 型になる呼び出しは、実引数を位置の順に検査し、型の違反と
    // `interrupt fn` 型の実引数のうち先のものを報告する（[interrupt.pass]）。
    let interrupt = types
        .iter()
        .any(|ty| matches!(ty.leaf(), Type::Interrupt(..)));
    let checked_arguments = arguments
        .iter()
        .zip(&signature.parameters)
        .map(|(arg, ty)| {
            let checked = if signature.method.is_some_and(|m| m.operator.is_some()) {
                super::expression::coerced(
                    arg,
                    Some(scope.substitute(*ty, &types, expr.location)?),
                    scope,
                )?
            } else {
                super::function_values::argument(
                    arg,
                    scope.substitute(*ty, &types, expr.location)?,
                    scope,
                )?
            };
            if interrupt && matches!(checked.ty.leaf(), Type::Interrupt(..)) {
                return Err(interrupt_type_argument(arg.start_location()));
            }
            Ok(checked)
        })
        .collect::<Result<Vec<_>, _>>()?;
    // 未確定のTを実行時テンプレートからtextへ決めない。定数テンプレートは
    // 既存どおり推論元にでき、検査済みIRを使うことで埋め込みを再検査しない。
    if template_only.iter().any(|only| *only) {
        for (ty, arg) in signature.parameters.iter().zip(&checked_arguments) {
            if let Type::Parameter(id) = ty
                && matches!(
                    &arg.value,
                    Value::Template {
                        constant: Some(_),
                        ..
                    }
                )
            {
                template_only[*id] = false;
            }
        }
        if template_only.iter().any(|only| *only) {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.inference",
                    "cannot infer text from runtime templates; specify type arguments or textbuf explicitly"
                ),
            ));
        }
    }
    let call_location = if matches!(expr.kind, ExpressionKind::MethodCall { .. }) {
        expr.start_location()
    } else {
        expr.location
    };
    super::contracts::check_call(signature, &checked_arguments, call_location, scope)?;
    let symbolic = types.iter().any(|t| scope.structs.unresolved(*t));
    let id = if symbolic {
        signature.id
    } else {
        request(signature.id, types.clone(), scope, expr.location)?
    };
    super::errors::finish(
        CheckedExpression {
            proof: 0,
            ty: result,
            value: Value::Call {
                id,
                arguments: checked_arguments,
                location: expr.location,
            },
        },
        &signature.errors,
        handler,
        expr,
        scope,
    )
}

// 具体型の要求は呼び出し元に依存しないので、成功を宣言と型引数ごとに再利用する。
// 型引数が残る転送は、呼び出し元の有効な要求が異なるため毎回検査する。
fn check_requirements(
    signature: &Signature,
    arguments: &[Type],
    scope: &Scope,
    location: Location,
) -> Result<(), Diagnostic> {
    if signature.needs.is_empty() {
        return Ok(());
    }
    let concrete = !arguments.iter().any(|t| scope.structs.unresolved(*t));
    let key = (signature.id, arguments.to_vec());
    if concrete && scope.instances.borrow().named_requirements.contains(&key) {
        return Ok(());
    }
    requirements::validate_substitution(&signature.needs, arguments, scope, location)?;
    for need in &signature.needs {
        requirements::satisfy(need, arguments, scope, location)?;
    }
    if concrete {
        scope.instances.borrow_mut().named_requirements.insert(key);
    }
    Ok(())
}

fn request(
    function: usize,
    arguments: Vec<Type>,
    scope: &Scope,
    location: Location,
) -> Result<usize, Diagnostic> {
    // 同じ具体化への再帰は再利用する。異なる具体化への再帰は、全型引数が同じか縮み、
    // 少なくとも一つが厳密に縮む場合だけ有限として扱う。
    for (previous_function, previous) in scope.named.instantiation_path.iter().rev() {
        if *previous_function != function || *previous == arguments {
            continue;
        }
        if !previous
            .iter()
            .zip(&arguments)
            .all(|(&a, &b)| scope.structs.contains_argument(a, b))
        {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.recursion",
                    "recursive instantiation [{}] -> [{}] must preserve or shrink each type argument",
                    previous.iter().map(|t| scope.type_name(*t)).collect::<Vec<_>>().join(", "),
                    arguments.iter().map(|t| scope.type_name(*t)).collect::<Vec<_>>().join(", ")
                ),
            ));
        }
    }
    let mut instances = scope.instances.borrow_mut();
    let key = (function, arguments.clone());
    if let Some(&id) = instances.named_ids.get(&key) {
        return Ok(id);
    }
    let id = instances.alloc_id(function);
    instances.named_ids.insert(key, id);
    let mut path = scope.named.instantiation_path.as_ref().clone();
    path.push((function, arguments.clone()));
    instances.named.push(Instance {
        function,
        arguments,
        id,
        path: Rc::new(path),
        location,
    });
    Ok(id)
}

pub(super) fn check_instances(
    program: &Program,
    globals: &Scope,
    output: &mut Vec<CheckedFunction>,
    warnings: &mut Vec<Location>,
) -> Result<(), Diagnostic> {
    loop {
        let instance = {
            let mut instances = globals.instances.borrow_mut();
            let Some(instance) = instances.named.get(instances.named_cursor).cloned() else {
                break;
            };
            instances.named_cursor += 1;
            instance
        };
        let function = &program.functions[instance.function];
        let mut scope = globals.clone();
        let types = instance
            .arguments
            .iter()
            .map(|t| scope.type_name(*t))
            .collect::<Vec<_>>()
            .join(", ");
        // 型引数の名前は、配列の寸法・軸の位置に書いた型引数（[generic.needs-index]）を引くために残す。
        scope.named = Rc::new(super::scope::NamedTypes {
            type_parameters: Rc::new(function.type_parameters.clone()),
            type_arguments: Some(Rc::new(instance.arguments)),
            instantiation_path: instance.path,
            ..Default::default()
        });
        let (checked, found) =
            functions::check_function(function, scope, instance.id).map_err(|error| {
                let mut diagnostic = instance.location.error(
                    error.kind,
                    crate::diagnostic!(
                        "generic.check",
                        "generic function '{}[{}]' is invalid for these type arguments",
                        function.name,
                        types
                    ),
                );
                diagnostic.related.push(error);
                diagnostic
            })?;
        output.push(checked);
        warnings.extend(found);
    }
    Ok(())
}

/// メソッドの署名を受け手の型引数で置き換える。本体の具体化は実際の呼び出し時に行う。
pub(super) fn method_signature(
    signature: &Signature,
    receiver: Type,
    scope: &Scope,
    location: Location,
) -> Result<Signature, Diagnostic> {
    let arguments = scope.method_arguments(receiver);
    let mut resolved = signature.clone();
    if signature.type_parameters == 0 {
        return Ok(resolved);
    }
    // メソッド固有の型引数は受け手から決まらないため、要求の署名と照合できない。
    if signature.type_parameters > arguments.len() {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "generic.needs-check",
                "methods with their own type parameters cannot satisfy @needs requirements"
            ),
        ));
    }
    check_requirements(signature, &arguments, scope, location)?;
    resolved.parameters = signature
        .parameters
        .iter()
        .map(|t| scope.substitute(*t, &arguments, location))
        .collect::<Result<_, _>>()?;
    resolved.result = scope.substitute(signature.result, &arguments, location)?;
    if let Some(method) = &mut resolved.method {
        method.owner = scope.substitute(method.owner, &arguments, location)?;
    }
    resolved.type_parameters = 0;
    resolved.type_parameter_names = None;
    Ok(resolved)
}

/// ポインタと配列の要素型をたどって、内側の構造体宣言IDを取り出す。
fn unwrap_struct(mut ty: Type, scope: &Scope) -> Option<usize> {
    loop {
        match ty.leaf() {
            Type::Struct(id) => return Some(id),
            Type::Array(id) | Type::ArrayRef { id, .. } => {
                ty = scope.structs.arrays.borrow().get(id).element;
            }
            _ => return None,
        }
    }
}

/// 型を使う位置で、構造体本体とフィールドに含まれる型の要求を確認する。
/// メソッド固有の要求はここでは検査しない。
pub(super) fn struct_requirements(
    ty: Type,
    scope: &Scope,
    location: Location,
) -> Result<(), Diagnostic> {
    let Some(first) = unwrap_struct(ty, scope) else {
        return Ok(());
    };
    if scope
        .instances
        .borrow()
        .validated_struct_requirements
        .contains(&first)
    {
        return Ok(());
    }
    let mut pending = vec![first];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id)
            || scope
                .instances
                .borrow()
                .validated_struct_requirements
                .contains(&id)
        {
            continue;
        }
        let declaration = scope.structs.get(id);
        if let Some(app) = &declaration.application {
            pending.extend(
                app.arguments
                    .iter()
                    .filter_map(|&arg| unwrap_struct(arg, scope)),
            );
            super::operator_methods::validate_instantiation(id, app, scope, location)?;
            requirements::validate_substitution(
                &declaration.needs,
                &app.arguments,
                scope,
                location,
            )?;
            for need in &declaration.needs {
                requirements::satisfy(need, &app.arguments, scope, location)?;
            }
        }
        pending.extend(
            declaration
                .fields
                .iter()
                .filter_map(|f| unwrap_struct(f.ty, scope)),
        );
    }
    let mut instances = scope.instances.borrow_mut();
    for id in seen {
        if !scope.structs.symbolic(Type::Struct(id)) {
            instances.validated_struct_requirements.insert(id);
        }
    }
    Ok(())
}

/// 呼び出し結果の型ヒントも、実際の呼び出しと同じ引数推論を使う。
pub(super) fn call_hint(
    signature: &Signature,
    explicit: &[Type],
    arguments: &[Expression],
    scope: &Scope,
    location: Location,
) -> Option<Type> {
    let types = if explicit.is_empty() {
        inference::resolve(signature, arguments, scope, location, false)
            .ok()?
            .types
    } else {
        if explicit.len() != signature.type_parameters {
            return None;
        }
        explicit
            .iter()
            .map(|ty| scope.resolve_type_at(*ty, location).ok())
            .collect::<Option<Vec<_>>>()?
    };
    scope.substitute(signature.result, &types, location).ok()
}

fn value_arguments(
    signature: &Signature,
    explicit: &[Type],
    scope: &Scope,
    location: Location,
) -> Result<Vec<Type>, Diagnostic> {
    if explicit.len() != signature.type_parameters || signature.type_parameters == 0 {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "generic.type-arguments",
                "function values require all {} type arguments explicitly; found {}",
                signature.type_parameters,
                explicit.len()
            ),
        ));
    }
    explicit
        .iter()
        .map(|t| scope.resolve_type_at(*t, location))
        .collect()
}

pub(super) fn function_value_type(
    signature: &Signature,
    explicit: &[Type],
    scope: &Scope,
    location: Location,
) -> Result<Type, Diagnostic> {
    let arguments = value_arguments(signature, explicit, scope, location)?;
    specialized_function_type(signature, &arguments, scope, location)
}

fn specialized_function_type(
    signature: &Signature,
    arguments: &[Type],
    scope: &Scope,
    location: Location,
) -> Result<Type, Diagnostic> {
    let parameters = signature
        .parameters
        .iter()
        .map(|t| scope.substitute(*t, arguments, location))
        .collect::<Result<Vec<_>, _>>()?;
    let result = scope.substitute(signature.result, arguments, location)?;
    if matches!(result, Type::Function(_)) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.type-call",
                "call-only function values cannot be returned"
            ),
        ));
    }
    for ty in parameters.iter().chain([&result]) {
        if ty.pointee().is_some() && matches!(ty.leaf(), Type::Function(_)) {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arena.ptr-type", "pointer requires a stored value type"),
            ));
        }
    }
    Ok(scope.intern_function(crate::ast::FunctionType {
        parameters,
        result,
        errors: signature.errors.clone(),
    }))
}

pub(super) fn function_value(
    expr: &Expression,
    signature: &Signature,
    explicit: &[Type],
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if !signature.contracts.is_empty() {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "contract.fn-value",
                "functions with contracts cannot be used as function values"
            ),
        ));
    }
    let arguments = value_arguments(signature, explicit, scope, expr.location)?;
    check_requirements(signature, &arguments, scope, expr.location)?;
    let ty = specialized_function_type(signature, &arguments, scope, expr.location)?;
    if let Some(required) = expected.filter(|required| *required != ty) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.value-from-name",
                "function type {} does not match required {}",
                scope.type_name(ty),
                scope.type_name(required)
            ),
        ));
    }
    let id = if arguments.iter().any(|ty| scope.structs.unresolved(*ty)) {
        signature.id
    } else {
        request(signature.id, arguments, scope, expr.location)?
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

/// 名前付き関数型の要求は、構造的に同じ型へまとめる前に使用した宣言で検査する。
/// 同じ署名を持つ別のfnshapeへ、要求が混入しないようにする。
pub(super) fn shape_requirements(
    ty: Type,
    scope: &Scope,
    location: Location,
) -> Result<(), Diagnostic> {
    // 要求を持てるのは型引数付きfnshapeだけ。既存の型では探索用の領域も作らない。
    if !scope.structs.shapes.has_generics
        || !matches!(
            ty.leaf(),
            Type::StaticShape(_) | Type::Shape(_) | Type::Application(_)
        )
    {
        return Ok(());
    }
    let mut pending = vec![ty];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(ty) = pending.pop() {
        let (id, shape) = match ty.leaf() {
            Type::StaticShape(id) | Type::Shape(id) => (id, true),
            Type::Application(id) => (id, false),
            _ => continue,
        };
        if !seen.insert((id, shape)) {
            continue;
        }
        let app = scope.structs.application(id);
        pending.extend(app.arguments.iter().copied());
        if !shape {
            continue;
        }
        let declaration = &scope.structs.shapes.declarations[app.declaration];
        let arguments = app
            .arguments
            .iter()
            .map(|t| {
                scope.substitute(
                    *t,
                    scope
                        .named
                        .type_arguments
                        .as_deref()
                        .map_or(&[], Vec::as_slice),
                    location,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        requirements::validate_substitution(&declaration.needs, &arguments, scope, location)?;
        for need in &declaration.needs {
            requirements::satisfy(need, &arguments, scope, location)?;
        }
        for argument in arguments {
            struct_requirements(argument, scope, location)?;
        }
    }
    Ok(())
}

/// 要求の型を解決してから、別名を含む重複・矛盾と内側の型の要求を検査する。
pub(super) fn definition_needs(scope: &Scope, location: Location) -> Result<(), Diagnostic> {
    if scope.named.needs.is_empty() {
        return Ok(());
    }
    let arguments: Vec<_> = (0..scope.named.type_parameters.len())
        .map(Type::Parameter)
        .collect();
    requirements::validate_substitution(&scope.named.needs, &arguments, scope, location)?;
    for need in scope.named.needs.iter() {
        for &ty in need.parameters.iter().chain([&need.result]) {
            scope.resolve_type_at(ty, need.location)?;
        }
    }
    Ok(())
}

/// 型引数に `interrupt fn` 型が入る呼び出しは、Suzの関数の仮引数と戻り値をその型にするので、
/// [interrupt.pass] の違反とする。主位置は、検査した型が `interrupt fn` 型の最初の実引数の先頭。
fn interrupt_type_argument(at: Location) -> Diagnostic {
    at.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "interrupt.pass",
            "interrupt fn values cannot be passed to type parameters of Suz functions"
        ),
    )
}
