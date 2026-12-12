//! 関数の契約（`@expects`・`@ensures`）の式検証・静的証明・事後条件の引き継ぎを扱う。
//!
//! 利用元: [`crate::check::functions`]、[`crate::check::type_parameters`]、[`crate::check::statements`]。
//! 主な対象規則: `[contract.decl]`、`[contract.expects]`、`[contract.ensures]`、`[contract.fn-value]`。

use super::{
    arrays::{
        bounds::{affine, pred_expr_from_checked},
        facts::{Affine, PredExpr, Term},
    },
    constants::constant_integer,
    ir::{CheckedExpression, Value},
    scope::{Scope, Signature},
    statements::Binding,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        BinaryOperator, ComparisonOperator, ContractKind, Expression, ExpressionKind, Location,
        LogicalOperator, Type,
    },
    numeric::{Int, Range},
};
use std::collections::BTreeMap;
mod validate;
pub(super) use validate::validate_and_assume;

/// 契約式内の仮引数名・寸法名・`return` 名を、呼び出し実引数や返却式へ対応づける環境。
struct SubstEnv<'a> {
    bindings: BTreeMap<&'a str, &'a CheckedExpression>,
    dimensions: BTreeMap<&'a str, (&'a CheckedExpression, usize)>,
    /// `true` のときは関数本体の `return` 検査（同一スコープのためローカル参照を許可）、
    /// `false` のときは呼び出し元での検査（呼び出し元のローカル名前空間へフォールバックしない）。
    allow_locals: bool,
    /// 実引数が可変の束縛をそのまま読む仮引数。後続の実引数や呼び出しで束縛が付け替わると、
    /// 渡した値と現在の束縛が別になるので、そのフィールドの経路を項にしない（[facts.values]）。
    unstable: std::collections::BTreeSet<&'a str>,
}

/// 取得済みの値ではなく、可変の束縛そのもの（またはその経路）を読む実引数か。
fn reads_mutable(mut expr: &CheckedExpression, scope: &Scope) -> bool {
    loop {
        if expr.proof != 0 {
            return false;
        }
        match &expr.value {
            Value::Field { target, .. } | Value::Deref(target) | Value::Cast(target) => {
                expr = target
            }
            Value::Local(id) => return scope.array_bounds.mutable_names.contains(*id),
            _ => return false,
        }
    }
}

fn unwrap_receiver(mut expr: &CheckedExpression) -> &CheckedExpression {
    while let Value::Receiver { target, .. } = &expr.value {
        expr = target;
    }
    expr
}

impl<'a> SubstEnv<'a> {
    fn from_call(
        signature: &'a Signature,
        arguments: &'a [CheckedExpression],
        scope: &Scope,
    ) -> Self {
        let mut bindings = BTreeMap::new();
        let mut unstable = std::collections::BTreeSet::new();
        if let Some(names) = &signature.parameter_names {
            for (name, arg) in names.iter().zip(arguments) {
                bindings.insert(name.as_str(), unwrap_receiver(arg));
                if !matches!(arg.value, Value::Receiver { .. }) && reads_mutable(arg, scope) {
                    unstable.insert(name.as_str());
                }
            }
        }
        let mut dimensions = BTreeMap::new();
        if let Some(dims) = &signature.dimension_names {
            for (name, param_index, axis) in dims.iter() {
                if let Some(arg) = arguments.get(*param_index) {
                    dimensions.insert(name.as_str(), (unwrap_receiver(arg), *axis));
                }
            }
        }
        Self {
            bindings,
            dimensions,
            allow_locals: false,
            unstable,
        }
    }

    fn from_return(returned: &'a CheckedExpression) -> Self {
        let mut bindings = BTreeMap::new();
        bindings.insert("return", returned);
        Self {
            bindings,
            dimensions: BTreeMap::new(),
            allow_locals: true,
            unstable: Default::default(),
        }
    }

    /// フィールドの経路の根が、付け替わりうる束縛を読んだ実引数か。
    fn unstable_field(&self, mut expr: &Expression) -> bool {
        loop {
            match &expr.kind {
                ExpressionKind::Group(inner)
                | ExpressionKind::Deref(inner)
                | ExpressionKind::Field { target: inner, .. } => expr = inner,
                ExpressionKind::Name(name) => return self.unstable.contains(name.as_str()),
                _ => return false,
            }
        }
    }

    fn lookup_scope(&self, name: &str, scope: &Scope) -> Option<Binding> {
        if self.allow_locals {
            scope.get(name)
        } else {
            scope.constants.get(name).cloned()
        }
    }
}

fn dim_checked_expr(arg: &CheckedExpression, axis: usize) -> CheckedExpression {
    CheckedExpression {
        proof: 0,
        ty: Type::Integer(crate::ast::IntegerType::Len),
        value: Value::ArrayLength {
            target: Box::new(arg.clone()),
            dimension: axis,
        },
    }
}

/// 式から `Affine`（`term + offset`）を抽出する（仮引数・`return` を環境で置換）。
fn subst_affine(expr: &Expression, env: &SubstEnv<'_>, scope: &Scope) -> Option<Affine> {
    match &expr.kind {
        ExpressionKind::Group(inner) => subst_affine(inner, env, scope),
        ExpressionKind::Integer { digits, negative } => {
            let v: i128 = digits.parse().ok()?;
            Some(Affine::constant(if *negative {
                v.checked_neg()?
            } else {
                v
            }))
        }
        ExpressionKind::Name(name) => {
            if let Some(bound) = env.bindings.get(name.as_str()) {
                return affine(bound, scope);
            }
            if let Some(&(arg, axis)) = env.dimensions.get(name.as_str()) {
                return super::arrays::bounds::target_dim_affine(arg, axis, scope);
            }
            if let Some(binding) = env.lookup_scope(name, scope) {
                if let Some(constant) = &binding.constant
                    && let Ok(Some(n)) = constant_integer(constant)
                {
                    return Some(Affine::constant(n));
                }
                if let Some(&dim) = scope.array_bounds.names.get(&binding.id) {
                    return match dim {
                        super::arrays::bounds::Dimension::Constant(n)
                        | super::arrays::bounds::Dimension::Static(_, _, n) => {
                            Some(Affine::constant(n))
                        }
                        super::arrays::bounds::Dimension::Source(id, axis, _) => {
                            Some(Affine::term(Term::Dim(id, axis)))
                        }
                    };
                }
                if binding.ty.is_integer() {
                    return Some(Affine::term(Term::Local(binding.id)));
                }
            }
            None
        }
        ExpressionKind::Len(inner) => {
            let checked = subst_length(inner, env, scope)?;
            affine(&checked, scope)
        }
        ExpressionKind::Negate(inner) => {
            let a = subst_affine(inner, env, scope)?;
            if a.term == Term::Zero {
                Some(Affine::constant(a.offset.checked_neg()?))
            } else {
                None
            }
        }
        ExpressionKind::Binary {
            operator: op @ (BinaryOperator::Add | BinaryOperator::Subtract),
            left,
            right,
        } => {
            let l = subst_affine(left, env, scope)?;
            let r = subst_affine(right, env, scope)?;
            match (l.term == Term::Zero, r.term == Term::Zero) {
                (_, true) => {
                    let delta = if *op == BinaryOperator::Subtract {
                        r.offset.checked_neg()?
                    } else {
                        r.offset
                    };
                    l.shifted(delta)
                }
                (true, false) if *op == BinaryOperator::Add => r.shifted(l.offset),
                _ => None,
            }
        }
        ExpressionKind::Field { .. } if !env.unstable_field(expr) => {
            let target = subst_checked_target(expr, env, scope)?;
            affine(&target, scope)
        }
        _ => None,
    }
}

/// 配列対象など、`Value::Local` や置換後の `CheckedExpression` を取得する補助。
fn subst_checked_target(
    expr: &Expression,
    env: &SubstEnv<'_>,
    scope: &Scope,
) -> Option<CheckedExpression> {
    match &expr.kind {
        ExpressionKind::Group(inner) => subst_checked_target(inner, env, scope),
        ExpressionKind::Name(name) => {
            if let Some(bound) = env.bindings.get(name.as_str()) {
                return Some((*bound).clone());
            }
            if let Some(&(arg, axis)) = env.dimensions.get(name.as_str()) {
                return Some(dim_checked_expr(arg, axis));
            }
            let binding = env.lookup_scope(name, scope)?;
            if let Some(c) = &binding.constant {
                return Some(c.clone());
            }
            Some(CheckedExpression {
                proof: 0,
                ty: binding.ty,
                value: Value::Local(binding.id),
            })
        }
        ExpressionKind::Field { target, name } => {
            let base = subst_checked_target(target, env, scope)?;
            let struct_id = match base.ty.pointee().unwrap_or(base.ty) {
                Type::Struct(id) => id,
                _ => return None,
            };
            let s = scope.structs.get(struct_id);
            let idx = s.fields.iter().position(|f| f.name == *name)?;
            if base.ty.pointee().is_none()
                && let Value::Struct { fields } = &base.value
            {
                return fields
                    .iter()
                    .find(|(i, _)| *i == idx)
                    .map(|(_, e)| e.clone());
            }
            let ty = s.fields[idx].ty;
            let base = if base.ty.pointee().is_some() {
                CheckedExpression {
                    proof: 0,
                    ty: base.ty.pointee().unwrap(),
                    value: Value::Deref(Box::new(base)),
                }
            } else {
                base
            };
            Some(CheckedExpression {
                proof: 0,
                ty,
                value: Value::Field {
                    target: Box::new(base),
                    index: idx,
                },
            })
        }
        ExpressionKind::Deref(inner) => {
            let base = subst_checked_target(inner, env, scope)?;
            let pointee = base.ty.pointee()?;
            Some(CheckedExpression {
                proof: 0,
                ty: pointee,
                value: Value::Deref(Box::new(base)),
            })
        }
        _ => None,
    }
}

/// 矩形配列の列挙型選択は、選択値によらず残る軸の寸法を保つ。
/// 契約の純粋性と添字型は宣言時に検査済みであり、ここでは添字を再評価しない。
fn subst_length(expr: &Expression, env: &SubstEnv<'_>, scope: &Scope) -> Option<CheckedExpression> {
    fn target(
        expr: &Expression,
        env: &SubstEnv<'_>,
        scope: &Scope,
    ) -> Option<(CheckedExpression, usize)> {
        match &expr.kind {
            ExpressionKind::Group(inner) => target(inner, env, scope),
            ExpressionKind::Slice {
                target: base,
                index: true,
                start: Some(_),
                end: None,
                fallback: None,
                ..
            } => {
                let (base, axis) = target(base, env, scope)?;
                let arrays = scope.structs.arrays.borrow();
                let array = arrays.get(base.ty.array_id()?);
                if axis + 1 >= array.rank()
                    || !matches!(
                        array.dims[axis],
                        Some(crate::ast::arrays::ArrayIndexType::Enum(_))
                    )
                {
                    return None;
                }
                Some((base, axis + 1))
            }
            _ => Some((subst_checked_target(expr, env, scope)?, 0)),
        }
    }
    let (target, axis) = target(expr, env, scope)?;
    if axis == 0 {
        Some(CheckedExpression {
            proof: 0,
            ty: Type::Integer(crate::ast::IntegerType::Len),
            value: Value::Len(Box::new(target)),
        })
    } else {
        Some(dim_checked_expr(&target, axis))
    }
}

use super::value_facts::narrow_by_facts;
pub(in crate::check) use super::value_facts::{checked_int_range, narrow_leaf_range};

/// 契約式内の整数式の証明済み値域を求める（仮引数・`return` を環境で置換）。
fn subst_range(expr: &Expression, env: &SubstEnv<'_>, scope: &Scope) -> Option<Range> {
    match &expr.kind {
        ExpressionKind::Group(inner) => subst_range(inner, env, scope),
        ExpressionKind::Integer { digits, negative } => {
            let v = Int::new(*negative, digits.parse().ok()?);
            Some(Range::point(v))
        }
        ExpressionKind::Name(name) => {
            if let Some(bound) = env.bindings.get(name.as_str()) {
                return checked_int_range(bound, scope);
            }
            if let Some(&(arg, axis)) = env.dimensions.get(name.as_str()) {
                let (known, dim_affine) = super::arrays::bounds::target_dim_info(arg, axis, scope);
                if let Some(n) = known {
                    return Some(Range::point(Int::from_i128(n)));
                }
                let (lo, hi) = Type::Integer(crate::ast::IntegerType::Len).integer_bounds()?;
                let mut range = Range::bounds(lo, hi);
                if let Some(a) = dim_affine {
                    narrow_by_facts(&mut range, &a, scope);
                }
                return (range.min <= range.max).then_some(range);
            }
            let binding = env.lookup_scope(name, scope)?;
            if let Some(c) = &binding.constant {
                return checked_int_range(c, scope);
            }
            let local = CheckedExpression {
                proof: 0,
                ty: binding.ty,
                value: Value::Local(binding.id),
            };
            checked_int_range(&local, scope)
        }
        ExpressionKind::Negate(inner) => {
            let r = subst_range(inner, env, scope)?;
            Some(Range {
                min: r.max.neg(),
                max: r.min.neg(),
            })
        }
        ExpressionKind::Binary {
            operator,
            left,
            right,
        } => {
            let l = subst_range(left, env, scope)?;
            let r = subst_range(right, env, scope)?;
            l.binary(*operator, r).ok().flatten()
        }
        ExpressionKind::Len(inner) => {
            let checked = subst_length(inner, env, scope)?;
            checked_int_range(&checked, scope)
        }
        ExpressionKind::Field { .. } if !env.unstable_field(expr) => {
            let target = subst_checked_target(expr, env, scope)?;
            checked_int_range(&target, scope)
        }
        _ => None,
    }
}

fn expr_is_integer(expr: &Expression, env: &SubstEnv<'_>, scope: &Scope) -> bool {
    match &expr.kind {
        ExpressionKind::Group(inner) | ExpressionKind::Negate(inner) => {
            expr_is_integer(inner, env, scope)
        }
        ExpressionKind::Integer { .. } | ExpressionKind::Len(_) => true,
        ExpressionKind::Float(_) => false,
        ExpressionKind::Name(name) => {
            if let Some(bound) = env.bindings.get(name.as_str()) {
                return bound.ty.is_integer() || bound.ty == Type::Exact;
            }
            if env.dimensions.contains_key(name.as_str()) {
                return true;
            }
            env.lookup_scope(name, scope)
                .is_some_and(|b| b.ty.is_integer() || b.ty == Type::Exact)
        }
        ExpressionKind::Binary { left, right, .. } => {
            expr_is_integer(left, env, scope) && expr_is_integer(right, env, scope)
        }
        ExpressionKind::Cast { target, .. } => scope
            .resolve_type_at(*target, expr.location)
            .is_ok_and(|t| t.is_integer()),
        ExpressionKind::Field { .. } | ExpressionKind::Deref(_) => {
            subst_checked_target(expr, env, scope)
                .is_some_and(|c| c.ty.is_integer() || c.ty == Type::Exact)
        }
        _ => false,
    }
}

/// 比較の相手がC固有整数型なら、整数リテラルはその型の値である（[ffi.literal-range]）。
/// 検査済みの条件と同じく、整数として計算しない記号の項にする。
fn c_integer_literal(
    pred: PredExpr,
    literal: &Expression,
    other: &Expression,
    env: &SubstEnv<'_>,
    scope: &Scope,
) -> PredExpr {
    let mut inner = literal;
    while let ExpressionKind::Group(group) = &inner.kind {
        inner = group;
    }
    let PredExpr::Int(value) = pred else {
        return pred;
    };
    if !matches!(inner.kind, ExpressionKind::Integer { .. }) {
        return pred;
    }
    let mut other = other;
    while let ExpressionKind::Group(group) = &other.kind {
        other = group;
    }
    let ty = match &other.kind {
        ExpressionKind::Name(name) => env
            .bindings
            .get(name.as_str())
            .map(|bound| bound.ty)
            .or_else(|| env.lookup_scope(name, scope).map(|binding| binding.ty)),
        _ => None,
    };
    match ty {
        Some(ty @ Type::CInteger(_)) => PredExpr::CInt(ty, value.to_string()),
        _ => pred,
    }
}

/// 契約式内の式を、仮引数・`return` 置換済みの正規化 `PredExpr` へ変換する。
fn subst_pred(expr: &Expression, env: &SubstEnv<'_>, scope: &Scope) -> Option<PredExpr> {
    match &expr.kind {
        ExpressionKind::Group(inner) => subst_pred(inner, env, scope),
        ExpressionKind::Bool(b) => Some(PredExpr::Bool(*b)),
        ExpressionKind::Integer { digits, negative } => {
            let v: i128 = digits.parse().ok()?;
            Some(PredExpr::Int(if *negative { v.checked_neg()? } else { v }))
        }
        ExpressionKind::Float(text) => {
            Some(PredExpr::FloatBits(text.parse::<f64>().ok()?.to_bits()))
        }
        ExpressionKind::Char(c) => Some(PredExpr::Char(*c)),
        ExpressionKind::Nil => Some(PredExpr::Nil),
        ExpressionKind::Name(name) => {
            if let Some(bound) = env.bindings.get(name.as_str()) {
                return pred_expr_from_checked(bound);
            }
            if let Some(&(arg, axis)) = env.dimensions.get(name.as_str()) {
                if let Some(target_pred) = pred_expr_from_checked(arg) {
                    return Some(PredExpr::Len(Box::new(target_pred), axis));
                }
                if let Some(a) = super::arrays::bounds::target_dim_affine(arg, axis, scope)
                    && a.term == Term::Zero
                {
                    return Some(PredExpr::Int(a.offset));
                }
                return None;
            }
            let binding = env.lookup_scope(name, scope)?;
            if let Some(c) = &binding.constant {
                return pred_expr_from_checked(c);
            }
            Some(PredExpr::Local(binding.id))
        }
        ExpressionKind::Field { target, name } => {
            let checked_target = subst_checked_target(target, env, scope)?;
            let struct_id = match checked_target.ty.pointee().unwrap_or(checked_target.ty) {
                Type::Struct(id) => id,
                _ => return None,
            };
            let idx = scope
                .structs
                .get(struct_id)
                .fields
                .iter()
                .position(|f| f.name == *name)?;
            if checked_target.ty.pointee().is_none()
                && let Value::Struct { fields } = &checked_target.value
            {
                return fields
                    .iter()
                    .find(|(i, _)| *i == idx)
                    .and_then(|(_, e)| pred_expr_from_checked(e));
            }
            let base_pred = pred_expr_from_checked(&checked_target)?;
            let base_pred = if checked_target.ty.pointee().is_some() {
                PredExpr::Deref(Box::new(base_pred))
            } else {
                base_pred
            };
            Some(PredExpr::Field(Box::new(base_pred), idx))
        }
        ExpressionKind::Deref(inner) => {
            Some(PredExpr::Deref(Box::new(subst_pred(inner, env, scope)?)))
        }
        ExpressionKind::Len(inner) => {
            Some(PredExpr::Len(Box::new(subst_pred(inner, env, scope)?), 0))
        }
        ExpressionKind::Not(inner) => Some(subst_pred(inner, env, scope)?.negate()),
        ExpressionKind::Negate(inner) => {
            Some(PredExpr::Neg(Box::new(subst_pred(inner, env, scope)?)))
        }
        ExpressionKind::Binary {
            operator,
            left,
            right,
        } => Some(PredExpr::Binary(
            *operator,
            Box::new(subst_pred(left, env, scope)?),
            Box::new(subst_pred(right, env, scope)?),
        )),
        ExpressionKind::Comparison {
            operators,
            operands,
            ..
        } if !operators.is_empty() => {
            let mut acc: Option<PredExpr> = None;
            for k in 0..operators.len() {
                let invertible = expr_is_integer(&operands[k], env, scope)
                    && expr_is_integer(&operands[k + 1], env, scope);
                let pair = PredExpr::compare(
                    operators[k],
                    c_integer_literal(
                        subst_pred(&operands[k], env, scope)?,
                        &operands[k],
                        &operands[k + 1],
                        env,
                        scope,
                    ),
                    c_integer_literal(
                        subst_pred(&operands[k + 1], env, scope)?,
                        &operands[k + 1],
                        &operands[k],
                        env,
                        scope,
                    ),
                    invertible,
                );
                acc = Some(match acc {
                    Some(prev) => PredExpr::And(Box::new(prev), Box::new(pair)),
                    None => pair,
                });
            }
            acc
        }
        ExpressionKind::Logical {
            operator: LogicalOperator::And,
            left,
            right,
        } => Some(PredExpr::And(
            Box::new(subst_pred(left, env, scope)?),
            Box::new(subst_pred(right, env, scope)?),
        )),
        ExpressionKind::Logical {
            operator: LogicalOperator::Or,
            left,
            right,
        } => Some(PredExpr::Or(
            Box::new(subst_pred(left, env, scope)?),
            Box::new(subst_pred(right, env, scope)?),
        )),
        ExpressionKind::Cast {
            operand, target, ..
        } => {
            let inner = subst_pred(operand, env, scope)?;
            let ty = scope.resolve_type_at(*target, expr.location).ok()?;
            if ty.is_integer() {
                Some(inner)
            } else {
                Some(PredExpr::Cast(Box::new(inner), ty))
            }
        }
        ExpressionKind::Slice {
            target,
            start: Some(start),
            index: true,
            ..
        } => Some(PredExpr::Index(
            Box::new(subst_pred(target, env, scope)?),
            vec![subst_pred(start, env, scope)?],
        )),
        _ => None,
    }
}

fn prove_comparison_pair(
    left: &Expression,
    op: ComparisonOperator,
    right: &Expression,
    env: &SubstEnv<'_>,
    scope: &Scope,
) -> bool {
    let facts = scope.array_bounds.facts.borrow();
    // 1. 差分制約グラフ（[array.bounds-proof]）
    if let (Some(l), Some(r)) = (
        subst_affine(left, env, scope),
        subst_affine(right, env, scope),
    ) {
        let ok = match op {
            ComparisonOperator::Less => facts.proves_lt(&l, &r).is_some(),
            ComparisonOperator::LessEqual => facts.proves_le(&l, &r).is_some(),
            ComparisonOperator::Greater => facts.proves_lt(&r, &l).is_some(),
            ComparisonOperator::GreaterEqual => facts.proves_le(&r, &l).is_some(),
            ComparisonOperator::Equal => facts.proves_eq(&l, &r).is_some(),
            ComparisonOperator::NotEqual => {
                facts.proves_lt(&l, &r).is_some()
                    || facts.proves_lt(&r, &l).is_some()
                    || facts.proves_ne(&l, &r)
                    || (r.term == Term::Zero && r.offset == 0 && facts.proves_nonzero(&l))
                    || (l.term == Term::Zero && l.offset == 0 && facts.proves_nonzero(&r))
            }
        };
        if ok {
            return true;
        }
    }
    drop(facts);

    // 2. 値域（[arith.width] + 証明済み定数上下限）
    if let (Some(lr), Some(rr)) = (
        subst_range(left, env, scope),
        subst_range(right, env, scope),
    ) {
        let ok = match op {
            ComparisonOperator::Less => lr.max < rr.min,
            ComparisonOperator::LessEqual => lr.max <= rr.min,
            ComparisonOperator::Greater => lr.min > rr.max,
            ComparisonOperator::GreaterEqual => lr.min >= rr.max,
            ComparisonOperator::Equal => lr.min == lr.max && rr.min == rr.max && lr.min == rr.min,
            ComparisonOperator::NotEqual => lr.max < rr.min || lr.min > rr.max,
        };
        if ok {
            return true;
        }
    }

    // 3. 一般条件の構文一致（括弧除去・比較反転・&& 分解済み）
    if let (Some(lp), Some(rp)) = (subst_pred(left, env, scope), subst_pred(right, env, scope)) {
        let lp = c_integer_literal(lp, left, right, env, scope);
        let rp = c_integer_literal(rp, right, left, env, scope);
        let invertible = expr_is_integer(left, env, scope) && expr_is_integer(right, env, scope);
        let target = PredExpr::compare(op, lp, rp, invertible);
        if scope
            .array_bounds
            .facts
            .borrow()
            .has_predicate(&target)
            .is_some()
        {
            return true;
        }
    }
    false
}

fn prove_condition(expr: &Expression, env: &SubstEnv<'_>, scope: &Scope) -> bool {
    match &expr.kind {
        ExpressionKind::Group(inner) => prove_condition(inner, env, scope),
        // 実引数を評価した後のビューについて、固定規則と記憶した条件から証明する（[array.disjoint-proof]）。
        ExpressionKind::Disjoint(left, right) => {
            match (
                subst_checked_target(left, env, scope),
                subst_checked_target(right, env, scope),
            ) {
                (Some(left), Some(right)) => super::disjoint::proves(&left, &right, scope),
                _ => false,
            }
        }
        ExpressionKind::Bool(b) => *b,
        ExpressionKind::Logical {
            operator: LogicalOperator::And,
            left,
            right,
        } => prove_condition(left, env, scope) && prove_condition(right, env, scope),
        ExpressionKind::Logical {
            operator: LogicalOperator::Or,
            left,
            right,
        } => {
            if prove_condition(left, env, scope) || prove_condition(right, env, scope) {
                return true;
            }
            if let Some(pred) = subst_pred(expr, env, scope)
                && scope
                    .array_bounds
                    .facts
                    .borrow()
                    .has_predicate(&pred)
                    .is_some()
            {
                return true;
            }
            false
        }
        ExpressionKind::Comparison {
            operators,
            operands,
            ..
        } => (0..operators.len()).all(|k| {
            prove_comparison_pair(&operands[k], operators[k], &operands[k + 1], env, scope)
        }),
        ExpressionKind::Not(inner) => {
            let mut cur = inner.as_ref();
            let mut negated = true;
            loop {
                match &cur.kind {
                    ExpressionKind::Group(g) => cur = g,
                    ExpressionKind::Not(n) => {
                        negated = !negated;
                        cur = n;
                    }
                    _ => break,
                }
            }
            if !negated {
                return prove_condition(cur, env, scope);
            }
            if let ExpressionKind::Logical {
                operator,
                left,
                right,
            } = &cur.kind
            {
                let negate = |value: &Expression| Expression {
                    kind: ExpressionKind::Not(Box::new(value.clone())),
                    location: value.location,
                    height: value.height + 1,
                };
                let a = prove_condition(&negate(left), env, scope);
                let b = prove_condition(&negate(right), env, scope);
                if match operator {
                    LogicalOperator::And => a || b,
                    LogicalOperator::Or => a && b,
                } {
                    return true;
                }
            }
            if let ExpressionKind::Comparison {
                operators,
                operands,
                ..
            } = &cur.kind
                && operators.len() == 1
                && expr_is_integer(&operands[0], env, scope)
                && expr_is_integer(&operands[1], env, scope)
            {
                let inv = match operators[0] {
                    ComparisonOperator::Less => ComparisonOperator::GreaterEqual,
                    ComparisonOperator::LessEqual => ComparisonOperator::Greater,
                    ComparisonOperator::Greater => ComparisonOperator::LessEqual,
                    ComparisonOperator::GreaterEqual => ComparisonOperator::Less,
                    ComparisonOperator::Equal => ComparisonOperator::NotEqual,
                    ComparisonOperator::NotEqual => ComparisonOperator::Equal,
                };
                if prove_comparison_pair(&operands[0], inv, &operands[1], env, scope) {
                    return true;
                }
            }
            if let Some(pred) = subst_pred(expr, env, scope) {
                if pred == PredExpr::Bool(true) {
                    return true;
                }
                if scope
                    .array_bounds
                    .facts
                    .borrow()
                    .has_predicate(&pred)
                    .is_some()
                {
                    return true;
                }
            }
            false
        }
        _ => {
            if let Some(pred) = subst_pred(expr, env, scope) {
                if pred == PredExpr::Bool(true) {
                    return true;
                }
                if scope
                    .array_bounds
                    .facts
                    .borrow()
                    .has_predicate(&pred)
                    .is_some()
                {
                    return true;
                }
            }
            false
        }
    }
}

/// 関数・メソッド呼び出し位置で `@expects` をすべて静的に証明する。
pub(super) fn check_call(
    signature: &Signature,
    arguments: &[CheckedExpression],
    call_location: Location,
    scope: &Scope,
) -> Result<(), Diagnostic> {
    if signature.contracts.is_empty() {
        return Ok(());
    }
    // 汎用関数の定義時検査（記号的型）では具体型が未確定のため、具体化時に判定する。
    if scope.generic_check() {
        return Ok(());
    }
    let env = SubstEnv::from_call(signature, arguments, scope);
    for contract in signature
        .contracts
        .iter()
        .filter(|c| c.kind == ContractKind::Expects)
    {
        // 戻り値型を決められなかった関数を条件から呼ぶ契約は、その違反を報告する。
        if let Some(error) = invalid_call(&contract.condition, scope) {
            return Err(error);
        }
        if !prove_condition(&contract.condition, &env, scope) {
            let mut diag = call_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "contract.expects",
                    "cannot statically prove @expects condition: {}",
                    super::proof_diagnostics::expression(
                        unproven(&contract.condition, &env, scope),
                        scope
                    )
                ),
            );
            diag.related.push(contract.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("contract.expects", "precondition declared here"),
            ));
            if let Some(names) = &signature.parameter_names {
                for (index, (name, arg)) in names.iter().zip(arguments).enumerate() {
                    super::proof_diagnostics::note(
                        &mut diag,
                        call_location,
                        format!(
                            "parameter {name} maps to argument {}: {}",
                            index + 1,
                            super::proof_diagnostics::checked(unwrap_receiver(arg), scope)
                                .unwrap_or_else(|| format!(
                                    "expression of type {}",
                                    scope.type_name(arg.ty)
                                ))
                        ),
                    );
                }
            }
            for (name, (arg, axis)) in &env.dimensions {
                let value = super::proof_diagnostics::checked(arg, scope)
                    .unwrap_or_else(|| format!("expression of type {}", scope.type_name(arg.ty)));
                super::proof_diagnostics::note(
                    &mut diag,
                    call_location,
                    format!(
                        "dimension {name} maps to length of axis {} of argument {value}",
                        axis + 1
                    ),
                );
            }
            explain_failure(
                &mut diag,
                unproven(&contract.condition, &env, scope),
                &env,
                scope,
            );
            return Err(diag);
        }
    }
    Ok(())
}

/// 式の中で、戻り値型を決められなかった関数（[`Scope::invalid_constants`]）を呼ぶか関数値に
/// する最初の違反。
pub(super) fn invalid_call(expr: &Expression, scope: &Scope) -> Option<Diagnostic> {
    struct Calls<'a> {
        scope: &'a Scope,
        found: Option<Diagnostic>,
    }
    impl<'ast> crate::ast::visit::Visitor<'ast> for Calls<'_> {
        fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
            if self.found.is_some() {
                return Ok(());
            }
            // 呼び出しのほか、関数値として名前を書いた形も含める。
            let name = match &expr.kind {
                ExpressionKind::Call { name, .. } | ExpressionKind::FunctionValue { name, .. } => {
                    Some(name)
                }
                ExpressionKind::Name(name) if !self.scope.contains_key(name) => Some(name),
                _ => None,
            };
            if let Some(name) = name
                && self.scope.functions.contains_key(name)
                && let Some(error) = self.scope.invalid_constants.get(name)
            {
                self.found = Some(error.clone());
                return Ok(());
            }
            crate::ast::visit::walk_expression(self, expr)
        }
    }
    if scope.invalid_constants.is_empty() {
        return None;
    }
    let mut calls = Calls { scope, found: None };
    let _ = crate::ast::visit::Visitor::expression(&mut calls, expr);
    calls.found
}

/// `return` 位置で現在の関数の `@ensures` をすべて静的に証明する。
pub(super) fn check_return(
    returned: &CheckedExpression,
    return_location: Location,
    scope: &Scope,
) -> Result<(), Diagnostic> {
    if scope.current_ensures.is_empty() || scope.generic_check() {
        return Ok(());
    }
    let env = SubstEnv::from_return(returned);
    for contract in scope.current_ensures.iter() {
        if !prove_condition(&contract.condition, &env, scope) {
            let mut diag = return_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "contract.ensures",
                    "cannot statically prove @ensures condition: {}",
                    super::proof_diagnostics::expression(
                        unproven(&contract.condition, &env, scope),
                        scope
                    )
                ),
            );
            diag.related.push(contract.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("contract.ensures", "postcondition declared here"),
            ));
            explain_failure(
                &mut diag,
                unproven(&contract.condition, &env, scope),
                &env,
                scope,
            );
            return Err(diag);
        }
    }
    Ok(())
}

/// 連言で最初の未証明条件を選ぶ。選択結果を受理判定には使わない。
fn unproven<'a>(expr: &'a Expression, env: &SubstEnv<'_>, scope: &Scope) -> &'a Expression {
    match &expr.kind {
        ExpressionKind::Group(inner) => unproven(inner, env, scope),
        ExpressionKind::Logical {
            operator: LogicalOperator::And,
            left,
            right,
        } => unproven(
            if prove_condition(left, env, scope) {
                right
            } else {
                left
            },
            env,
            scope,
        ),
        _ => expr,
    }
}

fn explain_failure(
    diag: &mut Diagnostic,
    condition: &Expression,
    env: &SubstEnv<'_>,
    scope: &Scope,
) {
    fn ranges(
        diag: &mut Diagnostic,
        expr: &Expression,
        env: &SubstEnv<'_>,
        scope: &Scope,
        seen: &mut std::collections::BTreeSet<String>,
    ) {
        match &expr.kind {
            ExpressionKind::Name(name) if seen.insert(name.clone()) => {
                if let Some(range) = subst_range(expr, env, scope) {
                    super::proof_diagnostics::note(
                        diag,
                        expr.location,
                        format!(
                            "known range of {name} at evaluation: {}..={}",
                            range.min, range.max
                        ),
                    );
                }
            }
            ExpressionKind::Comparison { operands, .. } => {
                for operand in operands {
                    ranges(diag, operand, env, scope, seen);
                    if let Some(range) = subst_range(operand, env, scope) {
                        let text = super::proof_diagnostics::expression(operand, scope);
                        super::proof_diagnostics::note(
                            diag,
                            operand.location,
                            format!("calculated range of {text}: {}..={}", range.min, range.max),
                        );
                    }
                }
            }
            ExpressionKind::Binary { left, right, .. }
            | ExpressionKind::Logical { left, right, .. } => {
                ranges(diag, left, env, scope, seen);
                ranges(diag, right, env, scope, seen);
            }
            ExpressionKind::Group(inner)
            | ExpressionKind::Negate(inner)
            | ExpressionKind::Not(inner) => ranges(diag, inner, env, scope, seen),
            _ => {}
        }
    }
    ranges(
        diag,
        condition,
        env,
        scope,
        &mut std::collections::BTreeSet::new(),
    );
    let display_bindings: Vec<_> = env
        .bindings
        .iter()
        .map(|(name, value)| (*name, super::proof_diagnostics::display_value(value)))
        .collect();
    let display_dimensions: Vec<_> = env
        .dimensions
        .iter()
        .map(|(name, (value, axis))| {
            (
                *name,
                (super::proof_diagnostics::display_value(value), *axis),
            )
        })
        .collect();
    let display_env = SubstEnv {
        bindings: display_bindings
            .iter()
            .map(|(name, value)| (*name, value))
            .collect(),
        dimensions: display_dimensions
            .iter()
            .map(|(name, (value, axis))| (*name, (value, *axis)))
            .collect(),
        allow_locals: env.allow_locals,
        unstable: env.unstable.clone(),
    };
    if let Some(pred) = subst_pred(condition, &display_env, scope) {
        if let Some(text) = super::proof_diagnostics::predicate(&pred, scope) {
            super::proof_diagnostics::note(
                diag,
                condition.location,
                format!("condition after substitution remains unproven: {text}"),
            );
        }
        super::proof_diagnostics::facts(diag, &pred, scope);
    }
    crate::diagnostics::advise(
        diag,
        "an if guard or an @expects contract only if the intended behavior and caller obligations permit it; the reported condition is unproven, not necessarily false",
    );
}

/// 初期化式が `@ensures` を持つ関数の直接呼び出し（または脱出ハンドラ付き呼び出し）なら `(signature, args)` を抽出する。
pub(super) fn extract_ensures_call(
    initializer: &CheckedExpression,
    scope: &Scope,
) -> Option<(std::rc::Rc<Signature>, Vec<CheckedExpression>)> {
    let (callee_id, call_args) = match &initializer.value {
        Value::Call { id, arguments, .. } => (*id, arguments.as_slice()),
        Value::HandledCall { call, handler } => {
            let exits = matches!(
                handler.as_ref(),
                super::ir::CallHandler::Return { .. } | super::ir::CallHandler::Fail(_)
            );
            if !exits {
                return None;
            }
            match &call.value {
                Value::Call { id, arguments, .. } => (*id, arguments.as_slice()),
                _ => return None,
            }
        }
        _ => return None,
    };
    let signature = scope.function_by_id(callee_id)?;
    if !signature
        .contracts
        .iter()
        .any(|c| c.kind == ContractKind::Ensures)
    {
        return None;
    }
    Some((std::rc::Rc::clone(signature), call_args.to_vec()))
}

/// `fix x = f(...)` のような束縛で、呼び出し先関数の `@ensures` を呼び出し元の `Facts` へ引き継ぐ。
/// 別名更新で壊れうる参照先・配列要素に依存する条件は持ち越さない。
pub(super) fn record_ensures_for_call(
    binding_id: usize,
    binding_ty: Type,
    ensures_call: Option<(std::rc::Rc<Signature>, Vec<CheckedExpression>)>,
    location: Location,
    scope: &Scope,
) {
    let Some((signature, mut call_args)) = ensures_call else {
        return;
    };
    // #メソッドの事後条件は取得時の受け手ではなく、更新後の格納先を指す。
    // 通常の値引数は取得時の事実を保ち、selfの経路だけを現在値へ戻す。
    fn current_receiver(value: &mut CheckedExpression) {
        value.proof = 0;
        match &mut value.value {
            Value::Field { target, .. } | Value::Cast(target) => current_receiver(target),
            _ => {}
        }
    }
    for argument in &mut call_args {
        if let Value::Receiver {
            target,
            mutable: true,
        } = &mut argument.value
        {
            current_receiver(target);
        }
    }
    let result_expr = CheckedExpression {
        proof: 0,
        ty: binding_ty,
        value: Value::Local(binding_id),
    };
    let mut env = SubstEnv::from_call(&signature, &call_args, scope);
    env.bindings.insert("return", &result_expr);
    for contract in signature
        .contracts
        .iter()
        .filter(|c| c.kind == ContractKind::Ensures)
    {
        record_ensures_expr(&contract.condition, &env, location, scope);
    }
}

fn record_ensures_expr(expr: &Expression, env: &SubstEnv<'_>, location: Location, scope: &Scope) {
    match &expr.kind {
        ExpressionKind::Group(inner) => record_ensures_expr(inner, env, location, scope),
        ExpressionKind::Logical {
            operator: LogicalOperator::And,
            left,
            right,
        } => {
            record_ensures_expr(left, env, location, scope);
            record_ensures_expr(right, env, location, scope);
        }
        ExpressionKind::Comparison {
            operators,
            operands,
            ..
        } => {
            for k in 0..operators.len() {
                if let (Some(l), Some(r)) = (
                    subst_affine(&operands[k], env, scope),
                    subst_affine(&operands[k + 1], env, scope),
                ) {
                    scope.array_bounds.facts.borrow_mut().add_comparison(
                        &l,
                        operators[k],
                        &r,
                        false,
                        location,
                    );
                }
                if let (Some(lp), Some(rp)) = (
                    subst_pred(&operands[k], env, scope),
                    subst_pred(&operands[k + 1], env, scope),
                ) {
                    let invertible = expr_is_integer(&operands[k], env, scope)
                        && expr_is_integer(&operands[k + 1], env, scope);
                    let pred = PredExpr::compare(operators[k], lp, rp, invertible);
                    let mut locals = Vec::new();
                    let mut shared = false;
                    pred.collect_deps(&mut locals, &mut shared);
                    if !shared {
                        scope
                            .array_bounds
                            .facts
                            .borrow_mut()
                            .add_predicate(pred, location);
                    }
                }
            }
        }
        _ => {
            if let Some(pred) = subst_pred(expr, env, scope) {
                let mut locals = Vec::new();
                let mut shared = false;
                pred.collect_deps(&mut locals, &mut shared);
                if !shared {
                    scope
                        .array_bounds
                        .facts
                        .borrow_mut()
                        .add_predicate(pred, location);
                }
            }
        }
    }
}
