//! IRの文をCの文へ変換する。分岐・反復・束縛・代入・returnを出力し、Suzの制御の意味を保つ。
//!
//! 利用元: [`crate::codegen::functions`]、[`crate::codegen::blocks`]。

use super::{
    ExpressionContext,
    arithmetic::integer_parts,
    casts::cast_parts,
    cleanups::{self, Cleanup},
    expressions::expression,
};
use crate::{ast::Type, check::CheckedStatement};
use std::fmt::Write;

fn c_int_bound(value: i128, ty: &str) -> String {
    if value == i64::MIN as i128 {
        format!("({ty})INT64_MIN")
    } else if value > i64::MAX as i128 {
        format!("({ty})UINT64_C({value})")
    } else if value > i32::MAX as i128 || value < -(i32::MAX as i128) {
        format!("({ty})INT64_C({value})")
    } else {
        format!("({ty}){value}")
    }
}

pub(super) fn emit_block(
    c: &mut String,
    statements: &[CheckedStatement],
    depth: usize,
    next_assignment: &mut usize,
    context: &mut ExpressionContext,
) {
    let scope = context.cleanups.len();
    context.cleanups.push(Cleanup::Scope);
    emit_statements(c, statements, depth, next_assignment, context);
    if !statements.last().is_some_and(cleanups::terminates) {
        cleanups::emit(c, depth, scope + 1, false, context);
    }
    context.cleanups.truncate(scope);
}

/// ブロックの境界を作らずに文を出力する。値ブロックは末尾の値を評価してから後始末を出力する。
pub(super) fn emit_statements(
    c: &mut String,
    statements: &[CheckedStatement],
    depth: usize,
    next_assignment: &mut usize,
    context: &mut ExpressionContext,
) {
    for statement in statements {
        let looped = matches!(
            statement,
            CheckedStatement::For(_) | CheckedStatement::Loop { .. }
        );
        if looped {
            context.cleanups.push(Cleanup::Loop);
        }
        emit_statement(c, statement, depth, next_assignment, context);
        if looped {
            context.cleanups.pop();
        }
    }
}

fn emit_statement(
    c: &mut String,
    statement: &CheckedStatement,
    depth: usize,
    next_assignment: &mut usize,
    context: &mut ExpressionContext,
) {
    let indent = "    ".repeat(depth);
    match statement {
        CheckedStatement::Parallel { location, spawns } => {
            super::parallel::emit(c, *location, spawns, depth, context);
        }
        CheckedStatement::ParallelFor {
            location,
            body,
            captures,
        } => {
            super::parallel::emit_for(c, *location, body, captures, depth, context);
        }
        CheckedStatement::Defer { body, error, .. } => {
            context.cleanups.push(Cleanup::Defer {
                body: body.clone(),
                error: *error,
            });
        }
        CheckedStatement::Arena { body, location, .. } if context.manual_arenas => {
            context.uses_arena = true;
            let id = context.next_cleanup;
            context.next_cleanup += 1;
            writeln!(
                c,
                "{indent}{{\n{indent}    suz_arena_mark suz_arena_mark_d{id} = suz_arena_save();"
            )
            .unwrap();
            let report = context.arena_report.map(|report| report.format);
            if let Some(report) = context.arena_report {
                if report.format == crate::ArenaReportFormat::Summary {
                    writeln!(c, "{indent}    size_t suz_arena_report_mark_d{id} = suz_arena_report_position;").unwrap();
                } else {
                    writeln!(
                        c,
                        "{indent}    suz_arena_report_frame suz_arena_report_mark_d{id};"
                    )
                    .unwrap();
                    let next = context.report_sites.len();
                    let (site, _) = context
                        .report_sites
                        .entry((location.line, location.column))
                        .or_insert_with(|| (next, context.report_function.clone()));
                    writeln!(c, "{indent}    suz_arena_tree_enter(&suz_arena_report_tree, &suz_arena_report_mark_d{id}, suz_arena_report_position, &suz_arena_report_site_{site});").unwrap();
                }
            }
            context.cleanups.push(Cleanup::Arena { id, report });
            emit_block(c, body, depth + 1, next_assignment, context);
            context.cleanups.pop();
            if !body.last().is_some_and(cleanups::terminates) {
                cleanups::restore(c, &format!("{indent}    "), id, report);
            }
            writeln!(c, "{indent}}}").unwrap();
        }
        CheckedStatement::Arena { body, location, .. } => {
            context.uses_arena = true;
            let id = *next_assignment;
            *next_assignment += 1;
            writeln!(c, "{indent}{{\n{indent}    suz_arena_mark suz_arena_mark_{id} __attribute__((cleanup(suz_arena_restore))) = suz_arena_save();").unwrap();
            if let Some(report) = context.arena_report {
                if report.format == crate::ArenaReportFormat::Summary {
                    writeln!(c, "{indent}    size_t suz_arena_report_mark_{id} __attribute__((cleanup(suz_arena_report_restore))) = suz_arena_report_position;").unwrap();
                } else {
                    writeln!(c, "{indent}    suz_arena_report_frame suz_arena_report_mark_{id} __attribute__((cleanup(suz_arena_report_leave)));").unwrap();
                    // 同じソース位置の具体化は同じ識別子とアクティブ状態を使う。
                    let next = context.report_sites.len();
                    let (site, _) = context
                        .report_sites
                        .entry((location.line, location.column))
                        .or_insert_with(|| (next, context.report_function.clone()));
                    writeln!(c, "{indent}    suz_arena_tree_enter(&suz_arena_report_tree, &suz_arena_report_mark_{id}, suz_arena_report_position, &suz_arena_report_site_{site});").unwrap();
                }
            }
            emit_block(c, body, depth + 1, next_assignment, context);
            writeln!(c, "{indent}}}").unwrap();
        }
        CheckedStatement::Store {
            target,
            id,
            value,
            body,
            ..
        } => {
            if super::soa::try_emit_store(
                c,
                target,
                *id,
                value,
                body,
                depth,
                next_assignment,
                context,
            ) {
                return;
            }
            writeln!(
                c,
                "{indent}{{\n{indent}    {} const suz_local_{id} = &({});",
                target.ty.pointer().c_name(),
                expression(target, context)
            )
            .unwrap();
            emit_block(c, body, depth + 1, next_assignment, context);
            writeln!(
                c,
                "{indent}    *suz_local_{id} = {};\n{indent}}}",
                expression(value, context)
            )
            .unwrap();
        }
        CheckedStatement::ArrayBulkWrite(bulk) => {
            super::arrays::emit_bulk_write(c, bulk, depth, next_assignment, context);
        }
        CheckedStatement::ArrayAxisBulkWrite(bulk) => {
            super::arrays::emit_axis_bulk_write(c, bulk, depth, next_assignment, context);
        }

        CheckedStatement::Recover(value) => {
            let target = context
                .recovery
                .as_mut()
                .expect("recover belongs to an error arm");
            target.used = true;
            let result = target.result.clone().expect("recover requires a value");
            let label = target.label.clone();
            writeln!(c, "{indent}{result} = {};", expression(value, context)).unwrap();
            let arm = cleanups::arm_target(context);
            cleanups::emit(c, depth, arm, false, context);
            writeln!(c, "{indent}goto {label};").unwrap();
        }

        CheckedStatement::Fail(value) => {
            let failure = super::errors::fail(Some(value), "", depth, context);
            writeln!(c, "{indent}{failure}").unwrap();
        }
        CheckedStatement::HandleCall { id, call, handler } => {
            super::errors::statement(c, *id, call, handler, &indent, context)
        }
        CheckedStatement::Ignore(ignore) => {
            if context.log_ignore {
                writeln!(c, "{indent}{};", super::logs::ignore(ignore, context)).unwrap();
            }
        }
        CheckedStatement::Log {
            parts,
            location,
            level,
            constant_texts,
        } => {
            // 検査済みIRを保持したまま生成だけを省く。値の読み取りや表示用データも登録しない。
            if !context.log_level.includes(*level) {
                return;
            }
            for text in constant_texts {
                super::text::shared_constant(text, context);
            }
            let id = *next_assignment;
            *next_assignment += 1;
            super::logs::emit(c, parts, (*location, *level), depth, id, context);
        }
        CheckedStatement::Expression(value) => {
            writeln!(c, "{indent}(void)({});", expression(value, context)).unwrap();
        }
        CheckedStatement::Match {
            id, target, arms, ..
        } => {
            writeln!(c, "{indent}{{").unwrap();
            writeln!(
                c,
                "{indent}    const {} suz_match_{id} = {};",
                target.ty.c_name(),
                expression(target, context)
            )
            .unwrap();
            writeln!(c, "{indent}    (void)suz_match_{id};").unwrap();
            for (index, (pattern, body)) in arms.iter().enumerate() {
                // 網羅性はIRへ変換する前に検査済みなので、最後の分岐は無条件にする。
                // breakはmatchではなく外側のSuzループに属するため、Cのswitchを使わない。
                if index + 1 == arms.len() {
                    writeln!(c, "{indent}    {}{{", if index == 0 { "" } else { "else " }).unwrap();
                } else {
                    let condition = super::expressions::match_condition(
                        target.ty,
                        &format!("suz_match_{id}"),
                        pattern,
                        context,
                    );
                    writeln!(
                        c,
                        "{indent}    {}if ({condition}) {{",
                        if index == 0 { "" } else { "else " }
                    )
                    .unwrap();
                }
                emit_block(c, body, depth + 2, next_assignment, context);
                writeln!(c, "{indent}    }}").unwrap();
            }
            writeln!(c, "{indent}}}").unwrap();
        }
        CheckedStatement::For(for_stmt) => {
            let crate::check::ir::CheckedFor {
                index,
                id,
                variable_type,
                target,
                reverse,
                body,
                discard_index,
                discard_value,
                ..
            } = for_stmt.as_ref();
            // `_` の位置の値は本体から参照できないので、ローカル変数を作らない。
            let index = if *discard_index { None } else { *index };
            match target {
                crate::check::ir::CheckedForTarget::Array(start) => {
                    super::arrays::emit_loop(
                        c,
                        index,
                        *discard_value,
                        *id,
                        *variable_type,
                        start,
                        *reverse,
                        body,
                        depth,
                        next_assignment,
                        context,
                    );
                }
                crate::check::ir::CheckedForTarget::Text(start) => {
                    super::characters::emit_text_loop(
                        c,
                        *id,
                        *discard_value,
                        start,
                        *reverse,
                        body,
                        depth,
                        next_assignment,
                        context,
                    );
                }
                crate::check::ir::CheckedForTarget::TypeRange { ty, lo, hi } => {
                    let c_ty = ty.c_name();
                    let start = c_int_bound(*lo, &c_ty);
                    let end = c_int_bound(*hi, &c_ty);
                    writeln!(c, "{indent}{{").unwrap();
                    writeln!(c, "{indent}    const {c_ty} suz_start_{id} = {start};").unwrap();
                    writeln!(c, "{indent}    const {c_ty} suz_end_{id} = {end};").unwrap();
                    if *reverse {
                        writeln!(c, "{indent}    _Bool suz_more_{id} = 1;").unwrap();
                        writeln!(c, "{indent}    {c_ty} suz_cursor_{id} = suz_end_{id};").unwrap();
                        writeln!(
                                c,
                                "{indent}    for (; suz_more_{id}; suz_more_{id} = suz_cursor_{id} > suz_start_{id}, suz_cursor_{id} -= suz_more_{id}) {{"
                            )
                            .unwrap();
                    } else {
                        writeln!(c, "{indent}    {c_ty} suz_cursor_{id} = suz_start_{id};")
                            .unwrap();
                        writeln!(c, "{indent}    _Bool suz_more_{id} = 1;").unwrap();
                        writeln!(
                                c,
                                "{indent}    for (; suz_more_{id}; suz_more_{id} = suz_cursor_{id} < suz_end_{id}, suz_cursor_{id} += suz_more_{id}) {{"
                            )
                            .unwrap();
                    }
                    if !*discard_value {
                        writeln!(
                            c,
                            "{indent}        const {c_ty} suz_local_{id} = suz_cursor_{id};"
                        )
                        .unwrap();
                        writeln!(c, "{indent}        (void)suz_local_{id};").unwrap();
                    }
                    context.immutable_locals.insert(*id);
                    emit_block(c, body, depth + 2, next_assignment, context);
                    writeln!(c, "{indent}    }}\n{indent}}}").unwrap();
                }
                crate::check::ir::CheckedForTarget::Range {
                    start,
                    end,
                    inclusive,
                } => {
                    let character = start.ty == crate::ast::Type::Char;
                    let ty = start.ty.c_name();
                    let start = expression(start, context);
                    let end = expression(end, context);
                    let comparison = if *inclusive { "<=" } else { "<" };
                    writeln!(c, "{indent}{{").unwrap();
                    writeln!(c, "{indent}    const {ty} suz_start_{id} = {start};").unwrap();
                    writeln!(c, "{indent}    const {ty} suz_end_{id} = {end};").unwrap();
                    if *reverse {
                        writeln!(c, "{indent}    _Bool suz_more_{id} = suz_start_{id} {comparison} suz_end_{id};").unwrap();
                        writeln!(c, "{indent}    {ty} suz_cursor_{id} = suz_end_{id};").unwrap();
                        if !inclusive && character {
                            writeln!(c, "{indent}    if (suz_more_{id}) suz_cursor_{id} = suz_cursor_{id} == 0xe000 ? 0xd7ff : suz_cursor_{id} - 1;").unwrap();
                        } else if !inclusive {
                            // 空の範囲では、型の最小値から減算してはならない。
                            writeln!(c, "{indent}    if (suz_more_{id}) --suz_cursor_{id};")
                                .unwrap();
                        }
                        // forの更新節で進めることで、最小値でのcontinueも扱う。
                        let step = if character {
                            format!(
                                "suz_cursor_{id} -= suz_more_{id} ? (suz_cursor_{id} == 0xe000 ? 0x801 : 1) : 0"
                            )
                        } else {
                            format!("suz_cursor_{id} -= suz_more_{id}")
                        };
                        writeln!(c, "{indent}    for (; suz_more_{id}; suz_more_{id} = suz_cursor_{id} > suz_start_{id}, {step}) {{").unwrap();
                    } else if !inclusive && !character {
                        // 半開区間では cursor < end のとき cursor + 1 <= end のため、加算で桁あふれしない。
                        writeln!(c, "{indent}    {ty} suz_cursor_{id} = suz_start_{id};").unwrap();
                        writeln!(
                                c,
                                "{indent}    for (; suz_cursor_{id} < suz_end_{id}; ++suz_cursor_{id}) {{"
                            )
                            .unwrap();
                    } else {
                        writeln!(c, "{indent}    {ty} suz_cursor_{id} = suz_start_{id};").unwrap();
                        writeln!(c, "{indent}    _Bool suz_more_{id} = 1;").unwrap();
                        // 最大値でのcontinue後も含め、加算する前に終了条件を検査する。
                        let step = if character {
                            format!(
                                "suz_cursor_{id} += suz_more_{id} ? (suz_cursor_{id} == 0xd7ff ? 0x801 : 1) : 0"
                            )
                        } else {
                            format!("suz_cursor_{id} += suz_more_{id}")
                        };
                        writeln!(c, "{indent}    for (; suz_more_{id} && suz_cursor_{id} {comparison} suz_end_{id}; suz_more_{id} = suz_cursor_{id} < suz_end_{id}, {step}) {{").unwrap();
                    }
                    if !*discard_value {
                        writeln!(
                            c,
                            "{indent}        const {ty} suz_local_{id} = suz_cursor_{id};"
                        )
                        .unwrap();
                        writeln!(c, "{indent}        (void)suz_local_{id};").unwrap();
                    }
                    context.immutable_locals.insert(*id);
                    emit_block(c, body, depth + 2, next_assignment, context);
                    writeln!(c, "{indent}    }}\n{indent}}}").unwrap();
                }
            }
        }
        CheckedStatement::SliceReturn {
            id, return_value, ..
        }
        | CheckedStatement::ArithmeticReturn {
            id, return_value, ..
        }
        | CheckedStatement::CastReturn {
            id, return_value, ..
        } => {
            let (ty, (setup, condition, converted)) = match statement {
                CheckedStatement::SliceReturn { operation, .. } => {
                    (operation.ty, super::slices::parts(operation, context))
                }
                CheckedStatement::ArithmeticReturn { operation, .. } => {
                    (operation.ty, integer_parts(operation, context))
                }
                CheckedStatement::CastReturn {
                    ty,
                    operand,
                    kind,
                    location,
                    ..
                } => (*ty, cast_parts(operand, *ty, *kind, *location, context)),
                _ => unreachable!(),
            };
            writeln!(c, "{indent}{setup};").unwrap();
            writeln!(c, "{indent}if (!({condition})) {{").unwrap();
            let value = expression(return_value, context);
            let returned = cleanups::returning(value, return_value.ty, depth + 1, context);
            writeln!(c, "{indent}    {returned}").unwrap();
            writeln!(c, "{indent}}}").unwrap();
            writeln!(
                c,
                "{indent}const {} suz_local_{id} = {converted};",
                ty.c_name()
            )
            .unwrap();
            writeln!(c, "{indent}(void)suz_local_{id};").unwrap();
        }
        CheckedStatement::Loop {
            condition, body, ..
        } => {
            let condition = condition
                .as_ref()
                .map(|expr| expression(expr, context))
                .unwrap_or_else(|| "1".into());
            writeln!(c, "{indent}while ({condition}) {{").unwrap();
            emit_block(c, body, depth + 1, next_assignment, context);
            writeln!(c, "{indent}}}").unwrap();
        }
        CheckedStatement::Break | CheckedStatement::Continue => {
            let target = cleanups::loop_target(context);
            cleanups::emit(c, depth, target, false, context);
            let jump = if matches!(statement, CheckedStatement::Break) {
                "break"
            } else {
                "continue"
            };
            writeln!(c, "{indent}{jump};").unwrap();
        }
        CheckedStatement::If {
            branches,
            otherwise,
        } if matches!(branches.as_slice(), [(condition, _)] if matches!(condition.value, crate::check::ir::Value::BinaryMatch(_))) =>
        {
            let [(condition, body)] = branches.as_slice() else {
                unreachable!()
            };
            let crate::check::ir::Value::BinaryMatch(binary) = &condition.value else {
                unreachable!()
            };
            let ok = super::binary::emit(c, binary, &indent, context);
            writeln!(c, "{indent}if ({ok}) {{").unwrap();
            emit_block(c, body, depth + 1, next_assignment, context);
            writeln!(c, "{indent}}}").unwrap();
            if let Some(body) = otherwise {
                writeln!(c, "{indent}else {{").unwrap();
                emit_block(c, body, depth + 1, next_assignment, context);
                writeln!(c, "{indent}}}").unwrap();
            }
        }
        CheckedStatement::If {
            branches,
            otherwise,
        } => {
            for (index, (condition, body)) in branches.iter().enumerate() {
                writeln!(
                    c,
                    "{indent}{}if ({}) {{",
                    if index == 0 { "" } else { "else " },
                    expression(condition, context)
                )
                .unwrap();
                emit_block(c, body, depth + 1, next_assignment, context);
                writeln!(c, "{indent}}}").unwrap();
            }
            if let Some(body) = otherwise {
                writeln!(c, "{indent}else {{").unwrap();
                emit_block(c, body, depth + 1, next_assignment, context);
                writeln!(c, "{indent}}}").unwrap();
            }
        }
        CheckedStatement::Block(inner) | CheckedStatement::Objection(inner) => {
            writeln!(c, "{indent}{{").unwrap();
            emit_block(c, inner, depth + 1, next_assignment, context);
            writeln!(c, "{indent}}}").unwrap();
        }
        CheckedStatement::Binding {
            mutable,
            id,
            ty,
            initializer,
            ..
        } => {
            writeln!(
                c,
                "{indent}{}{} suz_local_{id} = {};",
                if *mutable { "" } else { "const " },
                ty.c_name(),
                expression(initializer, context)
            )
            .unwrap();
            if !mutable {
                context.immutable_locals.insert(*id);
                if ty.array_id().is_some() {
                    super::arrays::cache(c, *id, *ty, &indent, context);
                }
            }
            // Suzは全束縛の読み取りを要求しないため、Cの未使用警告を抑える。
            writeln!(c, "{indent}(void)suz_local_{id};").unwrap();
        }
        CheckedStatement::Assign {
            root_type,
            id,
            fields,
            ty,
            value,
            ..
        } => {
            let index = *next_assignment;
            *next_assignment += 1;
            writeln!(
                c,
                "{indent}const {} suz_assign_{index} = {};",
                ty.c_name(),
                expression(value, context)
            )
            .unwrap();
            let mut local = context.local(*id);
            let mut owner = *root_type;
            for index in fields {
                write!(
                    local,
                    ".{}",
                    super::structs::field_name(owner, *index, context)
                )
                .unwrap();
                let Type::Struct(id) = owner else {
                    unreachable!("checked assignment field")
                };
                owner = context.structs[id].fields[*index].ty;
            }
            writeln!(c, "{indent}{local} = suz_assign_{index};").unwrap();
            writeln!(c, "{indent}(void){local};").unwrap();
        }
        CheckedStatement::Return { value, .. } => {
            let returned = expression(value, context);
            let returned = cleanups::returning(returned, value.ty, depth, context);
            writeln!(c, "{indent}{returned}").unwrap();
        }
    }
}
