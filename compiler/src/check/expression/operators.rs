//! 単項・二項演算のオペランド型と整数幅を検査し、整数の正確な演算と浮動小数点演算を区別する。
//!
//! 利用元: [`crate::check::expression`]。
//! 主な対象規則: `[arith.mix]`、`[expr.arithmetic-handler]`、`[expr.not]`、`[expr.operator-types]`、`[symbol.operations]`、`[text.operations]`。

use super::super::ir::{CheckedExpression, Value};
use super::super::ir::{CheckedHandler, IntegerOperation};
use super::expression;
use super::{default_type, has_float_source, operand_type};
use crate::ast::{BinaryOperator, FailureHandler, FloatType, IntegerType};
use crate::check::generic::domain;
use crate::check::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Type},
};

pub(super) fn check(
    expr: &Expression,
    expected: Option<Type>,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    Ok(match &expr.kind {
        ExpressionKind::ArithmeticHandler { operand, fallback } => {
            let mut call = operand.as_ref();
            while let ExpressionKind::Group(inner) = &call.kind {
                call = inner;
            }
            match &call.kind {
                ExpressionKind::MethodCall { .. } => {
                    return super::super::methods::call(
                        call,
                        expected,
                        bindings,
                        fallback.as_ref(),
                    );
                }
                ExpressionKind::Call {
                    name, arguments, ..
                } => {
                    return super::super::functions::call(
                        call,
                        name,
                        arguments,
                        expected,
                        bindings,
                        fallback.as_ref(),
                    );
                }
                ExpressionKind::Invoke { target, arguments } => {
                    return super::super::function_values::invoke(
                        call,
                        target,
                        arguments,
                        bindings,
                        fallback.as_ref(),
                    );
                }
                _ => {}
            }
            if bindings.has_operator_methods
                && super::super::operator_methods::is_call(call, bindings)
            {
                return super::super::operator_methods::handled_call(
                    expr,
                    call,
                    fallback.as_ref().unwrap(),
                    expected,
                    bindings,
                );
            }
            let mut checked = if super::super::exact::is_operator(operand)
                && super::super::exact::integer(operand, bindings)
            {
                super::super::exact::check(operand, expected, bindings, true)?
            } else {
                expression(operand, expected, bindings)?
            };
            if let Value::Integer {
                value,
                minus: Some(location),
            } = checked.value
            {
                checked.value = Value::IntegerArithmetic {
                    operation: IntegerOperation::NegatedLiteral(value),
                    location,
                    handler: None,
                };
            }
            let Value::IntegerArithmetic { handler, .. } = &mut checked.value else {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.arithmetic-handler",
                        "or requires a fallible integer operation"
                    ),
                ));
            };
            if handler.is_some() {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.arithmetic-handler",
                        "this operation already has an or handler"
                    ),
                ));
            }
            *handler = Some(match fallback.as_ref().unwrap() {
                FailureHandler::Ignore(ignore) => {
                    return Err(crate::check::errors::invalid_handler(ignore.location));
                }
                FailureHandler::Errors(handler) => {
                    return Err(crate::check::errors::invalid_handler(handler.location));
                }
                FailureHandler::Fail { location, .. } => {
                    return Err(super::super::errors::invalid_handler(*location));
                }
                FailureHandler::Value(value) => {
                    let exits = matches!(value.kind, ExpressionKind::Panic(_));
                    CheckedHandler::Value(Box::new(super::super::value_facts::value_fallback(
                        bindings,
                        exits,
                        value.location,
                        || super::coerced(value, Some(checked.ty), bindings),
                    )?))
                }
                FailureHandler::Return { value, location } => CheckedHandler::Return {
                    value: Box::new(super::super::arrays::bounds::with_fallback(
                        bindings,
                        true,
                        || crate::check::functions::return_value(value, bindings),
                    )?),
                    location: *location,
                },
            });
            checked
        }
        ExpressionKind::BitNot(_)
        | ExpressionKind::WrapNegate(_)
        | ExpressionKind::SaturatingNegate(_)
        | ExpressionKind::Negate(_)
        | ExpressionKind::Binary { .. } => {
            let ty = expected
                .or_else(|| operand_type(expr, bindings))
                .unwrap_or_else(|| default_type(expr, bindings));
            let ty = if ty.is_float() {
                match operand_type(expr, bindings) {
                    Some(known) if known.is_float() => {
                        super::super::exact::join(ty, known).unwrap()
                    }
                    _ => ty,
                }
            } else {
                ty
            };
            let arithmetic = matches!(&expr.kind, ExpressionKind::Negate(_))
                || matches!(&expr.kind, ExpressionKind::Binary { operator, .. } if operator.is_arithmetic());
            let integer_arithmetic = arithmetic && ty.is_integer();
            let integer_only = matches!(
                &expr.kind,
                ExpressionKind::Binary {
                    operator: BinaryOperator::ShiftLeft
                        | BinaryOperator::ShiftRight
                        | BinaryOperator::LogicalShiftRight
                        | BinaryOperator::SaturatingShiftLeft,
                    ..
                }
            );
            let operator_symbol = match &expr.kind {
                ExpressionKind::Binary { operator, .. }
                    if super::super::operator_methods::supported(*operator) =>
                {
                    Some(operator.symbol())
                }
                _ => None,
            };
            let type_error = |ty: Type| {
                if matches!(ty, Type::Integer(IntegerType::Len) | Type::Range(_))
                    && (!arithmetic
                        || matches!(&expr.kind, ExpressionKind::Binary { operator, .. } if operator.is_shift()))
                {
                    return Some(expr.location.error(
                        ErrorKind::InvalidSource,
                        if matches!(ty, Type::Range(_)) {
                            crate::diagnostic!(
                                "range.prohibited-ops",
                                "range types do not support bit-width, wrapping or saturating operations"
                            )
                        } else {
                            crate::diagnostic!(
                                "expr.operator-types",
                                "len_t does not support bit-width operations"
                            )
                        },
                    ));
                }
                if matches!(
                    &expr.kind,
                    ExpressionKind::Negate(_) | ExpressionKind::SaturatingNegate(_)
                ) && (matches!(ty, Type::Integer(i) if i.bounds().0 == 0)
                    || matches!(ty, Type::Range(r) if r.base.bounds().0 == 0))
                {
                    return Some(expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "expr.operator-types",
                            "integer negation requires a signed type"
                        ),
                    ));
                }
                ((integer_only && !ty.is_integer())
                    || !(ty.is_integer() || (arithmetic && ty.is_float())))
                .then(|| {
                    expr.location.error(
                        ErrorKind::InvalidSource,
                        match ty {
                            Type::Struct(_) | Type::Enum(_)
                                if matches!(
                                    &expr.kind,
                                    ExpressionKind::Negate(_)
                                        | ExpressionKind::WrapNegate(_)
                                        | ExpressionKind::SaturatingNegate(_)
                                        | ExpressionKind::BitNot(_)
                                ) =>
                            {
                                crate::diagnostic!(
                                    "operator.unary",
                                    "no unary operator {} defined for this type",
                                    super::super::operator_methods::unary(expr).unwrap().0
                                )
                            }
                            Type::Text => crate::diagnostic!(
                                "text.operations",
                                "text does not support arithmetic or bitwise operations"
                            ),
                            Type::Symbol => crate::diagnostic!(
                                "symbol.operations",
                                "symbol does not support arithmetic or bitwise operations"
                            ),
                            Type::Struct(_) | Type::Enum(_) if operator_symbol.is_some() => {
                                crate::diagnostic!(
                                    "operator.overload",
                                    "no matching operator {}; accepted right-hand types: none",
                                    operator_symbol.unwrap()
                                )
                            }
                            _ => crate::diagnostic!(
                                "expr.operator-types",
                                "invalid operand type for this operator"
                            ),
                        },
                    )
                })
            };
            let judgment = domain::judge_one(ty, |ty| type_error(ty).is_none());
            if !judgment.possible() {
                // 型ヒントだけで演算子違反を作らず、各オペランド自身の診断を残す。
                // この経路は不正な型に限り、通常の式を二重に検査しない。
                if let ExpressionKind::Binary { left, right, .. } = &expr.kind {
                    let mut failures = super::super::failures::Failures::default();
                    for operand in [left, right] {
                        let known = failures
                            .accept(expression(operand, None, bindings))
                            .map(|checked| checked.ty)
                            .or_else(|| super::unavailable_type(operand, bindings));
                        if let Some(ty) = known
                            && let Some(error) = type_error(ty)
                        {
                            failures.record(error);
                        }
                    }
                    failures.finish()?;
                }
                return Err(domain::indices()
                    .find_map(|i| type_error(domain::at(ty, i)?))
                    .expect("invalid operator type has a diagnostic"));
            }
            if judgment == domain::Judgment::Deferred {
                bindings.defer_rule(|i| type_error(domain::at(ty, i)?));
            }
            let value = match &expr.kind {
                ExpressionKind::Negate(inner) => {
                    let operand = Box::new(numeric_operand(inner, ty, bindings)?);
                    if integer_arithmetic {
                        Value::IntegerArithmetic {
                            operation: IntegerOperation::Negate(operand),
                            location: expr.location,
                            handler: None,
                        }
                    } else {
                        Value::Negate(operand)
                    }
                }
                ExpressionKind::BitNot(inner) => {
                    if !super::super::exact::is_operator(inner) {
                        same_width(operand_type(inner, bindings), ty, inner.location, bindings)?;
                    }
                    Value::BitNot(Box::new(expression(inner, Some(ty), bindings)?))
                }
                ExpressionKind::WrapNegate(inner) => {
                    if !super::super::exact::is_operator(inner) {
                        same_width(operand_type(inner, bindings), ty, inner.location, bindings)?;
                    }
                    Value::WrapNegate(Box::new(expression(inner, Some(ty), bindings)?))
                }
                ExpressionKind::SaturatingNegate(inner) => {
                    if !super::super::exact::is_operator(inner) {
                        same_width(operand_type(inner, bindings), ty, inner.location, bindings)?;
                    }
                    Value::SaturatingNegate(Box::new(expression(inner, Some(ty), bindings)?))
                }
                ExpressionKind::Binary {
                    operator,
                    left,
                    right,
                } => {
                    let typed_left = operand_type(left, bindings);
                    let typed_right = operand_type(right, bindings);
                    if domain::judge_one(ty, Type::is_integer).possible() {
                        for (operand, known) in [(left, typed_left), (right, typed_right)] {
                            if operator.is_shift() && std::ptr::eq(operand, right) {
                                continue;
                            }
                            if !super::super::exact::is_operator(operand)
                                && let Err(error) =
                                    same_width(known, ty, operand.location, bindings)
                            {
                                let mut failures = super::super::failures::Failures::default();
                                for child in [left, right] {
                                    let checked =
                                        failures.accept(expression(child, None, bindings));
                                    let known = checked
                                        .as_ref()
                                        .map(|value| value.ty)
                                        .or_else(|| super::unavailable_type(child, bindings));
                                    if let Some(invalid) = known.and_then(type_error) {
                                        failures.record(invalid);
                                    } else if std::ptr::eq(child, operand) && known.is_some() {
                                        failures.record(error.clone());
                                    }
                                }
                                return Err(failures.finish().unwrap_err());
                            }
                        }
                    }
                    let left_result = numeric_operand(left, ty, bindings);
                    let right_result = if operator.is_shift() {
                        super::super::exact::use_value(right, bindings)
                    } else {
                        numeric_operand(right, ty, bindings)
                    };
                    let mut failures = super::super::failures::Failures::default();
                    let left = failures.accept(left_result);
                    let checked_right = failures.accept(right_result);
                    let right_type = checked_right
                        .as_ref()
                        .map(|value| value.ty)
                        .or_else(|| super::unavailable_type(right, bindings));
                    if operator.is_shift()
                        && right_type.is_some_and(|ty| !(ty.is_integer() || ty == Type::Exact))
                    {
                        failures.record(expr.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "expr.operator-types",
                                "shift count requires an integer type"
                            ),
                        ));
                    }
                    failures.finish()?;
                    let left = Box::new(left.unwrap());
                    let right = Box::new(checked_right.unwrap());
                    let saturating_shift_infallible =
                        matches!(*operator, BinaryOperator::SaturatingShiftLeft)
                            && right
                                .ty
                                .integer_storage()
                                .is_some_and(|r| r.bounds().0 == 0);
                    if integer_arithmetic && !saturating_shift_infallible {
                        Value::IntegerArithmetic {
                            operation: IntegerOperation::Binary {
                                operator: *operator,
                                left,
                                right,
                            },
                            location: expr.location,
                            handler: None,
                        }
                    } else {
                        Value::Binary {
                            operator: *operator,
                            left,
                            right,
                        }
                    }
                }
                _ => unreachable!(),
            };
            CheckedExpression {
                proof: 0,
                ty,
                value,
            }
        }
        ExpressionKind::Not(inner) => {
            let mut failures = super::super::failures::Failures::default();
            let operand = failures.accept(expression(inner, None, bindings));
            let known = operand
                .as_ref()
                .map(|value| value.ty)
                .or_else(|| super::unavailable_type(inner, bindings));
            if let Some(ty) = known.filter(|ty| *ty != Type::Bool) {
                failures.record(expr.location.error(
                    ErrorKind::InvalidSource,
                    if matches!(ty, Type::Struct(_) | Type::Enum(_)) {
                        crate::diagnostic!(
                            "operator.unary",
                            "no unary operator not defined for this type"
                        )
                    } else {
                        crate::diagnostic!("expr.not", "not requires a bool operand")
                    },
                ));
            }
            failures.finish()?;
            let operand = operand.unwrap();
            CheckedExpression {
                proof: 0,
                ty: Type::Bool,
                value: Value::Not(Box::new(operand)),
            }
        }
        ExpressionKind::Logical { .. } => {
            let (checked, true_facts, false_facts) =
                super::super::arrays::bounds::eval_condition(expr, bindings)?;
            *bindings.array_bounds.facts.borrow_mut() =
                super::super::arrays::facts::Facts::join_all(&[true_facts, false_facts]);
            checked
        }
        ExpressionKind::Comparison {
            locations,
            operators,
            operands,
        } => {
            // 要求される型で型が決まる被演算子（`nil` など）の型は、ほかの被演算子の型で決まる。
            // ほかの被演算子が決まらない呼び出しを含むなら、その型も決まらない（[type.typeof]）。
            if !bindings.invalid_constants.is_empty()
                && operands.iter().any(super::needs_context)
                && let Some(invalid) = super::super::contracts::invalid_call(expr, bindings)
            {
                return Err(invalid);
            }
            if let Some(value) = super::super::operator_methods::comparison(expr, bindings)? {
                return Ok(value);
            }
            let ty = super::joined_type(
                operands
                    .iter()
                    .map(|operand| operand_type(operand, bindings)),
            )
            .unwrap_or_else(|| {
                if operands
                    .iter()
                    .any(|operand| has_float_source(operand, bindings))
                {
                    Type::Float(FloatType::F64)
                } else {
                    Type::Integer(IntegerType::I64)
                }
            });
            let numeric = ty.is_numeric();
            let mut has_array_operand =
                !numeric && crate::check::arrays::contains_reference(ty, bindings);
            if !has_array_operand {
                for operand in operands {
                    if is_empty_array_literal(operand)
                        || operand_type(operand, bindings).is_some_and(|op_ty| {
                            op_ty != ty
                                && !op_ty.is_numeric()
                                && crate::check::arrays::contains_reference(op_ty, bindings)
                        })
                    {
                        has_array_operand = true;
                        break;
                    }
                }
            }
            let float_type = super::joined_type(
                operands
                    .iter()
                    .map(|operand| operand_type(operand, bindings).filter(|ty| ty.is_float())),
            )
            .unwrap_or(Type::Float(FloatType::F64));
            // 配列比較の禁止は、ほかのオペランドの型に依存しない。
            // 成功したオペランドだけを根拠に禁止を作り、子式の診断と主位置で比較する。
            // 型ヒントだけから候補を作ると、引数が不正な呼び出し等の派生診断になる。
            let mut first_empty_array: Option<usize> = None;
            let checked_operands = operands
                .iter()
                .enumerate()
                .map(|(index, operand)| {
                    if is_empty_array_literal(operand) {
                        first_empty_array.get_or_insert(index);
                        return Ok(CheckedExpression {
                            proof: 0,
                            ty: Type::Void,
                            value: Value::Void,
                        });
                    }
                    // C整数リテラルとnilだけは比較相手から型を得る。
                    // 型の決まった値へ他方の型を要求せず、組合せは演算子で判定する。
                    if matches!(ty, Type::CInteger(_))
                        && let Some(value) = super::super::ffi::literal(operand, ty)?
                    {
                        Ok(value)
                    } else if is_nil_literal(operand)
                        && (ty.is_reference() || matches!(ty, Type::CData(_) | Type::Interrupt(..)))
                    {
                        // nil は比較相手の型を要求型にする。nil 許容の型なら nil は正しく、
                        // そうでなければ nil の位置の [arena.nil] を、比較の禁止とは独立した
                        // 候補に残す（[diagnostic.independent]）。
                        expression(operand, Some(ty), bindings)
                    } else if operand_type(operand, bindings).is_none()
                        && has_float_source(operand, bindings)
                    {
                        expression(operand, Some(float_type), bindings)
                    } else {
                        super::super::exact::comparison_value(operand, bindings)
                    }
                })
                .collect::<Vec<_>>();
            let mut failures = super::super::failures::Failures::default();
            for (index, operand) in checked_operands.iter().enumerate() {
                let candidate = match operand {
                    Err(error) => Some(error.clone()),
                    Ok(operand)
                        if first_empty_array == Some(index)
                            || (!operand.ty.is_numeric()
                                && operand.ty != Type::Exact
                                && operand.ty != Type::Void
                                && crate::check::arrays::contains_reference(
                                    operand.ty, bindings,
                                )) =>
                    {
                        Some(locations[index.saturating_sub(1)].error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.value",
                                "array references and structs containing them cannot be compared"
                            ),
                        ))
                    }
                    _ => None,
                };
                if let Some(candidate) = candidate {
                    failures.record(candidate);
                }
            }
            // 独立に確定した型だけで比較の禁止を判定する。未確定の値をIRに置かない。
            let known = |index: usize| {
                checked_operands[index]
                    .as_ref()
                    .ok()
                    .map(|value| value.ty)
                    .or_else(|| super::unavailable_type(&operands[index], bindings))
            };
            for (index, (operator, location)) in operators.iter().zip(locations).enumerate() {
                let left = known(index);
                let right = known(index + 1);
                let ordering_bool =
                    !operator.is_equality() && [left, right].contains(&Some(Type::Bool));
                let mixed_numeric = match (left, right) {
                    (Some(a), Some(b)) => {
                        let numeric = |ty: Type| ty.is_numeric() || ty == Type::Exact;
                        numeric(a) != numeric(b)
                    }
                    _ => false,
                };
                let mixed_non_numeric = !has_array_operand
                    && matches!((left, right), (Some(a), Some(b))
                        if a != b
                            && !(a.is_numeric() || a == Type::Exact)
                            && !(b.is_numeric() || b == Type::Exact)
                            && !(a.is_text() && b.is_text())
                            && !(a.is_reference() && b.is_reference()
                                && a.pointee() == b.pointee()));
                if ordering_bool || mixed_numeric || mixed_non_numeric {
                    failures.record(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "expr.operator-types",
                            "comparison requires compatible operand types"
                        ),
                    ));
                }
            }
            // 正しく型付けされたオペランドの型だけで成立する比較の禁止（ポインタ・関数値・
            // データポインタ）。nil の違反とは独立に、そのオペランドの直前の比較演算子を主位置にする。
            // 同じ演算子の位置では、上の型の組み合わせの違反を先に残す。
            for (index, operand) in checked_operands.iter().enumerate() {
                if let Ok(operand) = operand
                    && let Some(diagnostic) = forbidden_comparison(operand.ty, bindings)
                {
                    failures.record(
                        locations[index.saturating_sub(1)]
                            .error(ErrorKind::InvalidSource, diagnostic),
                    );
                }
            }
            failures.finish()?;
            let operands = checked_operands
                .into_iter()
                .collect::<Result<Vec<_>, _>>()?;
            // text.joinは比較の連鎖全体へ適用する。型の不一致を子式の変換で隠さない。
            let join_text = operands.iter().any(|operand| operand.ty == Type::Text);
            let operands: Vec<_> = operands
                .into_iter()
                .map(|operand| {
                    if join_text && operand.ty == Type::Symbol {
                        CheckedExpression {
                            proof: 0,
                            ty: Type::Text,
                            value: Value::TextView(Box::new(operand)),
                        }
                    } else {
                        operand
                    }
                })
                .collect();
            if numeric
                && operands
                    .iter()
                    .any(|v| !(v.ty.is_numeric() || v.ty == Type::Exact))
            {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.operator-types",
                        "numeric comparison requires numeric operands"
                    ),
                ));
            }
            for (pair, location) in operands.windows(2).zip(locations) {
                if let (Type::Range(a), Type::Range(b)) = (pair[0].ty, pair[1].ty)
                    && a.id != b.id
                {
                    return Err(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "range.compare",
                            "cannot compare different range types {} and {}",
                            bindings.type_name(pair[0].ty),
                            bindings.type_name(pair[1].ty)
                        ),
                    ));
                }
            }
            // Cのデータポインタと、それをフィールドに含む構造体は比較できない（[interrupt.pointer]）。
            if bindings.structs.contains_c_data(ty) {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("interrupt.pointer", "C data pointers cannot be compared"),
                ));
            }
            if crate::check::ffi::contains_pointer(ty, bindings) {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    if crate::check::arena::contains(ty, bindings) || ty.array_id().is_some() {
                        crate::diagnostic!(
                            "arena.ptr-operations",
                            "pointer values cannot be compared"
                        )
                    } else {
                        crate::diagnostic!(
                            "ffi.pointer-operations",
                            "pointer values cannot be compared"
                        )
                    },
                ));
            }
            if bindings.contains_function(ty) {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "fn.value-compare",
                        "function values and structs containing them cannot be compared"
                    ),
                ));
            }
            if matches!(ty, Type::Struct(_)) && operators.iter().all(|op| op.is_equality()) {
                crate::check::type_parameters::struct_equality(ty, bindings, expr.location)?;
            }
            if ty == Type::Void
                || (matches!(ty, Type::Bool | Type::Enum(_) | Type::Struct(_))
                    && operators.iter().any(|operator| !operator.is_equality()))
            {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    if matches!(ty, Type::Struct(_) | Type::Enum(_)) {
                        crate::diagnostic!(
                            "operator.overload",
                            "no matching operator {}; accepted right-hand types: none",
                            operators
                                .iter()
                                .find(|op| !op.is_equality())
                                .unwrap()
                                .symbol()
                        )
                    } else {
                        crate::diagnostic!(
                            "expr.operator-types",
                            "ordering comparisons require numeric operands"
                        )
                    },
                ));
            }
            for ((op, pair), location) in operators.iter().zip(operands.windows(2)).zip(locations) {
                if let Some(result) =
                    super::super::exact::constant_comparison(&pair[0], &pair[1], *op)
                {
                    bindings
                        .outputs
                        .comparisons
                        .borrow_mut()
                        .insert((location.line, location.column), result);
                }
            }
            CheckedExpression {
                proof: 0,
                ty: Type::Bool,
                value: Value::Comparison {
                    locations: locations.clone(),
                    methods: Vec::new(),
                    operators: operators.clone(),
                    operands,
                },
            }
        }
        _ => unreachable!(),
    })
}

/// 比較できない値の型の規則（[interrupt.pointer]・[arena.ptr-operations]・
/// [ffi.pointer-operations]・[fn.value-compare]）。配列参照（[array.value]）は呼び出し元で扱う。
fn forbidden_comparison(ty: Type, bindings: &Scope) -> Option<crate::DiagnosticMessage> {
    if ty.is_numeric() || matches!(ty, Type::Exact | Type::Void) {
        return None;
    }
    if bindings.structs.contains_c_data(ty) {
        return Some(crate::diagnostic!(
            "interrupt.pointer",
            "C data pointers cannot be compared"
        ));
    }
    if crate::check::ffi::contains_pointer(ty, bindings) {
        return Some(
            if crate::check::arena::contains(ty, bindings) || ty.array_id().is_some() {
                crate::diagnostic!("arena.ptr-operations", "pointer values cannot be compared")
            } else {
                crate::diagnostic!(
                    "ffi.pointer-operations",
                    "pointer values cannot be compared"
                )
            },
        );
    }
    if bindings.contains_function(ty) {
        return Some(crate::diagnostic!(
            "fn.value-compare",
            "function values and structs containing them cannot be compared"
        ));
    }
    None
}

fn is_nil_literal(mut expr: &Expression) -> bool {
    while let ExpressionKind::Group(inner) = &expr.kind {
        expr = inner;
    }
    matches!(expr.kind, ExpressionKind::Nil)
}

fn is_empty_array_literal(mut expr: &Expression) -> bool {
    while let ExpressionKind::Group(inner) = &expr.kind {
        expr = inner;
    }
    match &expr.kind {
        ExpressionKind::ArrayInit {
            values,
            repeated: false,
            ..
        } => values.is_empty(),
        ExpressionKind::New(boxed) => matches!(
            &boxed.kind,
            ExpressionKind::ArrayInit {
                values,
                repeated: false,
                ..
            } if values.is_empty()
        ),
        _ => false,
    }
}

fn same_width(
    known: Option<Type>,
    ty: Type,
    location: crate::ast::Location,
    bindings: &Scope,
) -> Result<(), Diagnostic> {
    let Some(from) = known.filter(|from| *from != ty) else {
        return Ok(());
    };
    let error = || {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "width.same-type",
                "bit-width operands must have the same integer type"
            ),
        )
    };
    let judgment = domain::judge(from, ty, |from, to| !to.is_integer() || from == to);
    if !judgment.possible() {
        return Err(error());
    }
    if judgment == domain::Judgment::Deferred {
        bindings.defer_rule(|i| {
            let (from, to) = (domain::at(from, i)?, domain::at(ty, i)?);
            (to.is_integer() && from != to).then(error)
        });
    }
    Ok(())
}

// 浮動小数点演算の中でも、整数の部分木では正確な整数除算を維持する。
fn numeric_operand(
    expr: &Expression,
    ty: Type,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if !super::super::exact::is_operator(expr)
        && let Some(from) = operand_type(expr, bindings).filter(|from| *from != ty)
    {
        let compatible = |from: Type, to: Type| {
            !(from.is_integer() && to.is_float()) || super::super::exact::widening(from, to)
        };
        let error = || {
            expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arith.mix",
                    "integer operand is not losslessly convertible; use as"
                ),
            )
        };
        let judgment = domain::judge(from, ty, compatible);
        if !judgment.possible() {
            return Err(error());
        }
        if judgment == domain::Judgment::Deferred {
            bindings.defer_rule(|i| {
                (!compatible(domain::at(from, i)?, domain::at(ty, i)?)).then(error)
            });
        }
    }
    let checked = super::floating_operand(expr, ty, bindings)?;
    if ty.is_float()
        && let Value::IntegerArithmetic {
            operation: IntegerOperation::Exact(e),
            ..
        } = &checked.value
    {
        fn divisions(e: &super::super::exact::Exact, bindings: &Scope) {
            use super::super::exact::ExactKind;
            match &e.kind {
                ExactKind::Binary(op, a, b) => {
                    if matches!(op, BinaryOperator::Divide) {
                        bindings
                            .outputs
                            .divisions
                            .borrow_mut()
                            .insert((e.location.line, e.location.column));
                    }
                    divisions(a, bindings);
                    divisions(b, bindings);
                }
                ExactKind::Negate(v) => divisions(v, bindings),
                _ => {}
            }
        }
        divisions(e, bindings);
    }
    Ok(checked)
}
