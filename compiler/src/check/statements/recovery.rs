//! 未確定の定数・値域を使う文があっても、独立した後続の本体を検査する。
//! 失敗した文の途中の状態を残さず、値を決められない束縛は原因の診断を引き継ぐ。

use super::{StatementContext, check_statement};
use crate::{
    Diagnostic,
    ast::{
        Expression, ExpressionKind, Statement,
        visit::{self, Visitor},
    },
};
use std::collections::BTreeSet;

pub(super) fn check(
    input: &[Statement],
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let mut failures = crate::check::failures::Failures::default();
    for statement in input {
        let mut first_line = FirstLine(usize::MAX);
        first_line
            .statement(statement)
            .expect("location collection does not diagnose");
        if first_line.0 != usize::MAX
            && failures.precedes(crate::ast::Location {
                line: first_line.0,
                column: 1,
            })
        {
            break;
        }
        // 有効なプログラムは通常経路を使う。未解決の宣言がある場合だけ検査前を保存する。
        let saved = context.bindings.clone();
        let mark = (
            context.declared.len(),
            context.output.len(),
            *context.next_id,
        );
        if let Err(error) = check_statement(statement, context) {
            *context.bindings = saved;
            context.declared.truncate(mark.0);
            context.output.truncate(mark.1);
            *context.next_id = mark.2;
            poison(statement, context, &error);
            failures.record(error);
        }
    }
    failures.finish()
}

struct FirstLine(usize);
impl Visitor for FirstLine {
    fn expression(&mut self, expression: &Expression) -> Result<(), Diagnostic> {
        self.0 = self.0.min(expression.location.line);
        visit::walk_expression(self, expression)
    }
    fn statement(&mut self, statement: &Statement) -> Result<(), Diagnostic> {
        let location = match statement {
            Statement::Arena { location, .. }
            | Statement::Let { location, .. }
            | Statement::Store { location, .. }
            | Statement::Log { location, .. }
            | Statement::Match { location, .. }
            | Statement::Binding { location, .. }
            | Statement::Assign { location, .. }
            | Statement::Break(location)
            | Statement::Continue(location) => Some(*location),
            Statement::For(for_statement) => Some(for_statement.location),
            Statement::ArrayBulkWrite(bulk) => Some(bulk.location),
            Statement::Ignore(ignore) => Some(ignore.location),
            _ => None,
        };
        if let Some(location) = location {
            self.0 = self.0.min(location.line);
        }
        visit::walk_statement(self, statement)
    }
}

#[derive(Default)]
struct Writes {
    names: BTreeSet<String>,
    shared: bool,
    calls: bool,
    closures: bool,
}

impl Visitor for Writes {
    fn expression(&mut self, expression: &Expression) -> Result<(), Diagnostic> {
        match &expression.kind {
            ExpressionKind::Closure(_) if !self.closures => return Ok(()),
            ExpressionKind::Call { .. } | ExpressionKind::Invoke { .. } => self.calls = true,
            ExpressionKind::MethodCall {
                target, mutable, ..
            } => {
                self.calls = true;
                if *mutable && let Some((name, _)) = crate::check::methods::path(target) {
                    self.names.insert(name.into());
                }
            }
            _ => {}
        }
        visit::walk_expression(self, expression)
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), Diagnostic> {
        match statement {
            Statement::Assign { name, .. } => {
                self.names.insert(name.clone());
            }
            Statement::Store { .. } | Statement::ArrayBulkWrite(_) => self.shared = true,
            _ => {}
        }
        visit::walk_statement(self, statement)
    }
}

/// 型の決まった先行varについて、構文上の再代入が全くなければ後続の値の検査に依存しない。
/// 未検査の書き換えや同名の内側束縛は、再代入の可能性として残し、未確定から違反を作らない。
pub(super) fn independent_unused(
    input: &[Statement],
    scope: &crate::check::scope::Scope,
    declared: &[String],
    error: Diagnostic,
) -> Diagnostic {
    let mut writes = Writes {
        closures: true,
        ..Writes::default()
    };
    writes
        .scope(input, None)
        .expect("write collection does not diagnose");
    let mut first = error;
    for name in declared {
        if let Some(binding) = scope.locals.get(name)
            && binding.mutable
            && !binding.assigned.get()
            && !writes.names.contains(name)
            && (binding.location.line, binding.location.column) < (first.line, first.column)
        {
            first = binding.location.error(
                crate::ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "var.never-reassigned",
                    "var binding '{name}' is never reassigned; declare it with fix"
                ),
            );
        }
    }
    first
}

fn poison(statement: &Statement, context: &mut StatementContext<'_>, error: &Diagnostic) {
    let mut writes = Writes::default();
    writes
        .statement(statement)
        .expect("write collection does not diagnose");
    let scope = &mut context.bindings;
    let mut unavailable = BTreeSet::new();
    if let Statement::Binding {
        name, dimensions, ..
    } = statement
    {
        unavailable.insert(name.clone());
        unavailable.extend(dimensions.iter().map(|dimension| dimension.name.clone()));
    }
    if let Statement::Binding {
        name,
        annotation: Some(annotation),
        location,
        ..
    } = statement
        && let Ok(ty) = scope.resolve_type_at(*annotation, *location)
    {
        std::rc::Rc::make_mut(&mut scope.unavailable_types).insert(name.clone(), ty);
    }
    for (name, binding) in &scope.locals {
        if writes.names.contains(name)
            || ((writes.shared || writes.calls)
                && scope.structs.contains_arena_references(binding.ty))
            || (writes.calls && scope.ref_captured.borrow().contains(&binding.id))
        {
            unavailable.insert(name.clone());
        }
    }
    for name in unavailable {
        if let Some(binding) = scope.locals.remove(&name) {
            std::rc::Rc::make_mut(&mut scope.unavailable_types).insert(name.clone(), binding.ty);
            scope
                .array_bounds
                .facts
                .borrow_mut()
                .forget_local(binding.id);
        }
        std::rc::Rc::make_mut(&mut scope.invalid_constants).insert(name, error.clone());
    }
}
