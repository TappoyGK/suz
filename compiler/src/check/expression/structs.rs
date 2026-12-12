//! 構造体リテラルとwith式のフィールドを検査し、フィールド名を番号へ解決する。
//!
//! 利用元: [`crate::check::expression`]。
//! 主な対象規則: `[struct.access]`、`[struct.literal]`、`[struct.with-target]`、`[struct.with-fields]`。

use super::expression;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Type},
    check::{
        ir::{CheckedExpression, Value},
        scope::Scope,
    },
};
use std::collections::BTreeSet;

pub(super) fn check(expr: &Expression, scope: &Scope) -> Result<CheckedExpression, Diagnostic> {
    match &expr.kind {
        ExpressionKind::With { target, fields } => {
            let target = expression(target, None, scope)?;
            let Type::Struct(id) = target.ty else {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("struct.with-target", "with requires a struct value"),
                ));
            };
            crate::check::sealed::access(
                id,
                expr.location,
                crate::check::sealed::Operation::With,
                scope,
            )?;
            let declaration = &scope.structs.get(id);
            let fields = initializers(declaration, fields, expr.location, false, scope)?;
            Ok(CheckedExpression {
                proof: 0,
                ty: target.ty,
                value: Value::With {
                    target: Box::new(target),
                    fields,
                },
            })
        }
        ExpressionKind::Struct { ty, fields } => {
            let Type::Struct(id) = scope.resolve_type_at(*ty, expr.location)? else {
                unreachable!("struct type resolved");
            };
            crate::check::sealed::access(
                id,
                expr.location,
                crate::check::sealed::Operation::Construct,
                scope,
            )?;
            let declaration = &scope.structs.get(id);
            let values = initializers(declaration, fields, expr.location, true, scope)?;
            Ok(CheckedExpression {
                proof: 0,
                ty: Type::Struct(id),
                value: Value::Struct { fields: values },
            })
        }
        ExpressionKind::Field { target, name } => {
            let target = expression(target, None, scope)?;
            if let Some(array_id) = target.ty.array_id() {
                let array = scope.structs.arrays.borrow().get(array_id).clone();
                if array.soa {
                    if target.ty.is_nilable() {
                        return Err(expr.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.value",
                                "use let before accessing a column of a nilable soa array"
                            ),
                        ));
                    }
                    let Type::Struct(struct_id) = array.element else {
                        unreachable!("soa array element must be a struct");
                    };
                    let (index, field_ty) = field(array.element, name, expr.location, scope)?;
                    let (leaf_offset, leaf_count) =
                        crate::ast::arrays::soa_field_range(struct_id, index, &|sid| {
                            scope.structs.get(sid).fields.iter().map(|f| f.ty).collect()
                        });
                    let col_soa = matches!(field_ty, Type::Struct(_));
                    let ty = scope
                        .structs
                        .arrays
                        .borrow_mut()
                        .intern_dims(field_ty, array.dims, col_soa)
                        .array_reference(target.ty.is_readonly_array());
                    return Ok(CheckedExpression {
                        proof: 0,
                        ty,
                        value: Value::SoaColumn {
                            target: Box::new(target),
                            field_index: index,
                            leaf_offset,
                            leaf_count,
                        },
                    });
                }
            }
            let target = if target.ty.pointee().is_some() {
                crate::check::arena::deref(target, expr.location)?
            } else {
                target
            };
            let (index, ty) = field(target.ty, name, expr.location, scope)?;
            Ok(CheckedExpression {
                proof: 0,
                ty,
                value: Value::Field {
                    target: Box::new(target),
                    index,
                },
            })
        }
        _ => unreachable!(),
    }
}

pub(crate) fn field(
    ty: Type,
    name: &str,
    location: crate::ast::Location,
    scope: &Scope,
) -> Result<(usize, Type), Diagnostic> {
    let Type::Struct(id) = ty else {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("struct.access", "field access requires a struct value"),
        ));
    };
    crate::check::sealed::access(id, location, crate::check::sealed::Operation::Field, scope)?;
    scope
        .structs
        .get(id)
        .fields
        .iter()
        .enumerate()
        .find(|(_, f)| f.name == name)
        .map(|(index, field)| (index, field.ty))
        .ok_or_else(|| {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("struct.access", "unknown struct field"),
            )
        })
}

// リテラルは全フィールドを要求し、withは指定したフィールドだけを差し替える。
fn initializers(
    declaration: &crate::ast::StructDeclaration,
    fields: &[crate::ast::FieldInitializer],
    location: crate::ast::Location,
    complete: bool,
    scope: &Scope,
) -> Result<Vec<(usize, CheckedExpression)>, Diagnostic> {
    let mut seen = BTreeSet::new();
    let mut indices = Vec::new();
    let mut failures = crate::check::failures::Failures::default();
    for field in fields {
        let index = declaration
            .fields
            .iter()
            .position(|f| f.name == field.name)
            .ok_or_else(|| {
                field.location.error(
                    ErrorKind::InvalidSource,
                    if complete {
                        crate::diagnostic!("struct.literal", "unknown field in struct literal")
                    } else {
                        crate::diagnostic!("struct.with-fields", "unknown field in with expression")
                    },
                )
            });
        let Some(index) = failures.accept(index) else {
            indices.push(None);
            continue;
        };
        if !seen.insert(index) {
            failures.record(field.location.error(
                ErrorKind::InvalidSource,
                if complete {
                    crate::diagnostic!("struct.literal", "duplicate field initializer")
                } else {
                    crate::diagnostic!("struct.with-fields", "duplicate field initializer")
                },
            ));
            indices.push(None);
            continue;
        }
        indices.push(Some(index));
    }
    // 所属の決まらないフィールドから、初期化漏れや期待型を仮定しない。
    if complete && indices.iter().all(Option::is_some) && seen.len() != declaration.fields.len() {
        failures.record(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "struct.literal",
                "struct literal must initialize every field"
            ),
        ));
    }
    let mut values = Vec::new();
    for (field, index) in fields.iter().zip(indices) {
        if failures.precedes(field.location) {
            break;
        }
        let Some(index) = index else { continue };
        // 原子セルを含むフィールドは、リテラルの中で直接初期化する（[atomic.init]）。
        scope
            .cells
            .slot
            .set(complete && crate::check::atomic::initializer(&field.value));
        let ty = declaration.fields[index].ty;
        let checked = super::interrupt_destination(&field.value, ty)
            .and_then(|()| super::coerced(&field.value, Some(ty), scope));
        if let Some(value) = failures.accept(checked) {
            values.push((index, value));
        }
    }
    failures.finish()?;
    Ok(values)
}
