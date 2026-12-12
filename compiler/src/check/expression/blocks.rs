//! 値ブロックの文と末尾の値を検査し、外側の束縛の参照を捕捉する。型のヒント取得と実際の検査を分ける。
//!
//! 利用元: [`crate::check::expression`]。
//! 主な対象規則: `[block.value]`。

use super::{
    super::ir::{CheckedExpression, Value},
    super::statements,
};
use crate::check::scope::Scope;
use crate::{
    Diagnostic,
    ast::{
        Expression, ExpressionKind, Statement, Type,
        visit::{self, Visitor},
    },
};
use std::collections::BTreeSet;

// 各値ブロックは独立したC関数になるため、ローカル番号は捕捉した番号とだけ区別できればよい。
fn prefix(
    input: &[Statement],
    bindings: &mut Scope,
) -> Result<(Vec<super::super::ir::CheckedStatement>, Vec<String>), Diagnostic> {
    let mut next_id = bindings
        .locals
        .values()
        .map(|b| b.id + 1)
        .max()
        .unwrap_or(0);
    let mut declared = Vec::new();
    let checked = statements::check_statements(input, bindings, &mut next_id, 0, &mut declared)?;
    Ok((checked, declared))
}

pub(super) fn operand_type(
    input: &[Statement],
    value: &Expression,
    bindings: &Scope,
) -> Option<Type> {
    // 宣言のない値ブロックでは、型ヒント用の環境を複製しても変わらない。
    if input.is_empty() {
        return super::operand_type(value, bindings);
    }
    super::operand_type(value, &local_hints(input, bindings))
}

pub(super) fn has_float_source(input: &[Statement], value: &Expression, bindings: &Scope) -> bool {
    if input.is_empty() {
        return super::has_float_source(value, bindings);
    }
    super::has_float_source(value, &local_hints(input, bindings))
}

pub(in crate::check) fn local_hints(input: &[Statement], bindings: &Scope) -> Scope {
    // ここではローカルの型だけを調べる。文の検査を呼ぶと、入れ子の引数全体を何度も構築・再検査してしまう。
    // 名前と値はcheck()で一度だけ検査し、型のヒント取得ではエラーを報告しない。
    let mut local = bindings.clone();
    for statement in input {
        if let Statement::Binding {
            name,
            annotation,
            initializer,
            location,
            dimensions,
            ..
        } = statement
        {
            let ty = annotation
                .and_then(|ty| bindings.resolve_type_at(ty, *location).ok())
                .or_else(|| super::operand_type(initializer, &local))
                .unwrap_or_else(|| super::default_type(initializer, &local));
            local
                .locals
                .insert(name.clone(), statements::Binding::hint(ty, *location));
            for dimension in dimensions {
                local.locals.insert(
                    dimension.name.clone(),
                    statements::Binding::hint(
                        crate::ast::Type::Integer(crate::ast::IntegerType::Len),
                        dimension.location,
                    ),
                );
            }
        }
    }
    local
}

pub(super) fn check(
    input: &[Statement],
    value: &Expression,
    expected: Option<Type>,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    // 値ブロックは値を作るので、囲む括弧やセルの操作から引き継いだ「セルの値を置ける位置」を
    // 最後の式へ引き継がない。最後の式がセルの値になる場合は、その式の違反になる（[atomic.copy]）。
    bindings.cells.slot.set(false);
    let mut references = References(BTreeSet::new());
    references.scope(input, Some(value))?;
    let captures = bindings
        .locals
        .iter()
        .filter(|(name, _)| references.0.contains(name.as_str()))
        .map(|(_, b)| (b.id, b.ty, b.mutable))
        .collect();
    // 文も型変換もなく外側の不変な整数を返す腕には、独立した字句環境が不要。
    // 可変値・変換・宣言を含む腕は、取得時点とスコープ終了を下で処理する。
    if input.is_empty()
        && let ExpressionKind::Name(name) = &value.kind
        && bindings.locals.get(name).is_some_and(|binding| {
            !binding.mutable
                && binding.ty.is_integer()
                && expected.is_none_or(|ty| ty == binding.ty)
        })
    {
        let value = super::coerced(value, expected, bindings)?;
        return Ok(CheckedExpression {
            proof: value.proof,
            ty: value.ty,
            value: Value::Block {
                statements: Vec::new(),
                value: Box::new(value),
                captures,
            },
        });
    }
    // 入れ子の値ブロックで環境全体を再帰スタックに積まない。
    let mut local = Box::new(bindings.clone());
    // セルの値の値ブロックで、末尾の `matchexpr type` の腕をここで選ぶ形は、文の本体の
    // 段階の違反を記録して続け、選んだ腕の判定（[atomic.init]・[knob.init]）と位置の順で
    // 比べる（[diagnostic.selection]）。
    let (statements, declared) = if super::super::atomic::defers_statements(value, bindings) {
        let mut next_id = local.locals.values().map(|b| b.id + 1).max().unwrap_or(0);
        let mut declared = Vec::new();
        let (statements, result) =
            statements::check_statements_recovering(input, &mut local, &mut next_id, &mut declared);
        if let Err(error) = result {
            let value = super::coerced(value, expected, &local);
            return Err(match value {
                Err(first) if (first.line, first.column) < (error.line, error.column) => first,
                _ => error,
            });
        }
        (statements, declared)
    } else {
        prefix(input, &mut local)?
    };
    let mut checked_value = super::coerced(value, expected, &local)?;
    // 外側の不変束縛はスコープ終了後も同じ項を使える。腕内の束縛と可変値だけ
    // 独立した取得値へ保存し、単に外側の値を返す腕で一時別名を増やさない。
    let outer_immutable = matches!(checked_value.value, Value::Local(id)
        if !local.array_bounds.mutable_names.contains(id)
            && !declared.iter().any(|name| local.locals.get(name).is_some_and(|binding| binding.id == id)));
    if !outer_immutable {
        super::super::value_facts::capture(&mut checked_value, value.location, &local);
    }
    if checked_value.proof != 0
        && declared.iter().any(|name| {
            local
                .locals
                .get(name)
                .is_some_and(|binding| binding.id + 1 == checked_value.proof)
        })
    {
        let result = super::super::value_facts::fresh(&local);
        super::super::value_facts::bind(result, &checked_value, value.location, &local);
        checked_value.proof = result + 1;
    }
    if checked_value.ty == Type::Void {
        return Err(value.location.error(
            crate::ErrorKind::InvalidSource,
            crate::diagnostic!(
                "block.value",
                "value block must end in a non-void expression"
            ),
        ));
    }
    let value = checked_value;
    statements::finish_scope(&mut local, declared)?;
    for (name, binding) in bindings.locals.iter() {
        if local[name].assigned.get() {
            binding.assigned.set(true);
        }
    }
    *bindings.array_bounds.facts.borrow_mut() = local.array_bounds.facts.into_inner();
    Ok(CheckedExpression {
        proof: value.proof,
        ty: value.ty,
        value: Value::Block {
            statements,
            value: Box::new(value),
            captures,
        },
    })
}

// シャドーイングを禁止しているため、外側の名前への参照は、入れ子の値ブロック内でも同じ束縛を指す。
struct References(BTreeSet<String>);
impl<'ast> Visitor<'ast> for References {
    fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
        if let ExpressionKind::Closure(closure) = &expr.kind {
            self.0
                .extend(closure.captures.iter().map(|c| c.name.clone()));
            return Ok(()); // 本体の名前は外側の値ブロックの参照ではない。
        }
        if let ExpressionKind::Name(name) | ExpressionKind::Call { name, .. } = &expr.kind {
            self.0.insert(name.clone());
        }
        visit::walk_expression(self, expr)
    }
    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
        if let Statement::Assign { name, .. } = statement {
            self.0.insert(name.clone());
        }
        visit::walk_statement(self, statement)
    }
}

/// 非脱出のerrorハンドラーを補助関数にする際に、外側から読む束縛だけを捕捉する。
pub(in crate::check) fn handler_captures(
    call: &Expression,
    arms: &[crate::ast::MatchArm<crate::ast::ErrorArmBody>],
    scope: &Scope,
) -> Vec<(usize, Type, bool)> {
    let mut references = References(BTreeSet::new());
    references.expression(call).unwrap();
    for arm in arms {
        match &arm.body {
            crate::ast::ErrorArmBody::Value(value) => references.expression(value).unwrap(),
            crate::ast::ErrorArmBody::Statements { body, .. } => {
                references.scope(body, None).unwrap()
            }
        }
    }
    scope
        .locals
        .iter()
        .filter(|(name, _)| references.0.contains(name.as_str()))
        .map(|(_, b)| (b.id, b.ty, b.mutable))
        .collect()
}
