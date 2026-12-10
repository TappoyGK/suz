//! `defer`・`errdefer` を各出口へ静的に展開する。
//!
//! 生成中のC関数ごとに、ブロック・ループ・error腕の境界と、登録済みの後始末・作業領域を
//! 積んでおく。出口では、抜ける範囲の後始末を宣言の逆順に出力する。後始末を含むC関数では
//! 作業領域の回収もここで出力し、内側の後始末→内側の回収→外側の後始末の順を保つ。
//!
//! 利用元: [`crate::codegen::statements`]、[`crate::codegen::errors`]、
//! [`crate::codegen::blocks`]、[`crate::codegen::functions`]、[`crate::codegen::closures`]。

use super::{ExpressionContext, statements::emit_block};
use crate::{
    ast::Type,
    check::{CheckedStatement, ir::CallHandler},
};
use std::fmt::Write;

#[derive(Clone)]
pub(super) enum Cleanup {
    /// Suzのブロック。ブロックの終わりでは、この印より上の後始末を実行する。
    Scope,
    /// break・continueの行き先。
    Loop,
    /// recoverの行き先（error腕）。
    Arm,
    Defer {
        body: Vec<CheckedStatement>,
        error: bool,
    },
    /// 明示的に回収する作業領域。
    Arena {
        id: usize,
        report: Option<crate::ArenaReportFormat>,
    },
}

/// C関数の境界で、外側の関数の後始末を退避する。
pub(super) struct Saved {
    cleanups: Vec<Cleanup>,
    manual_arenas: bool,
}

pub(super) fn enter_function(
    statements: &[CheckedStatement],
    context: &mut ExpressionContext,
) -> Saved {
    Saved {
        cleanups: std::mem::take(&mut context.cleanups),
        manual_arenas: std::mem::replace(&mut context.manual_arenas, contains_defer(statements)),
    }
}

pub(super) fn leave_function(saved: Saved, context: &mut ExpressionContext) {
    context.cleanups = saved.cleanups;
    context.manual_arenas = saved.manual_arenas;
}

/// 値ブロックは別のC関数になるため、その中の文だけを調べる。
fn contains_defer(statements: &[CheckedStatement]) -> bool {
    statements.iter().any(|statement| match statement {
        CheckedStatement::Defer { .. } => true,
        CheckedStatement::Arena { body, .. }
        | CheckedStatement::Store { body, .. }
        | CheckedStatement::Loop { body, .. }
        | CheckedStatement::Block(body)
        | CheckedStatement::Objection(body) => contains_defer(body),
        CheckedStatement::For(for_statement) => contains_defer(&for_statement.body),
        CheckedStatement::Match { arms, .. } => arms.iter().any(|(_, body)| contains_defer(body)),
        CheckedStatement::If {
            branches,
            otherwise,
        } => {
            branches.iter().any(|(_, body)| contains_defer(body))
                || otherwise.as_deref().is_some_and(contains_defer)
        }
        CheckedStatement::HandleCall { handler, .. } => matches!(
            handler.as_ref(),
            CallHandler::Branches(arms) if arms.iter().any(|(_, body)| contains_defer(body))
        ),
        _ => false,
    })
}

/// 制御がこの文の後へ進まない。ブロックの終わりの後始末を出力しない。
pub(super) fn terminates(statement: &CheckedStatement) -> bool {
    matches!(
        statement,
        CheckedStatement::Return { .. }
            | CheckedStatement::Fail(_)
            | CheckedStatement::Break
            | CheckedStatement::Continue
            | CheckedStatement::Recover(_)
    )
}

/// 最も内側のループの中の範囲。
pub(super) fn loop_target(context: &ExpressionContext) -> usize {
    context
        .cleanups
        .iter()
        .rposition(|cleanup| matches!(cleanup, Cleanup::Loop))
        .map_or(0, |index| index + 1)
}

/// 最も内側のerror腕の中の範囲。
pub(super) fn arm_target(context: &ExpressionContext) -> usize {
    context
        .cleanups
        .iter()
        .rposition(|cleanup| matches!(cleanup, Cleanup::Arm))
        .map_or(0, |index| index + 1)
}

fn pending(context: &ExpressionContext, from: usize, error: bool) -> bool {
    context.cleanups[from..]
        .iter()
        .any(|cleanup| match cleanup {
            Cleanup::Defer { error: only, .. } => error || !only,
            Cleanup::Arena { .. } => true,
            _ => false,
        })
}

/// `from` より上の後始末と作業領域の回収を、内側から順に出力する。
/// `error` は `fail` による退出で、`errdefer` も実行する。
pub(super) fn emit(
    c: &mut String,
    depth: usize,
    from: usize,
    error: bool,
    context: &mut ExpressionContext,
) {
    let indent = "    ".repeat(depth);
    for index in (from..context.cleanups.len()).rev() {
        match context.cleanups[index].clone() {
            Cleanup::Defer { body, error: only } if error || !only => {
                // 本体の中の出口は本体の中で完結する。外側の後始末を見せない。
                let outer = context.cleanups.split_off(index);
                writeln!(c, "{indent}{{").unwrap();
                emit_block(c, &body, depth + 1, &mut 0, context);
                writeln!(c, "{indent}}}").unwrap();
                context.cleanups.extend(outer);
            }
            Cleanup::Arena { id, report } => restore(c, &indent, id, report),
            _ => {}
        }
    }
}

pub(super) fn restore(
    c: &mut String,
    indent: &str,
    id: usize,
    report: Option<crate::ArenaReportFormat>,
) {
    match report {
        Some(crate::ArenaReportFormat::Summary) => writeln!(
            c,
            "{indent}suz_arena_report_restore(&suz_arena_report_mark_d{id});"
        )
        .unwrap(),
        Some(_) => writeln!(
            c,
            "{indent}suz_arena_report_leave(&suz_arena_report_mark_d{id});"
        )
        .unwrap(),
        None => {}
    }
    writeln!(c, "{indent}suz_arena_restore(&suz_arena_mark_d{id});").unwrap();
}

/// 関数から値を返す。値を先に評価して保持し、後始末を実行してから返す。
pub(super) fn returning(
    value: String,
    ty: Type,
    depth: usize,
    context: &mut ExpressionContext,
) -> String {
    if !pending(context, 0, false) {
        return format!("return {value};");
    }
    let mut c = String::from("{\n");
    let indent = "    ".repeat(depth + 1);
    let held = if ty == Type::Void {
        if !value.is_empty() {
            writeln!(c, "{indent}{value};").unwrap();
        }
        String::new()
    } else {
        let name = format!("suz_exit_{}", context.next_cleanup);
        context.next_cleanup += 1;
        writeln!(c, "{indent}const {} {name} = {value};", ty.c_name()).unwrap();
        name
    };
    emit(&mut c, depth + 1, 0, false, context);
    writeln!(c, "{indent}return {held};").unwrap();
    c.push_str(&"    ".repeat(depth));
    c.push('}');
    c
}

/// 関数から失敗する。エラー番号を先に評価して保持し、`errdefer` を含む後始末を実行する。
pub(super) fn failing(
    error: String,
    returned: String,
    depth: usize,
    context: &mut ExpressionContext,
) -> String {
    // `parallel for` の反復では、関数から戻らずにその反復を終える。
    let exit = context.iteration_exit.as_ref().map_or_else(
        || format!("return {returned};"),
        |label| format!("goto {label};"),
    );
    if !pending(context, 0, true) {
        return format!("*suz_error = {error}; {exit}");
    }
    let name = format!("suz_exit_{}", context.next_cleanup);
    context.next_cleanup += 1;
    let indent = "    ".repeat(depth + 1);
    let mut c = format!("{{\n{indent}const uint64_t {name} = {error};\n");
    emit(&mut c, depth + 1, 0, true, context);
    writeln!(c, "{indent}*suz_error = {name}; {exit}").unwrap();
    c.push_str(&"    ".repeat(depth));
    c.push('}');
    c
}
