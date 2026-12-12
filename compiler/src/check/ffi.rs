//! 外部関数の名前、C固有型の変換、バイト列取得の型とtrusted境界を検査する。
use super::scope::Signature;
use crate::{Diagnostic, ErrorKind, ast::Program};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

pub(super) fn signatures(
    program: &Program,
    structs: &super::type_parameters::structs::Structs,
    enum_names: &BTreeMap<String, usize>,
    binding_names: &BTreeSet<&str>,
    signatures: &mut BTreeMap<String, Rc<Signature>>,
) -> Result<(), Diagnostic> {
    // C関数名の重複は、同じファイルの中で調べる（[ffi.duplicate]）。ファイルの違う宣言の
    // Suz名は、ファイルごとの内部名になっている（[module.dir-file-local]）。
    let mut c_names = BTreeSet::new();
    for (index, function) in program.externs.iter().enumerate() {
        if !c_names.insert((function.file, &function.c_name)) {
            return Err(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "ffi.duplicate",
                    "C function is already declared in this file"
                ),
            ));
        }
        if signatures.contains_key(&function.name)
            || binding_names.contains(function.name.as_str())
            || enum_names.contains_key(&function.name)
            || structs.contains_name(&function.name)
            || structs.shapes.contains_name(&function.name)
        {
            return Err(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.duplicate", "duplicate top-level name"),
            ));
        }
        let parameters = function
            .parameters
            .iter()
            .map(|p| interrupt_parameter(p.ty, p.location, structs))
            .collect::<Result<Vec<_>, _>>()?;
        signatures.insert(
            function.name.clone(),
            Rc::new(Signature {
                type_parameters: 0,
                type_parameter_names: None,
                needs: Vec::new(),
                parameter_names: None,
                dimension_names: None,
                contracts: Vec::new(),
                method: None,
                external: true,
                interrupt: false,
                id: program.functions.len() + index,
                parameters,
                result: function.result,
                errors: Vec::new(),
                visible_lines: None,
            }),
        );
    }
    for function in &program.externs {
        for parameter in &function.parameters {
            if signatures.contains_key(&parameter.name)
                || binding_names.contains(parameter.name.as_str())
                || enum_names.contains_key(&parameter.name)
                || structs.contains_name(&parameter.name)
                || structs.shapes.contains_name(&parameter.name)
            {
                return Err(parameter.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("decl.shadowing", "parameter shadows a top-level name"),
                ));
            }
        }
    }
    Ok(())
}

/// `interrupt fn Shape` の仮引数を関数ポインタの型にする。Cから呼ぶ入口の仮引数と戻り値は、
/// extern関数と同じC ABIの型に限る（[interrupt.pass]）。
fn interrupt_parameter(
    ty: Type,
    location: Location,
    structs: &super::type_parameters::structs::Structs,
) -> Result<Type, Diagnostic> {
    if !matches!(ty, Type::InterruptShape(..)) {
        return Ok(ty);
    }
    let Some(resolved @ Type::Interrupt(id, _)) = structs.plain_shape(ty) else {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "interrupt.pass",
                "interrupt fn types require a fnshape without type parameters"
            ),
        ));
    };
    let shape = structs.shapes.types.borrow()[id].clone();
    let scalar = |ty: Type| crate::parser::ffi::numeric_type(ty) || ty == Type::Bool;
    if !shape.errors.is_empty()
        || !shape
            .parameters
            .iter()
            .all(|&ty| scalar(ty) || matches!(ty, Type::CData(_)))
        || !(shape.result == Type::Void || scalar(shape.result))
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "interrupt.pass",
                "interrupt fn types passed to C must use C interface types and cannot fail"
            ),
        ));
    }
    Ok(resolved)
}

use super::{
    ir::{CheckedExpression, Value},
    scope::Scope,
};
use crate::ast::{Expression, ExpressionKind, FailureHandler, Location, Type};

/// C固有型は文字列パーサーのスキーマに含めない。構造体内でも同じ制約を適用する。
pub(super) fn contains_c_type(ty: Type, scope: &Scope) -> bool {
    scope.structs.contains_c_type(ty)
}

/// C固有整数型の値をSuzの定数式として使った違反。
pub(super) fn c_dependent_constant(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "const.expression",
            "C-dependent values are not constant expressions"
        ),
    )
}

/// 整数リテラルだけを期待されるC型へ渡す。式の演算をC型で行う入口にはしない。
pub(super) fn literal(
    expr: &Expression,
    target: Type,
) -> Result<Option<CheckedExpression>, Diagnostic> {
    let value = match &expr.kind {
        ExpressionKind::Group(inner) => return literal(inner, target),
        ExpressionKind::Integer { digits, negative } => crate::numeric::Int::new(
            *negative,
            digits.parse().map_err(|_| {
                expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "ffi.literal-range",
                        "integer literal exceeds every supported C integer range"
                    ),
                )
            })?,
        ),
        ExpressionKind::Negate(inner) => {
            let Some(inner) = literal(inner, target)? else {
                return Ok(None);
            };
            let Value::CIntegerLiteral { value, .. } = inner.value else {
                unreachable!()
            };
            value.neg()
        }
        _ => return Ok(None),
    };
    Ok(Some(CheckedExpression {
        proof: 0,
        ty: target,
        value: Value::CIntegerLiteral {
            value,
            location: expr.location,
        },
    }))
}

pub(super) fn cast(
    operand: CheckedExpression,
    target: Type,
    kind: crate::ast::CastKind,
    fallback: &Option<FailureHandler>,
    location: Location,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    use crate::ast::CastKind;
    let integral = |t| {
        matches!(
            t,
            Type::CInteger(_) | Type::Integer(_) | Type::Range(_) | Type::Exact
        )
    };
    let valid = |t| integral(t) || matches!(t, Type::Float(_));
    let allowed = |from, to| {
        valid(from)
            && valid(to)
            && match kind {
                CastKind::Checked => true,
                CastKind::Wrap => integral(from) && integral(to),
                CastKind::Saturating => integral(to),
            }
    };
    let error = || {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("ffi.cast", "C numeric conversions require numeric types"),
        )
    };
    use super::generic::domain;
    match domain::judge(operand.ty, target, allowed) {
        domain::Judgment::Invalid => return Err(error()),
        domain::Judgment::Deferred => scope.defer_rule(|i| {
            (!allowed(domain::at(operand.ty, i)?, domain::at(target, i)?)).then(error)
        }),
        domain::Judgment::Valid => {}
    }
    if kind == CastKind::Wrap {
        if fallback.is_some() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "expr.cast-wrap-handler-syntax",
                    "integer as% does not accept or"
                ),
            ));
        }
        return Ok(CheckedExpression {
            proof: 0,
            ty: target,
            value: Value::Truncate(Box::new(operand)),
        });
    }
    if kind == CastKind::Saturating {
        if !operand.ty.is_float() {
            if fallback.is_some() {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.cast-sat-handler-syntax",
                        "integer as| does not accept or"
                    ),
                ));
            }
            return Ok(CheckedExpression {
                proof: 0,
                ty: target,
                value: Value::SaturatingCast(Box::new(operand)),
            });
        }
        if fallback.is_none() {
            let known_non_nan = !target.symbolic()
                && !super::constants::depends_on_generic(&operand)
                && super::constants::constant_float(&operand)?.is_some_and(|v| !v.is_nan());
            if !known_non_nan {
                scope
                    .outputs
                    .float_sat_nans
                    .borrow_mut()
                    .insert((location.line, location.column));
            }
            return Ok(CheckedExpression {
                proof: 0,
                ty: target,
                value: Value::SaturatingCast(Box::new(operand)),
            });
        }
    }
    if let Some(FailureHandler::Return {
        value,
        location: return_location,
    }) = fallback
    {
        let return_value = super::functions::return_value(value, scope)?;
        return Ok(CheckedExpression {
            proof: 0,
            ty: target,
            value: Value::CastReturn {
                return_location: *return_location,
                location,
                kind,
                operand: Box::new(operand),
                return_value: Box::new(return_value),
            },
        });
    }
    let value = match fallback {
        Some(FailureHandler::Value(value)) => Value::CheckedCast {
            location,
            constant_struct: None,
            kind,
            operand: Box::new(operand),
            fallback: Box::new(super::expression::coerced(value, Some(target), scope)?),
        },
        Some(_) => return Err(super::errors::invalid_handler(location)),
        // len_t は 2^31-1 以下なので、_size_t への変換は常に成功する（[len.type-widen]）。
        None if operand.ty == target
            || (operand.ty == Type::Integer(crate::ast::IntegerType::Len)
                && target == Type::CInteger(crate::ast::CIntegerType::Size))
            || domain::judge_one(target, |t| matches!(t, Type::Float(_)))
                == domain::Judgment::Valid =>
        {
            Value::Cast(Box::new(operand))
        }
        None => {
            return Err(super::diagnostic_help::cast(
                location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.cast-handler",
                        "conversion involving a C integer type requires or"
                    ),
                ),
                operand.ty,
                target,
                scope,
            ));
        }
    };
    Ok(CheckedExpression {
        proof: 0,
        ty: target,
        value,
    })
}

/// Cの実体表現のまま連続して並ぶ、非nil配列か（[ffi.bytes-source]）。
/// 要素型は [ffi.arena-pointer] の型付きポインタと同じく、C互換の数値型とextern構造体に限る。
pub(super) fn c_array(ty: Type, scope: &Scope) -> bool {
    let Type::ArrayRef {
        id, nilable: false, ..
    } = ty
    else {
        return false;
    };
    let array = scope.structs.arrays.borrow().get(id).clone();
    !array.soa
        && (crate::parser::numeric_c_type(array.element)
            || matches!(array.element, Type::Struct(id) if scope.structs.get(id).external.is_some()))
}

/// 非nil配列を、同じ要素型の型付きポインタ仮引数へ渡せるか（[ffi.arena-pointer]）。
/// 読み取り専用の配列は`*const T`へだけ渡せる。SoAの配列は連続した要素の列ではない。
pub(super) fn array_pointer(from: Type, to: Type, scope: &Scope) -> bool {
    // `*void` へは、C互換の型とSuzの構造体の、書き込み可能な非nilの1つの実体も渡せる。
    // `extern` 構造体の `*void` のフィールドと同じ値を受け取る（[ffi.arena-pointer]）。
    if to.pointee() == Some(Type::Void)
        && !to.is_readonly_pointer()
        && from.is_nonnil()
        && !from.is_readonly_pointer()
        && from.pointee().is_some_and(|pointee| {
            matches!(pointee, Type::Struct(_)) || super::c_data::c_compatible(pointee, scope)
        })
    {
        return true;
    }
    let Type::ArrayRef {
        id,
        mutable,
        nilable: false,
    } = from
    else {
        return false;
    };
    let Type::Pointer { shape, .. } = to else {
        return false;
    };
    if shape.depth() != 1 || (!mutable && !shape.is_readonly()) {
        return false;
    }
    if to.pointee() == Some(Type::Void) {
        return c_array(from, scope);
    }
    let array = scope.structs.arrays.borrow().get(id).clone();
    !array.soa && Some(array.element) == to.pointee()
}

/// 配列を渡せない理由を、Cのポインタ表記で示す。
pub(super) fn array_pointer_error(
    location: crate::ast::Location,
    from: Type,
    to: Type,
    scope: &Scope,
) -> Diagnostic {
    let pointee = to.pointee().expect("pointer parameter");
    let target = if pointee == Type::Void {
        "*void".to_owned()
    } else if to.is_readonly_pointer() {
        format!("*const {}", scope.type_name(pointee))
    } else {
        format!("*{}", scope.type_name(pointee))
    };
    let reason = if matches!(from, Type::ArrayRef { nilable: true, .. }) {
        "check a nilable array with let before passing it"
    } else if from.is_readonly_array() && !to.is_readonly_pointer() {
        "a read-only array can only be passed to a *const T parameter"
    } else if pointee == Type::Void {
        "*void requires a writable array or mut reference of a C-compatible type, or a mut reference to a Suz struct"
    } else {
        "the array element type must be the same as the pointer target type"
    };
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "ffi.arena-pointer",
            "cannot pass {} to {target}: {reason}",
            scope.type_name(from)
        ),
    )
}

/// ポインタを含む値にも比較を認めず、アドレス同一性を言語の値の等値性にしない。
pub(super) fn contains_pointer(ty: Type, scope: &Scope) -> bool {
    scope.structs.contains_pointer(ty)
}

/// バイト列取得のtrusted境界と対象型を検査する。長さだけの取得にはtrustedを要求しない。
pub(super) fn bytes(
    expr: &Expression,
    inner: &Expression,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let bytes = matches!(expr.kind, ExpressionKind::CBytes(_));
    if bytes && !bindings.trusted_block {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("ffi.trusted", "c_bytes requires a trusted block"),
        ));
    }
    let operand = super::expression::expression(inner, None, bindings)?;
    if !operand.ty.is_text() && !c_array(operand.ty, bindings) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "ffi.bytes-source",
                "C byte access requires symbol, text, or a non-nil array of a C-compatible element type"
            ),
        ));
    }
    Ok(if bytes {
        CheckedExpression {
            proof: 0,
            ty: Type::CPointer,
            value: Value::CBytes(Box::new(operand)),
        }
    } else {
        CheckedExpression {
            proof: 0,
            ty: Type::CInteger(crate::ast::CIntegerType::Size),
            value: Value::CByteLen {
                operand: Box::new(operand),
                location: expr.location,
            },
        }
    })
}

/// Cの対象環境で値が決まる部分式は、Suz側で評価する定数初期値に含めない。
pub(super) fn uses_c_environment(expr: &CheckedExpression) -> bool {
    if matches!(expr.ty, Type::CInteger(_)) {
        return true;
    }
    let mut found = false;
    expr.value
        .visit_constant_children(&mut |child| found |= uses_c_environment(child));
    found
}
