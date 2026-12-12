//! 値ブロックをCの補助関数にし、捕捉した外側の束縛を引数で渡す。
//!
//! 利用元: [`crate::codegen::expressions`]。

use super::{ExpressionContext, expressions::expression, statements::emit_statements};
use crate::{
    ast::Type,
    check::{CheckedExpression, CheckedStatement},
};
use std::fmt::Write;

pub(super) fn emit(
    statements: &[CheckedStatement],
    value: &CheckedExpression,
    captures: &[(usize, Type, bool)],
    context: &mut ExpressionContext,
) -> String {
    if statements.is_empty() {
        return expression(value, context);
    }
    let id = context.next_block;
    context.next_block += 1;
    let arguments = captures
        .iter()
        .map(|(id, _, _)| format!("&({})", context.local(*id)))
        .collect::<Vec<_>>()
        .join(", ");
    let saved_references = std::mem::replace(
        &mut context.references,
        captures.iter().map(|(id, _, _)| *id).collect(),
    );
    let saved_immutable_locals = std::mem::take(&mut context.immutable_locals);
    context.immutable_locals = captures
        .iter()
        .filter(|(id, _, _)| saved_immutable_locals.contains(id))
        .map(|(id, _, _)| *id)
        .collect();
    let saved_recovery = context.recovery.take();
    let saved_temporaries = std::mem::take(&mut context.temporaries);
    let saved_environments = std::mem::take(&mut context.closure_environments);
    let saved_cleanups = super::cleanups::enter_function(statements, context);
    let mut body = String::new();
    // 末尾の値を先に評価して保持し、その後に値ブロックの後始末を実行する。
    context.cleanups.push(super::cleanups::Cleanup::Scope);
    emit_statements(&mut body, statements, 1, &mut 0, context);
    let result = expression(value, context);
    let returned = super::cleanups::returning(result, value.ty, 1, context);
    writeln!(body, "    {returned}").unwrap();
    super::cleanups::leave_function(saved_cleanups, context);
    let parameters = captures
        .iter()
        .map(|(id, ty, mutable)| {
            format!(
                "{}{} *suz_ref_{id}",
                if *mutable { "" } else { "const " },
                ty.c_name()
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut function = format!(
        "static inline {} suz_block_{id}({}) {{\n",
        value.ty.c_name(),
        if parameters.is_empty() {
            "void"
        } else {
            &parameters
        }
    );
    for (id, ty, _) in captures {
        if ty.array_id().is_some() && context.immutable_locals.contains(id) {
            super::arrays::cache(&mut function, *id, *ty, "    ", context);
        }
    }
    for (index, ty) in context.temporaries.iter().enumerate() {
        writeln!(function, "    {} suz_cmp_{index};", ty.c_name()).unwrap();
    }
    for declaration in &context.closure_environments {
        writeln!(function, "    {declaration}").unwrap();
    }
    function.push_str(&body);
    function.push_str("}\n\n");
    // 入れ子の補助関数は、呼び出す側より前に出力済み。
    context.functions.push_str(&function);
    context.recovery = saved_recovery;
    context.temporaries = saved_temporaries;
    context.closure_environments = saved_environments;
    context.references = saved_references;
    context.immutable_locals = saved_immutable_locals;
    format!("suz_block_{id}({arguments})")
}
