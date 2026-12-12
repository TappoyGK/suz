//! 構造体のフィールドの整数値（[facts.model] の値経路・共有先経路）を、構築・コピー・`with`・
//! 代入・参照の先への書き込みから記録する（[facts.values]）。
//! 型の全フィールドを展開せず、ソースに書いたフィールドと、条件を覚えている経路だけを扱う。

use super::*;
use crate::ast::ComparisonOperator;
use crate::check::arrays::facts::{DEREF, Facts};

/// 後続の評価で変わらない値の項か。構造体リテラルのフィールドは、後続フィールドの評価の後に
/// 結ぶので、可変の束縛を直接指す項は使わない（取得済みの値の項は使える）。
fn stable(value: &Affine, scope: &Scope) -> bool {
    match &value.term {
        Term::Zero => true,
        Term::Local(id) => !scope.array_bounds.mutable_names.contains(*id),
        Term::Field(root, steps) => {
            !steps.contains(&DEREF) && !scope.array_bounds.mutable_names.contains(*root)
        }
        Term::Dim(..) | Term::PathDim(..) => false,
    }
}

/// `root` の経路 `prefix` へ格納した構造体の値 `value` の、整数のフィールドの関係を記録する。
/// 構造体リテラル・`with` はソースに書いたフィールドを、値のコピーは元の経路について覚えている
/// 条件だけを写す。覚えていない経路は、コピーの後に問い合わせても事実を持たないので写さない。
pub(in crate::check) fn bind(
    root: usize,
    prefix: &[usize],
    value: &CheckedExpression,
    location: Location,
    scope: &Scope,
) {
    bind_paths(root, prefix, value, false, location, scope);
}

/// 分岐の腕の末尾値 `value` を、結果の値 `result` の経路へ結ぶ（[facts.join]）。
/// 合流は結果の項について導ける上下限を各腕から集めるので、写した経路の上下限も結果の経路へ直接記録する。
pub(in crate::check) fn bind_result(
    result: usize,
    value: &CheckedExpression,
    location: Location,
    scope: &Scope,
) {
    bind_paths(result, &[], value, true, location, scope);
}

fn bind_paths(
    root: usize,
    prefix: &[usize],
    value: &CheckedExpression,
    bounds: bool,
    location: Location,
    scope: &Scope,
) {
    if scope.constant_initializer {
        return;
    }
    let mut target = prefix.to_vec();
    // 確保したばかりの構造体（`new Box { v: 1 }`）は、参照の先の経路へ書いたフィールドを結ぶ。
    let value = match &value.value {
        Value::New { value: inner, .. } if matches!(inner.ty, Type::Struct(_)) => {
            target.push(DEREF);
            inner.as_ref()
        }
        _ if matches!(value.ty, Type::Struct(_))
            || matches!(value.ty.pointee(), Some(Type::Struct(_))) =>
        {
            value
        }
        _ => return,
    };
    let mut equalities = Vec::new();
    collect(value, &mut target, &[], scope, &mut equalities);
    if equalities.is_empty() {
        return;
    }
    let mut facts = scope.array_bounds.facts.borrow_mut();
    for (steps, from) in equalities {
        let field = Term::Field(root, steps);
        let (lo, hi) = if bounds {
            let (lo, hi) = facts.proven_bounds(&from.term);
            (
                lo.and_then(|lo| lo.checked_add(from.offset)),
                hi.and_then(|hi| hi.checked_add(from.offset)),
            )
        } else {
            (None, None)
        };
        facts.add_comparison(
            &Affine::term(field.clone()),
            ComparisonOperator::Equal,
            &from,
            false,
            location,
        );
        if let Some(bound) = lo.and_then(i128::checked_neg) {
            facts.add_diff(Term::Zero, field.clone(), bound, Origins::One(location));
        }
        if let Some(hi) = hi {
            facts.add_diff(field, Term::Zero, hi, Origins::One(location));
        }
    }
}

fn collect(
    value: &CheckedExpression,
    target: &mut Vec<usize>,
    skip: &[usize],
    scope: &Scope,
    out: &mut Vec<(Vec<usize>, Affine)>,
) {
    match &value.value {
        Value::Struct { fields } => {
            for (index, field) in fields {
                if skip.contains(index) {
                    continue;
                }
                target.push(*index);
                if field.ty.is_integer() {
                    if let Some(from) = affine(field, scope).filter(|a| stable(a, scope)) {
                        out.push((target.clone(), from));
                    }
                } else {
                    collect(field, target, &[], scope, out);
                }
                target.pop();
            }
        }
        Value::With {
            target: base,
            fields,
        } => {
            let replaced: Vec<usize> = fields.iter().map(|(index, _)| *index).collect();
            collect(base, target, &replaced, scope, out);
            let literal = CheckedExpression {
                proof: 0,
                ty: value.ty,
                value: Value::Struct {
                    fields: fields.clone(),
                },
            };
            collect(&literal, target, skip, scope, out);
        }
        Value::Cast(inner) => collect(inner, target, skip, scope, out),
        // 値ブロック（`ifexpr` の腕を含む）は末尾の値を結ぶ。ブロック内の束縛の条件は
        // ブロックの終わりで忘れているので、残るのは外側から見える関係だけである。
        Value::Block { value: tail, .. } if tail.ty == value.ty && value.proof == 0 => {
            collect(tail, target, skip, scope, out)
        }
        _ => {
            let Some((root, steps)) = source_path(value) else {
                return;
            };
            let facts = scope.array_bounds.facts.borrow();
            for term in facts.field_terms(root, &steps) {
                let Term::Field(_, from_steps) = &term else {
                    continue;
                };
                let rest = &from_steps[steps.len()..];
                if rest.first().is_some_and(|first| skip.contains(first)) {
                    continue;
                }
                let mut to = target.clone();
                to.extend_from_slice(rest);
                out.push((to, Affine::term(term)));
            }
        }
    }
}

/// 代替値付きの呼び出し（`f() or Counter { n: 0 }`）の構造体の結果について、成功の経路の
/// `@ensures` と代替値のフィールドの値を同じ結果の値経路へ結んでから合流する（[facts.join]）。
/// 成功の経路が結果のフィールドについて何も保証しなければ、合流で残る条件はないので扱わない。
pub(super) fn capture_alternatives(
    value: &mut CheckedExpression,
    location: Location,
    scope: &Scope,
) {
    let Value::HandledCall { call, handler } = &value.value else {
        return;
    };
    let crate::check::ir::CallHandler::Value(fallback) = handler.as_ref() else {
        return;
    };
    if !matches!(value.ty, Type::Struct(_)) {
        return;
    }
    let Some(ensures) = crate::check::contracts::extract_ensures_call(call, scope) else {
        return;
    };
    // 合流後の環境は両方の経路で成り立つ。それぞれの経路の結果の値を、その環境の写しへ結ぶ。
    let base = scope.array_bounds.facts.borrow().clone();
    let result = fresh(scope);
    crate::check::contracts::record_ensures_for_call(
        result,
        value.ty,
        Some(ensures),
        location,
        scope,
    );
    let mut paths = vec![scope.array_bounds.facts.borrow().clone()];
    if !matches!(fallback.value, Value::Panic { .. }) {
        *scope.array_bounds.facts.borrow_mut() = base;
        bind_result(result, fallback, location, scope);
        paths.push(scope.array_bounds.facts.borrow().clone());
    }
    *scope.array_bounds.facts.borrow_mut() = Facts::join_value(&paths, result);
    value.proof = result + 1;
}

/// 構造体の値を読んだ経路（束縛そのもの、またはそのフィールドの経路）。
fn source_path(value: &CheckedExpression) -> Option<(usize, Vec<usize>)> {
    match &value.value {
        Value::Local(id) => Some((*id, Vec::new())),
        _ if value.proof != 0 => Some((value.proof - 1, Vec::new())),
        Value::Field { .. } => {
            // フィールドの経路の読み出し：整数でなくても経路の形は同じ。
            let probe = CheckedExpression {
                proof: 0,
                ty: Type::Integer(crate::ast::IntegerType::I32),
                value: value.value.clone(),
            };
            bounds::field_path(&probe)
        }
        _ => None,
    }
}

/// 値経路 `root.fields` への整数の代入の前後を記録する。右辺は忘れる前に取得した値の項へ結び、
/// 代入先を忘れた後で、代入先の経路とその値の等式を覚える（`c#n = c.n + 1` は旧値との関係）。
pub(in crate::check) struct StoredValue {
    value: Option<(usize, Affine)>,
}

impl StoredValue {
    /// 右辺 `rhs` を、代入先の型 `ty` の値として取得する。書き込みの前に呼ぶ。
    pub(in crate::check) fn capture(rhs: &CheckedExpression, ty: Type, scope: &Scope) -> Self {
        if !ty.is_integer() || scope.constant_initializer {
            return Self { value: None };
        }
        let Some(rhs) = affine(rhs, scope) else {
            return Self { value: None };
        };
        let id = fresh(scope);
        bounds::register_nonneg(id, ty, scope);
        Self {
            value: Some((id, rhs)),
        }
    }

    /// 書き込みの前に、右辺の値を取得済みの項へ結ぶ。
    pub(in crate::check) fn before(&self, facts: &mut Facts) {
        if let Some((id, rhs)) = &self.value {
            facts.record_value(*id, rhs.clone(), Origins::Empty);
        }
    }

    /// 書き込みで忘れた後に、書き込んだ経路の値を覚える。
    pub(in crate::check) fn after(
        &self,
        root: usize,
        steps: Vec<usize>,
        location: Location,
        facts: &mut Facts,
    ) {
        if let Some((id, _)) = &self.value {
            facts.add_comparison(
                &Affine::term(Term::Field(root, steps)),
                ComparisonOperator::Equal,
                &Affine::term(Term::Local(*id)),
                false,
                location,
            );
        }
    }
}

/// 参照の先への書き込み（`b#v = 式`）で、書き込んだ経路を覚えてよいか。
/// 書き込み先は右辺より先に決まる（[assign.eval-order]）。根が不変で参照を 1 段だけたどる
/// 経路は、右辺の評価で書き込み先が変わらない。それ以外は、右辺が束縛・参照を書き換えない
/// 単純な読み出しのときだけ、現在の経路と書き込み先が一致する。
pub(in crate::check) fn store_path(
    target: &CheckedExpression,
    value: &CheckedExpression,
    scope: &Scope,
) -> Option<(usize, Vec<usize>)> {
    if !target.ty.is_integer() {
        return None;
    }
    let (root, steps) = bounds::field_path(target)?;
    let fixed = !scope.array_bounds.mutable_names.contains(root)
        && steps.iter().filter(|&&s| s == DEREF).count() == 1
        && steps.first() == Some(&DEREF);
    (fixed || simple(value)).then_some((root, steps))
}

fn simple(value: &CheckedExpression) -> bool {
    match &value.value {
        Value::Integer { .. } | Value::Local(_) => true,
        Value::Field { target, .. } | Value::Deref(target) | Value::Cast(target) => simple(target),
        _ => false,
    }
}
