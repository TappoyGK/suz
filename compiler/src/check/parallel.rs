//! 構造化並行（`parallel`・`spawn`）の検査。子の本体は親の関数の中のブロックとして検査し、
//! 外の束縛の読み書きを子ごとに集めて、共有入力の型と書き込みの排他を確かめる。
//! 主な対象規則: `[parallel.place]`・`[parallel.escape]`・`[parallel.share]`・`[parallel.write]`・
//! `[parallel.order]`。

use super::{
    ir::{CheckedForTarget, CheckedSpawn, CheckedStatement, SpawnCapture},
    scope::Scope,
    statements::{Binding, StatementContext},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Expression, ExpressionKind, FailureHandler, ForStatement, ForTarget, Location, Spawn,
        Statement, Type,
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
    // 違反は [parallel.selection] の検査の順に判定し、最初に見つかったものを報告する。
    if context.bindings.in_cleanup {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "parallel.place",
                "parallel cannot appear inside a defer or errdefer body"
            ),
        ));
    }
    // 1. 子ごとに、脱出・読み書きの集め方・`interrupt fn` 型の束縛の使用。
    let mut accesses = Vec::with_capacity(spawns.len());
    for spawn in spawns {
        escapes(&spawn.body, "a spawn body")?;
        let mut access = Access {
            outer: &context.bindings.locals,
            structs: &context.bindings.structs,
            reads: BTreeMap::new(),
            writes: BTreeMap::new(),
            error: None,
            what: "a spawn",
            visible: None,
        };
        access.scope(&spawn.body, None)?;
        if let Some(error) = access.error {
            return Err(error);
        }
        interrupt_uses(&access.reads, &access.writes, context.bindings, "a spawn")?;
        accesses.push((access.reads, access.writes));
    }
    // 2. 子どうしの読み書きの衝突。
    conflicts(&accesses)?;

    // 3. 子ごとに、外の束縛の共有と、本体の検査。
    let saved_facts = context.bindings.array_bounds.facts.borrow().clone();
    let mut checked = Vec::with_capacity(spawns.len());
    let mut written = BTreeSet::new();
    for (spawn, (reads, writes)) in spawns.iter().zip(&accesses) {
        // 兄弟の子の本体で分かった条件は使わない（[parallel.order]）。
        *context.bindings.array_bounds.facts.borrow_mut() = saved_facts.clone();
        let mut replaced = Vec::new();
        let mut captures = BTreeMap::new();
        for (name, read) in by_first_use(reads, writes) {
            let binding = context.bindings.locals[name.as_str()].clone();
            if binding.constant.is_some() {
                continue;
            }
            captures.insert(binding.id, (binding.ty, binding.ty));
            if writes.contains_key(name.as_str()) {
                written.insert(binding.id);
                // 書き換え可能な実体・原子セル・つまみに届く外のvarは、代入の左辺以外で読めない。
                // 読めると、親の実体を書き換え可能な仮引数へ渡せ、親のセル・つまみを子が使えてしまう。
                if reads.contains_key(name.as_str())
                    && (reaches_writable(binding.ty, context.bindings, &mut BTreeSet::new())
                        || super::atomic::reaches(binding.ty, context.bindings))
                {
                    return Err(reads[name.as_str()].error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "parallel.write",
                            "a spawn that assigns '{name}' cannot also read it, because its value can reach writable data, an atomic cell or a knob"
                        ),
                    ));
                }
                continue;
            }
            share(&name, binding.ty, read, context.bindings)?;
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
        let saved_for_depth = context.bindings.parallel_for_depth.take();
        let saved_loop_depth = std::mem::replace(&mut context.bindings.loop_depth, 0);
        let saved_loop_breaks = context.bindings.array_bounds.loop_breaks.take();
        let result = super::statements::block(&spawn.body, context.bindings, context.next_id, 0);
        *context.bindings.array_bounds.loop_breaks.borrow_mut() = saved_loop_breaks;
        context.bindings.loop_depth = saved_loop_depth;
        context.bindings.parallel_for_depth = saved_for_depth;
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

/// 子の本体が使う外の束縛を、本体の中で最初に現れた位置の順に並べる。位置は、読む・書くの
/// うち前のもの。
fn by_first_use(reads: &Names, writes: &Names) -> Vec<(String, Location)> {
    let mut uses: BTreeMap<&str, Location> = BTreeMap::new();
    for (name, &at) in reads.iter().chain(writes.iter()) {
        uses.entry(name.as_str())
            .and_modify(|first| {
                if (at.line, at.column) < (first.line, first.column) {
                    *first = at;
                }
            })
            .or_insert(at);
    }
    let mut uses: Vec<(String, Location)> = uses
        .into_iter()
        .map(|(name, at)| (name.to_string(), at))
        .collect();
    uses.sort_by_key(|(_, at)| (at.line, at.column));
    uses
}

fn writable_reference(ty: Type) -> bool {
    match ty {
        Type::ArrayRef { mutable, .. } => mutable,
        Type::Pointer { .. } => !ty.is_readonly_pointer(),
        _ => false,
    }
}

/// 共有入力の型（[atomic.parallel]・[parallel.share]）。最外側の書き換え可能な参照は読み取り専用に落とせる。
fn share(name: &str, ty: Type, location: Location, scope: &Scope) -> Result<(), Diagnostic> {
    // 原子セル・つまみに届く束縛は、並行の子へ持ち込めない（[atomic.parallel]）。共有入力の
    // 判定と同じ位置（[parallel.selection] の共有入力の段）で判定する。
    if super::atomic::reaches(ty, scope) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "atomic.parallel",
                "'{name}' cannot be shared with a spawn or a parallel for because it can reach an atomic cell or a knob"
            ),
        ));
    }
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
        | Type::Atomic(_)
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

/// 子の本体が外の `interrupt fn` 型の束縛を読む・書くことは、その値をSuzの側の環境に
/// 保持するので [interrupt.pass] の違反とする。主位置は、本体の中で最初にその名前を
/// 書いた位置。複数あれば、その位置が前のもの。
fn interrupt_uses(
    reads: &Names,
    writes: &Names,
    scope: &Scope,
    what: &str,
) -> Result<(), Diagnostic> {
    for (name, first) in by_first_use(reads, writes) {
        let Some(binding) = scope.locals.get(name.as_str()) else {
            continue;
        };
        if matches!(binding.ty.leaf(), Type::Interrupt(..)) {
            return Err(first.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "interrupt.pass",
                    "'{name}' is an interrupt fn value of the enclosing function and cannot be used in {what}"
                ),
            ));
        }
    }
    Ok(())
}

/// 外の束縛の書き込みは、ほかの子が読みも書きもしないものに限る（[parallel.write]）。
/// 後の子をソースの順にたどり、その子の中で、前の子と衝突する使用のうち位置が前のものを報告する。
fn conflicts(accesses: &[(Names, Names)]) -> Result<(), Diagnostic> {
    for (later, (reads, writes)) in accesses.iter().enumerate() {
        let mut found: Option<(&String, Location)> = None;
        for (earlier_reads, earlier_writes) in &accesses[..later] {
            for (name, &location) in writes {
                if earlier_reads.contains_key(name) || earlier_writes.contains_key(name) {
                    found = earliest(found, (name, location));
                }
            }
            for (name, &location) in reads {
                if earlier_writes.contains_key(name) && !writes.contains_key(name) {
                    found = earliest(found, (name, location));
                }
            }
        }
        if let Some((name, location)) = found {
            return Err(conflict(name, location));
        }
    }
    Ok(())
}

fn earliest<'a>(
    found: Option<(&'a String, Location)>,
    next: (&'a String, Location),
) -> Option<(&'a String, Location)> {
    match found {
        Some(old) if (old.1.line, old.1.column) <= (next.1.line, next.1.column) => Some(old),
        _ => Some(next),
    }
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
    /// 診断で使う、本体の呼び名（`a spawn`・`a parallel for`）。
    what: &'static str,
    /// 歩いているクロージャの中で外の束縛を指せる名前（参照キャプチャーした名前）。クロージャの
    /// 外では `None`。クロージャの中では、値で捕捉した名前はクロージャが保持する値
    /// （[closure.capture-value]）を、仮引数と本体で宣言した名前はクロージャの束縛を指し、
    /// どれも外の束縛ではない。
    visible: Option<Vec<String>>,
}

impl Access<'_> {
    /// 本体の中のこの位置で、名前が指す外の束縛。クロージャの中では、参照キャプチャーした名前だけ。
    fn binding(&self, name: &str) -> Option<&Binding> {
        if let Some(visible) = &self.visible
            && !visible.iter().any(|visible| visible == name)
        {
            return None;
        }
        self.outer.get(name)
    }
    fn outer(&self, name: &str) -> bool {
        self.binding(name).is_some()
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
        let Some(binding) = self.binding(name) else {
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
        let what = self.what;
        self.error = Some(if append {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "text.append-arena",
                    "{what} cannot append to text '{name}' created outside it; use textbuf to copy it"
                ),
            )
        } else {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.write",
                    "{what} cannot write through '{name}' to data shared with the parent"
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
                    && let Some(binding) = self.binding(name)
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
                        self.write(&capture.name, capture.name_location);
                    } else {
                        self.read(&capture.name, capture.name_location);
                    }
                }
                // クロージャの本体から外の束縛に届くのは、参照キャプチャーした名前だけ。値で捕捉した
                // 名前への代入・追記はクロージャが保持する値の書き換え（[closure.capture-value]）で、
                // 仮引数と本体で宣言した名前はクロージャの束縛なので、どれも本体の検査に任せる。
                let visible = closure
                    .captures
                    .iter()
                    .filter(|capture| capture.by_reference && self.outer(&capture.name))
                    .map(|capture| capture.name.clone())
                    .collect();
                let before = self.visible.replace(visible);
                let result = self.scope(&closure.function.statements, None);
                self.visible = before;
                return result;
            }
            _ => {}
        }
        visit::walk_expression(self, expr)
    }
}

/// `spawn` の本体から外へ抜ける `return`・`or return` を探す。
/// break・continue・recoverは、本体の中で開いたループ・error腕の深さで検査する。
fn escapes(body: &[Statement], place: &'static str) -> Result<(), Diagnostic> {
    struct Escapes(&'static str);
    fn escape(location: Location, what: &str, place: &str) -> Diagnostic {
        location.error(
            ErrorKind::InvalidSource,
            if place == "a spawn body" {
                crate::diagnostic!("parallel.escape", "{what} cannot leave {place}")
            } else {
                crate::diagnostic!("parallel.for-escape", "{what} cannot leave {place}")
            },
        )
    }
    impl<'ast> Visitor<'ast> for Escapes {
        fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
            if let Statement::Return(_, keyword) = statement {
                return Err(escape(*keyword, "return", self.0));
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
                return Err(escape(*location, "or return", self.0));
            }
            visit::walk_expression(self, expr)
        }
    }
    Escapes(place).scope(body, None)
}

/// `parallel for x in a { ... }`・`parallel for i, x in a { ... }`（[parallel.for]）。
/// 本体は `spawn` の本体と同じく親の関数の中のブロックとして検査する。対象の配列は担当の要素・行だけを
/// 読み書きでき、本体が読む外の配列とは重ならないことをコンパイル時に証明する（[parallel.for-disjoint]）。
pub(super) fn for_statement(
    location: Location,
    for_stmt: &ForStatement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    // 違反は [parallel.selection] の検査の順に判定し、最初に見つかったものを報告する。
    if context.bindings.in_cleanup {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "parallel.place",
                "parallel cannot appear inside a defer or errdefer body"
            ),
        ));
    }
    let ForTarget::Expression(target_expr) = &for_stmt.target else {
        return Err(for_stmt.loop_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("parallel.for", "parallel for requires an array to iterate"),
        ));
    };
    // 0. 対象の形。対象の式の型が決まり、配列でない（text・nil 許容の配列など）なら
    // [parallel.for]。対象の式の検査の違反は、7 の対象の式と本体の検査で報告する。
    if super::ranges::check_references(target_expr, context.bindings).is_ok()
        && let Ok(value) = super::expression::expression(target_expr, None, context.bindings)
        && (value.ty.array_id().is_none() || value.ty.is_nilable())
    {
        return Err(for_stmt.loop_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("parallel.for", "parallel for requires an array to iterate"),
        ));
    }
    // 1. 脱出。
    escapes(&for_stmt.body, "a parallel for")?;
    // 2. 担当の要素。
    let target_name = match &target_expr.kind {
        ExpressionKind::Name(name) if context.bindings.locals.contains_key(name.as_str()) => {
            Some(name.clone())
        }
        _ => None,
    };
    let index_name = for_stmt
        .index
        .as_ref()
        .map(|(name, _)| name.clone())
        .filter(|name| name != "_");
    let mut target_used = false;
    if let Some(name) = &target_name {
        let mut owned = Owned {
            name,
            index: index_name.as_deref(),
            used: false,
        };
        owned.scope(&for_stmt.body, None)?;
        target_used = owned.used;
    }
    // 3. 読み書きの集め方と、親の実体の書き換え。
    let mut outer = context.bindings.locals.clone();
    if let Some(name) = &target_name {
        outer.remove(name.as_str());
    }
    let mut access = Access {
        outer: &outer,
        structs: &context.bindings.structs,
        reads: BTreeMap::new(),
        writes: BTreeMap::new(),
        error: None,
        what: "a parallel for",
        visible: None,
    };
    access.scope(&for_stmt.body, None)?;
    if let Some(error) = access.error {
        return Err(error);
    }
    // 4. `interrupt fn` 型の束縛の使用。
    interrupt_uses(
        &access.reads,
        &access.writes,
        context.bindings,
        "a parallel for",
    )?;
    // 5. 外で宣言した `var` への代入。主位置は、位置がいちばん前の代入（[parallel.for-write]）。
    // 値の仮引数・`fix` への代入は、7 の本体の検査の [fn.parameter]・[var.fix-assign] にする。
    if let Some((name, location)) = access
        .writes
        .iter()
        .filter(|(name, _)| outer.get(name.as_str()).is_some_and(|b| b.mutable))
        .min_by_key(|(_, location)| (location.line, location.column))
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "parallel.for-write",
                "a parallel for cannot assign '{name}' declared outside it"
            ),
        ));
    }

    // 6. 外の束縛ごとに（最初に現れた位置の順）、共有と入力の配列。
    let saved_facts = context.bindings.array_bounds.facts.borrow().clone();
    let mut replaced = Vec::new();
    let mut captures = BTreeMap::new();
    let mut inputs = Vec::new();
    if let Some(name) = &target_name
        && target_used
    {
        let binding = &context.bindings.locals[name.as_str()];
        captures.insert(binding.id, (binding.ty, binding.ty));
    }
    for (name, read) in by_first_use(&access.reads, &BTreeMap::new()) {
        let binding = context.bindings.locals[name.as_str()].clone();
        if binding.constant.is_some() {
            continue;
        }
        captures.insert(binding.id, (binding.ty, binding.ty));
        share(&name, binding.ty, read, context.bindings)?;
        match binding.ty {
            Type::ArrayRef { nilable: false, .. } => inputs.push((name.clone(), read)),
            ty if reaches_array(ty, context.bindings, &mut BTreeSet::new()) => {
                return Err(read.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "parallel.for-input",
                        "a parallel for cannot read arrays through '{name}'; take each array into a fix name before the loop"
                    ),
                ));
            }
            _ => {}
        }
        if writable_reference(binding.ty) {
            let readonly = match binding.ty {
                Type::ArrayRef { id, nilable, .. } => Type::ArrayRef {
                    id,
                    mutable: false,
                    nilable,
                },
                ty => ty.with_readonly(true),
            };
            let mut alias = binding.clone();
            alias.ty = readonly;
            captures.insert(binding.id, (binding.ty, readonly));
            replaced.push((name.clone(), binding));
            context.bindings.locals.insert(name.clone(), alias);
        }
    }
    // 7. 本体の検査（対象の式を含む）。
    let saved_recovery = context.bindings.recovery.take();
    let saved_cleanups = std::mem::take(&mut context.bindings.cleanups);
    let saved_spawn = std::mem::replace(&mut context.bindings.in_spawn, true);
    let saved_for_depth = context.bindings.parallel_for_depth.replace(1);
    let saved_loop_depth = std::mem::replace(&mut context.bindings.loop_depth, 0);
    let saved_loop_breaks = context.bindings.array_bounds.loop_breaks.take();
    let plain = [Statement::For(Box::new(for_stmt.clone()))];
    context.bindings.parallel_for_location = Some(for_stmt.loop_location);
    let result = super::statements::block(&plain, context.bindings, context.next_id, 0);
    context.bindings.parallel_for_location = None;
    *context.bindings.array_bounds.loop_breaks.borrow_mut() = saved_loop_breaks;
    context.bindings.loop_depth = saved_loop_depth;
    context.bindings.parallel_for_depth = saved_for_depth;
    context.bindings.in_spawn = saved_spawn;
    context.bindings.cleanups = saved_cleanups;
    context.bindings.recovery = saved_recovery;
    for (name, binding) in replaced {
        context.bindings.locals.insert(name, binding);
    }
    let mut statements = result?;
    let Some(CheckedStatement::For(checked)) = statements.pop() else {
        unreachable!("for 文の検査結果")
    };
    context.output.extend(statements);
    let CheckedForTarget::Array(target) = &checked.target else {
        return Err(for_stmt.loop_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("parallel.for", "parallel for requires an array to iterate"),
        ));
    };
    // 8. 要素の型。
    let element = target
        .ty
        .array_id()
        .map(|id| context.bindings.structs.arrays.borrow().get(id).element);
    if let Some(element) = element
        && reaches_writable(element, context.bindings, &mut BTreeSet::new())
    {
        return Err(target_expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "parallel.for-element",
                "the elements of a parallel for array must not contain writable references or non-static fn values"
            ),
        ));
    }
    // 9. 書き込む配列と入力の配列の重なり。
    *context.bindings.array_bounds.facts.borrow_mut() = saved_facts.clone();
    if target.ty.is_writable_array() {
        for (name, read) in &inputs {
            let input = super::expression::expression(
                &Expression {
                    kind: ExpressionKind::Name(name.clone()),
                    location: *read,
                    height: 0,
                },
                None,
                context.bindings,
            )?;
            if !super::disjoint::proves(target, &input, context.bindings) {
                return Err(disjoint_violation(name, *read));
            }
        }
    }
    // 反復が書き込みうる配列の要素と共有参照先の条件を忘れる。
    {
        let mut facts = context.bindings.array_bounds.facts.borrow_mut();
        *facts = saved_facts;
        facts.forget_shared();
    }
    context.output.push(CheckedStatement::ParallelFor {
        location,
        body: checked,
        captures: captures
            .into_iter()
            .map(|(id, (outer, inner))| SpawnCapture { id, outer, inner })
            .collect(),
    });
    Ok(())
}

fn disjoint_violation(name: &str, read: Location) -> Diagnostic {
    read.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "parallel.for-disjoint",
            "cannot prove that '{name}' does not overlap the array written by this parallel for"
        ),
    )
}

/// 配列へ届く型か（構造体のフィールド・参照の先を含む）。
fn reaches_array(ty: Type, scope: &Scope, seen: &mut BTreeSet<usize>) -> bool {
    match ty {
        Type::ArrayRef { .. } | Type::Array(_) => true,
        Type::Pointer { .. } => reaches_array(ty.pointee().unwrap_or(Type::Void), scope, seen),
        Type::Struct(id) => {
            if !seen.insert(id) {
                return false;
            }
            let fields: Vec<Type> = scope.structs.get(id).fields.iter().map(|f| f.ty).collect();
            fields.into_iter().any(|f| reaches_array(f, scope, seen))
        }
        _ => false,
    }
}

/// `parallel for` の対象の名前は、担当の要素・行（`a.[i]`・`a#[i]`）と `len a` にだけ書ける
/// （[parallel.for-owned]）。
struct Owned<'a> {
    name: &'a str,
    index: Option<&'a str>,
    used: bool,
}

impl Owned<'_> {
    fn error(&self, location: Location) -> Diagnostic {
        let name = self.name;
        match self.index {
            Some(index) => location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.for-owned",
                    "inside this parallel for, '{name}' can be used only as {name}.[{index}] or {name}#[{index}]"
                ),
            ),
            None => location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.for-owned",
                    "inside this parallel for, '{name}' cannot be used; iterate with an index to access the element"
                ),
            ),
        }
    }
}

impl<'ast> Visitor<'ast> for Owned<'_> {
    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
        if let Statement::Assign { name, location, .. } = statement
            && name == self.name
        {
            return Err(self.error(*location));
        }
        visit::walk_statement(self, statement)
    }
    fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
        match &expr.kind {
            ExpressionKind::Slice {
                target,
                start: Some(start),
                end: None,
                index: true,
                fallback,
                ..
            } if matches!(&target.kind, ExpressionKind::Name(n) if n == self.name) => {
                if matches!(&start.kind, ExpressionKind::Name(i) if Some(i.as_str()) == self.index)
                {
                    self.used = true;
                    // 対象の名前の外の部分（失敗時の扱い）だけを調べる。
                    return visit::walk_handler(self, fallback);
                }
                Err(self.error(target.location))
            }
            ExpressionKind::Len(target) if matches!(&target.kind, ExpressionKind::Name(n) if n == self.name) =>
            {
                self.used = true;
                Ok(())
            }
            ExpressionKind::Name(name) | ExpressionKind::Call { name, .. } if name == self.name => {
                Err(self.error(expr.location))
            }
            ExpressionKind::Closure(closure) => {
                if let Some(capture) = closure.captures.iter().find(|c| c.name == self.name) {
                    return Err(self.error(capture.name_location));
                }
                visit::walk_expression(self, expr)
            }
            _ => visit::walk_expression(self, expr),
        }
    }
}
