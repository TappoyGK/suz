//! 構造化並行（`parallel`・`spawn`）の検査。子の本体は親の関数の中のブロックとして検査し、
//! 外の束縛の読み書きを子ごとに集めて、共有入力の型と書き込みの排他を確かめる。
//! 主な対象規則: `[parallel.place]`・`[parallel.escape]`・`[parallel.share]`・`[parallel.write]`・
//! `[parallel.order]`。

use super::{
    ir::{CheckedSpawn, CheckedStatement, SpawnCapture},
    scope::Scope,
    statements::{Binding, StatementContext},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Expression, ExpressionKind, FailureHandler, Location, Spawn, Statement, Type,
        visit::{self, Visitor},
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// 外の束縛の名前と、本体で最初に現れた位置。
type Names = BTreeMap<String, Location>;

pub(super) fn statement(
    location: Location,
    spawns: &[Spawn],
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    if context.bindings.in_cleanup {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "parallel.place",
                "parallel cannot appear inside a defer or errdefer body"
            ),
        ));
    }
    let mut accesses = Vec::with_capacity(spawns.len());
    for spawn in spawns {
        escapes(&spawn.body)?;
        let mut access = Access {
            outer: &context.bindings.locals,
            structs: &context.bindings.structs,
            reads: BTreeMap::new(),
            writes: BTreeMap::new(),
            error: None,
        };
        access.scope(&spawn.body, None)?;
        if let Some(error) = access.error {
            return Err(error);
        }
        accesses.push((access.reads, access.writes));
    }
    conflicts(&accesses)?;

    let saved_facts = context.bindings.array_bounds.facts.borrow().clone();
    let mut checked = Vec::with_capacity(spawns.len());
    let mut written = BTreeSet::new();
    for (spawn, (reads, writes)) in spawns.iter().zip(&accesses) {
        // 兄弟の子の本体で分かった条件は使わない（[parallel.order]）。
        *context.bindings.array_bounds.facts.borrow_mut() = saved_facts.clone();
        let mut replaced = Vec::new();
        let mut captures = BTreeMap::new();
        for (name, &read) in reads.iter().chain(writes.iter()) {
            let binding = context.bindings.locals[name.as_str()].clone();
            if binding.constant.is_some() {
                continue;
            }
            captures.insert(binding.id, (binding.ty, binding.ty));
            if writes.contains_key(name) {
                written.insert(binding.id);
                // 書き換え可能な実体に届く外のvarは、代入の左辺以外で読めない。
                // 読めると、親の実体を書き換え可能な仮引数へ渡せてしまう。
                if reads.contains_key(name)
                    && reaches_writable(binding.ty, context.bindings, &mut BTreeSet::new())
                {
                    return Err(reads[name].error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "parallel.write",
                            "a spawn that assigns '{name}' cannot also read it, because its value can reach writable data"
                        ),
                    ));
                }
                continue;
            }
            share(name, binding.ty, read, context.bindings)?;
            if writable_reference(binding.ty) {
                // 子の中では読み取り専用の参照として扱う（[parallel.share]）。
                let readonly = match binding.ty {
                    Type::ArrayRef { id, nilable, .. } => Type::ArrayRef {
                        id,
                        mutable: false,
                        nilable,
                    },
                    ty => ty.with_readonly(true),
                };
                // 同じ束縛のまま型だけを替え、親で分かった条件（配列の長さなど）を引き継ぐ。
                let mut alias = binding.clone();
                alias.ty = readonly;
                captures.insert(binding.id, (binding.ty, readonly));
                replaced.push((name.clone(), binding));
                context.bindings.locals.insert(name.clone(), alias);
            }
        }
        let saved_recovery = context.bindings.recovery.take();
        let saved_cleanups = std::mem::take(&mut context.bindings.cleanups);
        let saved_spawn = std::mem::replace(&mut context.bindings.in_spawn, true);
        let saved_loop_depth = std::mem::replace(&mut context.bindings.loop_depth, 0);
        let saved_loop_breaks = context.bindings.array_bounds.loop_breaks.take();
        let result = super::statements::block(&spawn.body, context.bindings, context.next_id, 0);
        *context.bindings.array_bounds.loop_breaks.borrow_mut() = saved_loop_breaks;
        context.bindings.loop_depth = saved_loop_depth;
        context.bindings.in_spawn = saved_spawn;
        context.bindings.cleanups = saved_cleanups;
        context.bindings.recovery = saved_recovery;
        for (name, binding) in replaced {
            context.bindings.locals.insert(name, binding);
        }
        checked.push(CheckedSpawn {
            statements: result?,
            captures: captures
                .into_iter()
                .map(|(id, (outer, inner))| SpawnCapture { id, outer, inner })
                .collect(),
        });
    }
    // 子が書き込みうる外のvarと共有参照先の条件を忘れる。
    {
        let mut facts = context.bindings.array_bounds.facts.borrow_mut();
        *facts = saved_facts;
        facts.forget_shared();
        facts.forget_locals(&written);
    }
    context.output.push(CheckedStatement::Parallel {
        location,
        spawns: checked,
    });
    Ok(())
}

fn writable_reference(ty: Type) -> bool {
    match ty {
        Type::ArrayRef { mutable, .. } => mutable,
        Type::Pointer { .. } => !ty.is_readonly_pointer(),
        _ => false,
    }
}

/// 共有入力の型（[parallel.share]）。最外側の書き換え可能な参照は読み取り専用に落とせる。
fn share(name: &str, ty: Type, location: Location, scope: &Scope) -> Result<(), Diagnostic> {
    let inner = match ty {
        Type::ArrayRef { id, .. } => scope.structs.arrays.borrow().get(id).element,
        Type::Pointer { .. } => ty.pointee().unwrap_or(Type::Void),
        _ => ty,
    };
    let mut seen = BTreeSet::new();
    let shareable = if ty.is_reference() {
        !reaches_writable(inner, scope, &mut seen)
    } else {
        !reaches_writable(ty, scope, &mut seen)
    };
    if shareable {
        return Ok(());
    }
    Err(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "parallel.share",
            "'{name}' cannot be shared with a spawn because it can reach writable data or a non-static fn value"
        ),
    ))
}

/// 書き換え可能な参照、`static` でない関数値、具体的な型が定まらない値に届くか。
fn reaches_writable(ty: Type, scope: &Scope, seen: &mut BTreeSet<usize>) -> bool {
    match ty {
        Type::Pointer { .. } => {
            !ty.is_readonly_pointer()
                || reaches_writable(ty.pointee().unwrap_or(Type::Void), scope, seen)
        }
        Type::ArrayRef { id, mutable, .. } => {
            let element = scope.structs.arrays.borrow().get(id).element;
            mutable || reaches_writable(element, scope, seen)
        }
        Type::Array(id) => {
            let element = scope.structs.arrays.borrow().get(id).element;
            reaches_writable(element, scope, seen)
        }
        Type::Struct(id) => {
            if !seen.insert(id) {
                return false;
            }
            let fields: Vec<Type> = scope.structs.get(id).fields.iter().map(|f| f.ty).collect();
            fields.into_iter().any(|f| reaches_writable(f, scope, seen))
        }
        Type::Function(_)
        | Type::CPointer
        | Type::Parameter(_)
        | Type::Application(_)
        | Type::StaticOf(_)
        | Type::StaticShape(_)
        | Type::Shape(_)
        | Type::GenericInt
        | Type::GenericFloat
        | Type::Numeric(_)
        | Type::Unresolved => true,
        _ => false,
    }
}

/// 外の束縛の書き込みは、ほかの子が読みも書きもしないものに限る（[parallel.write]）。
fn conflicts(accesses: &[(Names, Names)]) -> Result<(), Diagnostic> {
    let mut failures = super::failures::Failures::default();
    for (later, (reads, writes)) in accesses.iter().enumerate() {
        for (earlier_reads, earlier_writes) in &accesses[..later] {
            for (name, location) in writes {
                if earlier_reads.contains_key(name) || earlier_writes.contains_key(name) {
                    failures.record(conflict(name, *location));
                }
            }
            for (name, location) in reads {
                if earlier_writes.contains_key(name) && !writes.contains_key(name) {
                    failures.record(conflict(name, *location));
                }
            }
        }
    }
    failures.finish()
}

fn conflict(name: &str, location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "parallel.write",
            "'{name}' is written by one spawn and used by another spawn of the same parallel"
        ),
    )
}

/// 子の本体が読む・書く外の束縛を集める。最初の位置を主位置にする。
struct Access<'a> {
    outer: &'a BTreeMap<String, Binding>,
    structs: &'a super::type_parameters::structs::Structs,
    reads: BTreeMap<String, Location>,
    writes: BTreeMap<String, Location>,
    error: Option<Diagnostic>,
}

impl Access<'_> {
    fn outer(&self, name: &str) -> bool {
        self.outer.contains_key(name)
    }
    fn read(&mut self, name: &str, location: Location) {
        if self.outer(name) {
            self.reads.entry(name.to_owned()).or_insert(location);
        }
    }
    fn write(&mut self, name: &str, location: Location) {
        if self.outer(name) {
            self.writes.entry(name.to_owned()).or_insert(location);
        }
    }
    /// `name.f.g = v` の代入。途中で参照を通るなら、外の束縛が指す実体の書き換えになる。
    fn assign(&mut self, name: &str, fields: &[String], location: Location) {
        let Some(binding) = self.outer.get(name) else {
            return;
        };
        let mut ty = binding.ty;
        for field in fields {
            if ty.is_reference() {
                self.entity(
                    &Expression {
                        kind: ExpressionKind::Name(name.to_owned()),
                        location,
                        height: 0,
                    },
                    location,
                    false,
                );
                return;
            }
            let Type::Struct(id) = ty else {
                break;
            };
            let Some(next) = self
                .structs
                .get(id)
                .fields
                .iter()
                .find(|f| &f.name == field)
                .map(|f| f.ty)
            else {
                break;
            };
            ty = next;
        }
        self.write(name, location);
    }
    /// 外の束縛が指す実体の書き換え。
    fn entity(&mut self, target: &Expression, location: Location, append: bool) {
        let Some(name) = root(target) else {
            return;
        };
        if !self.outer(name) || self.error.is_some() {
            return;
        }
        self.error = Some(if append {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "text.append-arena",
                    "a spawn cannot append to text '{name}' created outside it; use textbuf to copy it"
                ),
            )
        } else {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.write",
                    "a spawn cannot write through '{name}' to data shared with the parent"
                ),
            )
        });
    }
}

fn root(expr: &Expression) -> Option<&str> {
    match &expr.kind {
        ExpressionKind::Name(name) => Some(name),
        ExpressionKind::Field { target, .. }
        | ExpressionKind::Slice { target, .. }
        | ExpressionKind::MultiIndex { target, .. }
        | ExpressionKind::Receiver { target, .. }
        | ExpressionKind::Deref(target)
        | ExpressionKind::Group(target) => root(target),
        _ => None,
    }
}

impl<'ast> Visitor<'ast> for Access<'_> {
    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
        match statement {
            Statement::Assign {
                name,
                fields,
                location,
                ..
            } => self.assign(name, fields, *location),
            Statement::Store {
                target, location, ..
            } => self.entity(target, *location, false),
            Statement::ArrayBulkWrite(bulk) => self.entity(&bulk.target, bulk.location, false),
            _ => {}
        }
        visit::walk_statement(self, statement)
    }
    fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
        match &expr.kind {
            ExpressionKind::Name(name) | ExpressionKind::Call { name, .. } => {
                self.read(name, expr.location);
            }
            ExpressionKind::TextAppend { left, .. } => self.entity(left, expr.location, true),
            ExpressionKind::MethodCall {
                target,
                mutable: true,
                ..
            } => {
                if let Some(name) = root(target)
                    && let Some(binding) = self.outer.get(name)
                {
                    if binding.ty.is_reference() {
                        self.entity(target, expr.location, false);
                    } else {
                        self.write(name, expr.location);
                    }
                }
            }
            ExpressionKind::Closure(closure) => {
                for capture in &closure.captures {
                    if capture.by_reference {
                        self.write(&capture.name, capture.location);
                    } else {
                        self.read(&capture.name, capture.location);
                    }
                }
            }
            _ => {}
        }
        visit::walk_expression(self, expr)
    }
}

/// `spawn` の本体から外へ抜ける `return`・`or return` を探す。
/// break・continue・recoverは、本体の中で開いたループ・error腕の深さで検査する。
fn escapes(body: &[Statement]) -> Result<(), Diagnostic> {
    struct Escapes;
    fn escape(location: Location, what: &str) -> Diagnostic {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("parallel.escape", "{what} cannot leave a spawn body"),
        )
    }
    impl<'ast> Visitor<'ast> for Escapes {
        fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
            if let Statement::Return(_, keyword) = statement {
                return Err(escape(*keyword, "return"));
            }
            visit::walk_statement(self, statement)
        }
        fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
            if matches!(expr.kind, ExpressionKind::Closure(_)) {
                return Ok(()); // クロージャー自身のreturnは、その関数に属する。
            }
            let fallback = match &expr.kind {
                ExpressionKind::ArithmeticHandler { fallback, .. }
                | ExpressionKind::Cast { fallback, .. }
                | ExpressionKind::Slice { fallback, .. }
                | ExpressionKind::MultiIndex { fallback, .. } => fallback.as_ref(),
                ExpressionKind::ArrayReduction(reduction) => reduction.fallback.as_ref(),
                _ => None,
            };
            if let Some(FailureHandler::Return { location, .. }) = fallback {
                return Err(escape(*location, "or return"));
            }
            visit::walk_expression(self, expr)
        }
    }
    Escapes.scope(body, None)
}
