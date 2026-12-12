//! テンプレートへ埋め込む配列・構造体の表示可能性を判定する。
//!
//! 主な対象規則: `[symbol.interpolation]`。

use super::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Location, Type},
};

/// 埋め込める値の型か。配列・構造体は要素・フィールドが表示でき、型の依存に循環がない場合に限る。
pub(super) fn check(ty: Type, location: Location, scope: &Scope) -> Result<(), Diagnostic> {
    let mut path = Vec::new();
    let mut shown = std::collections::BTreeSet::new();
    match visit(ty, &mut path, &mut shown, scope) {
        Ok(()) => Ok(()),
        Err(cause) => {
            let mut error = location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("symbol.interpolation", "this type cannot be interpolated"),
            );
            if let Cause::Field(note_location, note) = cause {
                error.related.push(note_location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("symbol.interpolation", "{note}"),
                ));
            }
            Err(error)
        }
    }
}

/// 表示できない原因。
enum Cause {
    /// 型そのものが表示できない（ポインタ・関数値・C固有型など）。
    Type,
    /// 配列の要素・構造体のフィールドの型の依存が、たどる途中の型へ戻る。
    Cycle,
    /// 原因のフィールドの宣言位置と説明。
    Field(Location, String),
}

fn leaf(ty: Type) -> bool {
    matches!(
        ty,
        Type::Integer(_)
            | Type::Range(_)
            | Type::Float(_)
            | Type::Exact
            | Type::Bool
            | Type::Char
            | Type::Enum(_)
            | Type::Symbol
            | Type::Text
    )
}

fn key(ty: Type) -> Type {
    match ty {
        Type::ArrayRef { id, .. } => Type::Array(id),
        ty => ty,
    }
}

/// `shown` には表示できると確かめ終えた型を覚え、同じ型を2回たどらない。
fn visit(
    ty: Type,
    path: &mut Vec<Type>,
    shown: &mut std::collections::BTreeSet<Type>,
    scope: &Scope,
) -> Result<(), Cause> {
    if leaf(ty) || shown.contains(&key(ty)) {
        return Ok(());
    }
    if path.contains(&key(ty)) {
        return Err(Cause::Cycle);
    }
    match ty {
        Type::Struct(id) => {
            let declaration = scope.structs.get(id);
            if declaration.external.is_some() {
                return Err(Cause::Type);
            }
            path.push(key(ty));
            let mut result = Ok(());
            for field in &declaration.fields {
                result = visit(field.ty, path, shown, scope).map_err(|cause| match cause {
                    Cause::Field(..) => cause,
                    Cause::Cycle | Cause::Type => {
                        let reason = if matches!(cause, Cause::Cycle) {
                            "this field leads back to a type being displayed"
                        } else {
                            "this field cannot be displayed"
                        };
                        Cause::Field(
                            field.location,
                            format!(
                                "{reason}: {}.{} has type {}",
                                scope.type_name(ty),
                                field.name,
                                scope.type_name(field.ty)
                            ),
                        )
                    }
                });
                if result.is_err() {
                    break;
                }
            }
            path.pop();
            if result.is_ok() {
                shown.insert(key(ty));
            }
            result
        }
        Type::ArrayRef { id, .. } => {
            let element = scope.structs.arrays.borrow().get(id).element;
            path.push(key(ty));
            let result = visit(element, path, shown, scope);
            path.pop();
            if result.is_ok() {
                shown.insert(key(ty));
            }
            result
        }
        _ => Err(Cause::Type),
    }
}
