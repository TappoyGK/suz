//! 明示したキャプチャーを解決し、クロージャ本体を独立した関数として検査する。
//! 値は読み取り専用の仮引数、参照は外側のvarへの別名として、既存の関数・文の検査を使う。

use super::{
    functions,
    ir::{CheckedCapture, CheckedClosure, CheckedExpression, Value},
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Closure, Parameter, Type},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check(
    closure: &Closure,
    shape: usize,
    outer: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    super::arena::observe_type(Type::Function(shape), outer);
    let signature = outer.function_types.borrow()[shape].clone();
    if closure
        .function
        .parameters
        .iter()
        .map(|p| outer.resolve_type_at(p.ty, p.location))
        .collect::<Result<Vec<_>, _>>()?
        != signature.parameters
        || outer.resolve_type_at(closure.function.result, closure.function.location)?
            != signature.result
        || closure.function.errors != signature.errors
    {
        return Err(closure.function.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "closure.place",
                "closure signature does not match the required fn type"
            ),
        ));
    }
    let mut names: BTreeSet<_> = closure
        .function
        .parameters
        .iter()
        .map(|p| p.name.clone())
        .collect();
    let mut function = closure.function.clone();
    let mut captures = Vec::new();
    let mut references = BTreeMap::new();
    for capture in &closure.captures {
        if !names.insert(capture.name.clone()) {
            return Err(capture.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "closure.capture-list",
                    "capture name is duplicated or conflicts with a parameter"
                ),
            ));
        }
        let binding = outer
            .locals
            .get(&capture.name)
            .cloned()
            .or_else(|| outer.bulk_scope.borrow().locals.get(&capture.name).cloned())
            .ok_or_else(|| {
                capture.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "closure.capture-list",
                        "capture must name a local binding visible here"
                    ),
                )
            })?;
        if capture.by_reference {
            if !binding.mutable {
                return Err(capture.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "closure.capture-list",
                        "reference capture requires a local var or an outer reference capture"
                    ),
                ));
            }
            references.insert(capture.name.clone(), binding.clone());
            outer.ref_captured.borrow_mut().insert(binding.id);
        }
        // `interrupt fn` 型の値は、Suzの側の環境に保持できない（[interrupt.pass]）。
        // `var` の位置の [closure.capture-list] は、名前の位置のこの違反より前なので先に判定する。
        if matches!(binding.ty.leaf(), Type::Interrupt(..)) {
            return Err(capture.name_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "interrupt.pass",
                    "closures cannot capture interrupt fn values"
                ),
            ));
        }
        captures.push(CheckedCapture {
            value: binding.constant.clone().unwrap_or(CheckedExpression {
                proof: 0,
                ty: binding.ty,
                value: Value::Local(binding.id),
            }),
            by_reference: capture.by_reference,
        });
        function.parameters.push(Parameter {
            dimensions: Vec::new(),
            name: capture.name.clone(),
            ty: binding.ty,
            location: capture.location,
        });
    }
    let mut scope = outer.for_closure();
    scope.uncaptured = referenced_outer_names(&closure.function, outer)?;
    scope.bulk_scope = std::rc::Rc::new(std::cell::RefCell::new(super::scope::BulkScope {
        locals: std::collections::BTreeMap::new(),
        next_id: outer.bulk_scope.borrow().next_id.clone(),
    }));
    scope.array_bounds =
        super::arrays::bounds::captures(&captures, closure.function.parameters.len(), outer);
    scope.value_captures = closure
        .captures
        .iter()
        .filter(|c| !c.by_reference)
        .map(|c| c.name.clone())
        .collect();
    let (function, _) = functions::check_with_captures(&function, scope, 0, &references)?;
    for (name, binding) in references {
        if binding.assigned.get() {
            outer.locals[&name].assigned.set(true);
        }
    }
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Function(shape),
        value: Value::Closure(Box::new(CheckedClosure {
            location: closure.function.location,
            function,
            captures,
        })),
    })
}

/// 捕捉漏れの診断に必要な名前だけを本体から引く。外側の束縛数ではなく本体の大きさに比例する。
fn referenced_outer_names(
    function: &crate::ast::Function,
    outer: &Scope,
) -> Result<BTreeSet<String>, Diagnostic> {
    use crate::ast::{
        Expression, ExpressionKind,
        visit::{self, Visitor},
    };
    struct Names<'a> {
        outer: &'a Scope,
        names: BTreeSet<String>,
    }
    impl<'ast> Visitor<'ast> for Names<'_> {
        fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
            if let ExpressionKind::Name(name) | ExpressionKind::Call { name, .. } = &expr.kind
                && (self.outer.locals.contains_key(name)
                    || self.outer.bulk_scope.borrow().locals.contains_key(name)
                    || self.outer.uncaptured.contains(name))
            {
                self.names.insert(name.clone());
            }
            if let ExpressionKind::Closure(closure) = &expr.kind {
                for contract in &closure.function.contracts {
                    self.expression(&contract.condition)?;
                }
            }
            visit::walk_expression(self, expr)
        }
    }
    let mut names = Names {
        outer,
        names: BTreeSet::new(),
    };
    for contract in &function.contracts {
        names.expression(&contract.condition)?;
    }
    names.scope(&function.statements, None)?;
    Ok(names.names)
}
