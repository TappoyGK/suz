//! 証明失敗の診断。失効記録は失敗した入力の再検査中にだけ収集する。
//! 証明の規則・主診断の選択・位置には介入しない。
use super::{
    arrays::{bounds::pred_expr_from_checked, facts::PredExpr},
    ir::CheckedExpression,
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind as E, Location, LogicalOperator, Type},
};
use std::cell::Cell;

thread_local! { static TRACE: Cell<bool> = const { Cell::new(false) }; }
pub(super) fn tracing() -> bool {
    TRACE.get()
}
pub(super) fn with_trace<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            TRACE.set(self.0);
        }
    }
    let _reset = Reset(TRACE.replace(true));
    f()
}
pub(super) fn needs_trace(error: &Diagnostic) -> bool {
    matches!(
        error.rule(),
        "contract.expects" | "contract.ensures" | "array.access-handler"
    ) || error.related.iter().any(needs_trace)
}

type Names<'a> = std::collections::BTreeMap<usize, (&'a str, Type)>;

fn local<'a>(id: usize, scope: &'a Scope, names: Option<&Names<'a>>) -> Option<(&'a str, Type)> {
    if let Some(names) = names {
        return names.get(&id).copied();
    }
    scope
        .locals
        .iter()
        .find(|(_, b)| b.id == id)
        .map(|(name, b)| (name.as_str(), b.ty))
}
fn pred_type(p: &PredExpr, scope: &Scope, names: Option<&Names<'_>>) -> Option<Type> {
    match p {
        PredExpr::Local(id) => Some(local(*id, scope, names)?.1),
        PredExpr::Deref(p) => pred_type(p, scope, names)?.pointee(),
        PredExpr::Field(p, i) => {
            let Type::Struct(id) = pred_type(p, scope, names)? else {
                return None;
            };
            Some(scope.structs.get(id).fields.get(*i)?.ty)
        }
        PredExpr::Cast(_, ty) => Some(*ty),
        _ => None,
    }
}
/// 名前が現在のスコープで解決できない事実は、内部IDを利用者に見せず省く。
pub(super) fn predicate(p: &PredExpr, scope: &Scope) -> Option<String> {
    predicate_using(p, scope, None)
}

fn predicate_using(p: &PredExpr, scope: &Scope, names: Option<&Names<'_>>) -> Option<String> {
    use PredExpr as P;
    let show = |p: &P| predicate_using(p, scope, names);
    Some(match p {
        P::Bool(b) => b.to_string(),
        P::Int(n) => n.to_string(),
        P::FloatBits(n) => f64::from_bits(*n).to_string(),
        P::Char(c) => format!("{:?}", char::from_u32(*c)?),
        P::Symbol(s) => s.clone(),
        P::CInt(_, value) => value.clone(),
        P::Nil => "nil".into(),
        P::Local(id) => local(*id, scope, names)?.0.into(),
        P::Field(p, i) => {
            let Type::Struct(id) = pred_type(p, scope, names)? else {
                return None;
            };
            format!(
                "{}.{}",
                show(p)?,
                scope.structs.get(id).fields.get(*i)?.name
            )
        }
        P::Deref(p) => format!(".({})", show(p)?),
        P::Len(p, 0) => format!("len {}", show(p)?),
        P::Len(p, axis) => format!("length of axis {} of {}", axis + 1, show(p)?),
        P::Index(p, indices) => format!(
            "{}.[{}]",
            show(p)?,
            indices
                .iter()
                .map(show)
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        ),
        P::Not(p) => format!("not ({})", show(p)?),
        P::Neg(p) => format!("-({})", show(p)?),
        P::Binary(op, l, r) => format!("({} {} {})", show(l)?, op.symbol(), show(r)?),
        P::Compare {
            op, left, right, ..
        } => format!("{} {} {}", show(left)?, op.symbol(), show(right)?),
        P::And(l, r) => format!("({}) && ({})", show(l)?, show(r)?),
        P::Or(l, r) => format!("({}) || ({})", show(l)?, show(r)?),
        P::Cast(p, ty) => format!("({} as {})", show(p)?, scope.type_name(*ty)),
        P::Disjoint(l, r) => format!("disjoint({}, {})", show(l)?, show(r)?),
    })
}
pub(super) fn checked(v: &CheckedExpression, scope: &Scope) -> Option<String> {
    if let Some(text) = display_predicate(v).and_then(|p| predicate(&p, scope)) {
        return Some(text);
    }
    use super::ir::Value;
    match &v.value {
        Value::Call { id, arguments, .. } => {
            let (name, _) = scope
                .functions
                .iter()
                .find(|(_, signature)| signature.id == *id)?;
            Some(format!(
                "{name}({})",
                arguments
                    .iter()
                    .map(|a| checked(a, scope))
                    .collect::<Option<Vec<_>>>()?
                    .join(", ")
            ))
        }
        Value::Invoke {
            target, arguments, ..
        } => Some(format!(
            "{}({})",
            checked(target, scope)?,
            arguments
                .iter()
                .map(|a| checked(a, scope))
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        )),
        Value::Receiver { target, .. } => checked(target, scope),
        Value::Field { target, index } => {
            let Type::Struct(id) = target.ty.pointee().unwrap_or(target.ty) else {
                return None;
            };
            Some(format!(
                "{}.{}",
                checked(target, scope)?,
                scope.structs.get(id).fields.get(*index)?.name
            ))
        }
        _ => None,
    }
}

/// 診断表示だけ取得値の番号を元の式へ戻す。証明には取得時の番号を使い続ける。
pub(super) fn display_value(value: &CheckedExpression) -> CheckedExpression {
    fn clear(value: &mut CheckedExpression) {
        value.proof = 0;
        value
            .value
            .visit_constant_parts_mut(&mut clear, &mut |_| {});
    }
    let mut shown = value.clone();
    clear(&mut shown);
    shown
}
fn display_predicate(value: &CheckedExpression) -> Option<PredExpr> {
    pred_expr_from_checked(&display_value(value))
}

pub(super) fn array_condition(
    target: &CheckedExpression,
    start: Option<&CheckedExpression>,
    end: Option<&CheckedExpression>,
    index: bool,
    axis: usize,
    scope: &Scope,
    mut error: Option<&mut Diagnostic>,
) -> String {
    let summarized = error
        .as_deref_mut()
        .and_then(|error| ranges::array(error, target, start, end, index, axis, scope));
    let target_pred = display_predicate(target);
    let length = target_pred
        .as_ref()
        .map(|p| PredExpr::Len(Box::new(p.clone()), axis));
    let start_pred = start
        .and_then(display_predicate)
        .or_else(|| (!index).then_some(PredExpr::Int(0)));
    let end_pred = end.and_then(display_predicate).or_else(|| length.clone());
    let len_text = length
        .as_ref()
        .and_then(|p| predicate(p, scope))
        .or_else(|| {
            checked(target, scope).map(|name| {
                if axis == 0 {
                    format!("len {name}")
                } else {
                    format!("length of axis {} of {name}", axis + 1)
                }
            })
        })
        .unwrap_or_else(|| format!("length of axis {}", axis + 1));
    let start_text = start_pred
        .as_ref()
        .and_then(|p| predicate(p, scope))
        .or_else(|| start.and_then(|v| checked(v, scope)))
        .unwrap_or_else(|| "index expression".into());
    let end_text = end_pred
        .as_ref()
        .and_then(|p| predicate(p, scope))
        .or_else(|| end.and_then(|v| checked(v, scope)))
        .unwrap_or_else(|| "end expression".into());
    if let (Some(start), Some(length), Some(error)) = (start_pred, length, error) {
        let needed = PredExpr::And(Box::new(start), Box::new(length));
        let needed = if !index {
            if let Some(end) = end_pred {
                PredExpr::And(Box::new(needed), Box::new(end))
            } else {
                needed
            }
        } else {
            needed
        };
        facts_except(error, &needed, scope, summarized.as_ref());
    }
    if index {
        format!("0 <= {start_text} < {len_text}")
    } else {
        format!("0 <= {start_text} <= {end_text} <= {len_text}")
    }
}

/// 契約の原文上の名前を保つ。代入後の条件・実引数対応は別の note にする。
pub(super) fn expression(e: &Expression, scope: &Scope) -> String {
    let show = |e: &Expression| expression(e, scope);
    match &e.kind {
        E::Name(n) => n.clone(),
        E::Bool(b) => b.to_string(),
        E::Float(s) => s.clone(),
        E::Integer { digits, negative } => format!("{}{digits}", if *negative { "-" } else { "" }),
        E::Nil => "nil".into(),
        E::Char(c) => format!("{:?}", char::from_u32(*c).unwrap_or('?')),
        E::Group(e) => format!("({})", show(e)),
        E::Len(e) => format!("len {}", show(e)),
        E::Deref(e) => format!(".({})", show(e)),
        E::Negate(e) => format!("-({})", show(e)),
        E::Not(e) => format!("not ({})", show(e)),
        E::Field { target, name } => format!("{}.{name}", show(target)),
        E::Variant { enum_name, variant } => format!("{enum_name}.{variant}"),
        E::Binary {
            operator,
            left,
            right,
        } => format!("({} {} {})", show(left), operator.symbol(), show(right)),
        E::Logical {
            operator,
            left,
            right,
        } => format!(
            "({}) {} ({})",
            show(left),
            if matches!(operator, LogicalOperator::And) {
                "&&"
            } else {
                "||"
            },
            show(right)
        ),
        E::Comparison {
            operators,
            operands,
            ..
        } => {
            let mut s = show(&operands[0]);
            for (op, v) in operators.iter().zip(&operands[1..]) {
                s.push_str(&format!(" {} {}", op.symbol(), show(v)));
            }
            s
        }
        E::Cast {
            operand, target, ..
        } => format!("({} as {})", show(operand), scope.type_name(*target)),
        E::Slice { target, start, .. } => format!(
            "{}.[{}]",
            show(target),
            start.as_ref().map(|s| show(s)).unwrap_or_default()
        ),
        E::MultiIndex {
            target, indices, ..
        } => format!(
            "{}.[{}]",
            show(target),
            indices.iter().map(show).collect::<Vec<_>>().join(", ")
        ),
        E::Disjoint(left, right) => format!("disjoint({}, {})", show(left), show(right)),
        E::Template(parts) => format!(
            "{:?}",
            parts
                .iter()
                .filter_map(|p| match p {
                    crate::ast::TemplatePart::Text(s) => Some(s.as_str()),
                    _ => None,
                })
                .collect::<String>()
        ),
        _ => format!("expression at {}:{}", e.location.line, e.location.column),
    }
}

pub(super) fn note(error: &mut Diagnostic, at: Location, text: String) {
    error.related.push(at.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("contract.proof-diagnostic", "{text}"),
    ));
}
mod ranges;
pub(super) fn facts(error: &mut Diagnostic, needed: &PredExpr, scope: &Scope) {
    facts_except(error, needed, scope, None);
}

fn facts_except(
    error: &mut Diagnostic,
    needed: &PredExpr,
    scope: &Scope,
    summarized: Option<&PredExpr>,
) {
    if !tracing() {
        return;
    }
    let mut deps = Vec::new();
    let mut shared = false;
    needed.collect_deps(&mut deps, &mut shared);
    if deps.is_empty() {
        return;
    }
    let names: Names<'_> = scope
        .locals
        .iter()
        .map(|(name, b)| (b.id, (name.as_str(), b.ty)))
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    for (p, origins, lost) in scope.array_bounds.facts.borrow().diagnostic_facts() {
        if lost.is_none() && summarized == Some(&p) {
            continue;
        }
        let mut locals = Vec::new();
        let mut shared = false;
        p.collect_deps(&mut locals, &mut shared);
        if !locals.iter().any(|id| deps.contains(id)) {
            continue;
        }
        let Some(text) = predicate_using(&p, scope, Some(&names)) else {
            continue;
        };
        fn term_count(p: &PredExpr) -> usize {
            match p {
                PredExpr::Int(_) => 0,
                PredExpr::Binary(_, left, right) => term_count(left) + term_count(right),
                PredExpr::Neg(inner) | PredExpr::Cast(inner, _) => term_count(inner),
                _ => 1,
            }
        }
        fn unsupported(p: &PredExpr) -> bool {
            fn linear(
                p: &PredExpr,
                sign: i128,
                terms: &mut std::collections::BTreeMap<PredExpr, i128>,
            ) -> bool {
                use crate::ast::BinaryOperator::{Add, Subtract};
                match p {
                    PredExpr::Int(_) => true,
                    PredExpr::Binary(op @ (Add | Subtract), left, right) => {
                        linear(left, sign, terms)
                            && linear(right, if *op == Add { sign } else { -sign }, terms)
                    }
                    PredExpr::Neg(inner) => linear(inner, -sign, terms),
                    PredExpr::Binary(..) => false,
                    _ => {
                        *terms.entry(p.clone()).or_default() += sign;
                        true
                    }
                }
            }
            match p {
                PredExpr::Compare { left, right, .. } => {
                    let mut terms = std::collections::BTreeMap::new();
                    if linear(left, 1, &mut terms) && linear(right, -1, &mut terms) {
                        terms.retain(|_, coefficient| *coefficient != 0);
                        terms.len() > 2
                            || terms.values().any(|n| n.abs() > 1)
                            || (terms.len() == 2 && terms.values().sum::<i128>() != 0)
                    } else {
                        unsupported(left) || unsupported(right)
                    }
                }
                PredExpr::Binary(crate::ast::BinaryOperator::Multiply, left, right) => {
                    term_count(left) > 0 && term_count(right) > 0
                }
                PredExpr::Binary(_, left, right)
                | PredExpr::And(left, right)
                | PredExpr::Or(left, right) => unsupported(left) || unsupported(right),
                PredExpr::Not(inner) | PredExpr::Neg(inner) => unsupported(inner),
                _ => false,
            }
        }
        for at in origins {
            if lost.is_none() && unsupported(&p) {
                let msg = format!(
                    "this relationship is not used to narrow ranges: {text}; use individual value bounds or an or fallback"
                );
                if seen.insert((at, msg.clone())) {
                    note(error, at, msg);
                }
                continue;
            }
            let msg = format!(
                "{}: {text}",
                if lost.is_some() {
                    "previously retained fact on this path"
                } else {
                    "retained fact"
                }
            );
            if seen.insert((at, msg.clone())) {
                note(error, at, msg);
            }
        }
        if let Some(at) = lost {
            let msg = format!("this operation invalidated the retained fact on this path: {text}");
            if seen.insert((at, msg.clone())) {
                note(error, at, msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracing_preserves_successful_code_and_resets_after_unwinding() {
        for source in [
            "fn main() -> u8 { return 0 }",
            "@expects(n != 0)\nfn f(n: i32) -> i32 { return n }\nfn main() -> u8 { fix v = f(1)\nreturn 0 }",
            "fn f(a: .[i32], i: i32) -> i32 { if 0 <= i < len a { return a.[i] }\nreturn 0 }\nfn main() -> u8 { return 0 }",
            "fn f(a: i32, flag: bool) -> i32 { var n = a\nif flag { n = 1 } else { n = 2 }\nreturn n }\nfn main() -> u8 { return 0 }",
        ] {
            assert!(!tracing());
            let ordinary = crate::compile(source.as_bytes()).unwrap();
            let traced = with_trace(|| crate::compile(source.as_bytes()).unwrap());
            assert_eq!(ordinary, traced);
            assert!(!tracing());
        }
        let panic = std::panic::catch_unwind(|| with_trace(|| panic!("test trace cleanup")));
        assert!(panic.is_err());
        assert!(!tracing());
    }
}
