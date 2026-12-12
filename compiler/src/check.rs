//! ASTの名前・型・値と制御の条件を検査し、C生成へ渡すIRを作る。具体的な判定は子モジュールに分担する。
//!
//! 利用元: [`crate::analyze`]。

mod arena;
mod arrays;
mod cleanup;
mod closures;
mod constants;
mod contracts;
mod control;
mod declarations;
mod diagnostic_help;
mod diagnostics;
pub(super) mod display;
mod errors;
pub(crate) mod exact;
mod expression;
mod failures;
mod ffi;
mod function_values;
mod functions;
mod generic;
pub(crate) mod ir;
mod matches;
mod methods;
mod operator_methods;
mod proof_diagnostics;
mod ranges;
mod scope;
mod statements;
mod text;
mod text_parse;
mod text_structure;
mod type_match;
mod type_parameters;
mod value_facts;
mod writes;

use crate::{Diagnostic, ast::Program};
pub(crate) use ir::{
    CheckedExpression, CheckedHandler, CheckedProgram, CheckedStatement, IntegerOperation, Value,
};

pub(crate) fn check(program: &Program) -> Result<CheckedProgram, Diagnostic> {
    let result = functions::check(program);
    if let Err(error) = &result
        && proof_diagnostics::needs_trace(error)
        && let Err(traced) = proof_diagnostics::with_trace(|| functions::check(program))
        && (traced.rule(), traced.line, traced.column) == (error.rule(), error.line, error.column)
    {
        return Err(traced);
    }
    result
}

/// 数値型名を使える場所は、式の値に依存しない宣言の制約として収集する。
pub(crate) fn validate_declarations(program: &Program) -> Result<(), Diagnostic> {
    generic::validate(program)
}

#[cfg(test)]
#[path = "check/tests/bools.rs"]
mod bool_tests;
#[cfg(test)]
#[path = "check/tests/chains.rs"]
mod chain_tests;
#[cfg(test)]
#[path = "check/tests/comparisons.rs"]
mod comparison_tests;
#[cfg(test)]
#[path = "check/tests/floats.rs"]
mod float_tests;
#[cfg(test)]
#[path = "check/tests/branches.rs"]
mod if_tests;
#[cfg(test)]
#[path = "check/tests/logical.rs"]
mod logical_tests;
#[cfg(test)]
#[path = "check/tests/loops.rs"]
mod loop_tests;
#[cfg(test)]
#[path = "check/tests/bindings.rs"]
mod tests;

#[cfg(test)]
#[path = "check/tests/generic.rs"]
mod generic_tests;
