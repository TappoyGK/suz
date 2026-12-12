//! `sealed struct` を宣言したモジュールの外からの、構築とフィールドの参照を拒否する。
//!
//! 権限は、操作を書いた位置の行が、宣言したモジュールのファイルにあるかで決める。
//! 呼び出し元や `use` の別名では変わらない。
//!
//! 主な対象規則: `[sealed.self-module]`、`[sealed.hidden]`、`[sealed.nested-cast]`。

use crate::{
    Diagnostic, ErrorKind,
    ast::{Location, Type},
    check::scope::Scope,
};

/// 宣言したモジュールの中に限る操作。
#[derive(Clone, Copy)]
pub(crate) enum Operation {
    /// 構造体リテラルによる構築。
    Construct,
    /// フィールドの参照と代入、SoA配列の列の取り出し。
    Field,
    /// `with` 式。
    With,
}

/// 構造体 `id` が、`location` から見て、フィールドを隠した `sealed struct` か。
fn hidden(id: usize, location: Location, scope: &Scope) -> bool {
    scope
        .structs
        .get(id)
        .sealed
        .as_ref()
        .is_some_and(|sealed| sealed.hides_from(location))
}

/// `location` に書いた操作が、構造体 `id` に認められることを確かめる（[sealed.hidden]）。
pub(crate) fn access(
    id: usize,
    location: Location,
    operation: Operation,
    scope: &Scope,
) -> Result<(), Diagnostic> {
    if !hidden(id, location, scope) {
        return Ok(());
    }
    let name = scope.structs.name(Type::Struct(id));
    Err(location.error(
        ErrorKind::InvalidSource,
        match operation {
            Operation::Construct => crate::diagnostic!(
                "sealed.hidden",
                "sealed struct '{name}' can be constructed only in the module that declares it"
            ),
            Operation::Field => crate::diagnostic!(
                "sealed.hidden",
                "fields of sealed struct '{name}' can be accessed only in the module that declares it"
            ),
            Operation::With => crate::diagnostic!(
                "sealed.hidden",
                "sealed struct '{name}' can be updated by with only in the module that declares it"
            ),
        },
    ))
}

/// `symbol`・`text`（`source`）から構造体 `id` への `as` が、`location` から見てフィールドを
/// 隠した `sealed struct` を作らないことを確かめる。変換先そのものは [sealed.hidden]、
/// フィールドに含むものは [sealed.nested-cast] とする。
pub(crate) fn conversion(
    id: usize,
    source: &str,
    location: Location,
    scope: &Scope,
) -> Result<(), Diagnostic> {
    if hidden(id, location, scope) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "sealed.hidden",
                "sealed struct '{}' can be converted from {source} only in the module that declares it",
                scope.structs.name(Type::Struct(id))
            ),
        ));
    }
    if !scope.structs.any_sealed {
        return Ok(());
    }
    for &inner in reached_sealed(id, scope).iter() {
        if hidden(inner, location, scope) {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "sealed.nested-cast",
                    "struct '{}' contains sealed struct '{}', which can be converted from {source} only in the module that declares it",
                    scope.structs.name(Type::Struct(id)),
                    scope.structs.name(Type::Struct(inner))
                ),
            ));
        }
    }
    Ok(())
}

/// 構造体 `id` のフィールドの型から（入れ子を含めて）たどれる `sealed struct` を、たどった順に
/// 重複なく返す。同じ構造体は1回だけたどり、結果は変換先ごとに覚える。どのモジュールから
/// 見て隠れるかは、`as` を書いた位置ごとに [`hidden`] で決める。
fn reached_sealed(id: usize, scope: &Scope) -> std::rc::Rc<[usize]> {
    if let Some(cached) = scope.structs.sealed_reach_cache.borrow().get(&id) {
        return cached.clone();
    }
    let mut visited = std::collections::BTreeSet::new();
    let mut reached = Vec::new();
    // 構造体は、値として自分自身を含まない（[struct.recursion]）。
    let mut pending: Vec<Type> = scope.structs.get(id).fields.iter().map(|f| f.ty).collect();
    while let Some(ty) = pending.pop() {
        let Type::Struct(inner) = ty else { continue };
        // 2回目に届いた構造体のフィールドは、1回目に積んで調べ終えている。
        if !visited.insert(inner) {
            continue;
        }
        let declaration = scope.structs.get(inner);
        if declaration.sealed.is_some() {
            reached.push(inner);
        }
        pending.extend(declaration.fields.iter().map(|f| f.ty));
    }
    let reached: std::rc::Rc<[usize]> = reached.into();
    scope
        .structs
        .sealed_reach_cache
        .borrow_mut()
        .insert(id, reached.clone());
    reached
}
