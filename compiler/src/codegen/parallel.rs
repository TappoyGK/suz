//! `parallel` の各子をCの関数へ切り出し、ランタイム（`suz_parallel.h`）へ渡す。
//! 子は外側の局所変数をポインタの環境で受け取り、失敗はエラーの値として子の記録へ書く。
//! 主な対象規則: `[runtime.parallel]`・`[runtime.parallel-fail]`。

use super::{ExpressionContext, statements::emit_block};
use crate::{
    ast::Location,
    check::ir::{
        CheckedExpression, CheckedFor, CheckedForTarget, CheckedSpawn, CheckedStatement,
        SpawnCapture, Value,
    },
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
        .map(|spawn| function(&spawn.captures, &spawn.statements, None, context))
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
        super::expressions::c_string(context.file_name(location.line)),
        context.file_line(location.line),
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

/// `parallel for` の反復の情報。
struct Iteration<'a> {
    body: &'a CheckedFor,
    target: crate::ast::Type,
}

/// 子の本体を `static void suz_spawn_N(void *environment, uint64_t *suz_error)` として出力する。
/// `parallel for` は、まとまりの関数 `static void suz_pfor_chunk_N(void *environment, uint64_t *suz_chunk_error)`
/// のループの中に本体を直接置く。反復ごとに変わらない値はループの前で求め、位置の添字と要素は
/// ループの中で局所変数に置く。
fn function(
    captures: &[SpawnCapture],
    statements: &[CheckedStatement],
    iteration: Option<Iteration<'_>>,
    context: &mut ExpressionContext,
) -> usize {
    let id = context.next_spawn_function;
    context.next_spawn_function += 1;
    let saved_immutable_locals = std::mem::take(&mut context.immutable_locals);
    context.immutable_locals = captures
        .iter()
        .filter(|capture| {
            saved_immutable_locals.contains(&capture.id) || capture.outer != capture.inner
        })
        .map(|capture| capture.id)
        .collect();
    let report_function = format!(
        "{}::<{}>",
        context.report_function,
        if iteration.is_some() {
            "parallel for"
        } else {
            "spawn"
        }
    );
    let saved_report_function = std::mem::replace(&mut context.report_function, report_function);
    // 計測の木は呼び出し元のスレッドだけが更新する。子の作業領域は木に記録しない。
    let saved_report = context.arena_report.take();
    let saved_recovery = context.recovery.take();
    let saved_temporaries = std::mem::take(&mut context.temporaries);
    let saved_environments = std::mem::take(&mut context.closure_environments);
    let saved_bulk = std::mem::take(&mut context.bulk_bindings);
    let saved_references = std::mem::replace(
        &mut context.references,
        captures.iter().map(|capture| capture.id).collect(),
    );
    // 読み取り専用にした参照は、子の入口で変換した値を局所変数に置く。
    let mut converted = String::new();
    // `parallel for` で反復ごとに変わる位置・添字・要素。まとまりのループの中に置く。
    let mut per_iteration = String::new();
    for capture in captures.iter().filter(|c| c.outer != c.inner) {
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
    for capture in captures.iter().filter(|c| c.outer != c.inner) {
        context.references.remove(&capture.id);
        if capture.inner.array_id().is_some() {
            super::arrays::cache(&mut converted, capture.id, capture.inner, "    ", context);
        }
    }
    // 反復の位置から、対象の配列の寸法・添字・要素を局所変数に置く。
    if let Some(iteration) = &iteration {
        let loop_id = iteration.body.id;
        let array = context
            .arrays
            .get(iteration.target.array_id().expect("配列の対象"))
            .clone();
        writeln!(
            converted,
            "    const {ty} suz_iter_{loop_id} = suz_frame->target;",
            ty = iteration.target.c_name()
        )
        .unwrap();
        super::arrays::iteration_prologue(
            &mut converted,
            "    ",
            loop_id,
            &array,
            iteration.target,
        );
        // 反復数はチャンクの側で使うので、ここでは使わない寸法がある。
        for dimension in 0..array.rank() {
            if array.runtime_dim_index(dimension).is_some() {
                writeln!(
                    converted,
                    "    (void)suz_iter_length_{loop_id}_{dimension};"
                )
                .unwrap();
            }
        }
        super::arrays::iteration_locals(
            &mut per_iteration,
            "    ",
            iteration.body.index,
            iteration.body.discard_value,
            loop_id,
            iteration.body.variable_type,
            &array,
            context,
        );
    }
    let saved_result = context.function_result.replace(crate::ast::Type::Void);
    let saved_fallible = std::mem::replace(&mut context.fallible, true);
    let mut body = String::from("    *suz_error = 0;\n");
    let saved_cleanups = super::cleanups::enter_function(statements, context);
    let saved_exit = context.iteration_exit.take();
    if let Some(iteration) = &iteration {
        // 反復の本体をまとまりのループの中に直接置き、反復ごとに変わらない値はループの前で
        // 1回だけ求める。失敗はラベルへ移ってこの反復だけを終え、`continue` も同じ反復を
        // 終える（[parallel.for-escape]）。
        let label = format!("suz_iteration_end_{id}");
        context.iteration_exit = Some(label.clone());
        context.cleanups.push(super::cleanups::Cleanup::Loop);
        body = format!(
            "    *suz_chunk_error = 0;\n    for (int32_t suz_pos_{pos} = (int32_t)suz_range->start; suz_pos_{pos} < (int32_t)suz_range->end; ++suz_pos_{pos}) {{\n        uint64_t suz_iteration_error = 0;\n        {{\n        uint64_t *const suz_error = &suz_iteration_error;\n        (void)suz_error;\n{per_iteration}        do {{\n",
            pos = iteration.body.id
        );
        emit_block(&mut body, statements, 3, &mut 0, context);
        body.push_str(&format!(
            "        }} while (0);\n        }}\n        {label}: __attribute__((unused));\n        if (suz_iteration_error != 0 && *suz_chunk_error == 0) *suz_chunk_error = suz_iteration_error;\n    }}\n"
        ));
        context.cleanups.pop();
    } else {
        emit_block(&mut body, statements, 1, &mut 0, context);
    }
    super::cleanups::leave_function(saved_cleanups, context);
    context.iteration_exit = saved_exit;
    let mut definition = String::new();
    if !captures.is_empty() || iteration.is_some() {
        writeln!(definition, "typedef struct {{").unwrap();
        for index in 0..captures.len() {
            writeln!(definition, "    void *capture_{index};").unwrap();
        }
        if iteration.is_some() {
            writeln!(definition, "    const void *target;").unwrap();
        }
        writeln!(definition, "}} suz_spawn_env_{id};").unwrap();
    }
    if let Some(iteration) = &iteration {
        // まとまりの入口で取り込みと対象を1回だけ写すフレーム。反復の関数はインライン化され、
        // フレームはアドレスの漏れない局所変数になるので、取り込みを反復ごとに読み直さない。
        writeln!(definition, "typedef struct {{").unwrap();
        for (index, capture) in captures.iter().enumerate() {
            writeln!(
                definition,
                "    {} capture_{index};",
                capture.outer.c_name()
            )
            .unwrap();
        }
        writeln!(
            definition,
            "    {} target;\n}} suz_pfor_frame_{id};",
            iteration.target.c_name()
        )
        .unwrap();
        // まとまりの入口で取り込みと対象を1回だけフレームへ写す。
        writeln!(
            definition,
            "static void suz_pfor_chunk_{id}(void *environment, uint64_t *suz_chunk_error) {{\n    const suz_parallel_range *const suz_range = environment;\n    const suz_spawn_env_{id} *const suz_environment = suz_range->environment;\n    suz_pfor_frame_{id} suz_frame_value = {{ {frame} }};\n    suz_pfor_frame_{id} *const suz_frame = &suz_frame_value;",
            frame = captures
                .iter()
                .enumerate()
                .map(|(index, capture)| format!(
                    "*({} *)suz_environment->capture_{index}",
                    capture.outer.c_name()
                ))
                .chain([format!(
                    "*(const {} *)suz_environment->target",
                    iteration.target.c_name()
                )])
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
    } else {
        writeln!(
            definition,
            "static void suz_spawn_{id}(void *environment, uint64_t *suz_error) {{\n    (void)environment;"
        )
        .unwrap();
    }
    for (index, capture) in captures.iter().enumerate() {
        let local = capture.id;
        let source = if iteration.is_some() {
            format!("&suz_frame->capture_{index}")
        } else {
            format!("((suz_spawn_env_{id} *)environment)->capture_{index}")
        };
        writeln!(
            definition,
            "    {} *const suz_ref_{local} = {source};\n    (void)suz_ref_{local};",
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

/// `parallel for`（[runtime.parallel-for]）。対象を一度だけ評価し、反復の位置をチャンクに分けて
/// ランタイムへ渡す。反復数が0なら何もしない。
pub(super) fn emit_for(
    c: &mut String,
    location: Location,
    body: &CheckedFor,
    captures: &[SpawnCapture],
    depth: usize,
    context: &mut ExpressionContext,
) {
    context.uses_parallel = true;
    let indent = "    ".repeat(depth);
    let CheckedForTarget::Array(target) = &body.target else {
        unreachable!("parallel for の対象は配列")
    };
    let loop_id = body.id;
    let array = context
        .arrays
        .get(target.ty.array_id().expect("配列の対象"))
        .clone();
    let ty = target.ty.c_name();
    let value = super::expressions::expression(target, context);
    let id = function(
        captures,
        &body.body,
        Some(Iteration {
            body,
            target: target.ty,
        }),
        context,
    );
    let count = match array.dims[0] {
        Some(dim) => format!("(size_t){}", dim.count_i128()),
        None => format!(
            "(size_t)suz_iter_{loop_id}.lengths[{}]",
            array.runtime_dim_index(0).expect("実行時の寸法")
        ),
    };
    let mut values = captures
        .iter()
        .map(|capture| format!("(void *)&({})", context.local(capture.id)))
        .collect::<Vec<_>>();
    values.push(format!("(const void *)&suz_iter_{loop_id}"));
    let values = values.join(", ");
    writeln!(
        c,
        "{indent}{{\n{indent}    const {ty} suz_iter_{loop_id} = {value};\n{indent}    const size_t suz_pfor_count_{id} = {count};\n{indent}    if (suz_pfor_count_{id} > 0) {{\n{indent}        suz_spawn_env_{id} suz_spawn_values_{id} = {{ {values} }};\n{indent}        const size_t suz_pfor_chunks_{id} = suz_parallel_chunks(suz_pfor_count_{id});\n{indent}        suz_parallel_range suz_pfor_ranges_{id}[suz_pfor_chunks_{id}];\n{indent}        suz_parallel_task suz_pfor_tasks_{id}[suz_pfor_chunks_{id}];\n{indent}        for (size_t suz_k = 0; suz_k < suz_pfor_chunks_{id}; ++suz_k) {{\n{indent}            suz_pfor_ranges_{id}[suz_k] = (suz_parallel_range){{ .environment = &suz_spawn_values_{id}, .start = suz_pfor_count_{id} * suz_k / suz_pfor_chunks_{id}, .end = suz_pfor_count_{id} * (suz_k + 1) / suz_pfor_chunks_{id} }};\n{indent}            suz_pfor_tasks_{id}[suz_k].run = suz_pfor_chunk_{id};\n{indent}            suz_pfor_tasks_{id}[suz_k].environment = &suz_pfor_ranges_{id}[suz_k];\n{indent}        }}\n{indent}        const uint64_t suz_parallel_error_{id} = suz_parallel(suz_pfor_tasks_{id}, suz_pfor_chunks_{id}, {source}, {line}, {column});",
        source = super::expressions::c_string(context.file_name(location.line)),
        line = context.file_line(location.line),
        column = location.column
    )
    .unwrap();
    if context.fallible {
        let failure = super::errors::fail(
            None,
            &format!("suz_parallel_error_{id}"),
            depth + 2,
            context,
        );
        writeln!(
            c,
            "{indent}        if (__builtin_expect(suz_parallel_error_{id} != 0, 0)) {{ {failure} }}"
        )
        .unwrap();
    } else {
        writeln!(c, "{indent}        (void)suz_parallel_error_{id};").unwrap();
    }
    writeln!(c, "{indent}    }}\n{indent}}}").unwrap();
}
