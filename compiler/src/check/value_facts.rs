//! 評価済みの値を独立した項に結び、束縛・分岐・契約で同じ事実を参照する。
//! 利用元: 式の意味検査。実行時の式を再評価せず、取得済みの値と後続の書き換えを区別する。

use super::{arrays::bounds::affine, constants::constant_integer};
use super::{
    arrays::{
        bounds,
        facts::{Affine, Origins, Term},
    },
    ir::{CheckedExpression, IntegerOperation, Value},
    scope::Scope,
};
use crate::{
    ast::{BinaryOperator, Location, Type},
    numeric::{Int, Range},
};
pub(super) mod fields;
pub(super) mod shapes;

/// 分岐間で共有する取得値の番号・代替経路。関数ごとに一度だけ確保する。
#[derive(Default)]
pub(in crate::check) struct Values {
    pub next_value: std::cell::Cell<usize>,
    pub fallback_paths:
        std::cell::RefCell<std::collections::BTreeMap<usize, [super::arrays::facts::Facts; 2]>>,
}

/// 実行時のローカル番号（0から昇順）とは逆方向に証明用の値番号を割り当てる。
/// 分岐と値ブロックの環境はカウンターを共有し、別の評価を同じ値にしない。
pub(super) fn fresh(scope: &Scope) -> usize {
    let next = scope.array_bounds.values.next_value.get();
    scope.array_bounds.values.next_value.set(next + 1);
    usize::MAX - 1 - next
}

/// 検査成功後の値を取得する。途中算術は型へ切り詰めず、格納済みの式だけ型境界と交差させる。
pub(super) fn capture(value: &mut CheckedExpression, location: Location, scope: &Scope) {
    // 成功型が void の呼び出しも、成功した後の `@ensures` を引き継ぐ（[contract.ensures-propagate]）。
    if value.ty == Type::Void {
        if !scope.constant_initializer
            && let Some(ensures) = super::contracts::extract_ensures_call(value, scope)
        {
            let id = fresh(scope);
            super::contracts::record_ensures_for_call(id, value.ty, Some(ensures), location, scope);
        }
        return;
    }
    if !scope.constant_initializer && !value.ty.is_integer() {
        shapes::capture(value, location, scope);
        if value.proof == 0 {
            fields::capture_alternatives(value, location, scope);
        }
        return;
    }
    if !value.ty.is_integer()
        || scope.constant_initializer
        || matches!(value.value, Value::Integer { .. })
    {
        return;
    }
    if value.proof != 0 {
        return;
    }
    // 取得済み参照の寸法は既に独立した値であり、整数の一時別名を重ねない。
    if matches!(value.value, Value::Len(_) | Value::ArrayLength { .. }) {
        return;
    }
    // 要素・参照先の整数値は寸法と違って変わりうる。型の区間以外に保持する
    // 事実はないため、区間の再計算や一時項の生成を行わない。
    if matches!(
        value.value,
        Value::ArrayElement { .. }
            | Value::ArrayRead { .. }
            | Value::Deref(_)
            | Value::Invoke { .. }
    ) {
        return;
    }
    if matches!(&value.value, Value::Binary { operator, .. }
        if !matches!(operator, BinaryOperator::And | BinaryOperator::ShiftRight | BinaryOperator::LogicalShiftRight))
    {
        return;
    }
    // フィールドの整数値は、読み出した時点の値として独立した項へ結ぶ。後続の書き込みで
    // 経路の条件を忘れても、取得済みの値の関係は残る（[facts.values]）。
    if let Value::Field { .. } = value.value
        && let Some((root, steps)) = bounds::field_path(value)
    {
        let id = fresh(scope);
        bounds::register_nonneg(id, value.ty, scope);
        scope.array_bounds.facts.borrow_mut().record_value(
            id,
            Affine::term(Term::Field(root, steps)),
            Origins::Empty,
        );
        value.proof = id + 1;
        return;
    }
    if let Value::Local(local) = value.value {
        let id = fresh(scope);
        scope.array_bounds.facts.borrow_mut().record_value(
            id,
            Affine::term(Term::Local(local)),
            Origins::Empty,
        );
        value.proof = id + 1;
        return;
    }
    if capture_alternatives(value, location, scope) {
        return;
    }
    let ensures = super::contracts::extract_ensures_call(value, scope);
    if matches!(value.value, Value::Call { .. }) && ensures.is_none() {
        return;
    }
    let affine = bounds::affine(value, scope);
    // 葉の取得値が確定した一項＋定数は、その項を直接参照できる。
    // 格納後の区間はchecked_int_rangeがIRの格納境界から導く。
    if affine.is_some() && ensures.is_none() {
        return;
    }
    let range = checked_int_range(value, scope);
    if affine.is_none()
        && ensures.is_none()
        && range.is_none_or(|range| {
            value.ty.integer_bounds().is_some_and(|(lo, hi)| {
                range.min == Int::from_i128(lo) && range.max == Int::from_i128(hi)
            })
        })
    {
        return;
    }
    let id = fresh(scope);
    bind_facts(id, affine, range, value.ty, location, scope);
    super::contracts::record_ensures_for_call(id, value.ty, ensures, location, scope);
    value.proof = id + 1;
}

/// 代替値を評価した直後の環境を保存する。結果の合流前に環境だけを混ぜると、
/// 各経路で結果と更新後の変数が等しい関係を失うため、親の式が両経路を受け取る。
pub(super) fn value_fallback(
    scope: &Scope,
    exits: bool,
    location: Location,
    check: impl FnOnce() -> Result<CheckedExpression, crate::Diagnostic>,
) -> Result<CheckedExpression, crate::Diagnostic> {
    let before = scope.array_bounds.facts.borrow().clone();
    let mut saved = None;
    let result = bounds::with_fallback(scope, exits, || {
        let mut value = check()?;
        if !exits && !scope.constant_initializer && value.ty.is_integer() {
            let id = fresh(scope);
            bind(id, &value, location, scope);
            value.proof = id + 1;
            saved = Some((id, scope.array_bounds.facts.borrow().clone()));
        }
        Ok(value)
    });
    if let Some((id, after)) = saved {
        scope
            .array_bounds
            .values
            .fallback_paths
            .borrow_mut()
            .insert(id, [before, after]);
    }
    result
}

/// 成功側の契約・格納後区間と代替値を別々の結果項へ対応づけてから合流する。
/// ここで作る成功側のIRは事実の抽出専用であり、式の検査・実行は繰り返さない。
fn capture_alternatives(value: &mut CheckedExpression, location: Location, scope: &Scope) -> bool {
    let mut success;
    let fallback = match &value.value {
        Value::IntegerArithmetic {
            operation,
            location,
            handler: Some(super::ir::CheckedHandler::Value(fallback)),
        } => {
            success = CheckedExpression {
                proof: 0,
                ty: value.ty,
                value: Value::IntegerArithmetic {
                    operation: operation.clone(),
                    location: *location,
                    handler: None,
                },
            };
            fallback.as_ref()
        }
        Value::HandledCall { call, handler } => {
            let super::ir::CallHandler::Value(fallback) = handler.as_ref() else {
                return false;
            };
            success = call.as_ref().clone();
            fallback
        }
        Value::CheckedCast {
            operand, fallback, ..
        } => {
            success = CheckedExpression {
                proof: 0,
                ty: value.ty,
                value: Value::Cast(operand.clone()),
            };
            fallback.as_ref()
        }
        _ => return false,
    };
    let paths = fallback.proof.checked_sub(1).and_then(|id| {
        scope
            .array_bounds
            .values
            .fallback_paths
            .borrow_mut()
            .remove(&id)
    });
    let [success_path, fallback_path] = paths.unwrap_or_else(|| {
        let base = scope.array_bounds.facts.borrow().clone();
        [base.clone(), base]
    });
    *scope.array_bounds.facts.borrow_mut() = success_path;
    capture(&mut success, location, scope);
    let result = fresh(scope);
    bind(result, &success, location, scope);
    let mut paths = vec![scope.array_bounds.facts.borrow().clone()];
    if !matches!(fallback.value, Value::Panic { .. }) {
        *scope.array_bounds.facts.borrow_mut() = fallback_path;
        bind(result, fallback, location, scope);
        paths.push(scope.array_bounds.facts.borrow().clone());
    }
    *scope.array_bounds.facts.borrow_mut() =
        super::arrays::facts::Facts::join_value(&paths, result);
    value.proof = result + 1;
    true
}

/// 既に評価した値を結果項に対応づける。分岐の各腕では同じ結果項を使用する。
pub(super) fn bind(id: usize, value: &CheckedExpression, location: Location, scope: &Scope) {
    let affine = bounds::affine(value, scope);
    let mut source = value;
    while let Value::Block { value: tail, .. } = &source.value {
        if tail.ty != source.ty {
            break;
        }
        source = tail;
    }
    // 取得済みの項・ローカルそのものの範囲は、別名を結ぶだけで引き継がれる。
    // 型より狭い上下限を再問い合わせして、同じ代表へ同じ辺を足す必要はない。
    // 演算・変換の範囲転送は新しい情報を生むため、従来どおり計算する。
    let range =
        if affine.is_some() && (source.proof != 0 || matches!(source.value, Value::Local(_))) {
            None
        } else {
            checked_int_range(value, scope)
        };
    bind_facts(id, affine, range, value.ty, location, scope);
}

fn bind_facts(
    id: usize,
    affine: Option<Affine>,
    range: Option<Range>,
    ty: Type,
    location: Location,
    scope: &Scope,
) {
    let mut facts = scope.array_bounds.facts.borrow_mut();
    if let Some(affine) = affine {
        facts.record_value(id, affine, Origins::Empty);
    }
    if let Some(range) = range {
        let declared = ty.integer_bounds();
        if let Some(lo) = range.min.to_i128()
            && declared.is_none_or(|(min, _)| lo > min)
            && let Some(bound) = lo.checked_neg()
        {
            facts.add_diff(Term::Zero, Term::Local(id), bound, Origins::One(location));
        }
        if let Some(hi) = range.max.to_i128()
            && declared.is_none_or(|(_, max)| hi < max)
        {
            facts.add_diff(Term::Local(id), Term::Zero, hi, Origins::One(location));
        }
    }
}

/// `Facts` で証明済みの定数上下限を使って `range` を狭める。
pub(super) fn narrow_by_facts(range: &mut Range, a: &Affine, scope: &Scope) {
    let (lo, hi) = scope.array_bounds.facts.borrow().proven_bounds(&a.term);
    if let Some(l) = lo.and_then(|v| v.checked_add(a.offset)) {
        let l_int = Int::from_i128(l);
        if l_int > range.min {
            range.min = l_int;
        }
    }
    if let Some(h) = hi.and_then(|v| v.checked_add(a.offset)) {
        let h_int = Int::from_i128(h);
        if h_int < range.max {
            range.max = h_int;
        }
    }
}

/// 算術・キャストの葉ノードの型範囲 `[min, max]` を、`Facts` で証明済みの定数上下限で狭める。
/// 定数畳み込み（例：`0 as u8`）は行わず、ローカル束縛・配列寸法の記憶済み条件のみを使う。
pub(in crate::check) fn narrow_leaf_range(
    expr: &CheckedExpression,
    min: i128,
    max: i128,
    scope: &Scope,
) -> Range {
    let mut range = Range::bounds(min, max);
    if scope.array_bounds.facts.borrow().is_empty() {
        return range;
    }
    if let Some(a) = affine(expr, scope)
        && a.term != Term::Zero
    {
        narrow_by_facts(&mut range, &a, scope);
    }
    if range.min <= range.max {
        range
    } else {
        Range::bounds(min, max)
    }
}

/// 検査済み整数式の証明済み値域 `(min, max)` を求める（`Exact`・`Facts`・型境界を統合）。
pub(in crate::check) fn checked_int_range(
    expr: &CheckedExpression,
    scope: &Scope,
) -> Option<Range> {
    if expr.proof != 0 {
        let (lo, hi) = expr.ty.integer_bounds()?;
        let mut range = Range::bounds(lo, hi);
        narrow_by_facts(
            &mut range,
            &Affine::term(Term::Local(expr.proof - 1)),
            scope,
        );
        return (range.min <= range.max).then_some(range);
    }
    if let Ok(Some(n)) = constant_integer(expr) {
        return Some(Range::point(Int::from_i128(n)));
    }
    match &expr.value {
        Value::Len(target) => {
            if let Some(n) = super::arrays::bounds::known_length(target, 0, scope) {
                return Some(Range::point(Int::from_i128(n)));
            }
        }
        Value::ArrayLength { target, dimension } => {
            if let Some(n) = super::arrays::bounds::known_length(target, *dimension, scope) {
                return Some(Range::point(Int::from_i128(n)));
            }
        }
        _ => {}
    }
    let mut range = match &expr.value {
        Value::Block { value, .. } => checked_int_range(value, scope),
        Value::Exact(e) => e.range,
        Value::IntegerArithmetic {
            operation: IntegerOperation::Exact(e),
            handler,
            ..
        } => {
            let (lo, hi) = expr.ty.integer_bounds()?;
            let stored = e.range.map(|r| Range {
                min: r.min.max(Int::from_i128(lo)),
                max: r.max.min(Int::from_i128(hi)),
            });
            match handler {
                Some(super::ir::CheckedHandler::Value(fallback))
                    if !matches!(fallback.value, Value::Panic { .. }) =>
                {
                    let alternative = checked_int_range(fallback, scope)?;
                    Some(
                        stored
                            .filter(|r| r.min <= r.max)
                            .map_or(alternative, |r| Range {
                                min: r.min.min(alternative.min),
                                max: r.max.max(alternative.max),
                            }),
                    )
                }
                _ => stored,
            }
        }
        Value::Binary {
            operator,
            left,
            right,
        }
        | Value::IntegerArithmetic {
            operation:
                IntegerOperation::Binary {
                    operator,
                    left,
                    right,
                },
            handler: None,
            ..
        } => bit_range(*operator, left, right, scope).or_else(|| {
            expr.ty
                .integer_bounds()
                .map(|(lo, hi)| Range::bounds(lo, hi))
        }),
        Value::Cast(inner)
            if expr.ty.is_integer() && (inner.ty.is_integer() || inner.ty == Type::Exact) =>
        {
            let inner_r = checked_int_range(inner, scope);
            let ty_r = expr
                .ty
                .integer_bounds()
                .map(|(lo, hi)| Range::bounds(lo, hi));
            match (inner_r, ty_r) {
                (Some(a), Some(b)) => Some(Range {
                    min: a.min.max(b.min),
                    max: a.max.min(b.max),
                }),
                (a, b) => a.or(b),
            }
        }
        _ => expr
            .ty
            .integer_bounds()
            .map(|(lo, hi)| Range::bounds(lo, hi)),
    }?;
    if let Some(a) = affine(expr, scope) {
        narrow_by_facts(&mut range, &a, scope);
    }
    (range.min <= range.max).then_some(range)
}

/// ビット演算の区間転送。シフトは検査成功側だけを扱い、負の算術右シフトも単調性で囲む。
fn bit_range(
    op: BinaryOperator,
    left: &CheckedExpression,
    right: &CheckedExpression,
    scope: &Scope,
) -> Option<Range> {
    // 区間転送を行わない演算では、左右の値域問い合わせ自体を省く。
    if !matches!(
        op,
        BinaryOperator::And | BinaryOperator::ShiftRight | BinaryOperator::LogicalShiftRight
    ) {
        return None;
    }
    let a = checked_int_range(left, scope)?;
    let b = checked_int_range(right, scope)?;
    let (lo, hi) = (a.min.to_i128()?, a.max.to_i128()?);
    let (blo, bhi) = (b.min.to_i128()?, b.max.to_i128()?);
    match op {
        BinaryOperator::And => {
            let upper = [(lo, hi), (blo, bhi)]
                .into_iter()
                .filter(|(lo, _)| *lo >= 0)
                .map(|(_, hi)| hi)
                .min()?;
            // 少なくとも一方が非負なら符号ビットは必ず0。
            (lo >= 0 || blo >= 0).then(|| Range::bounds(0, upper))
        }
        BinaryOperator::ShiftRight | BinaryOperator::LogicalShiftRight => {
            let width = left.ty.integer_storage()?.bits();
            let first = blo.max(0);
            let last = bhi.min(i128::from(width) - 1);
            if first > last {
                return None;
            }
            if op == BinaryOperator::LogicalShiftRight && lo < 0 {
                if first == 0 {
                    let (min, max) = left.ty.integer_bounds()?;
                    return Some(Range::bounds(min, max));
                }
                let max = (1u128.checked_shl(width)? - 1) >> (first as u32);
                return i128::try_from(max).ok().map(|max| Range::bounds(0, max));
            }
            let ends = [lo >> first, lo >> last, hi >> first, hi >> last];
            Some(Range::bounds(*ends.iter().min()?, *ends.iter().max()?))
        }
        _ => None,
    }
}

/// 加減算を値取得済みの項で整理する。結果が一項と定数に収まる場合だけ差制約へ渡す。
/// 途中演算の幅は別途検査済みであり、項の相殺によってその検査を省略しない。
pub(super) fn exact_affine(kind: &super::exact::ExactKind, scope: &Scope) -> Option<Affine> {
    use super::exact::ExactKind;
    fn simple(kind: &ExactKind, scope: &Scope) -> Option<Affine> {
        match kind {
            ExactKind::Literal(n) => Some(Affine::constant(n.to_i128()?)),
            ExactKind::Leaf(value) => bounds::affine(value, scope),
            ExactKind::Negate(inner) => {
                let value = simple(&inner.kind, scope)?;
                (value.term == Term::Zero)
                    .then(|| value.offset.checked_neg().map(Affine::constant))
                    .flatten()
            }
            ExactKind::Binary(
                op @ (BinaryOperator::Add | BinaryOperator::Subtract),
                left,
                right,
            ) => {
                let left = simple(&left.kind, scope)?;
                let right = simple(&right.kind, scope)?;
                if right.term == Term::Zero {
                    left.shifted(if *op == BinaryOperator::Add {
                        right.offset
                    } else {
                        right.offset.checked_neg()?
                    })
                } else if *op == BinaryOperator::Add && left.term == Term::Zero {
                    right.shifted(left.offset)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
    // 項＋定数は係数表を作らず、元の別名と根拠位置も保つ。
    if let Some(value) = simple(kind, scope) {
        return Some(value);
    }
    fn collect(
        kind: &ExactKind,
        sign: i128,
        scope: &Scope,
        terms: &mut std::collections::BTreeMap<Term, i128>,
        offset: &mut i128,
    ) -> Option<()> {
        let affine = match kind {
            ExactKind::Literal(n) => Affine::constant(n.to_i128()?),
            ExactKind::Leaf(value) => scope
                .array_bounds
                .facts
                .borrow()
                .canonical(&bounds::affine(value, scope)?)?,
            ExactKind::Negate(inner) => {
                return collect(&inner.kind, sign.checked_neg()?, scope, terms, offset);
            }
            ExactKind::Binary(
                op @ (BinaryOperator::Add | BinaryOperator::Subtract),
                left,
                right,
            ) => {
                collect(&left.kind, sign, scope, terms, offset)?;
                return collect(
                    &right.kind,
                    if *op == BinaryOperator::Subtract {
                        sign.checked_neg()?
                    } else {
                        sign
                    },
                    scope,
                    terms,
                    offset,
                );
            }
            _ => return None,
        };
        *offset = offset.checked_add(affine.offset.checked_mul(sign)?)?;
        if affine.term != Term::Zero {
            let coefficient = terms.entry(affine.term).or_default();
            *coefficient = coefficient.checked_add(sign)?;
        }
        Some(())
    }
    let mut terms = std::collections::BTreeMap::new();
    let mut offset = 0;
    collect(kind, 1, scope, &mut terms, &mut offset)?;
    terms.retain(|_, coefficient| *coefficient != 0);
    if terms.is_empty() {
        return Some(Affine::constant(offset));
    }
    if terms.len() != 1 {
        return None;
    }
    let (term, coefficient) = terms.into_iter().next()?;
    (coefficient == 1).then_some(Affine { term, offset })
}
