//! テンプレートへ埋め込む配列・構造体の表示可能性を判定する。
//!
//! 主な対象規則: `[symbol.interpolation]`。

use super::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Location, Type},
};

/// 埋め込める値の型か。配列・構造体は要素・フィールドが表示でき、型の依存に循環がない場合に限る。
/// 型引数は `@needs T: ${}` を持つ場合に限り、表示可能な葉として扱う。
pub(super) fn check(ty: Type, location: Location, scope: &Scope) -> Result<(), Diagnostic> {
    let mut path = Vec::new();
    let mut shown = std::collections::BTreeSet::new();
    match visit(ty, &mut path, &mut shown, scope) {
        Ok(()) => Ok(()),
        Err(cause) => {
            let mut error = match &cause {
                // 要求のない型引数をフィールドに含む構造体も、型引数の要求不足として扱う。
                Cause::Missing(parameter) | Cause::Field(_, _, Some(parameter)) => {
                    let name = scope.type_name(Type::Parameter(*parameter));
                    let mut error = location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.operations",
                            "operation '${{}}' on type parameter {} requires a matching @needs declaration",
                            name
                        ),
                    );
                    crate::diagnostics::advise(
                        &mut error,
                        format!("adding @needs {name}: ${{}} to the generic declaration"),
                    );
                    error
                }
                _ => location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("symbol.interpolation", "this type cannot be interpolated"),
                ),
            };
            error.related.extend(notes(cause, scope));
            Err(error)
        }
    }
}

/// 具体化した型が `@needs T: ${}` を満たすか。満たさない場合は原因の関連診断を返す。
pub(in crate::check) fn satisfied(ty: Type, scope: &Scope) -> Result<(), Vec<Diagnostic>> {
    visit(
        ty,
        &mut Vec::new(),
        &mut std::collections::BTreeSet::new(),
        scope,
    )
    .map_err(|cause| notes(cause, scope))
}

fn notes(cause: Cause, scope: &Scope) -> Vec<Diagnostic> {
    match cause {
        Cause::Field(location, note, inner) => {
            let mut notes = vec![location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("symbol.interpolation", "{note}"),
            )];
            if let Some(inner) = inner {
                notes.extend(notes_for_missing(inner, scope));
            }
            notes
        }
        Cause::Missing(parameter) => notes_for_missing(parameter, scope),
        Cause::Type | Cause::Cycle => Vec::new(),
    }
}

fn notes_for_missing(parameter: usize, scope: &Scope) -> Vec<Diagnostic> {
    scope
        .named
        .type_parameters
        .get(parameter)
        .map(|p| {
            p.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("generic.operations", "type parameter declared here"),
            )
        })
        .into_iter()
        .collect()
}

/// 表示できない原因。
enum Cause {
    /// 型そのものが表示できない（ポインタ・関数値・C固有型など）。
    Type,
    /// 配列の要素・構造体のフィールドの型の依存が、たどる途中の型へ戻る。
    Cycle,
    /// 型引数に `@needs T: ${}` がない。
    Missing(usize),
    /// 原因のフィールドの宣言位置と説明。要求のない型引数が原因なら、その型引数も持つ。
    Field(Location, String, Option<usize>),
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
                    Cause::Cycle | Cause::Type | Cause::Missing(_) => {
                        let missing = match cause {
                            Cause::Missing(parameter) => Some(parameter),
                            _ => None,
                        };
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
                            missing,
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
        Type::Parameter(parameter) => match scope.named.type_arguments.as_deref() {
            Some(arguments) => visit(arguments[parameter], path, shown, scope),
            None if displayable_parameter(parameter, scope) => Ok(()),
            None => Err(Cause::Missing(parameter)),
        },
        _ => Err(Cause::Type),
    }
}

/// 型引数が `@needs T: ${}` を持つか。
fn displayable_parameter(parameter: usize, scope: &Scope) -> bool {
    scope
        .named
        .needs
        .candidates(parameter, false, "${}")
        .any(|need| {
            need.parameter == parameter
                && need.operation == crate::ast::generics::RequiredOperation::Display
        })
}
