//! 文を順に検査し、束縛・代入・分岐・反復のIRを作る。スコープ内の再代入や制御移動の条件を確認する。
//!
//! 利用元: [`crate::check::functions`]、[`crate::check::expression`] のブロック検査。
//! 主な対象規則: `[char.for-type]`、`[const.decl]`、`[decl.duplicate]`、`[decl.local-scope]`、`[decl.shadowing]`、`[fn.parameter]`。

use super::{
    control::lower_return_handler,
    expression::expression,
    ir::{CheckedExpression, CheckedStatement},
};
use crate::check::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Location, Statement, Type},
};

mod recovery;

#[derive(Clone)]
pub(super) struct Binding {
    pub(super) constant: Option<CheckedExpression>,
    pub(super) id: usize,
    pub(super) ty: Type,
    pub(super) mutable: bool,
    pub(super) parameter: bool,
    pub(super) loop_variable: bool,
    pub(super) assigned: std::cell::Cell<bool>,
    pub(super) location: Location,
}

impl Binding {
    // 型のヒント取得では、IRを出力せず代入状態も調べない。
    pub(super) fn hint(ty: Type, location: Location) -> Self {
        Self::local(0, ty, false, false, location)
    }

    pub(super) fn local(
        id: usize,
        ty: Type,
        mutable: bool,
        loop_variable: bool,
        location: Location,
    ) -> Self {
        Self {
            constant: None,
            id,
            ty,
            mutable,
            parameter: false,
            loop_variable,
            assigned: Default::default(),
            location,
        }
    }
}

pub(super) fn block(
    input: &[Statement],
    bindings: &mut Scope,
    next_id: &mut usize,
    loop_depth: usize,
) -> Result<Vec<CheckedStatement>, Diagnostic> {
    block_with_bindings(input, bindings, next_id, loop_depth, Vec::new())
}

pub(super) fn block_with_bindings(
    input: &[Statement],
    bindings: &mut Scope,
    next_id: &mut usize,
    loop_depth: usize,
    mut declared: Vec<String>,
) -> Result<Vec<CheckedStatement>, Diagnostic> {
    let statements = match check_statements(input, bindings, next_id, loop_depth, &mut declared) {
        Ok(statements) => statements,
        Err(error) => {
            return Err(recovery::independent_unused(
                input, bindings, &declared, error,
            ));
        }
    };
    finish_scope(bindings, declared)?;
    Ok(statements)
}

pub(super) fn check_statements(
    input: &[Statement],
    bindings: &mut Scope,
    next_id: &mut usize,
    loop_depth: usize,
    declared: &mut Vec<String>,
) -> Result<Vec<CheckedStatement>, Diagnostic> {
    let mut context = StatementContext {
        bindings,
        next_id,
        loop_depth,
        declared,
        output: Vec::new(),
    };
    let saved_loop = context.bindings.loop_depth;
    let cleanups = context.bindings.cleanups.len();
    context.bindings.loop_depth = loop_depth;
    let result = if context.bindings.invalid_constants.is_empty()
        && context.bindings.invalid_ranges.is_empty()
    {
        input
            .iter()
            .try_for_each(|statement| check_statement(statement, &mut context))
    } else {
        recovery::check(input, &mut context)
    };
    context.bindings.loop_depth = saved_loop;
    if result.is_ok() {
        // ブロックの終わりへ到達した場合は、このブロックのdeferを実行した後の状態にする。
        super::cleanup::forget_writes(context.bindings, cleanups, false);
    }
    context.bindings.cleanups.truncate(cleanups);
    result?;
    Ok(context.output)
}

/// 文の本体の段階の違反を記録して後続の独立した文の検査を続け、検査できた文と最初の
/// 違反を返す。セルの値の値ブロックで、末尾の `matchexpr type` の腕を選んでから違反を
/// 位置の順で比べるために使う（[diagnostic.independent]）。
pub(super) fn check_statements_recovering(
    input: &[Statement],
    bindings: &mut Scope,
    next_id: &mut usize,
    declared: &mut Vec<String>,
) -> (Vec<CheckedStatement>, Result<(), Diagnostic>) {
    let mut context = StatementContext {
        bindings,
        next_id,
        loop_depth: 0,
        declared,
        output: Vec::new(),
    };
    let saved_loop = context.bindings.loop_depth;
    let cleanups = context.bindings.cleanups.len();
    context.bindings.loop_depth = 0;
    let result = recovery::check_with(input, &mut context, true);
    context.bindings.loop_depth = saved_loop;
    if result.is_ok() {
        super::cleanup::forget_writes(context.bindings, cleanups, false);
    }
    context.bindings.cleanups.truncate(cleanups);
    (context.output, result)
}

pub(super) struct StatementContext<'a> {
    pub(super) bindings: &'a mut Scope,
    pub(super) next_id: &'a mut usize,
    pub(super) loop_depth: usize,
    pub(super) declared: &'a mut Vec<String>,
    pub(super) output: Vec<CheckedStatement>,
}

fn check_statement(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let first = context.bindings.array_bounds.values.next_value.get();
    check_statement_inner(statement, context)?;
    let last = context.bindings.array_bounds.values.next_value.get();
    let mut facts = context.bindings.array_bounds.facts.borrow_mut();
    // 文の結果を束縛へ移した後は評価用の仮名を消す。外側の式が取得済みの値は残す。
    for value in (first..last).rev() {
        facts.forget_value(usize::MAX - 1 - value);
        context
            .bindings
            .array_bounds
            .values
            .fallback_paths
            .borrow_mut()
            .remove(&(usize::MAX - 1 - value));
    }
    Ok(())
}

fn check_statement_inner(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    #[cfg(test)]
    super::generic::work();
    match statement {
        Statement::Arena { .. } | Statement::Let { .. } | Statement::Store { .. } => {
            super::arena::statement(statement, context)?
        }
        Statement::ArrayBulkWrite(bulk) => super::arrays::bulk::check(bulk, context)?,
        Statement::BinaryLet(binary) => super::binary::statement(binary, context)?,
        Statement::Defer { .. } => super::cleanup::statement(statement, context)?,
        Statement::Parallel { location, spawns } => {
            super::parallel::statement(*location, spawns, context)?
        }
        Statement::ParallelFor { location, body } => {
            context.bindings.program_loops_used.set(true);
            super::parallel::for_statement(*location, body, context)?
        }
        Statement::Recover(value, keyword) => {
            if context.bindings.recovery.is_none()
                && context.bindings.in_spawn
                && !context.bindings.in_cleanup
            {
                // `parallel for` の本体では spawn と区別して報告する（[parallel.for-escape]）。
                return Err(keyword.error(
                    ErrorKind::InvalidSource,
                    if context.bindings.parallel_for_depth.is_some() {
                        crate::diagnostic!(
                            "parallel.for-escape",
                            "recover cannot leave a parallel for"
                        )
                    } else {
                        crate::diagnostic!("parallel.escape", "recover cannot leave a spawn body")
                    },
                ));
            }
            if context.bindings.recovery.is_none() && context.bindings.in_cleanup {
                return Err(keyword.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "defer.escape",
                        "recover cannot leave a defer or errdefer body"
                    ),
                ));
            }
            let Some(ty) = context.bindings.recovery.filter(|ty| *ty != Type::Void) else {
                return Err(value.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "err.recover",
                        "recover requires a non-void error block arm"
                    ),
                ));
            };
            let value = super::expression::coerced(value, Some(ty), context.bindings)?;
            super::cleanup::forget_writes(context.bindings, 0, false);
            context.output.push(CheckedStatement::Recover(value));
        }
        Statement::Ignore(ignore) => {
            let location = ignore.location;
            if context.bindings.recovery != Some(Type::Void) {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "err.or-ignore",
                        "ignore statements require a void error arm"
                    ),
                ));
            }
            context
                .output
                .push(CheckedStatement::Ignore(ignore.clone()));
        }

        Statement::Fail(value, _) => {
            context
                .output
                .push(CheckedStatement::Fail(super::errors::fail(
                    value,
                    context.bindings,
                )?))
        }
        Statement::Log {
            body,
            location,
            level,
        } => {
            // 除外ログだけが使うsymbol定数を、プログラム全体の起動時登録へ漏らさない。
            // 型・警告・寿命の検査は通常どおり行い、定数の登録先だけを分ける。
            let texts = &context.bindings.outputs.constant_texts;
            let outer_texts = std::mem::take(&mut *texts.borrow_mut());
            let checked = super::text::output(body, context.bindings);
            // 検査失敗時も外側の登録先を戻す。束縛表を複製せず、式の代入効果を維持する。
            let constant_texts = std::mem::replace(&mut *texts.borrow_mut(), outer_texts);
            let checked = checked?;
            context.output.push(CheckedStatement::Log {
                level: *level,
                parts: checked,
                location: *location,
                constant_texts,
            });
        }
        Statement::Expression(value) => {
            let mut checked = expression(value, None, context.bindings)?;
            if let super::ir::Value::HandledCall { handler, .. } = &checked.value
                && matches!(
                    handler.as_ref(),
                    super::ir::CallHandler::Return { .. } | super::ir::CallHandler::Fail(_)
                )
                && checked.ty != Type::Void
            {
                return Err(value.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.or-return-position",
                        "a call statement with or return or or fail must have success type void"
                    ),
                ));
            }
            // void呼び出しを文へ移した場合、評価すべき値の式は残らない。
            if !lower_return_handler(
                &mut checked,
                &mut context.output,
                context.next_id,
                value.location,
            ) {
                context.output.push(CheckedStatement::Expression(checked));
            }
        }
        Statement::Match {
            target,
            arms,
            location,
        } => {
            let target = crate::check::exact::use_value(target, context.bindings)?;
            let patterns = super::matches::patterns(target.ty, arms, *location, context.bindings)?;
            let id = *context.next_id;
            *context.next_id += 1;
            let base_facts = context.bindings.array_bounds.facts.borrow().clone();
            let mut exits = Vec::new();
            let mut checked = Vec::new();
            for (arm, pattern) in arms.iter().zip(patterns.values) {
                *context.bindings.array_bounds.facts.borrow_mut() = base_facts.clone();
                super::arrays::bounds::record_match_arm(
                    &target,
                    &pattern,
                    arm.location,
                    context.bindings,
                );
                let body = block(
                    &arm.body,
                    context.bindings,
                    context.next_id,
                    context.loop_depth,
                )?;
                if !super::arrays::bounds::block_exits(&body) {
                    exits.push(context.bindings.array_bounds.facts.borrow().clone());
                }
                checked.push((pattern, body));
            }
            *context.bindings.array_bounds.facts.borrow_mut() =
                super::arrays::facts::Facts::join_all(&exits);
            context.output.push(CheckedStatement::Match {
                id,
                target: Box::new(target),
                arms: checked,
                pattern_warnings: patterns.warnings,
            });
        }
        Statement::MatchType {
            subject,
            arms,
            location,
        } => {
            let plan = super::type_match::plan(*subject, arms, *location, context.bindings)?;
            // 汎用定義の検査では、実行しない分岐の汎用呼び出しを具体化しない。
            let instances = (!plan.selected).then(|| context.bindings.instances.borrow().clone());
            let base_facts = context.bindings.array_bounds.facts.borrow().clone();
            let mut exits = Vec::new();
            let mut selected = Vec::new();
            for scope in &plan.arms {
                let arm = &arms[scope.index];
                *context.bindings.array_bounds.facts.borrow_mut() = base_facts.clone();
                let saved = super::type_match::enter(scope, arm, context.bindings)?;
                let body = block(
                    &arm.body,
                    context.bindings,
                    context.next_id,
                    context.loop_depth,
                );
                super::type_match::leave(saved, context.bindings);
                let body = body?;
                if !super::arrays::bounds::block_exits(&body) {
                    exits.push(context.bindings.array_bounds.facts.borrow().clone());
                }
                if plan.selected {
                    selected = body;
                }
            }
            if let Some(instances) = instances {
                *context.bindings.instances.borrow_mut() = instances;
            }
            *context.bindings.array_bounds.facts.borrow_mut() =
                super::arrays::facts::Facts::join_all(&exits);
            context.output.push(CheckedStatement::Block(selected));
        }
        Statement::For(_) => {
            context.bindings.program_loops_used.set(true);
            check_for(statement, context)?;
        }

        Statement::Loop {
            location,
            condition,
            body,
        } => {
            context.bindings.program_loops_used.set(true);
            super::arrays::bounds::forget_loop_writes(body, condition.as_ref(), context.bindings);
            context
                .bindings
                .array_bounds
                .loop_breaks
                .borrow_mut()
                .push(Some(Vec::new()));
            let (condition, false_facts) = if let Some(expr) = condition {
                let (value, true_facts, false_facts) =
                    super::arrays::bounds::eval_condition(expr, context.bindings)?;
                if value.ty != Type::Bool {
                    context.bindings.array_bounds.loop_breaks.borrow_mut().pop();
                    return Err(expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("while.loop", "while condition must be bool"),
                    ));
                }
                *context.bindings.array_bounds.facts.borrow_mut() = true_facts;
                (Some(value), Some(false_facts))
            } else {
                (None, None)
            };
            let body = block(
                body,
                context.bindings,
                context.next_id,
                context.loop_depth + 1,
            );
            let mut breaks = context
                .bindings
                .array_bounds
                .loop_breaks
                .borrow_mut()
                .pop()
                .flatten()
                .unwrap_or_default();
            let body = body?;
            if let Some(f) = false_facts {
                breaks.push(f);
            }
            *context.bindings.array_bounds.facts.borrow_mut() =
                super::arrays::facts::Facts::join_all(&breaks);
            context.output.push(CheckedStatement::Loop {
                location: *location,
                condition,
                body,
            });
        }
        Statement::Break(location) | Statement::Continue(location) => {
            if matches!(statement, Statement::Break(_))
                && context.bindings.parallel_for_depth == Some(context.loop_depth)
                && !context.bindings.in_cleanup
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "parallel.for-escape",
                        "break cannot leave a parallel for; use continue to finish one iteration"
                    ),
                ));
            }
            if context.loop_depth == 0 && context.bindings.in_spawn && !context.bindings.in_cleanup
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "parallel.escape",
                        "{} cannot leave a spawn body",
                        if matches!(statement, Statement::Break(_)) {
                            "break"
                        } else {
                            "continue"
                        }
                    ),
                ));
            }
            if context.loop_depth == 0 && context.bindings.in_cleanup {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "defer.escape",
                        "{} cannot leave a defer or errdefer body",
                        if matches!(statement, Statement::Break(_)) {
                            "break"
                        } else {
                            "continue"
                        }
                    ),
                ));
            }
            if context.loop_depth == 0 {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "loop.jump-context",
                        "break and continue require an enclosing loop"
                    ),
                ));
            }
            super::cleanup::forget_writes(context.bindings, 0, false);
            if matches!(statement, Statement::Break(_))
                && let Some(Some(top)) = context
                    .bindings
                    .array_bounds
                    .loop_breaks
                    .borrow_mut()
                    .last_mut()
            {
                top.push(context.bindings.array_bounds.facts.borrow().clone());
            }
            context
                .output
                .push(if matches!(statement, Statement::Break(_)) {
                    CheckedStatement::Break
                } else {
                    CheckedStatement::Continue
                });
        }
        Statement::If {
            branches,
            otherwise,
        } => {
            let mut checked = Vec::new();
            let mut fallthrough = context.bindings.array_bounds.facts.borrow().clone();
            let mut exits = Vec::new();
            for (condition, body) in branches {
                *context.bindings.array_bounds.facts.borrow_mut() = fallthrough;
                let (value, true_facts, false_facts) =
                    super::arrays::bounds::eval_condition(condition, context.bindings)?;
                if value.ty != Type::Bool {
                    return Err(condition.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("if.condition", "if and elif conditions must be bool"),
                    ));
                }
                *context.bindings.array_bounds.facts.borrow_mut() = true_facts;
                let body = block(body, context.bindings, context.next_id, context.loop_depth)?;
                if !super::arrays::bounds::block_exits(&body) {
                    exits.push(context.bindings.array_bounds.facts.borrow().clone());
                }
                checked.push((value, body));
                fallthrough = false_facts;
            }
            let otherwise = if let Some(body) = otherwise {
                *context.bindings.array_bounds.facts.borrow_mut() = fallthrough;
                let body = block(body, context.bindings, context.next_id, context.loop_depth)?;
                if !super::arrays::bounds::block_exits(&body) {
                    exits.push(context.bindings.array_bounds.facts.borrow().clone());
                }
                Some(body)
            } else {
                exits.push(fallthrough);
                None
            };
            *context.bindings.array_bounds.facts.borrow_mut() =
                super::arrays::facts::Facts::join_all(&exits);
            context.output.push(CheckedStatement::If {
                branches: checked,
                otherwise,
            });
        }
        Statement::Trusted(inner) => {
            // スコープを複製すると、外側の変数への再代入の記録まで分離される。
            // 通常のブロックと同じ束縛を使い、trustedの状態だけを一時的に切り替える。
            let previous = context.bindings.trusted_block;
            context.bindings.trusted_block = true;
            let checked = block(inner, context.bindings, context.next_id, context.loop_depth);
            context.bindings.trusted_block = previous;
            context.output.push(CheckedStatement::Block(checked?));
        }
        Statement::Objection(inner) => {
            context.output.push(CheckedStatement::Objection(block(
                inner,
                context.bindings,
                context.next_id,
                context.loop_depth,
            )?));
        }
        Statement::Block(inner) => {
            context.output.push(CheckedStatement::Block(block(
                inner,
                context.bindings,
                context.next_id,
                context.loop_depth,
            )?));
        }
        Statement::Binding { .. } => check_binding(statement, context)?,

        Statement::Assign { .. } => check_assign(statement, context)?,

        Statement::Return(value, _) => {
            context.output.push(CheckedStatement::Return {
                value: super::functions::return_value(value, context.bindings)?,
                location: value.location,
            });
        }
    }
    Ok(())
}

fn check_for(statement: &Statement, context: &mut StatementContext<'_>) -> Result<(), Diagnostic> {
    let Statement::For(for_stmt) = statement else {
        unreachable!("matching statement handler")
    };
    let crate::ast::ForStatement {
        index,
        name,
        location,
        target,
        reverse,
        body,
        ..
    } = for_stmt.as_ref();
    let parallel_for = context.bindings.parallel_for_location.take();

    let (checked_target, index_type, variable_type) = match target {
        crate::ast::ForTarget::Range {
            start,
            end,
            inclusive,
        } => {
            if index.is_some() {
                return Err(start.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "for.pair-target",
                        "two-variable iteration cannot be used with a range"
                    ),
                ));
            }
            let (start, end) = super::ranges::bounds(start, end, context.bindings)?;
            let ty = start.ty;
            (
                super::ir::CheckedForTarget::Range {
                    start: Box::new(start),
                    end: Box::new(end),
                    inclusive: *inclusive,
                },
                None,
                ty,
            )
        }
        crate::ast::ForTarget::Type {
            name: type_name,
            location: type_location,
        } => {
            if index.is_some() {
                return Err(type_location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "for.pair-target",
                        "two-variable iteration cannot be used with a type name"
                    ),
                ));
            }
            if let Some(&id) = context.bindings.enum_names.get(type_name.as_str()) {
                let decl = &context.bindings.enums[id];
                let ty = Type::Enum(decl.ty);
                let hi = (decl.variants.len() - 1) as i128;
                (
                    super::ir::CheckedForTarget::TypeRange { ty, lo: 0, hi },
                    None,
                    ty,
                )
            } else if let Some(&id) = context.bindings.range_names.get(type_name.as_str()) {
                let decl = &context.bindings.ranges[id];
                let ty = Type::Range(decl.ty);
                let (lo, hi) = decl.ty.bounds();
                (
                    super::ir::CheckedForTarget::TypeRange { ty, lo, hi },
                    None,
                    ty,
                )
            } else {
                return Err(type_location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "for.type-name",
                        "type iteration requires a declared enum or range type"
                    ),
                ));
            }
        }
        crate::ast::ForTarget::Expression(start) => {
            super::ranges::check_references(start, context.bindings)?;
            let value = expression(start, None, context.bindings)?;
            if let Some(location) = parallel_for
                && (value.ty.array_id().is_none() || value.ty.is_nilable())
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("parallel.for", "parallel for requires an array to iterate"),
                ));
            }
            if let Some(id) = value.ty.array_id().filter(|_| !value.ty.is_nilable()) {
                // 配列への `_, _` は1変数形式と同じ反復になるため、2個目の `_` で拒否する。
                // 配列以外の対象では、名前を書いた場合と同じ [for.pair-target] で拒否する。
                if index
                    .as_ref()
                    .is_some_and(|(index_name, _)| index_name == "_")
                    && name == "_"
                {
                    return Err(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.iteration",
                            "two wildcard loop variables iterate like one; write {} _ in",
                            if *reverse { "rev" } else { "for" }
                        ),
                    ));
                }
                let (rank, element, sub_dims, soa, first_index) = {
                    let arrays = context.bindings.structs.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.rank(),
                        array.element,
                        (array.rank() > 1).then(|| array.sub_dims()),
                        array.soa,
                        array.first_index_type(),
                    )
                };
                let elem_ty = if rank == 1 {
                    element
                } else {
                    context
                        .bindings
                        .structs
                        .arrays
                        .borrow_mut()
                        .intern_dims(element, sub_dims.unwrap(), soa)
                        .array_reference(value.ty.is_readonly_array())
                };
                let idx_ty = index.as_ref().map(|_| {
                    first_index
                        .map(crate::ast::arrays::ArrayIndexType::ty)
                        .unwrap_or(Type::Integer(crate::ast::IntegerType::Len))
                });
                (
                    super::ir::CheckedForTarget::Array(Box::new(value)),
                    idx_ty,
                    elem_ty,
                )
            } else if index.is_none() && value.ty.is_text() {
                (
                    super::ir::CheckedForTarget::Text(Box::new(value)),
                    None,
                    Type::Char,
                )
            } else if index.is_some() {
                return Err(start.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "for.pair-target",
                        "two-variable iteration requires a non-nil array"
                    ),
                ));
            } else {
                return Err(start.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "char.for-type",
                        "iteration without a range requires text or a non-nil array"
                    ),
                ));
            }
        }
    };

    // `_`は名前を束縛しないため、重複・隠蔽の対象にせず、本体から参照できる名前も作らない。
    let wildcard = |name: &str| name == "_";
    let discard_index = index
        .as_ref()
        .is_some_and(|(index_name, _)| wildcard(index_name));
    let discard_value = wildcard(name);
    if let Some((index_name, index_location)) = index
        && !wildcard(index_name)
    {
        if context.bindings.functions.contains_key(index_name)
            || context.bindings.is_type_name(index_name)
            || context.bindings.contains_key(index_name)
        {
            return Err(index_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.shadowing", "loop variable shadows an existing name"),
            ));
        }
        if index_name == name {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("decl.duplicate", "duplicate loop variable '{name}'"),
            ));
        }
    }
    if !wildcard(name)
        && (context.bindings.functions.contains_key(name)
            || context.bindings.is_type_name(name)
            || context.bindings.contains_key(name))
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("decl.shadowing", "loop variable shadows an existing name"),
        ));
    }
    let binding_name = |name: &str, id: usize| {
        if wildcard(name) {
            format!("_#{id}")
        } else {
            name.to_owned()
        }
    };

    let mut declared = Vec::with_capacity(if index.is_some() { 2 } else { 1 });
    let checked_index =
        if let (Some((index_name, index_location)), Some(idx_ty)) = (index, index_type) {
            let index_id = *context.next_id;
            *context.next_id += 1;
            let index_name = binding_name(index_name, index_id);
            context.bindings.insert_local(
                index_name.clone(),
                Binding::local(index_id, idx_ty, false, true, *index_location),
            );
            declared.push(index_name);
            Some((index_id, idx_ty))
        } else {
            None
        };
    let id = *context.next_id;
    *context.next_id += 1;
    let name = binding_name(name, id);
    context.bindings.insert_local(
        name.clone(),
        Binding::local(id, variable_type, false, true, *location),
    );
    declared.push(name);

    super::arrays::bounds::forget_loop_writes(body, None, context.bindings);
    let pre_loop = if context.bindings.array_bounds.facts.borrow().is_empty() {
        None
    } else {
        Some(context.bindings.array_bounds.facts.borrow().clone())
    };
    match &checked_target {
        super::ir::CheckedForTarget::Range {
            start,
            end,
            inclusive,
        } => {
            super::arrays::bounds::register_nonneg(id, variable_type, context.bindings);
            super::arrays::bounds::loop_bound(
                id,
                start,
                end,
                *inclusive,
                *location,
                context.bindings,
            );
        }
        super::ir::CheckedForTarget::TypeRange { .. } => {
            super::arrays::bounds::register_nonneg(id, variable_type, context.bindings);
        }
        super::ir::CheckedForTarget::Array(start) => {
            if let Some((index_id, idx_ty)) = checked_index {
                super::arrays::bounds::register_nonneg(index_id, idx_ty, context.bindings);
                if idx_ty == Type::Integer(crate::ast::IntegerType::Len) {
                    super::arrays::bounds::loop_array_index_bound(
                        index_id,
                        start,
                        index.as_ref().unwrap().1,
                        context.bindings,
                    );
                }
            }
            if let Some(array) = start.ty.array_id() {
                let rank = context.bindings.structs.arrays.borrow().get(array).rank();
                if rank > 1 {
                    let dimensions = super::arrays::bounds::shape(start, context.bindings)
                        .into_iter()
                        .skip(1)
                        .collect();
                    super::arrays::bounds::register(
                        id,
                        variable_type,
                        false,
                        dimensions,
                        context.bindings,
                    );
                } else {
                    super::arrays::bounds::register(
                        id,
                        variable_type,
                        false,
                        Vec::new(),
                        context.bindings,
                    );
                }
            }
        }
        super::ir::CheckedForTarget::Text(_) => {}
    }
    context
        .bindings
        .array_bounds
        .loop_breaks
        .borrow_mut()
        .push(None);
    let body = check_statements(
        body,
        context.bindings,
        context.next_id,
        context.loop_depth + 1,
        &mut declared,
    );
    context.bindings.array_bounds.loop_breaks.borrow_mut().pop();
    match pre_loop {
        None => context
            .bindings
            .array_bounds
            .facts
            .borrow_mut()
            .clear_edges(),
        Some(saved) => *context.bindings.array_bounds.facts.borrow_mut() = saved,
    }
    let body = body?;
    finish_scope(context.bindings, declared)?;
    context
        .output
        .push(CheckedStatement::For(Box::new(super::ir::CheckedFor {
            location: for_stmt.loop_location,
            index: checked_index,
            id,
            variable_type,
            discard_index,
            discard_value,
            target: checked_target,
            reverse: *reverse,
            body,
        })));

    Ok(())
}

fn check_binding(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let Statement::Binding {
        mutable,
        name,
        location,
        annotation,
        dimensions,
        initializer,
    } = statement
    else {
        unreachable!("matching statement handler")
    };

    if context.bindings.functions.contains_key(name) || context.bindings.is_type_name(name) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("decl.shadowing", "binding shadows a top-level name"),
        ));
    }
    if context.bindings.contains_key(name) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            if context.declared.contains(name) && context.bindings[name].parameter {
                crate::diagnostic!(
                    "fn.parameter-scope",
                    "binding duplicates a parameter '{name}'"
                )
            } else if context.declared.contains(name) {
                crate::diagnostic!("decl.duplicate", "duplicate binding '{name}'")
            } else {
                crate::diagnostic!(
                    "decl.shadowing",
                    "binding '{name}' shadows an outer binding"
                )
            },
        ));
    }
    // 登録する前に解決する。束縛は自身の初期化式から参照できない。
    let mut initializer = super::expression::coerced(
        initializer,
        annotation
            .map(|t| context.bindings.resolve_type_at(t, *location))
            .transpose()?,
        context.bindings,
    )?;
    if matches!(initializer.ty, Type::Function(_)) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.type-call",
                "call-only function values cannot be stored in bindings"
            ),
        ));
    }
    if initializer.ty == Type::Void {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("type.void", "bindings cannot have type void"),
        ));
    }
    let dimensions_known = super::arrays::bounds::shape(&initializer, context.bindings);
    let binding_rhs = initializer
        .ty
        .is_integer()
        .then(|| super::arrays::bounds::affine(&initializer, context.bindings))
        .flatten();
    let ensures_call = super::contracts::extract_ensures_call(&initializer, context.bindings);
    lower_return_handler(
        &mut initializer,
        &mut context.output,
        context.next_id,
        *location,
    );
    let id = *context.next_id;
    *context.next_id += 1;
    context.declared.push(name.clone());
    let ty = initializer.ty;
    context.bindings.insert_local(
        name.clone(),
        Binding::local(id, ty, *mutable, false, *location),
    );
    super::arrays::bounds::register(id, ty, *mutable, dimensions_known, context.bindings);
    if !*mutable {
        super::value_facts::shapes::bind(id, &[], &initializer, *location, context.bindings);
    }
    super::disjoint::record(id, *mutable, &initializer, context.bindings);
    super::arrays::bounds::record_binding_equality(id, binding_rhs, *location, context.bindings);
    super::value_facts::fields::bind(id, &[], &initializer, *location, context.bindings);
    super::arrays::bounds::record_binding_remainder(id, &initializer, *location, context.bindings);
    super::contracts::record_ensures_for_call(id, ty, ensures_call, *location, context.bindings);
    context.output.push(CheckedStatement::Binding {
        location: *location,
        mutable: *mutable,
        id,
        ty,
        initializer: Box::new(initializer),
    });
    super::arrays::dimensions::bind(
        dimensions,
        id,
        ty,
        context.bindings,
        context.next_id,
        context.declared,
        &mut context.output,
        None,
    )?;

    Ok(())
}

fn check_assign(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let Statement::Assign {
        name,
        fields,
        location,
        value,
        compound,
    } = statement
    else {
        unreachable!("matching statement handler")
    };

    if let Some(error) = context.bindings.invalid_constants.get(name)
        && !context.bindings.contains_key(name)
    {
        return Err(error.clone());
    }
    let binding = context.bindings.get(name).ok_or_else(|| {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("decl.local-scope", "binding '{name}' is not in scope"),
        )
    })?;
    if super::arena::indirect_path(binding.ty, fields, context.bindings) {
        return super::arena::named_store(statement, context);
    }
    if binding.constant.is_some() {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("const.decl", "cannot assign to a constant"),
        ));
    }
    if !binding.mutable {
        return Err(location.error(
            ErrorKind::InvalidSource,
            if context.bindings.value_captures.contains(name) {
                crate::diagnostic!(
                    "closure.capture-value",
                    "cannot assign to a value capture '{name}'"
                )
            } else if binding.parameter {
                crate::diagnostic!("fn.parameter", "cannot assign to parameter '{name}'")
            } else if binding.loop_variable {
                crate::diagnostic!("for.variable", "cannot assign to loop variable '{name}'")
            } else {
                crate::diagnostic!("var.fix-assign", "cannot assign to fix binding '{name}'")
            },
        ));
    }
    super::writes::check(value, name, fields, context.bindings)?;
    let (id, mut ty) = (binding.id, binding.ty);
    let mut indices = Vec::new();
    for name in fields {
        let (index, field_type) =
            super::expression::structs::field(ty, name, *location, context.bindings)?;
        indices.push(index);
        ty = field_type;
    }
    // フィールドへの代入の右辺は、Cへ渡す関数ポインタの置き場に当たる（[interrupt.pass]）。
    // 局所変数そのものへの代入と、複合代入（演算子の型の検査に任せる）は当たらない。
    if !fields.is_empty() && !*compound {
        super::expression::interrupt_destination(value, ty)?;
    }
    let mut value = if *compound {
        super::operator_methods::compound(value, ty, context.bindings)?
    } else {
        super::expression::coerced(value, Some(ty), context.bindings)?
    };
    let assign_rhs = (indices.is_empty() && ty.is_integer())
        .then(|| super::arrays::bounds::affine(&value, context.bindings))
        .flatten();
    // フィールドの値経路への代入は、書き込んだ経路と取得した右辺の値を結ぶ（[facts.values]）。
    let stored = if indices.is_empty() {
        super::value_facts::fields::StoredValue::capture(&value, Type::Void, context.bindings)
    } else {
        super::value_facts::fields::StoredValue::capture(&value, ty, context.bindings)
    };
    lower_return_handler(&mut value, &mut context.output, context.next_id, *location);
    context.bindings[name].assigned.set(true);
    context
        .bindings
        .array_bounds
        .facts
        .borrow_mut()
        .change_at(*location, |facts| {
            stored.before(facts);
            facts.forget_path(id, &indices);
            super::arrays::bounds::record_binding_equality_into(id, assign_rhs, *location, facts);
            stored.after(id, indices.clone(), *location, facts);
        });
    super::value_facts::fields::bind(id, &indices, &value, *location, context.bindings);
    context.output.push(CheckedStatement::Assign {
        root_type: binding.ty,
        location: *location,
        id,
        fields: indices,
        ty,
        value: Box::new(value),
    });

    Ok(())
}

pub(super) fn finish_scope(bindings: &mut Scope, declared: Vec<String>) -> Result<(), Diagnostic> {
    let mut removed = Vec::with_capacity(declared.len());
    let mut first_unused = None;
    for name in declared {
        let binding = bindings.remove_local(&name).unwrap();
        if binding.mutable && !binding.assigned.get() && first_unused.is_none() {
            first_unused = Some(binding.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "var.never-reassigned",
                    "var binding '{name}' is never reassigned; declare it with fix"
                ),
            ));
        }
        removed.push(binding.id);
    }
    // 宣言の逆順に忘れることで、同じ値から多数束縛した関数で消去時の補完辺が爆発するのを防ぐ。
    for id in removed.into_iter().rev() {
        bindings.array_bounds.arrays.remove(&id);
        bindings.array_bounds.names.remove(&id);
        bindings.array_bounds.loops.remove(&id);
        bindings.array_bounds.facts.borrow_mut().forget_local(id);
        bindings.array_bounds.facts.borrow_mut().unmark_nonneg(id);
    }
    if let Some(error) = first_unused {
        return Err(error);
    }
    Ok(())
}
