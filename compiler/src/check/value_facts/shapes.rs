//! 取得済み配列参照の寸法を、構造体のフィールド経路・コピー・withへ対応づける。
//! 配列要素の整数値は記録せず、参照の取得後に変わらない寸法だけを扱う。

use super::*;
use crate::ast::ComparisonOperator;

pub(super) fn term(id: usize, path: &[usize], axis: usize) -> Term {
    if path.is_empty() {
        Term::Dim(id, axis)
    } else {
        Term::PathDim(id, path.to_vec(), axis)
    }
}

fn source(value: &CheckedExpression, path: &[usize], axis: usize, scope: &Scope) -> Option<Affine> {
    if value.proof != 0 {
        return Some(Affine::term(term(value.proof - 1, path, axis)));
    }
    match &value.value {
        Value::Struct { fields } if !path.is_empty() => source(
            &fields.iter().find(|(i, _)| *i == path[0])?.1,
            &path[1..],
            axis,
            scope,
        ),
        Value::With { target, fields } if !path.is_empty() => {
            if let Some((_, field)) = fields.iter().find(|(i, _)| *i == path[0]) {
                source(field, &path[1..], axis, scope)
            } else {
                source(target, path, axis, scope)
            }
        }
        Value::Field { target, index } => {
            let mut full = vec![*index];
            full.extend_from_slice(path);
            source(target, &full, axis, scope)
        }
        Value::Cast(inner) => source(inner, path, axis, scope),
        Value::Local(id) if !path.is_empty() => {
            Some(Affine::term(Term::PathDim(*id, path.to_vec(), axis)))
        }
        _ if path.is_empty() => bounds::target_dim_affine(value, axis, scope),
        _ => None,
    }
}

fn paths(ty: Type, scope: &Scope, prefix: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, usize)>) {
    if let Some(array) = ty.array_id() {
        let rank = scope.structs.arrays.borrow().get(array).rank();
        out.extend((0..rank).map(|axis| (prefix.clone(), axis)));
    } else if let Type::Struct(id) = ty
        // 配列を含まない構造体は寸法の経路を持たない。型ごとの判定を覚えて、入れ子をたどり直さない。
        && scope.structs.contains_array_reference(ty)
    {
        for (index, field) in scope.structs.get(id).fields.iter().enumerate() {
            prefix.push(index);
            paths(field.ty, scope, prefix, out);
            prefix.pop();
        }
    }
}

/// 取得した値の寸法を独立した項へコピーする。後続フィールドの評価前に呼ぶ。
pub(super) fn capture(value: &mut CheckedExpression, location: Location, scope: &Scope) {
    if value.proof != 0 {
        return;
    }
    // 不変の値経路・構築済みリテラルは、その経路を直接使える。変わりうる束縛の
    // 読み出しと契約付き呼び出しだけ独立した寸法の項を作る。
    match &value.value {
        Value::Local(id) => {
            if scope.array_bounds.arrays.contains_key(id)
                || !scope.array_bounds.mutable_names.contains(*id)
            {
                return;
            }
        }
        Value::Call { .. } | Value::HandledCall { .. } => {}
        _ => return,
    }
    let mut dimensions = Vec::new();
    paths(value.ty, scope, &mut Vec::new(), &mut dimensions);
    if dimensions.is_empty() {
        return;
    }
    let id = fresh(scope);
    for (path, axis) in dimensions {
        if let Some(from) = source(value, &path, axis, scope) {
            scope.array_bounds.facts.borrow_mut().add_comparison(
                &Affine::term(term(id, &path, axis)),
                ComparisonOperator::Equal,
                &from,
                false,
                location,
            );
        }
        if path.is_empty() {
            scope.array_bounds.facts.borrow_mut().add_comparison(
                &Affine::term(Term::Dim(id, axis)),
                ComparisonOperator::Equal,
                &Affine::term(Term::PathDim(id, Vec::new(), axis)),
                false,
                location,
            );
        }
    }
    let ensures = super::super::contracts::extract_ensures_call(value, scope);
    super::super::contracts::record_ensures_for_call(id, value.ty, ensures, location, scope);
    value.proof = id + 1;
}

/// 束縛・フィールド代入の成功後に、取得済みの寸法を格納先へ結び直す。
pub(in crate::check) fn bind(
    root: usize,
    fields: &[usize],
    value: &CheckedExpression,
    location: Location,
    scope: &Scope,
) {
    let mut dimensions = Vec::new();
    paths(value.ty, scope, &mut Vec::new(), &mut dimensions);
    for (path, axis) in dimensions {
        if let Some(from) = source(value, &path, axis, scope) {
            let mut target = fields.to_vec();
            target.extend(path);
            scope.array_bounds.facts.borrow_mut().add_comparison(
                &Affine::term(Term::PathDim(root, target, axis)),
                ComparisonOperator::Equal,
                &from,
                false,
                location,
            );
            if fields.is_empty()
                && value.ty.array_id().is_some()
                && scope.array_bounds.arrays.contains_key(&root)
            {
                scope.array_bounds.facts.borrow_mut().add_comparison(
                    &Affine::term(Term::Dim(root, axis)),
                    ComparisonOperator::Equal,
                    &from,
                    false,
                    location,
                );
            }
        }
    }
}
