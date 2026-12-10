//! `parallel` の各子をCの関数へ切り出し、ランタイム（`suz_parallel.h`）へ渡す。
//! 子は外側の局所変数をポインタの環境で受け取り、失敗はエラーの値として子の記録へ書く。
//! 主な対象規則: `[runtime.parallel]`・`[runtime.parallel-fail]`。

use super::{ExpressionContext, statements::emit_block};
use crate::{
    ast::Location,
    check::ir::{CheckedExpression, CheckedSpawn, Value},
};
use std::fmt::Write;

pub(super) fn emit(
    c: &mut String,
    location: Location,
    spawns: &[CheckedSpawn],
    depth: usize,
    context: &mut ExpressionContext,
) {
    context.uses_parallel = true;
    let indent = "    ".repeat(depth);
    let group = context.next_spawn;
    context.next_spawn += 1;
    let functions: Vec<usize> = spawns
        .iter()
        .map(|spawn| function(spawn, context))
        .collect();
    writeln!(c, "{indent}{{").unwrap();
    for (spawn, id) in spawns.iter().zip(&functions) {
        if spawn.captures.is_empty() {
            continue;
        }
        let values = spawn
            .captures
            .iter()
            .map(|capture| format!("(void *)&({})", context.local(capture.id)))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            c,
            "{indent}    suz_spawn_env_{id} suz_spawn_values_{id} = {{ {values} }};"
        )
        .unwrap();
    }
    let tasks = spawns
        .iter()
        .zip(&functions)
        .map(|(spawn, id)| {
            let environment = if spawn.captures.is_empty() {
                "NULL".to_owned()
            } else {
                format!("&suz_spawn_values_{id}")
            };
            format!("{{ .run = suz_spawn_{id}, .environment = {environment} }}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(
        c,
        "{indent}    suz_parallel_task suz_parallel_tasks_{group}[{}] = {{ {tasks} }};",
        spawns.len()
    )
    .unwrap();
    writeln!(
        c,
        "{indent}    const uint64_t suz_parallel_error_{group} = suz_parallel(suz_parallel_tasks_{group}, {}, {}, {}, {});",
        spawns.len(),
        super::expressions::c_string(&context.source_name),
        location.line,
        location.column
    )
    .unwrap();
    if context.fallible {
        let failure = super::errors::fail(
            None,
            &format!("suz_parallel_error_{group}"),
            depth + 1,
            context,
        );
        writeln!(
            c,
            "{indent}    if (__builtin_expect(suz_parallel_error_{group} != 0, 0)) {{ {failure} }}"
        )
        .unwrap();
    } else {
        writeln!(c, "{indent}    (void)suz_parallel_error_{group};").unwrap();
    }
    writeln!(c, "{indent}}}").unwrap();
}

/// 子の本体を `static void suz_spawn_N(void *environment, uint64_t *suz_error)` として出力する。
fn function(spawn: &CheckedSpawn, context: &mut ExpressionContext) -> usize {
    let id = context.next_spawn_function;
    context.next_spawn_function += 1;
    let saved_immutable_locals = std::mem::take(&mut context.immutable_locals);
    context.immutable_locals = spawn
        .captures
        .iter()
        .filter(|capture| {
            saved_immutable_locals.contains(&capture.id) || capture.outer != capture.inner
        })
        .map(|capture| capture.id)
        .collect();
    let report_function = format!("{}::<spawn>", context.report_function);
    let saved_report_function = std::mem::replace(&mut context.report_function, report_function);
    // 計測の木は呼び出し元のスレッドだけが更新する。子の作業領域は木に記録しない。
    let saved_report = context.arena_report.take();
    let saved_recovery = context.recovery.take();
    let saved_temporaries = std::mem::take(&mut context.temporaries);
    let saved_environments = std::mem::take(&mut context.closure_environments);
    let saved_bulk = std::mem::take(&mut context.bulk_bindings);
    let saved_references = std::mem::replace(
        &mut context.references,
        spawn.captures.iter().map(|capture| capture.id).collect(),
    );
    // 読み取り専用にした参照は、子の入口で変換した値を局所変数に置く。
    let mut converted = String::new();
    for capture in spawn.captures.iter().filter(|c| c.outer != c.inner) {
        let value = super::expressions::expression(
            &CheckedExpression {
                proof: 0,
                ty: capture.inner,
                value: Value::Cast(Box::new(CheckedExpression {
                    proof: 0,
                    ty: capture.outer,
                    value: Value::Local(capture.id),
                })),
            },
            context,
        );
        writeln!(
            converted,
            "    const {} suz_local_{} = {value};\n    (void)suz_local_{};",
            capture.inner.c_name(),
            capture.id,
            capture.id
        )
        .unwrap();
    }
    for capture in spawn.captures.iter().filter(|c| c.outer != c.inner) {
        context.references.remove(&capture.id);
        if capture.inner.array_id().is_some() {
            super::arrays::cache(&mut converted, capture.id, capture.inner, "    ", context);
        }
    }
    let saved_result = context.function_result.replace(crate::ast::Type::Void);
    let saved_fallible = std::mem::replace(&mut context.fallible, true);
    let mut body = String::from("    *suz_error = 0;\n");
    let saved_cleanups = super::cleanups::enter_function(&spawn.statements, context);
    emit_block(&mut body, &spawn.statements, 1, &mut 0, context);
    super::cleanups::leave_function(saved_cleanups, context);
    let mut definition = String::new();
    if !spawn.captures.is_empty() {
        writeln!(definition, "typedef struct {{").unwrap();
        for index in 0..spawn.captures.len() {
            writeln!(definition, "    void *capture_{index};").unwrap();
        }
        writeln!(definition, "}} suz_spawn_env_{id};").unwrap();
    }
    writeln!(
        definition,
        "static void suz_spawn_{id}(void *environment, uint64_t *suz_error) {{\n    (void)environment;"
    )
    .unwrap();
    for (index, capture) in spawn.captures.iter().enumerate() {
        let local = capture.id;
        writeln!(
            definition,
            "    {} *const suz_ref_{local} = ((suz_spawn_env_{id} *)environment)->capture_{index};\n    (void)suz_ref_{local};",
            capture.outer.c_name()
        )
        .unwrap();
        if capture.outer == capture.inner
            && capture.outer.array_id().is_some()
            && context.immutable_locals.contains(&local)
        {
            super::arrays::cache(&mut definition, local, capture.outer, "    ", context);
        }
    }
    for (index, ty) in context.temporaries.iter().enumerate() {
        writeln!(definition, "    {} suz_cmp_{index};", ty.c_name()).unwrap();
    }
    for declaration in &context.closure_environments {
        writeln!(definition, "    {declaration}").unwrap();
    }
    definition.push_str(&converted);
    definition.push_str(&body);
    definition.push_str("}\n\n");
    // 入れ子の子・クロージャ・値ブロックは、外側の本体より先に出力済み。
    context.functions.push_str(&definition);
    context.fallible = saved_fallible;
    context.function_result = saved_result;
    context.references = saved_references;
    context.bulk_bindings = saved_bulk;
    context.closure_environments = saved_environments;
    context.temporaries = saved_temporaries;
    context.recovery = saved_recovery;
    context.arena_report = saved_report;
    context.report_function = saved_report_function;
    context.immutable_locals = saved_immutable_locals;
    id
}
