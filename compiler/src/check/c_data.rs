//! Cから受け取ったデータポインタを、`or` 付きの変換でSuzの参照と配列にする。
//!
//! 利用元: [`crate::check::expression::casts`]。
//! 主な対象規則: `[interrupt.pointer]`、`[interrupt.convert]`。

use super::ir::{CheckedExpression, Value};
use super::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{CDataTarget, CastKind, Expression, ExpressionKind, FailureHandler, Location, Type},
};

/// 変換の被演算子に書いた `c_array(p, n)` の実引数。
fn c_array_arguments(operand: &Expression) -> Option<&[Expression]> {
    match &operand.kind {
        ExpressionKind::Call {
            name, arguments, ..
        } if name == "c_array" => Some(arguments),
        _ => None,
    }
}

fn error(location: Location, message: &'static str) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("interrupt.convert", "{}", message),
    )
}

/// 要素や参照先に使えるC互換の型か。`void` の先は型を持たないので、この型の実体として読む。
pub(super) fn c_compatible(ty: Type, scope: &Scope) -> bool {
    crate::parser::numeric_c_type(ty)
        || matches!(ty, Type::Struct(id) if scope.structs.get(id).external.is_some())
}

/// Cのデータポインタからの変換なら検査して返す。そうでなければ `None` を返し、通常の変換に任せる。
pub(super) fn cast(
    expr: &Expression,
    operand: &Expression,
    kind: CastKind,
    target: Type,
    fallback: Option<&FailureHandler>,
    scope: &Scope,
) -> Result<Option<CheckedExpression>, Diagnostic> {
    let array = c_array_arguments(operand);
    if array.is_none() && target.pointee().is_none() {
        return Ok(None);
    }
    let (pointer, length) = match array {
        Some(arguments) => {
            if arguments.len() != 2 {
                return Err(error(
                    operand.location,
                    "c_array requires a C pointer and an element count",
                ));
            }
            (&arguments[0], Some(&arguments[1]))
        }
        None => (operand, None),
    };
    let pointer = super::expression::expression(pointer, None, scope)?;
    let Type::CData(leaf) = pointer.ty else {
        if array.is_some() {
            return Err(error(
                pointer_location(operand),
                "c_array requires a pointer received from C",
            ));
        }
        // Suzの参照同士の変換は、従来どおり [arena.ptr-operations] で拒否する。
        return Ok(None);
    };
    if !scope.trusted_block {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "ffi.trusted",
                "converting a C pointer requires a trusted block"
            ),
        ));
    }
    if kind != CastKind::Checked {
        return Err(error(
            expr.location,
            "C pointers are converted only with as and or",
        ));
    }
    let Some(fallback) = fallback else {
        return Err(error(
            expr.location,
            "converting a C pointer requires or because the pointer can be null",
        ));
    };
    let source = leaf.target;
    let widened = matches!(
        source,
        CDataTarget::Void | CDataTarget::Integer(crate::ast::IntegerType::U8)
    );
    let (element, readonly) = match length {
        None => {
            if target.is_nilable() || target.pointee().and_then(Type::pointee).is_some() {
                return Err(error(
                    expr.location,
                    "a C pointer converts only to a non-nil single-level mut T or ref T",
                ));
            }
            (target.pointee().unwrap(), target.is_readonly_pointer())
        }
        Some(_) => {
            let Type::ArrayRef {
                id,
                mutable,
                nilable: false,
            } = target
            else {
                return Err(error(
                    expr.location,
                    "c_array converts only to a non-nil #[T] or .[T]",
                ));
            };
            let array = scope.structs.arrays.borrow().get(id).clone();
            if array.soa || array.dims.len() != 1 || array.dims[0].is_some() {
                return Err(error(
                    expr.location,
                    "c_array converts only to a one-dimensional array of C values",
                ));
            }
            (array.element, !mutable)
        }
    };
    let matches_source = match source {
        CDataTarget::Void => false,
        source => source.ty() == element,
    };
    // `*void` で受け取った利用者データは、元のSuzの構造体の1つの実体へ戻せる。元の型であることは
    // 利用者の契約とする（[interrupt.convert]）。
    let userdata = length.is_none()
        && source == CDataTarget::Void
        && matches!(element, Type::Struct(id) if scope.structs.get(id).external.is_none());
    if !userdata && (!c_compatible(element, scope) || !(matches_source || widened)) {
        return Err(error(
            expr.location,
            "the target type must match the C pointer, or the pointer must be *u8 or *void",
        ));
    }
    if leaf.readonly && !readonly {
        return Err(error(
            expr.location,
            "a *const pointer cannot become a writable reference",
        ));
    }
    let operand = match length {
        None => pointer,
        Some(length) => {
            let length = super::expression::expression(length, None, scope)?;
            if !length.ty.is_integer() && !matches!(length.ty, Type::CInteger(_)) {
                return Err(error(
                    length_location(operand),
                    "c_array requires an integer count",
                ));
            }
            CheckedExpression {
                proof: 0,
                ty: pointer.ty,
                value: Value::CArray {
                    pointer: Box::new(pointer),
                    length: Box::new(length),
                },
            }
        }
    };
    let value = match fallback {
        FailureHandler::Value(value) => Value::CheckedCast {
            location: expr.location,
            constant_struct: None,
            kind,
            operand: Box::new(operand),
            fallback: Box::new(super::expression::coerced(value, Some(target), scope)?),
        },
        FailureHandler::Return {
            value,
            location: return_location,
        } => Value::CastReturn {
            return_location: *return_location,
            location: expr.location,
            kind,
            operand: Box::new(operand),
            return_value: Box::new(super::functions::return_value(value, scope)?),
        },
        _ => return Err(super::errors::invalid_handler(expr.location)),
    };
    Ok(Some(CheckedExpression {
        proof: 0,
        ty: target,
        value,
    }))
}

fn pointer_location(operand: &Expression) -> Location {
    c_array_arguments(operand)
        .and_then(<[Expression]>::first)
        .map_or(operand.location, |e| e.location)
}

fn length_location(operand: &Expression) -> Location {
    c_array_arguments(operand)
        .and_then(|a| a.get(1))
        .map_or(operand.location, |e| e.location)
}

/// `c_array` は変換の被演算子にだけ書ける（[interrupt.convert]）。
pub(super) fn reject_call(expr: &Expression) -> Result<(), Diagnostic> {
    if c_array_arguments(expr).is_some() {
        return Err(error(
            expr.location,
            "c_array can only be converted directly with as #[T] or as .[T]",
        ));
    }
    Ok(())
}

/// Cのデータポインタの型へ暗黙に渡せる値か（[interrupt.pointer]）。非nilの `mut T`・`ref T` と
/// 1次元の配列参照を、同じ `T` のポインタか `*void` へ渡せる。`*void` には利用者データとして
/// Suzの構造体の `mut T`・`ref T` も渡せる。読み取り専用の参照は `*const` へだけ渡せる。
pub(super) fn accepts(from: Type, to: crate::ast::CDataLeaf, scope: &Scope) -> bool {
    if let Type::CData(leaf) = from {
        return leaf.target == to.target
            && (!leaf.readonly || to.readonly)
            && (!leaf.nilable || to.nilable);
    }
    if from.is_nilable() {
        return false;
    }
    let (element, readonly, single) = if let Some(pointee) = from.pointee() {
        if pointee.pointee().is_some() {
            return false;
        }
        (pointee, from.is_readonly_pointer(), true)
    } else if let Type::ArrayRef { id, mutable, .. } = from {
        let array = scope.structs.arrays.borrow().get(id).clone();
        if array.soa || array.dims.len() != 1 {
            return false;
        }
        (array.element, !mutable, false)
    } else {
        return false;
    };
    if readonly && !to.readonly {
        return false;
    }
    match to.target {
        CDataTarget::Void => {
            c_compatible(element, scope) || (single && matches!(element, Type::Struct(_)))
        }
        target => target.ty() == element,
    }
}
