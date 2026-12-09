//! matchの対象型、定数パターン、範囲パターン、重複と網羅性を検査する。汎用型に依存する判定は具体化まで保留する。
//!
//! 利用元: [`crate::check::expression`]、[`crate::check::statements`]。
//! 主な対象規則: `[arith.match]`、`[const.expression]`、`[lit.range]`、`[match.exhaustive]`、`[match.pattern]`、`[match.target]`、`[range.match]`。

mod ranges;

use super::{
    constants, diagnostics,
    expression::expression,
    ir::{CheckedExpression, CheckedMatchPattern, Value},
};
use crate::check::generic::domain;
use crate::check::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Location, MatchArm, MatchPattern, Type},
    numeric::Int,
};
use std::collections::BTreeSet;

pub(super) struct Patterns {
    pub values: Vec<CheckedMatchPattern>,
    pub warnings: Vec<Location>,
}

pub(super) fn patterns<T>(
    ty: Type,
    arms: &[MatchArm<T>],
    location: Location,
    bindings: &Scope,
) -> Result<Patterns, Diagnostic> {
    if !(ty.is_integer()
        || matches!(
            ty,
            Type::CInteger(_)
                | Type::Exact
                | Type::Char
                | Type::Bool
                | Type::Enum(_)
                | Type::Symbol
                | Type::Text
        ))
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.target",
                "match requires an integer, char, bool, enum, symbol or text target"
            ),
        ));
    }
    if bindings.generic_check() && ty.symbolic() {
        bindings
            .instances
            .borrow_mut()
            .symbolic_match_locations
            .insert(location);
    }
    let use_intervals = ranges::supports_range(ty);
    let symbolic_generic = bindings.generic_check() && ty.symbolic();
    let mut seen = vec![
        BTreeSet::new();
        if bindings.generic_check() {
            domain::NUMERIC_COMBINATIONS
        } else {
            1
        }
    ];
    let mut generic_intervals = if symbolic_generic {
        vec![Vec::new(); domain::NUMERIC_COMBINATIONS]
    } else {
        Vec::new()
    };
    let mut intervals = Vec::new();
    let mut arm_intervals = Vec::with_capacity(arms.len());
    let mut wildcard = None;
    let mut values = Vec::new();
    let mut warnings = Vec::new();
    for (index, arm) in arms.iter().enumerate() {
        match &arm.pattern {
            MatchPattern::Wildcard => {
                if !(ty.is_integer()
                    || matches!(
                        ty,
                        Type::CInteger(_) | Type::Exact | Type::Char | Type::Symbol | Type::Text
                    ))
                    || wildcard.is_some()
                    || index + 1 != arms.len()
                {
                    return Err(arm.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "match.pattern",
                            "wildcard is allowed only as the final integer, char, symbol or text match arm"
                        ),
                    ));
                }
                wildcard = Some(arm.location);
                arm_intervals.push(None);
                values.push(CheckedMatchPattern::Wildcard);
            }
            MatchPattern::Range {
                start,
                end,
                inclusive,
            } => {
                let (checked, interval) = ranges::check_range_pattern(
                    ty,
                    start,
                    end,
                    *inclusive,
                    arm.location,
                    bindings,
                    &mut warnings,
                )?;
                if let Some(interval) = interval {
                    if symbolic_generic {
                        for (i, list) in generic_intervals.iter_mut().enumerate() {
                            if domain::at(ty, i).is_some() {
                                list.push(interval);
                            }
                        }
                    } else {
                        intervals.push(interval);
                    }
                }
                arm_intervals.push(interval);
                values.push(checked);
            }
            MatchPattern::Value(pattern) => {
                ranges::check_const_dependencies(pattern, bindings)?;
                if matches!(ty, Type::CInteger(_)) {
                    // C固有整数型の定数名は、Suzの定数式ではないためパターンにしない。
                    let checked = match super::ffi::literal(pattern, ty)? {
                        Some(literal) => literal,
                        None => {
                            let checked = expression(pattern, Some(ty), bindings)?;
                            if matches!(checked.value, Value::CIntegerLiteral { .. }) {
                                return Err(super::ffi::c_dependent_constant(pattern.location));
                            }
                            checked
                        }
                    };
                    diagnostics::collect(&checked, &mut warnings);
                    let Value::CIntegerLiteral { value, .. } = checked.value else {
                        return Err(arm.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "const.expression",
                                "match pattern must be constant"
                            ),
                        ));
                    };
                    let iv = ranges::Interval {
                        lo: value,
                        hi: value,
                        location: arm.location,
                    };
                    intervals.push(iv);
                    arm_intervals.push(Some(iv));
                    values.push(CheckedMatchPattern::Value(checked));
                    continue;
                }
                let checked = if ty == Type::Exact || ty.symbolic() {
                    super::exact::comparison_value(pattern, bindings)?
                } else {
                    expression(
                        pattern,
                        Some(if ty == Type::Symbol { Type::Text } else { ty }),
                        bindings,
                    )?
                };
                if ty == Type::Exact && !matches!(checked.ty, Type::Exact | Type::Integer(_)) {
                    return Err(pattern.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("arith.match", "exact match requires integer patterns"),
                    ));
                }
                if ty.symbolic() && checked.ty != Type::Exact && !domain::same(ty, checked.ty) {
                    return Err(pattern.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "type.expected",
                            "expected {}, found {}",
                            bindings.type_name(ty),
                            bindings.type_name(checked.ty)
                        ),
                    ));
                }
                if ty.symbolic() && checked.ty != Type::Exact {
                    bindings.defer_rule(|i| {
                        let (to, from) = (domain::at(ty, i)?, domain::at(checked.ty, i)?);
                        (to != from).then(|| {
                            pattern.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "type.expected",
                                    "expected {}, found {}",
                                    bindings.type_name(to),
                                    bindings.type_name(from)
                                ),
                            )
                        })
                    });
                }
                if ty.symbolic()
                    && let Some(n) = super::exact::constant(&checked)
                {
                    let fits =
                        domain::judge_one(ty, |t| crate::numeric::Range::point(n).fits_type(t));
                    if !fits.possible() {
                        return Err(pattern.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "lit.range",
                                "integer pattern is out of range for int"
                            ),
                        ));
                    }
                }
                diagnostics::collect(&checked, &mut warnings);
                // 定数評価はその箇所の規則として扱う。型に依存する値とパターンの重複は保留し、
                // ソースの本体を再検査しない。
                let mut representative = None;
                let mut first_error = None;
                let mut all_duplicate = true;
                let mut deferred_errors = vec![None; seen.len()];
                for (i, seen) in seen.iter_mut().enumerate() {
                    let evaluated = if bindings.generic_check() {
                        evaluate_generic_pattern(&checked, pattern, ty, i, bindings)
                    } else {
                        constants::evaluate(&checked)
                    };
                    match evaluated {
                        Ok(Some(value)) => {
                            if symbolic_generic {
                                if let Some(n) = constant_int_value(&value) {
                                    generic_intervals[i].push(ranges::Interval {
                                        lo: n,
                                        hi: n,
                                        location: arm.location,
                                    });
                                }
                                all_duplicate = false;
                            } else {
                                let duplicate = !seen.insert(pattern_key(&value));
                                all_duplicate &= duplicate;
                                if duplicate && !use_intervals {
                                    deferred_errors[i] = Some(arm.location.error(
                                        ErrorKind::InvalidSource,
                                        crate::diagnostic!(
                                            "match.pattern",
                                            "duplicate evaluated pattern"
                                        ),
                                    ));
                                }
                            }
                            representative.get_or_insert(value);
                        }
                        Err(error) => {
                            deferred_errors[i] = Some(error.clone());
                            first_error.get_or_insert(error);
                            all_duplicate = false;
                        }
                        Ok(None) => {
                            all_duplicate = false;
                        }
                    }
                }
                let mut value = representative.ok_or_else(|| {
                    first_error.unwrap_or_else(|| {
                        arm.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "const.expression",
                                "match pattern must be constant"
                            ),
                        )
                    })
                })?;
                if all_duplicate && !use_intervals {
                    return Err(arm.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("match.pattern", "duplicate evaluated pattern"),
                    ));
                }
                if bindings.generic_check() {
                    bindings.defer_rule(|i| deferred_errors[i].clone());
                }
                if ty == Type::Exact && value.ty != Type::Exact {
                    let n = super::exact::constant(&value).ok_or_else(|| {
                        arm.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "match.pattern",
                                "exact match requires integer patterns"
                            ),
                        )
                    })?;
                    value = ranges::exact_expr(n, arm.location);
                }
                if ty == Type::Symbol {
                    value.ty = Type::Symbol;
                    super::text::register_constants(&value, bindings);
                }
                let iv = if use_intervals && !symbolic_generic {
                    constant_int_value(&value).map(|n| ranges::Interval {
                        lo: n,
                        hi: n,
                        location: arm.location,
                    })
                } else {
                    None
                };
                if let Some(iv) = iv {
                    intervals.push(iv);
                }
                arm_intervals.push(iv);
                values.push(CheckedMatchPattern::Value(value));
            }
        }
    }
    if symbolic_generic {
        let mut overlap_errors = vec![None; domain::NUMERIC_COMBINATIONS];
        let mut all_overlap = true;
        let mut first_overlap = None;
        for (i, list) in generic_intervals.iter().enumerate() {
            let Some(concrete_ty) = domain::at(ty, i) else {
                continue;
            };
            match ranges::check_overlap(concrete_ty, list) {
                Ok(_) => all_overlap = false,
                Err(err) => {
                    first_overlap.get_or_insert_with(|| err.clone());
                    overlap_errors[i] = Some(err);
                }
            }
        }
        if all_overlap && let Some(err) = first_overlap {
            return Err(err);
        }
        bindings.defer_rule(|i| overlap_errors[i].clone());
        if wildcard.is_none() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("match.exhaustive", "match must cover every value"),
            ));
        }
    } else if use_intervals {
        let allow_redundant_wildcard = bindings.instance()
            && bindings
                .instances
                .borrow()
                .symbolic_match_locations
                .contains(&location);
        ranges::check_intervals_and_exhaustiveness(
            ty,
            &intervals,
            wildcard,
            location,
            allow_redundant_wildcard,
        )?;
        ranges::omit_covered_lower_bounds(ty, &mut values, &arm_intervals);
    } else {
        let exhaustive = match ty {
            Type::Bool => seen.iter().any(|seen| seen.len() == 2),
            Type::Enum(ty) => seen.iter().any(|seen| seen.len() == ty.count),
            _ => wildcard.is_some(),
        };
        if !exhaustive {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("match.exhaustive", "match must cover every value"),
            ));
        }
    }
    Ok(Patterns { values, warnings })
}

fn constant_int_value(value: &CheckedExpression) -> Option<Int> {
    match &value.value {
        Value::Integer { value, .. } => Some(Int::from_i128(*value)),
        Value::Exact(e) => super::exact::evaluate(e)?.ok(),
        Value::CIntegerLiteral { value, .. } => Some(*value),
        _ => None,
    }
}

fn pattern_key(value: &CheckedExpression) -> String {
    match &value.value {
        Value::Integer { value, .. } => value.to_string(),
        Value::Exact(e) => super::exact::evaluate(e).unwrap().unwrap().to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Text { text, .. } => text.clone(),
        _ => unreachable!("constant match pattern has a validated type"),
    }
}

// リテラルの綴り（特に-0）には型別の規則がある。他の正確な定数は、
// 具体型のパターンと同じく、対象の格納範囲で評価する。
fn evaluate_generic_pattern(
    checked: &CheckedExpression,
    pattern: &crate::ast::Expression,
    target: Type,
    index: usize,
    bindings: &Scope,
) -> Result<Option<CheckedExpression>, Diagnostic> {
    let Some(target) = domain::at(target, index) else {
        return Ok(None);
    };
    let pattern = super::generic::without_groups(pattern);
    if let (Type::Integer(ty), crate::ast::ExpressionKind::Integer { digits, negative }) =
        (target, &pattern.kind)
    {
        return super::expression::integer_literal(digits, *negative, ty, pattern.location)
            .map(Some);
    }
    let mut stored;
    let checked = if checked.ty == Type::Exact && target.is_integer() {
        stored = checked.clone();
        stored.ty = target;
        &stored
    } else {
        checked
    };
    constants::generic::at(checked, index, bindings)
}
