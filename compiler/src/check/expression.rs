//! 式の型を推論して検査し、型と参照先を持つIRの式へ変換する。構文別の判定は子モジュールへ渡す。
//!
//! 利用元: [`crate::check::statements`]、[`crate::check::functions`]。
//! 主な対象規則: `[decl.local-scope]`、`[enum.access]`、`[num.fn-convert]`。

use crate::check::generic::domain;
use crate::check::scope::Scope;
pub(super) mod blocks;
mod branches;
pub(in crate::check) mod casts;
mod operators;
pub(super) mod slices;
pub(crate) mod structs;

use super::ir::{CheckedExpression, Value};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FloatType, IntegerType, Location, Type},
};

// オペランドの型を保つ式をたどって、既知の型を探す。数値リテラルは既定型を選ぶ前に他方の型を受け取る。
mod types;
use types::literal;
pub(super) use types::{default_type, has_float_source, joined_type, operand_type};
pub(in crate::check) use types::{integer_literal, scalar_literal};

/// 未確定の値について、成功した宣言から保持した型だけを返す。式の型ヒントは使わない。
pub(super) fn unavailable_type(expr: &Expression, scope: &Scope) -> Option<Type> {
    match &expr.kind {
        ExpressionKind::Group(inner) => unavailable_type(inner, scope),
        ExpressionKind::Name(name)
            if scope.invalid_constants.contains_key(name) && !scope.contains_key(name) =>
        {
            scope.unavailable_types.get(name).copied()
        }
        _ => None,
    }
}

// ポインターを鍵とする項目が式や束縛より長く残らないようにする。
struct HintSession<'a>(&'a Scope);
impl<'a> HintSession<'a> {
    fn new(scope: &'a Scope) -> Self {
        if scope.hint_depth.get() == 0 {
            scope.type_hints.borrow_mut().clear();
            scope.float_hints.borrow_mut().clear();
        }
        scope.hint_depth.set(scope.hint_depth.get() + 1);
        Self(scope)
    }
}
impl Drop for HintSession<'_> {
    fn drop(&mut self) {
        self.0.hint_depth.set(self.0.hint_depth.get() - 1);
        if self.0.hint_depth.get() == 0 {
            self.0.type_hints.borrow_mut().clear();
            self.0.float_hints.borrow_mut().clear();
        }
    }
}

#[inline(never)]
fn check_array_reduction(
    expr: &Expression,
    required: Option<Type>,
    bindings: &Scope,
    widen: Widening,
    argument: Option<super::generic::Family>,
) -> Result<CheckedExpression, Diagnostic> {
    let checked = super::arrays::reduction::check(expr, required, bindings)?;
    if let Some(to) = required
        && to != checked.ty
    {
        if widen.accepts(checked.ty, to) {
            return Ok(CheckedExpression {
                proof: 0,
                ty: to,
                value: Value::Cast(Box::new(checked)),
            });
        }
        return Err(conversion_error(
            expr.start_location(),
            checked.ty,
            to,
            argument,
            false,
            checked.ty.name(),
            to.name(),
        ));
    }
    Ok(checked)
}

#[inline(never)]
fn check_name(
    name: &str,
    location: crate::ast::Location,
    bindings: &Scope,
    required: Option<Type>,
    widen: Widening,
    argument: Option<super::generic::Family>,
) -> Result<CheckedExpression, Diagnostic> {
    if let Some(error) = bindings.invalid_constants.get(name)
        && !bindings.contains_key(name)
    {
        if let (Some(&from), Some(to)) = (bindings.unavailable_types.get(name), required)
            && from != to
            && !(from == Type::Symbol && to == Type::Text)
            && domain::judge(from, to, |from, to| widen.accepts(from, to))
                == domain::Judgment::Invalid
        {
            let candidate = conversion_error(
                location,
                from,
                to,
                argument,
                false,
                &bindings.type_name(from),
                &bindings.type_name(to),
            );
            if (candidate.line, candidate.column) < (error.line, error.column) {
                return Err(candidate);
            }
        }
        return Err(error.clone());
    }
    let binding = bindings.get(name).ok_or_else(|| {
        location.error(
            ErrorKind::InvalidSource,
            if bindings.uncaptured.contains(name) {
                crate::diagnostic!(
                    "closure.scope",
                    "outer binding '{name}' must be listed in the capture list"
                )
            } else if name == "self" {
                crate::diagnostic!(
                    "method.self-keyword",
                    "self is only available in a method or an explicit capture"
                )
            } else {
                crate::diagnostic!("decl.local-scope", "binding '{name}' is not in scope")
            },
        )
    })?;
    if matches!(binding.ty, Type::Function(_)) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fn.call-only",
                "call-only parameters can only be called or forwarded by name"
            ),
        ));
    }
    Ok(binding.constant.unwrap_or(CheckedExpression {
        proof: 0,
        ty: binding.ty,
        value: Value::Local(binding.id),
    }))
}

pub(super) fn expression(
    expr: &Expression,
    expected: Option<Type>,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let _hints = HintSession::new(bindings);
    let checked = expression_inner(expr, expected, bindings, Widening::None, None)?;
    super::text::register_constants(&checked, bindings);
    Ok(checked)
}

// 数値の拡大変換は、conv.widen-placesに列挙した文脈だけで有効にする。
pub(super) fn coerced(
    expr: &Expression,
    expected: Option<Type>,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let _hints = HintSession::new(bindings);
    let checked = expression_inner(expr, expected, bindings, Widening::All, None)?;
    super::text::register_constants(&checked, bindings);
    Ok(checked)
}

// この文脈は引数の境界だけに適用する。括弧はその境界を保ち、
// textの直接テンプレートだけ現在の作業領域への組み立てを許す。
pub(super) fn call_argument(
    expr: &Expression,
    expected: Type,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let _hints = HintSession::new(bindings);
    let mut direct = expr;
    while let ExpressionKind::Group(inner) = &direct.kind {
        direct = inner;
    }
    let checked = if expected == Type::Text
        && let ExpressionKind::Template(parts) = &direct.kind
    {
        let mut checked = super::text::argument(parts, direct.location, bindings)?;
        finish_expression(&mut checked, direct, bindings);
        checked
    } else {
        expression_inner(expr, Some(expected), bindings, Widening::All, None)?
    };
    super::text::register_constants(&checked, bindings);
    Ok(checked)
}

/// externの呼び出しの実引数。型付きポインタの仮引数には、同じ要素型の非nil配列も渡せる。
pub(super) fn extern_argument(
    expr: &Expression,
    expected: Type,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    interrupt_destination(expr, expected)?;
    let _hints = HintSession::new(bindings);
    let checked = expression_inner(
        expr,
        Some(expected),
        bindings,
        Widening::ExternArgument,
        None,
    )?;
    super::text::register_constants(&checked, bindings);
    Ok(checked)
}

/// Cへ渡す関数ポインタの置き場（externの関数の仮引数と、externの構造体のフィールド）に書く値は、
/// interrupt fnの名前と、nil許容ならnilだけである（[interrupt.pass]）。束縛した値とフィールドから
/// 読んだ値は、束縛・局所変数への代入・分岐の結果には使えるが、ここへは渡せない。
/// `target` は置き場の型、主位置は渡した式の先頭。
pub(super) fn interrupt_destination(expr: &Expression, target: Type) -> Result<(), Diagnostic> {
    if let Type::Interrupt(_, nilable) = target
        && !matches!(expr.kind, ExpressionKind::FunctionValue { .. })
        && !(nilable && matches!(expr.kind, ExpressionKind::Nil))
    {
        return Err(expr.start_location().error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "interrupt.pass",
                "interrupt fn parameters and fields accept only fn followed by an interrupt fn name{}",
                if nilable { ", or nil" } else { "" }
            ),
        ));
    }
    Ok(())
}

// この文脈は引数の境界だけに適用する。括弧はその境界を保ち、
// その他の部分式はそれぞれ通常の検査文脈を使う。
pub(super) fn generic_argument(
    expr: &Expression,
    expected: Type,
    family: super::generic::Family,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let _hints = HintSession::new(bindings);
    let checked = expression_inner(expr, Some(expected), bindings, Widening::All, Some(family))?;
    super::text::register_constants(&checked, bindings);
    Ok(checked)
}

#[derive(Clone, Copy)]
enum Widening {
    None,
    All,
    FloatDestination,
    /// externの型付きポインタ仮引数。数値の拡大に加え、非nil配列の先頭ポインタを受け付ける。
    ExternArgument,
}
impl Widening {
    fn accepts(self, from: Type, to: Type) -> bool {
        from == to
            || from.lifts_to(to)
            || (match self {
                Self::None => false,
                Self::All | Self::ExternArgument => true,
                Self::FloatDestination => to.is_float(),
            } && super::exact::widening(from, to))
    }
}

pub(super) fn floating_operand(
    expr: &Expression,
    ty: Type,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let _hints = HintSession::new(bindings);
    let checked = expression_inner(expr, Some(ty), bindings, Widening::FloatDestination, None)?;
    super::text::register_constants(&checked, bindings);
    Ok(checked)
}

// 型検査と同時に必要な解析を記録し、無関係な本体をもう一度走査しない。
fn expression_inner(
    expr: &Expression,
    required: Option<Type>,
    bindings: &Scope,
    widen: Widening,
    argument: Option<super::generic::Family>,
) -> Result<CheckedExpression, Diagnostic> {
    // 原子セルの値を置ける位置か（[atomic.copy]）。フィールドの読み出しの被演算子のうち、
    // その場所から読む形（名前・参照外し・フィールドの読み出しと、それらを囲む括弧）は
    // 値を複製しないので、読んだフィールドの値の型で判定する。ほかの形は値を複製する。
    let slot = bindings.cells.slot.replace(false);
    let place = |e: &Expression| {
        let mut e = e;
        while let ExpressionKind::Group(inner) = &e.kind {
            e = inner;
        }
        matches!(
            e.kind,
            ExpressionKind::Name(_) | ExpressionKind::Deref(_) | ExpressionKind::Field { .. }
        )
    };
    // `#` メソッドの受け手は、呼び出し元の受け手そのものを表し、値を複製しない
    // （[method.self-write]）。受け手の式には、セルを含む値を書ける。
    let slot = slot || matches!(expr.kind, ExpressionKind::Receiver { mutable: true, .. });
    if matches!(&expr.kind, ExpressionKind::Field { target, .. } if place(target))
        || (slot && matches!(expr.kind, ExpressionKind::Group(_)))
    {
        bindings.cells.slot.set(true);
    }
    let checked = if bindings.invalid_ranges.is_empty() {
        expression_checked(expr, required, bindings, widen, argument)
    } else {
        expression_with_invalid_ranges(expr, required, bindings, widen, argument)
    };
    bindings.cells.slot.set(false);
    let mut checked = checked.map_err(|error| failed_result_operand(error, expr, bindings))?;
    if !slot && super::atomic::holds(checked.ty, bindings) {
        return Err(super::atomic::copy_error(expr.location));
    }
    finish_expression(&mut checked, expr, bindings);
    Ok(checked)
}

/// 戻り値型を決められなかった関数の呼び出しを被演算子・受け手・実引数に持つ式は、その決まらない
/// 型を必要とする判定（演算子・メソッドの候補、推論）を候補にしない（[type.typeof]・
/// [diagnostic.dependent]）。子の式をそれぞれ検査し、その型によらず成り立つ違反（決まらない呼び出しを
/// 含まない子の違反を含む）と、その関数の元の違反のうち、主位置が先のものを返す。汎用の呼び出しの
/// 推論の違反は [`super::type_parameters`] で扱う。
fn failed_result_operand(error: Diagnostic, expr: &Expression, bindings: &Scope) -> Diagnostic {
    if bindings.invalid_constants.is_empty() {
        return error;
    }
    let Some(invalid) = super::contracts::invalid_call(expr, bindings) else {
        return error;
    };
    // 返ってきた違反が元の違反そのものなら、ほかの子の独立した違反と比べる。そうでなければ、
    // 決まらない型を必要とする判定の違反だけを置き換える。
    let original =
        (invalid.line, invalid.column, invalid.rule()) == (error.line, error.column, error.rule());
    if !original
        && (matches!(expr.kind, ExpressionKind::Call { .. })
            || !matches!(
                error.rule(),
                "operator.overload"
                    | "operator.unary"
                    | "expr.operator-types"
                    | "method.call"
                    | "generic.inference"
                    | "generic.type-arguments"
            ))
    {
        return error;
    }
    struct Children<'ast>(Vec<&'ast Expression>);
    impl<'ast> crate::ast::visit::Visitor<'ast> for Children<'ast> {
        fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
            self.0.push(expr);
            Ok(())
        }
    }
    let mut failures = super::failures::Failures::default();
    failures.record(invalid);
    // 受け手の型が決まっていてメソッドが見つからない（または受け手の記号が合わない）違反は、
    // 決まらない呼び出しによらず成り立つ。
    if let Some(missing) = method_failure(expr, bindings) {
        failures.record(missing);
    }
    // 汎用でない関数の呼び出しの実引数は、仮引数の型を要求される型として検査する。仮引数の型は
    // 決まらない呼び出しによらず決まっている。
    if let Some((arguments, parameters, kind)) = concrete_parameters(expr, bindings) {
        for (argument, &parameter) in arguments.iter().zip(&parameters) {
            failures.accept(match kind {
                ArgumentKind::Extern => extern_argument(argument, parameter, bindings),
                ArgumentKind::Operator => coerced(argument, Some(parameter), bindings),
                ArgumentKind::Plain => {
                    super::function_values::argument(argument, parameter, bindings)
                }
            });
        }
        return failures.finish().err().unwrap_or(error);
    }
    let mut children = Children(Vec::new());
    let _ = crate::ast::visit::walk_expression(&mut children, expr);
    for child in children.0 {
        // 要求される型で型が決まる子（`nil` など）は、要求される型によらない部分だけを検査する。
        if needs_context(child) {
            failures.accept(context_free(child, bindings));
            continue;
        }
        failures.accept(expression_inner(child, None, bindings, Widening::All, None));
    }
    failures.finish().err().unwrap_or(error)
}

/// 受け手の型が決まっているメソッド呼び出しで、メソッドも関数値のフィールドも見つからない場合と、
/// 受け手の記号が宣言と合わない場合の [method.call]（[`super::methods::call`] と同じ判定と位置）。
fn method_failure(expr: &Expression, scope: &Scope) -> Option<Diagnostic> {
    let ExpressionKind::MethodCall {
        target,
        name: member,
        mutable,
        ..
    } = &expr.kind
    else {
        return None;
    };
    // 受け手の型が戻り値型の決まらない呼び出しから決まるなら（`e(x).m(1)`・`id(e(x)).m(1)`）、
    // 受け手の型は決まっていない（`operand_type` は `StaticOf` や仮の型を返す）。
    if scope.invalid_constants.is_empty() {
        // 決まらない呼び出しがない。
    } else if type_from_invalid_call(target, scope) {
        return None;
    }
    let ty = operand_type(target, scope)?;
    if matches!(ty.leaf(), Type::StaticOf(_)) {
        return None;
    }
    if matches!(ty.pointee().unwrap_or(ty), Type::Atomic(_) | Type::Knob(_)) {
        return None;
    }
    if let Some(name) = super::methods::resolved_name(ty, member, scope)
        && let Some(function) = scope.functions.get(&name)
    {
        let method = function.method?;
        if method.mutable == *mutable {
            return None;
        }
        return Some(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "method.call",
                "method receiver symbol does not match its declaration"
            ),
        ));
    }
    if !*mutable
        && let Type::Struct(id) = ty.pointee().unwrap_or(ty)
        && scope
            .structs
            .get(id)
            .fields
            .iter()
            .any(|f| f.name == *member)
    {
        return None;
    }
    Some(expr.location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("method.call", "unknown method '{member}'"),
    ))
}

/// 式の型が、戻り値型の決まらない呼び出し（`invalid_constants` の関数）の戻り値型から決まるか。
/// 呼び出しそのもの、括弧・演算の被演算子、型引数を決める実引数、フィールドの読み出し・添字・
/// メソッド呼び出しの対象、`ifexpr`・`matchexpr` の腕とブロックの値をたどる。添字の式・`ifexpr` の
/// 条件・汎用でない呼び出しの実引数・型を書いた構造体リテラルのフィールドなど、式の型を決めない
/// 部分はたどらない。
fn type_from_invalid_call(expr: &Expression, scope: &Scope) -> bool {
    let invalid = |name: &str| {
        scope.functions.contains_key(name) && scope.invalid_constants.contains_key(name)
    };
    match &expr.kind {
        ExpressionKind::Call {
            name, arguments, ..
        } => {
            if scope.contains_key(name) {
                return false;
            }
            if invalid(name) {
                return true;
            }
            let Some(signature) = scope.functions.get(name) else {
                return false;
            };
            arguments
                .iter()
                .zip(&signature.parameters)
                .any(|(argument, parameter)| {
                    (0..signature.type_parameters)
                        .any(|index| super::type_parameters::mentions(*parameter, index, scope))
                        && type_from_invalid_call(argument, scope)
                })
        }
        ExpressionKind::FunctionValue { name, .. } => invalid(name),
        ExpressionKind::Name(name) => !scope.contains_key(name) && invalid(name),
        ExpressionKind::Group(inner)
        | ExpressionKind::Negate(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::Deref(inner)
        | ExpressionKind::New(inner) => type_from_invalid_call(inner, scope),
        ExpressionKind::ArithmeticHandler { operand, .. } => type_from_invalid_call(operand, scope),
        ExpressionKind::Binary { left, right, .. } => {
            type_from_invalid_call(left, scope) || type_from_invalid_call(right, scope)
        }
        ExpressionKind::Field { target, .. }
        | ExpressionKind::Slice { target, .. }
        | ExpressionKind::MultiIndex { target, .. }
        | ExpressionKind::With { target, .. }
        | ExpressionKind::MethodCall { target, .. }
        | ExpressionKind::Invoke { target, .. } => type_from_invalid_call(target, scope),
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            branches
                .iter()
                .any(|(_, value)| type_from_invalid_call(value, scope))
                || type_from_invalid_call(otherwise, scope)
        }
        ExpressionKind::Match { arms, .. } => arms
            .iter()
            .any(|arm| type_from_invalid_call(&arm.body, scope)),
        ExpressionKind::MatchType { arms, .. } => arms
            .iter()
            .any(|arm| type_from_invalid_call(&arm.body, scope)),
        ExpressionKind::Block { value, .. } => type_from_invalid_call(value, scope),
        _ => false,
    }
}

/// 要求される型で型が決まる式（[`needs_context`]）の、要求される型によらず成り立つ違反。
/// 検査するのは、`new` の置き場所（[arena.new]）と、`ifexpr` の条件と腕（文のないブロックを通す）
/// だけ。そのほかの子（`nil`・バリアント・実行時テンプレート・クロージャ・`matchexpr`・値がそれらの、
/// 文のあるブロック）は、全体を検査しない。
pub(super) fn context_free(expr: &Expression, bindings: &Scope) -> Result<(), Diagnostic> {
    if !needs_context(expr) {
        return expression_inner(expr, None, bindings, Widening::All, None).map(|_| ());
    }
    match &expr.kind {
        ExpressionKind::Group(inner) => context_free(inner, bindings),
        ExpressionKind::New(_) => super::arena::new_placement(expr, bindings),
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            let mut failures = super::failures::Failures::default();
            for (condition, value) in branches {
                failures.accept(
                    expression_inner(condition, Some(Type::Bool), bindings, Widening::All, None)
                        .map(|_| ()),
                );
                failures.accept(context_free(value, bindings));
            }
            failures.accept(context_free(otherwise, bindings));
            failures.finish()
        }
        // 文のないブロック（`ifexpr` の腕）は、その値と同じ。
        ExpressionKind::Block { statements, value } if statements.is_empty() => {
            context_free(value, bindings)
        }
        // `matchexpr` の腕と文のあるブロックの値は、パターンや文で宣言した束縛を使うので、ここでは
        // 検査しない。
        _ => Ok(()),
    }
}

/// 汎用でない関数の呼び出しの実引数を、どう検査するか（[`super::functions::call`] と同じ分け方）。
#[derive(Clone, Copy)]
enum ArgumentKind {
    Extern,
    Operator,
    Plain,
}

/// 汎用でない関数の呼び出し（名前による呼び出し、受け手のあるメソッド呼び出し、関数値の呼び出し）
/// なら、その実引数と、仮引数の型と、検査の仕方を返す。仮引数の型は [`super::functions::call`]・
/// [`super::function_values::invoke`] と同じく決める。
fn concrete_parameters<'a>(
    expr: &'a Expression,
    scope: &Scope,
) -> Option<(&'a [Expression], Vec<Type>, ArgumentKind)> {
    match &expr.kind {
        ExpressionKind::Call {
            type_arguments,
            name,
            arguments,
        } => {
            if !type_arguments.is_empty() {
                return None;
            }
            if scope.contains_key(name) {
                let target = Expression {
                    kind: ExpressionKind::Name(name.clone()),
                    location: expr.location,
                    height: 1,
                };
                return value_parameters(&target, arguments, scope);
            }
            named_parameters(name, arguments, 0, scope)
        }
        ExpressionKind::Invoke { target, arguments } => value_parameters(target, arguments, scope),
        ExpressionKind::MethodCall {
            target,
            name: member,
            mutable,
            type_arguments,
            arguments,
        } => {
            if !type_arguments.is_empty() {
                return None;
            }
            let ty = operand_type(target, scope)?;
            if let Some(name) = super::methods::resolved_name(ty, member, scope)
                && scope.functions.contains_key(&name)
            {
                let method = scope.functions[&name].method?;
                if method.mutable != *mutable {
                    return None;
                }
                return named_parameters(&name, arguments, 1, scope);
            }
            // フィールドに格納した関数値の呼び出し。
            if *mutable {
                return None;
            }
            let Type::Struct(id) = ty.pointee().unwrap_or(ty) else {
                return None;
            };
            let field = scope
                .structs
                .get(id)
                .fields
                .iter()
                .find(|f| f.name == *member)?
                .ty;
            function_value_parameters(field, arguments, scope)
        }
        _ => None,
    }
}

/// 名前で呼ぶ汎用でない関数の仮引数（受け手の分 `skip` を除く）。
fn named_parameters<'a>(
    name: &str,
    arguments: &'a [Expression],
    skip: usize,
    scope: &Scope,
) -> Option<(&'a [Expression], Vec<Type>, ArgumentKind)> {
    let signature = scope.functions.get(name)?;
    if signature.type_parameters != 0
        || signature.is_generic()
        || signature.parameters.len() != arguments.len() + skip
    {
        return None;
    }
    let kind = if signature.external {
        ArgumentKind::Extern
    } else if signature.method.is_some_and(|m| m.operator.is_some()) {
        ArgumentKind::Operator
    } else {
        ArgumentKind::Plain
    };
    Some((arguments, signature.parameters[skip..].to_vec(), kind))
}

/// 関数値の呼び出しの仮引数。呼び出す式の型が決まらなければ `None`。
fn value_parameters<'a>(
    target: &Expression,
    arguments: &'a [Expression],
    scope: &Scope,
) -> Option<(&'a [Expression], Vec<Type>, ArgumentKind)> {
    function_value_parameters(operand_type(target, scope)?, arguments, scope)
}

fn function_value_parameters<'a>(
    ty: Type,
    arguments: &'a [Expression],
    scope: &Scope,
) -> Option<(&'a [Expression], Vec<Type>, ArgumentKind)> {
    let (Type::StaticFunction(id) | Type::Function(id)) = ty else {
        return None;
    };
    let parameters = scope.function_types.borrow()[id].parameters.clone();
    if parameters.len() != arguments.len() {
        return None;
    }
    Some((arguments, parameters, ArgumentKind::Plain))
}

/// 要求される型で型が決まる式（[diagnostic.dependent]）。単独で検査すると、元の式にない違反になる
/// ので、決まらない呼び出しの違反を置き換える候補にはしない。`nil`、バリアント、実行時テンプレート
/// （[symbol.template]）、要素のない `new #[]`、クロージャ、腕がそれらの `ifexpr`・`matchexpr`、
/// 値がそれらのブロック。
pub(super) fn needs_context(expr: &Expression) -> bool {
    match &expr.kind {
        ExpressionKind::Group(inner) => needs_context(inner),
        ExpressionKind::Nil
        | ExpressionKind::Variant { .. }
        | ExpressionKind::Template(_)
        | ExpressionKind::Closure(_) => true,
        ExpressionKind::New(inner) => matches!(
            &inner.kind,
            ExpressionKind::ArrayInit { values, .. } if values.is_empty()
        ),
        ExpressionKind::If {
            branches,
            otherwise,
        } => needs_context(otherwise) || branches.iter().any(|(_, value)| needs_context(value)),
        ExpressionKind::Match { arms, .. } => arms.iter().any(|arm| needs_context(&arm.body)),
        ExpressionKind::Block { value, .. } => needs_context(value),
        _ => false,
    }
}

// 取得した値の事実登録は子の評価が終わってから行い、再帰中のスタックには載せない。
#[inline(never)]
fn finish_expression(checked: &mut CheckedExpression, expr: &Expression, bindings: &Scope) {
    // 不変の実束縛はその項自体が取得値を表す。可変束縛の別名は省略しない。
    if !matches!(checked.value, Value::Local(id) if !bindings.array_bounds.mutable_names.contains(id))
    {
        super::value_facts::capture(checked, expr.location, bindings);
    }
    super::arena::observe_type(checked.ty, bindings);
    if let Type::StaticOf(id) = checked.ty {
        bindings.structs.typeof_unresolved.borrow_mut().push(id);
    }
    if matches!(
        &checked.value,
        Value::Call { .. } | Value::Invoke { .. } | Value::HandledCall { .. }
    ) || matches!(&checked.value, Value::Comparison { methods, .. } if methods.iter().any(Option::is_some))
    {
        bindings.calls_used.set(true);
    }
}

// 不正な値域がない通常入力では、再帰的な式検査のスタックに失敗伝播の一時値を載せない。
#[inline(never)]
fn expression_with_invalid_ranges(
    expr: &Expression,
    required: Option<Type>,
    bindings: &Scope,
    widen: Widening,
    argument: Option<super::generic::Family>,
) -> Result<CheckedExpression, Diagnostic> {
    if let Some(ty) = required {
        bindings.require_type_ranges(ty)?;
    }
    let checked = expression_checked(expr, required, bindings, widen, argument)?;
    bindings.require_type_ranges(checked.ty)?;
    Ok(checked)
}

fn expression_checked(
    expr: &Expression,
    required: Option<Type>,
    bindings: &Scope,
    widen: Widening,
    argument: Option<super::generic::Family>,
) -> Result<CheckedExpression, Diagnostic> {
    // 括弧は期待型を伝えるが、式全体への要求の主位置は外側の開き括弧に保つ。
    // 内部の名前解決・演算子の違反には、その構文要素自身の位置を使う。
    let primary = expr.start_location();
    let mut expr = expr;
    while let ExpressionKind::Group(inner) = &expr.kind {
        expr = inner;
    }
    if required.is_some_and(|ty| ty.pointee().is_some() && matches!(ty.leaf(), Type::Function(_))) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("arena.ptr-type", "pointer requires a stored value type"),
        ));
    }
    if let Some(Type::CInteger(_)) = required
        && let Some(value) = super::ffi::literal(expr, required.unwrap())?
    {
        return Ok(value);
    }
    // 互換性のない数値の種類は独立して推論する。入れ子の汎用呼び出しでも、
    // 変換の診断は外側の仮引数に対して報告する。
    let inference_hint = if argument == Some(super::generic::Family::Int)
        && (has_float_source(expr, bindings)
            || operand_type(expr, bindings).is_some_and(Type::is_float))
    {
        None
    } else {
        required
    };
    let checked = if bindings.named.type_arguments.is_none()
        && !bindings.named.type_parameters.is_empty()
        && let Some(checked) = super::type_parameters::operation(expr, bindings)?
    {
        checked
    } else if bindings.has_operator_methods
        && let ExpressionKind::Binary {
            operator,
            left,
            right,
        } = &expr.kind
        && super::operator_methods::owner(left, bindings).is_some()
        && super::operator_methods::supported(*operator)
    {
        super::operator_methods::call(
            expr,
            operator.symbol(),
            left,
            right,
            inference_hint,
            bindings,
        )?
    } else if bindings.has_operator_methods
        && let Some((op, operand)) = super::operator_methods::unary(expr)
        && super::operator_methods::owner(operand, bindings).is_some()
    {
        super::operator_methods::unary_call(expr, op, operand, inference_hint, bindings)?
    } else if super::exact::is_operator(expr) && super::exact::integer(expr, bindings) {
        super::exact::check(expr, inference_hint, bindings, false)?
    } else if let ExpressionKind::Block { statements, value } = &expr.kind {
        blocks::check(statements, value, inference_hint, bindings)?
    } else {
        checked_form(expr, required, inference_hint, bindings, widen, argument)?
    };

    if matches!(checked.ty, Type::Pointer { shape, .. } if shape.depth() > 256) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("arena.ptr-type", "pointer type nesting exceeds 256"),
        ));
    }
    // Suzの参照と配列は、同じ実体を指すCのデータポインタとして渡す。由来と寿命は引き継ぐ。
    if let Some(Type::CData(leaf)) = required
        && checked.ty != Type::CData(leaf)
        && super::c_data::accepts(checked.ty, leaf, bindings)
    {
        return Ok(CheckedExpression {
            proof: 0,
            ty: Type::CData(leaf),
            value: Value::ArrayData(Box::new(checked)),
        });
    }
    let generic_result = matches!(&expr.kind, ExpressionKind::Call { name, .. }
        if bindings.functions.get(name).is_some_and(|f| f.result.generic()))
        || super::methods::generic_result(expr, bindings);
    let conversion = required.map(|to| {
        if checked.ty == to {
            (domain::Judgment::Valid, 0)
        } else {
            domain::judge_with_failures(checked.ty, to, |from, to| widen.accepts(from, to))
        }
    });
    if let Some((domain::Judgment::Deferred, failures)) = conversion {
        let (from, to, location) = (checked.ty, required.unwrap(), primary);
        bindings.defer_check(failures, move |i| {
            let (from, to) = (domain::at(from, i).unwrap(), domain::at(to, i).unwrap());
            conversion_error(
                location,
                from,
                to,
                argument,
                generic_result,
                from.name(),
                to.name(),
            )
        });
    }
    if let Some(ty) = required
        && ty != checked.ty
        && conversion.is_some_and(|(judgment, _)| judgment.possible())
    {
        return Ok(CheckedExpression {
            proof: 0,
            ty,
            value: Value::Cast(Box::new(checked)),
        });
    }
    if matches!(widen, Widening::ExternArgument)
        && let Some(ty) = required
        && super::ffi::array_pointer(checked.ty, ty, bindings)
    {
        return Ok(CheckedExpression {
            proof: 0,
            ty,
            value: Value::ArrayData(Box::new(checked)),
        });
    }
    if matches!(widen, Widening::ExternArgument)
        && let Some(ty) = required
        && ty.pointee().is_some()
        && checked.ty != ty
        && (checked.ty.array_id().is_some() || ty.pointee() == Some(Type::Void))
    {
        return Err(super::ffi::array_pointer_error(
            primary, checked.ty, ty, bindings,
        ));
    }
    if required == Some(Type::Text) && checked.ty == Type::Symbol {
        return Ok(CheckedExpression {
            proof: 0,
            ty: Type::Text,
            value: Value::TextView(Box::new(checked)),
        });
    }
    if required.is_some_and(|ty| !domain::same(ty, checked.ty)) {
        return Err(conversion_error(
            primary,
            checked.ty,
            required.unwrap(),
            argument,
            generic_result,
            &bindings.type_name(checked.ty),
            &bindings.type_name(required.unwrap()),
        ));
    }
    Ok(checked)
}

fn conversion_error(
    location: Location,
    from: Type,
    to: Type,
    argument: Option<super::generic::Family>,
    generic_result: bool,
    from_name: &str,
    to_name: &str,
) -> Diagnostic {
    if Type::is_numeric(from) && Type::is_numeric(to) && (argument.is_some() || generic_result) {
        let message = if argument == Some(super::generic::Family::Int) && from.is_float() {
            crate::diagnostic!(
                "num.fn-convert",
                "floating-point values cannot be passed to an int parameter"
            )
            .to_owned()
        } else {
            crate::diagnostic!(
                "num.fn-convert",
                "{} {} cannot be {} as {} without loss",
                if argument.is_some() {
                    "argument"
                } else {
                    "generic result"
                },
                from_name,
                if argument.is_some() {
                    "passed"
                } else {
                    "received"
                },
                to_name
            )
        };
        return location.error(ErrorKind::InvalidSource, message);
    }
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("type.expected", "expected {}, found {}", to_name, from_name),
    )
}

// 他の分岐にも型の手がかりがなければ、newの初期値に通常の既定型を使う。
// 既知の分岐がある場合は先にそちらを使い、数値リテラルの文脈依存を保つ。

/// `matchexpr type`。各分岐には、その位置に要求される型を分岐の置き換えに合わせて要求する。
/// 汎用定義の検査では、要求される型がなければ全分岐が同じ型であることを求める。
fn type_match(
    subject: Type,
    arms: &[crate::ast::TypeArm<Expression>],
    required: Option<Type>,
    location: crate::ast::Location,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let plan = super::type_match::plan(subject, arms, location, bindings)?;
    let instances = (!plan.selected).then(|| bindings.instances.borrow().clone());
    let mut scope = bindings.clone();
    let mut result: Option<CheckedExpression> = None;
    for arm_scope in &plan.arms {
        let arm = &arms[arm_scope.index];
        super::atomic::type_arm(&scope, location, &arm.body)?;
        let saved = super::type_match::enter(arm_scope, arm, &mut scope)?;
        let expected = required
            .map(|ty| scope.resolve_type_at(ty, arm.location))
            .transpose();
        let checked = expected.and_then(|expected| coerced(&arm.body, expected, &scope));
        super::type_match::leave(saved, &mut scope);
        let checked = checked?;
        match &result {
            Some(first) if required.is_none() && first.ty != checked.ty => {
                return Err(arm.body.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "match.type-check",
                        "arms of matchexpr type have different types {} and {}; write the required type",
                        bindings.type_name(first.ty),
                        bindings.type_name(checked.ty)
                    ),
                ));
            }
            Some(_) => {}
            None => result = Some(checked),
        }
    }
    if let Some(instances) = instances {
        *bindings.instances.borrow_mut() = instances;
    }
    let mut result = result.expect("match type has at least one arm to check");
    if !plan.selected
        && let Some(required) = required
    {
        result.ty = required;
    }
    Ok(result)
}

// 値ブロックの再帰中に他の構文の一時領域をスタックへ積まない。
#[inline(never)]
fn checked_form(
    expr: &Expression,
    required: Option<Type>,
    inference_hint: Option<Type>,
    bindings: &Scope,
    widen: Widening,
    argument: Option<super::generic::Family>,
) -> Result<CheckedExpression, Diagnostic> {
    Ok(match &expr.kind {
        ExpressionKind::ArrayInit { .. } => {
            super::arrays::constant_initializer(expr, required, bindings)?
        }
        ExpressionKind::MethodCall { .. } => {
            super::methods::call(expr, inference_hint, bindings, None)?
        }
        ExpressionKind::Receiver { target, mutable } => {
            super::methods::receiver(target, *mutable, bindings)?
        }
        ExpressionKind::Panic(body) => super::errors::panic(
            body,
            expr.location,
            required.unwrap_or(Type::Void),
            bindings,
        )?,
        ExpressionKind::Closure(_) => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "closure.place",
                    "closures are only allowed as direct arguments to fn parameters"
                ),
            ));
        }
        ExpressionKind::FunctionValue {
            name,
            type_arguments,
        } => super::function_values::value(expr, name, type_arguments, required, bindings)?,
        ExpressionKind::Invoke { target, arguments } => {
            super::function_values::invoke(expr, target, arguments, bindings, None)?
        }
        ExpressionKind::ArrayBulkInit { .. } => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.bulk", "bulk array initialization requires 'new'"),
            ));
        }
        ExpressionKind::ArrayReduction(_) => {
            return check_array_reduction(expr, required, bindings, widen, argument);
        }
        ExpressionKind::Slice { .. } => super::arrays::read_or_text(expr, bindings)?,
        ExpressionKind::MultiIndex { .. } => {
            return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.index",
                        "comma-separated array indexing is only allowed inside an axis-bound bulk write or bulk array initialization"
                    ),
                ));
        }
        ExpressionKind::TextAppend { .. }
        | ExpressionKind::TextBuffer { .. }
        | ExpressionKind::Template(_) => super::text::expression(expr, required, bindings)?,
        ExpressionKind::Struct { .. }
        | ExpressionKind::With { .. }
        | ExpressionKind::Field { .. } => structs::check(expr, bindings)?,
        ExpressionKind::Variant { enum_name, variant } => {
            let decl = bindings
                .enums
                .iter()
                .find(|e| &e.name == enum_name)
                .ok_or_else(|| {
                    expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("enum.access", "unknown enum type"),
                    )
                })?;
            let value = decl
                .variants
                .iter()
                .position(|name| name == variant)
                .ok_or_else(|| {
                    expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("enum.access", "unknown enum variant"),
                    )
                })?;
            CheckedExpression {
                proof: 0,
                ty: Type::Enum(decl.ty),
                value: Value::Integer {
                    value: value as i128,
                    minus: None,
                },
            }
        }
        ExpressionKind::Void => CheckedExpression {
            proof: 0,
            ty: Type::Void,
            value: Value::Void,
        },
        ExpressionKind::Call {
            name, arguments, ..
        } => {
            super::c_data::reject_call(expr)?;
            super::functions::call(expr, name, arguments, inference_hint, bindings, None)?
        }
        ExpressionKind::Block { statements, value } => {
            blocks::check(statements, value, inference_hint, bindings)?
        }
        ExpressionKind::New(_) | ExpressionKind::Deref(_) | ExpressionKind::Nil => {
            super::arena::expression(expr, required, bindings)?
        }
        ExpressionKind::AtomicInit(value) => super::atomic::init(expr, value, required, bindings)?,
        ExpressionKind::KnobInit(value) => super::atomic::knob_init(value, required, bindings)?,
        ExpressionKind::CBytes(inner) | ExpressionKind::CByteLen(inner) => {
            super::ffi::bytes(expr, inner, bindings)?
        }
        ExpressionKind::Embed { text, path } => {
            super::embed::expression(*text, path, expr.location, bindings)?
        }
        ExpressionKind::Len(inner) => {
            let operand = expression(inner, None, bindings)?;
            if !operand.ty.is_text()
                && !(!operand.ty.is_nilable() && operand.ty.array_id().is_some())
            {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    if matches!(operand.ty, Type::Struct(_) | Type::Enum(_)) {
                        crate::diagnostic!(
                            "operator.unary",
                            "no unary operator len defined for this type"
                        )
                    } else {
                        crate::diagnostic!("len.targets", "len requires symbol or text")
                    },
                ));
            }
            CheckedExpression {
                proof: 0,
                ty: Type::Integer(IntegerType::Len),
                value: Value::Len(Box::new(operand)),
            }
        }
        ExpressionKind::Disjoint(left, right) => {
            let mut operands = Vec::with_capacity(2);
            for operand in [left, right] {
                let checked = expression(operand, None, bindings)?;
                if checked.ty.is_nilable() || checked.ty.array_id().is_none() {
                    return Err(operand.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.disjoint",
                            "disjoint requires non-nil array operands"
                        ),
                    ));
                }
                operands.push(checked);
            }
            let right = operands.pop().expect("2つのオペランド");
            let left = operands.pop().expect("2つのオペランド");
            CheckedExpression {
                proof: 0,
                ty: Type::Bool,
                value: Value::Disjoint {
                    left: Box::new(left),
                    right: Box::new(right),
                },
            }
        }
        ExpressionKind::ArithmeticHandler { .. }
        | ExpressionKind::BitNot(_)
        | ExpressionKind::WrapNegate(_)
        | ExpressionKind::SaturatingNegate(_)
        | ExpressionKind::Negate(_)
        | ExpressionKind::Binary { .. }
        | ExpressionKind::Not(_)
        | ExpressionKind::Logical { .. }
        | ExpressionKind::Comparison { .. } => operators::check(expr, inference_hint, bindings)?,
        ExpressionKind::Cast { .. } => casts::check(expr, bindings)?,
        ExpressionKind::Float(text) => literal(
            text,
            false,
            true,
            inference_hint.unwrap_or(Type::Float(FloatType::F64)),
            expr.location,
            bindings,
        )?,
        ExpressionKind::Match { .. } | ExpressionKind::If { .. } => {
            branches::check(expr, inference_hint, bindings)?
        }
        ExpressionKind::MatchType { subject, arms } => {
            type_match(*subject, arms, required, expr.location, bindings)?
        }
        ExpressionKind::Integer { digits, negative } => literal(
            digits,
            *negative,
            false,
            inference_hint.unwrap_or(Type::Integer(IntegerType::I64)),
            expr.location,
            bindings,
        )?,

        ExpressionKind::Char(value) => CheckedExpression {
            proof: 0,
            ty: Type::Char,
            value: Value::Integer {
                value: i128::from(*value),
                minus: None,
            },
        },
        ExpressionKind::Bool(value) => CheckedExpression {
            proof: 0,
            ty: Type::Bool,
            value: Value::Bool(*value),
        },
        ExpressionKind::Name(name) => {
            if bindings.functions.contains_key(name) {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("fn.value-mark", "use fn {name} to create a function value"),
                ));
            }
            check_name(name, expr.location, bindings, required, widen, argument)?
        }
        ExpressionKind::Group(_) => unreachable!("groups are unwrapped above"),
    })
}
