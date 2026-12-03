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
        let mut writes = Writes::default();
        writes
            .statement(statement)
            .expect("write collection does not diagnose");
        let mut saved_bindings: Vec<_> = writes
            .names
            .iter()
            .filter_map(|name| {
                context
                    .bindings
                    .locals
                    .get(name)
                    .map(|binding| (name.clone(), binding.clone(), binding.assigned.get()))
            })
            .collect();
        if writes.calls || writes.shared {
            saved_bindings.extend(
                context
                    .bindings
                    .locals
                    .iter()
                    .filter(|(name, binding)| {
                        !writes.names.contains(*name)
                            && (context
                                .bindings
                                .structs
                                .contains_arena_references(binding.ty)
                                || (writes.calls
                                    && context
                                        .bindings
                                        .ref_captured
                                        .borrow()
                                        .contains(&binding.id)))
                    })
                    .map(|(name, binding)| (name.clone(), binding.clone(), binding.assigned.get())),
            );
        }
        // ローカル表は複製せず、変更対象だけを保存する。条件集合は永続データ構造を
        // 共有して退避し、失敗した文が追加した範囲保証を後続へ持ち越さない。
        let bounds = save_bounds(context.bindings, &saved_bindings);
        let invalid = context.bindings.invalid_constants.clone();
        let unavailable = context.bindings.unavailable_types.clone();
        let mark = (
            context.declared.len(),
            context.output.len(),
            *context.next_id,
        );
        if let Err(error) = check_statement(statement, context) {
            let bounds_state = &mut context.bindings.array_bounds;
            // 新しい束縛と、書き換えた既存束縛に属する寸法情報だけを戻す。
            bounds_state.arrays.split_off(&mark.2);
            bounds_state.names.split_off(&mark.2);
            bounds_state.loops.split_off(&mark.2);
            for (_, binding, _) in &saved_bindings {
                bounds_state.arrays.remove(&binding.id);
                bounds_state.names.remove(&binding.id);
                bounds_state.loops.remove(&binding.id);
            }
            bounds_state.arrays.extend(bounds.arrays);
            bounds_state.names.extend(bounds.names);
            bounds_state.loops.extend(bounds.loops);
            bounds_state.facts = bounds.facts;
            bounds_state.loop_breaks = bounds.loop_breaks;
            let mut locals = std::mem::take(&mut context.bindings.locals);
            // for の一時束縛も、途中で失敗したときは同じ ID 境界で除く。
            locals.retain(|_, binding| binding.id < mark.2);
            for (name, binding, assigned) in saved_bindings {
                binding.assigned.set(assigned);
                locals.insert(name, binding);
            }
            context.bindings.invalid_constants = invalid;
            context.bindings.unavailable_types = unavailable;
            context.bindings.locals = locals;
            context.declared.truncate(mark.0);
            context.output.truncate(mark.1);
            *context.next_id = mark.2;
            poison(statement, context, &error, writes);
            failures.record(error);
        }
    }
    failures.finish()
}

fn save_bounds(
    scope: &crate::check::scope::Scope,
    bindings: &[(String, super::Binding, bool)],
) -> crate::check::arrays::bounds::State {
    let state = &scope.array_bounds;
    let mut saved = crate::check::arrays::bounds::State {
        facts: state.facts.clone(),
        loop_breaks: state.loop_breaks.clone(),
        ..Default::default()
    };
    for (_, binding, _) in bindings {
        let id = binding.id;
        if let Some(value) = state.arrays.get(&id) {
            saved.arrays.insert(id, value.clone());
        }
        if let Some(value) = state.names.get(&id) {
            saved.names.insert(id, *value);
        }
        if let Some(value) = state.loops.get(&id) {
            saved.loops.insert(id, value.clone());
        }
    }
    saved
}

struct FirstLine(usize);
impl<'ast> Visitor<'ast> for FirstLine {
    fn expression(&mut self, expression: &'ast Expression) -> Result<(), Diagnostic> {
        self.0 = self.0.min(expression.location.line);
        visit::walk_expression(self, expression)
    }
    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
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

impl<'ast> Visitor<'ast> for Writes {
    fn expression(&mut self, expression: &'ast Expression) -> Result<(), Diagnostic> {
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

    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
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

fn poison(
    statement: &Statement,
    context: &mut StatementContext<'_>,
    error: &Diagnostic,
    writes: Writes,
) {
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
