//! `disjoint(a, b)` の静的証明（[array.disjoint-proof]）。
//!
//! 配列のビューごとに由来（直接の `new`・定数領域・名前で表した保存場所）と、
//! その中での範囲（SoA の葉列・最初の次元の切り出し）を記録し、固定規則で非重複を判定する。
//! 条件として分かった `disjoint(a, b)` は、述語として `Facts` に記録したものを使う。
//!
//! 利用元: [`super::statements`]、[`super::contracts`]、[`super::parallel`]。

use super::{
    CheckedExpression, Value,
    arrays::{
        bounds,
        facts::{Affine, PredExpr},
    },
    scope::Scope,
};
use crate::ast::Type;
use std::collections::BTreeSet;

/// 配列のビューの格納の由来。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Root {
    /// 直接の `new` 式（またはその場で確保する配列の式）で初期化した `fix` の束縛ID。
    Fresh(usize),
    /// 定数領域の配列（定数の配列・`embed_bytes`）。
    Static,
    /// 名前や保存場所から読んだ配列（同じ述語なら同じ由来）。
    Named(PredExpr),
    /// 由来が分からない配列。
    Unknown,
}

#[derive(Clone, Debug)]
pub(super) struct Origin {
    pub root: Root,
    /// SoA の葉列の範囲（先頭, 個数）。`None` は全葉列。
    pub leaves: Option<(usize, usize)>,
    /// 最初の次元の切り出し `[start, end)`。由来の配列そのものに対する範囲だけを持つ。
    pub rows: Option<Option<(Affine, Affine)>>,
    /// 非重複の事実を探すときに使う、自身と祖先のビューの述語。
    pub ancestors: Vec<PredExpr>,
}

/// `fix` の束縛の由来を記録する（[array.disjoint-proof]）。`var` は付け替えられるので記録しない。
pub(super) fn record(id: usize, mutable: bool, initializer: &CheckedExpression, scope: &Scope) {
    if mutable || initializer.ty.array_id().is_none() || initializer.ty.is_nilable() {
        return;
    }
    let mut origin = origin(initializer, scope);
    if origin.root == Root::Unknown && fresh(initializer) {
        origin.root = Root::Fresh(id);
    }
    scope.origins.borrow_mut().insert(id, origin);
}

/// 新しく確保する配列の式か。
fn fresh(expr: &CheckedExpression) -> bool {
    match &expr.value {
        Value::New { .. } => true,
        Value::Array { .. } | Value::ArrayBulkInit(_) => expr.ty.is_writable_array(),
        _ => false,
    }
}

fn origin(expr: &CheckedExpression, scope: &Scope) -> Origin {
    let own = bounds::pred_expr_from_checked(expr);
    let mut result = match &expr.value {
        Value::Local(id) => match scope.origins.borrow().get(id) {
            Some(known) => known.clone(),
            None => named(own.clone()),
        },
        Value::Receiver { target, .. } => origin(target, scope),
        // 書き込み可能な配列から読み取り専用の配列への変換は、同じ格納を指す。
        Value::Cast(target) if target.ty.array_id().is_some() => origin(target, scope),
        Value::Array { .. } | Value::ArrayBulkInit(_) if !expr.ty.is_writable_array() => {
            plain(Root::Static)
        }
        Value::Embed { text: false, .. } => plain(Root::Static),
        Value::ArrayView {
            target,
            start,
            end,
            index,
            ..
        } => {
            let mut inner = origin(target, scope);
            let range = if *index {
                // 部分配列 `a.[i]` は最初の次元の1行 `[i, i + 1)`。
                start
                    .as_ref()
                    .and_then(|s| bounds::affine(s, scope))
                    .map(|s| {
                        let mut e = s.clone();
                        e.offset += 1;
                        (s, e)
                    })
            } else {
                let s = match start {
                    Some(s) => bounds::affine(s, scope),
                    None => Some(Affine::constant(0)),
                };
                let e = match end {
                    Some(e) => bounds::affine(e, scope),
                    None => bounds::target_dim_affine(target, 0, scope),
                };
                s.zip(e)
            };
            inner.rows = match inner.rows {
                // 切り出しの中の切り出しは、由来の配列での範囲を求めない。
                None => Some(range),
                Some(_) => Some(None),
            };
            inner
        }
        Value::SoaColumn {
            target,
            leaf_offset,
            leaf_count,
            ..
        } => {
            let mut inner = origin(target, scope);
            inner.leaves = Some(match inner.leaves {
                None => (*leaf_offset, *leaf_count),
                Some((outer, _)) => (outer + leaf_offset, *leaf_count),
            });
            inner
        }
        _ => named(own.clone()),
    };
    if let Some(own) = own
        && !result.ancestors.contains(&own)
    {
        result.ancestors.insert(0, own);
    }
    result
}

fn plain(root: Root) -> Origin {
    Origin {
        root,
        leaves: None,
        rows: None,
        ancestors: Vec::new(),
    }
}

fn named(pred: Option<PredExpr>) -> Origin {
    match pred {
        Some(pred) => plain(Root::Named(pred)),
        None => plain(Root::Unknown),
    }
}

/// 2つの配列のビューが重ならないことを、固定規則と記憶した条件から証明できるか。
pub(super) fn proves(left: &CheckedExpression, right: &CheckedExpression, scope: &Scope) -> bool {
    if leaf_types_disjoint(left.ty, right.ty, scope) {
        return true;
    }
    let a = origin(left, scope);
    let b = origin(right, scope);
    let facts = scope.array_bounds.facts.borrow();
    for x in &a.ancestors {
        for y in &b.ancestors {
            if facts
                .has_predicate(&PredExpr::disjoint(x.clone(), y.clone()))
                .is_some()
            {
                return true;
            }
        }
    }
    match (&a.root, &b.root) {
        (Root::Static, Root::Static) => false,
        (Root::Static, _) => right.ty.is_writable_array(),
        (_, Root::Static) => left.ty.is_writable_array(),
        (Root::Fresh(x), Root::Fresh(y)) if x != y => true,
        (x, y) if x == y && *x != Root::Unknown => {
            if let (Some((s1, c1)), Some((s2, c2))) = (a.leaves, b.leaves)
                && (s1 + c1 <= s2 || s2 + c2 <= s1)
            {
                return true;
            }
            if let (Some(Some((s1, e1))), Some(Some((s2, e2)))) = (&a.rows, &b.rows) {
                return facts.proves_le_without_origins(e1, s2)
                    || facts.proves_le_without_origins(e2, s1);
            }
            false
        }
        _ => false,
    }
}

/// 葉の要素型の集合が交わらない配列どうしは、格納を共有しない（[array.type]）。
fn leaf_types_disjoint(left: Type, right: Type, scope: &Scope) -> bool {
    let a = leaf_types(left, scope);
    let b = leaf_types(right, scope);
    a.is_disjoint(&b)
}

fn leaf_types(ty: Type, scope: &Scope) -> BTreeSet<Type> {
    let Some(id) = ty.array_id() else {
        return BTreeSet::new();
    };
    let arrays = scope.structs.arrays.borrow();
    let array = arrays.get(id);
    if array.soa
        && let Type::Struct(struct_id) = array.element
    {
        crate::ast::arrays::soa_leaves(struct_id, &|sid| {
            scope.structs.get(sid).fields.iter().map(|f| f.ty).collect()
        })
        .into_iter()
        .map(|leaf| leaf.ty)
        .collect()
    } else {
        BTreeSet::from([array.element])
    }
}
