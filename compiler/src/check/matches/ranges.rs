//! matchの範囲パターン端点検査、区間重複検査、および宣言値域に対する網羅性検査を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[arith.match]`、`[char.range]`、`[const.expression]`、`[match.exhaustive]`、`[match.pattern]`、`[range.match]`。

use super::super::{
    constants, declarations, diagnostics, exact,
    expression::expression,
    ir::{CheckedExpression, CheckedMatchPattern, Value},
    scope::Scope,
};
use crate::check::generic::domain;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, Location, Type},
    numeric::{Int, Range},
};
use std::cmp::Ordering;

#[derive(Clone, Copy)]
pub(super) struct Interval {
    pub lo: Int,
    pub hi: Int,
    pub location: Location,
}

pub(super) fn supports_range(ty: Type) -> bool {
    ty.is_integer() || matches!(ty, Type::CInteger(_) | Type::Exact | Type::Char)
}

pub(super) fn has_finite_domain(ty: Type) -> bool {
    matches!(ty, Type::Integer(_) | Type::Range(_) | Type::Char)
}

pub(super) fn check_const_dependencies(
    expr: &Expression,
    bindings: &Scope,
) -> Result<(), Diagnostic> {
    let mut names = Vec::new();
    declarations::dependencies(expr, &mut names)?;
    for (name, location) in names {
        if !bindings
            .get(&name)
            .is_some_and(|binding| binding.constant.is_some())
        {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "match patterns can reference only constants"
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn check_range_pattern(
    ty: Type,
    start: &Expression,
    end: &Expression,
    inclusive: bool,
    arm_location: Location,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<(CheckedMatchPattern, Option<Interval>), Diagnostic> {
    if !supports_range(ty) {
        return Err(arm_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.pattern",
                "range patterns are only supported for integer and char match targets"
            ),
        ));
    }
    check_const_dependencies(start, bindings)?;
    check_const_dependencies(end, bindings)?;

    if ty == Type::Char {
        return check_char_range(start, end, inclusive, arm_location, bindings, warnings);
    }
    if matches!(ty, Type::CInteger(_)) {
        return check_c_int_range(ty, start, end, inclusive, arm_location, bindings, warnings);
    }
    if ty == Type::Exact {
        return check_exact_range(start, end, inclusive, arm_location, bindings, warnings);
    }
    if ty.symbolic() {
        return check_generic_int_range(
            ty,
            start,
            end,
            inclusive,
            arm_location,
            bindings,
            warnings,
        );
    }
    check_finite_int_range(ty, start, end, inclusive, arm_location, bindings, warnings)
}

fn check_char_range(
    start: &Expression,
    end: &Expression,
    inclusive: bool,
    arm_location: Location,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<(CheckedMatchPattern, Option<Interval>), Diagnostic> {
    let lo = eval_char_endpoint(start, bindings, warnings)?;
    let hi_raw = eval_char_endpoint(end, bindings, warnings)?;
    let hi = if inclusive {
        if lo > hi_raw {
            return Err(arm_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "empty or reversed char range pattern {}..={}",
                    format_char(lo),
                    format_char(hi_raw)
                ),
            ));
        }
        hi_raw
    } else {
        if lo >= hi_raw {
            return Err(arm_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "empty or reversed char range pattern {}..<{}",
                    format_char(lo),
                    format_char(hi_raw)
                ),
            ));
        }
        char_prev(hi_raw).expect("hi_raw > lo >= 0 has a predecessor scalar")
    };
    let pattern = if lo == hi {
        CheckedMatchPattern::Value(char_expr(lo))
    } else {
        let bound = if inclusive { hi } else { hi_raw };
        CheckedMatchPattern::Range {
            start: Box::new(char_expr(lo)),
            end: Box::new(char_expr(bound)),
            inclusive,
            omit_start: lo == 0,
            omit_end: hi == 0x10_FFFF,
        }
    };
    Ok((
        pattern,
        Some(Interval {
            lo: Int::from_i128(lo as i128),
            hi: Int::from_i128(hi as i128),
            location: arm_location,
        }),
    ))
}

fn eval_char_endpoint(
    expr: &Expression,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<u32, Diagnostic> {
    let checked = expression(expr, Some(Type::Char), bindings)?;
    diagnostics::collect(&checked, warnings);
    let evaluated = constants::evaluate(&checked)?.ok_or_else(|| {
        expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("const.expression", "match pattern must be constant"),
        )
    })?;
    let Value::Integer { value, .. } = evaluated.value else {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.pattern",
                "char range pattern requires char endpoints"
            ),
        ));
    };
    Ok(value as u32)
}

fn check_c_int_range(
    ty: Type,
    start: &Expression,
    end: &Expression,
    inclusive: bool,
    arm_location: Location,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<(CheckedMatchPattern, Option<Interval>), Diagnostic> {
    let lo = eval_c_int_endpoint(start, ty, bindings, warnings)?;
    let hi_raw = eval_c_int_endpoint(end, ty, bindings, warnings)?;
    let hi = inclusive_int_upper(lo, hi_raw, inclusive, arm_location)?;
    let pattern = if lo == hi {
        CheckedMatchPattern::Value(c_int_expr(ty, lo, arm_location))
    } else {
        CheckedMatchPattern::Range {
            start: Box::new(c_int_expr(ty, lo, start.location)),
            end: Box::new(c_int_expr(ty, hi, end.location)),
            inclusive: true,
            omit_start: false,
            omit_end: false,
        }
    };
    Ok((
        pattern,
        Some(Interval {
            lo,
            hi,
            location: arm_location,
        }),
    ))
}

fn check_exact_range(
    start: &Expression,
    end: &Expression,
    inclusive: bool,
    arm_location: Location,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<(CheckedMatchPattern, Option<Interval>), Diagnostic> {
    let lo = eval_int_endpoint(start, Type::Exact, bindings, warnings)?;
    let hi_raw = eval_int_endpoint(end, Type::Exact, bindings, warnings)?;
    let hi = inclusive_int_upper(lo, hi_raw, inclusive, arm_location)?;
    let pattern = if lo == hi {
        CheckedMatchPattern::Value(exact_expr(lo, arm_location))
    } else {
        CheckedMatchPattern::Range {
            start: Box::new(exact_expr(lo, start.location)),
            end: Box::new(exact_expr(hi, end.location)),
            inclusive: true,
            omit_start: false,
            omit_end: false,
        }
    };
    Ok((
        pattern,
        Some(Interval {
            lo,
            hi,
            location: arm_location,
        }),
    ))
}

fn check_generic_int_range(
    ty: Type,
    start: &Expression,
    end: &Expression,
    inclusive: bool,
    arm_location: Location,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<(CheckedMatchPattern, Option<Interval>), Diagnostic> {
    let lo = eval_int_endpoint(start, ty, bindings, warnings)?;
    let hi_raw = eval_int_endpoint(end, ty, bindings, warnings)?;
    let hi = inclusive_int_upper(lo, hi_raw, inclusive, arm_location)?;
    let mut deferred_bounds = vec![None; domain::NUMERIC_COMBINATIONS];
    let mut any_valid = false;
    for (i, slot) in deferred_bounds.iter_mut().enumerate() {
        let Some(concrete_ty) = domain::at(ty, i) else {
            continue;
        };
        match check_finite_int_bounds(concrete_ty, lo, hi, arm_location, bindings) {
            Ok(()) => any_valid = true,
            Err(err) => *slot = Some(err),
        }
    }
    if !any_valid {
        return Err(arm_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.pattern",
                "range pattern {}..={} is out of range for int",
                lo,
                hi
            ),
        ));
    }
    if bindings.generic_check() {
        bindings.defer_rule(|i| deferred_bounds[i].clone());
    }
    Ok((
        CheckedMatchPattern::Wildcard,
        Some(Interval {
            lo,
            hi,
            location: arm_location,
        }),
    ))
}

fn check_finite_int_range(
    ty: Type,
    start: &Expression,
    end: &Expression,
    inclusive: bool,
    arm_location: Location,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<(CheckedMatchPattern, Option<Interval>), Diagnostic> {
    let lo = eval_int_endpoint(start, ty, bindings, warnings)?;
    let hi_raw = eval_int_endpoint(end, ty, bindings, warnings)?;
    let hi = inclusive_int_upper(lo, hi_raw, inclusive, arm_location)?;
    check_finite_int_bounds(ty, lo, hi, arm_location, bindings)?;
    let (dom_lo_raw, dom_hi_raw) = ty.integer_bounds().expect("finite integer type has bounds");
    let dom_lo = Int::from_i128(dom_lo_raw);
    let dom_hi = Int::from_i128(dom_hi_raw);
    let pattern = if lo == hi {
        CheckedMatchPattern::Value(int_expr(ty, lo))
    } else {
        let bound = if inclusive { hi } else { hi_raw };
        CheckedMatchPattern::Range {
            start: Box::new(int_expr(ty, lo)),
            end: Box::new(int_expr(ty, bound)),
            inclusive,
            omit_start: lo <= dom_lo,
            omit_end: hi >= dom_hi,
        }
    };
    Ok((
        pattern,
        Some(Interval {
            lo,
            hi,
            location: arm_location,
        }),
    ))
}

pub(super) fn check_finite_int_bounds(
    ty: Type,
    lo: Int,
    hi: Int,
    arm_location: Location,
    bindings: &Scope,
) -> Result<(), Diagnostic> {
    let (dom_lo_raw, dom_hi_raw) = ty.integer_bounds().expect("finite integer type has bounds");
    let dom_lo = Int::from_i128(dom_lo_raw);
    let dom_hi = Int::from_i128(dom_hi_raw);
    if lo < dom_lo || hi > dom_hi {
        let outside = if lo < dom_lo && hi > dom_hi {
            format!("{lo}..={hi}")
        } else if lo < dom_lo {
            let max_out = if hi < dom_lo {
                hi
            } else {
                dom_lo.sub(Int::new(false, 1)).unwrap()
            };
            format_int_interval(lo, max_out)
        } else {
            let min_out = if lo > dom_hi {
                lo
            } else {
                dom_hi.add(Int::new(false, 1)).unwrap()
            };
            format_int_interval(min_out, hi)
        };
        return Err(arm_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.pattern",
                "range pattern {} is outside {} ({}..={})",
                outside,
                bindings.type_name(ty),
                dom_lo,
                dom_hi
            ),
        ));
    }
    Ok(())
}

fn eval_int_endpoint(
    expr: &Expression,
    target: Type,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<Int, Diagnostic> {
    let checked = exact::comparison_value(expr, bindings)?;
    diagnostics::collect(&checked, warnings);
    if target == Type::Exact {
        if !(matches!(checked.ty, Type::Exact | Type::Integer(_) | Type::Range(_))) {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arith.match", "exact match requires integer patterns"),
            ));
        }
    } else if let Type::Range(r) = checked.ty {
        if target != Type::Range(r) {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "expected {}, found {}",
                    bindings.type_name(target),
                    bindings.type_name(checked.ty)
                ),
            ));
        }
    } else if !matches!(checked.ty, Type::Exact | Type::Integer(_)) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "type.expected",
                "expected {}, found {}",
                bindings.type_name(target),
                bindings.type_name(checked.ty)
            ),
        ));
    }
    eval_checked_int(&checked, expr.location)
}

fn eval_c_int_endpoint(
    expr: &Expression,
    target: Type,
    bindings: &Scope,
    warnings: &mut Vec<Location>,
) -> Result<Int, Diagnostic> {
    if let Some(lit) = super::super::ffi::literal(expr, target)? {
        let Value::CIntegerLiteral { value, .. } = lit.value else {
            unreachable!()
        };
        return Ok(value);
    }
    let checked = exact::comparison_value(expr, bindings)?;
    diagnostics::collect(&checked, warnings);
    // リテラル以外でC固有整数型の値になるのは、C固有整数型の定数名である。
    if matches!(checked.value, Value::CIntegerLiteral { .. }) {
        return Err(super::super::ffi::c_dependent_constant(expr.location));
    }
    if matches!(checked.ty, Type::Range(_)) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.pattern",
                "expected {}, found {}",
                bindings.type_name(target),
                bindings.type_name(checked.ty)
            ),
        ));
    }
    if (matches!(checked.ty, Type::CInteger(_)) && checked.ty != target)
        || !matches!(
            checked.ty,
            Type::Exact | Type::Integer(_) | Type::CInteger(_)
        )
    {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "type.expected",
                "expected {}, found {}",
                bindings.type_name(target),
                bindings.type_name(checked.ty)
            ),
        ));
    }
    eval_checked_int(&checked, expr.location)
}

fn eval_checked_int(checked: &CheckedExpression, location: Location) -> Result<Int, Diagnostic> {
    if let Value::CIntegerLiteral { value, .. } = checked.value {
        return Ok(value);
    }
    if let Some(n) = exact::constant(checked) {
        return Ok(n);
    }
    if let Some(evaluated) = constants::evaluate(checked)? {
        if let Some(n) = exact::constant(&evaluated) {
            return Ok(n);
        }
        if let Value::Integer { value, .. } = evaluated.value {
            return Ok(Int::from_i128(value));
        }
    }
    Err(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("const.expression", "match pattern must be constant"),
    ))
}

fn inclusive_int_upper(
    lo: Int,
    hi_raw: Int,
    inclusive: bool,
    arm_location: Location,
) -> Result<Int, Diagnostic> {
    if inclusive {
        if lo > hi_raw {
            return Err(arm_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "empty or reversed range pattern {}..={}",
                    lo,
                    hi_raw
                ),
            ));
        }
        Ok(hi_raw)
    } else {
        if lo >= hi_raw {
            return Err(arm_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "empty or reversed range pattern {}..<{}",
                    lo,
                    hi_raw
                ),
            ));
        }
        hi_raw.sub(Int::new(false, 1)).ok_or_else(|| {
            arm_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arith.width", "range pattern endpoint exceeds 128 bits"),
            )
        })
    }
}

pub(super) fn check_overlap(ty: Type, intervals: &[Interval]) -> Result<Vec<Interval>, Diagnostic> {
    let mut sorted = intervals.to_vec();
    sorted.sort_by(|a, b| {
        a.lo.cmp(&b.lo)
            .then_with(|| a.hi.cmp(&b.hi))
            .then_with(|| a.location.line.cmp(&b.location.line))
            .then_with(|| a.location.column.cmp(&b.location.column))
    });

    for pair in sorted.windows(2) {
        let prev = pair[0];
        let curr = pair[1];
        if curr.lo <= prev.hi {
            let shared_lo = curr.lo;
            let shared_hi = if prev.hi < curr.hi { prev.hi } else { curr.hi };
            let (earlier, later) = match (prev.location.line, prev.location.column)
                .cmp(&(curr.location.line, curr.location.column))
            {
                Ordering::Greater => (curr.location, prev.location),
                _ => (prev.location, curr.location),
            };
            let shared = format_interval(ty, shared_lo, shared_hi);
            let mut diag = later.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "overlapping match pattern covers {}",
                    shared
                ),
            );
            diag.related.push(earlier.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "match.pattern",
                    "previous match pattern already covers {}",
                    shared
                ),
            ));
            return Err(diag);
        }
    }
    Ok(sorted)
}

pub(super) fn check_intervals_and_exhaustiveness(
    ty: Type,
    intervals: &[Interval],
    wildcard: Option<Location>,
    match_location: Location,
    allow_redundant_wildcard: bool,
) -> Result<(), Diagnostic> {
    let sorted = check_overlap(ty, intervals)?;

    if !has_finite_domain(ty) {
        if wildcard.is_none() {
            return Err(match_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("match.exhaustive", "match must cover every value"),
            ));
        }
        return Ok(());
    }

    let first_gap = if ty == Type::Char {
        find_first_gap_char(&sorted)
    } else {
        let (dom_lo, dom_hi) = ty.integer_bounds().expect("finite integer domain");
        find_first_gap_int(&sorted, Int::from_i128(dom_lo), Int::from_i128(dom_hi))
    };

    match (first_gap, wildcard) {
        (None, Some(wc_loc)) if !allow_redundant_wildcard => Err(wc_loc.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.exhaustive",
                "wildcard arm is unreachable because match already covers every value"
            ),
        )),
        (Some((gap_lo, gap_hi)), None) => Err(match_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "match.exhaustive",
                "match must cover every value (missing {})",
                format_interval(ty, gap_lo, gap_hi)
            ),
        )),
        _ => Ok(()),
    }
}

pub(super) fn omit_covered_lower_bounds(
    ty: Type,
    patterns: &mut [CheckedMatchPattern],
    arm_intervals: &[Option<Interval>],
) {
    if !has_finite_domain(ty) {
        return;
    }
    let mut covered_until = if ty == Type::Char {
        Some(Int::ZERO)
    } else {
        let (dom_lo, _) = ty.integer_bounds().expect("finite integer domain");
        Some(Int::from_i128(dom_lo))
    };
    let one = Int::new(false, 1);
    for (pattern, interval) in patterns.iter_mut().zip(arm_intervals.iter()) {
        let Some(iv) = interval else {
            continue;
        };
        let Some(cur) = covered_until else {
            break;
        };
        if iv.lo == cur {
            if let CheckedMatchPattern::Range { omit_start, .. } = pattern {
                *omit_start = true;
            }
            covered_until = if ty == Type::Char {
                char_next(iv.hi.magnitude as u32).map(|v| Int::from_i128(v as i128))
            } else {
                let (_, dom_hi) = ty.integer_bounds().expect("finite integer domain");
                let dom_hi = Int::from_i128(dom_hi);
                if iv.hi >= dom_hi {
                    None
                } else {
                    iv.hi.add(one)
                }
            };
        }
    }
}

fn find_first_gap_int(sorted: &[Interval], dom_lo: Int, dom_hi: Int) -> Option<(Int, Int)> {
    let one = Int::new(false, 1);
    let mut cursor = Some(dom_lo);
    for iv in sorted {
        let cur = cursor?;
        if iv.lo > cur {
            return Some((cur, iv.lo.sub(one).expect("iv.lo > cur")));
        }
        if iv.hi >= cur {
            cursor = if iv.hi >= dom_hi {
                None
            } else {
                iv.hi.add(one)
            };
        }
    }
    cursor.map(|cur| (cur, dom_hi))
}

fn find_first_gap_char(sorted: &[Interval]) -> Option<(Int, Int)> {
    let mut cursor = Some(0u32);
    for iv in sorted {
        let cur = cursor?;
        let lo = iv.lo.magnitude as u32;
        let hi = iv.hi.magnitude as u32;
        if lo > cur {
            let gap_hi = char_prev(lo).expect("lo > cur >= 0");
            return Some((Int::from_i128(cur as i128), Int::from_i128(gap_hi as i128)));
        }
        if hi >= cur {
            cursor = char_next(hi);
        }
    }
    cursor.map(|cur| (Int::from_i128(cur as i128), Int::from_i128(0x10_FFFF)))
}

fn char_next(v: u32) -> Option<u32> {
    if v == 0xD7FF {
        Some(0xE000)
    } else if v >= 0x10_FFFF {
        None
    } else {
        Some(v + 1)
    }
}

fn char_prev(v: u32) -> Option<u32> {
    if v == 0xE000 {
        Some(0xD7FF)
    } else if v == 0 {
        None
    } else {
        Some(v - 1)
    }
}

fn char_expr(codepoint: u32) -> CheckedExpression {
    CheckedExpression {
        proof: 0,
        ty: Type::Char,
        value: Value::Integer {
            value: codepoint as i128,
            minus: None,
        },
    }
}

fn int_expr(ty: Type, n: Int) -> CheckedExpression {
    CheckedExpression {
        proof: 0,
        ty,
        value: Value::Integer {
            value: n.to_i128().expect("checked finite integer fits in i128"),
            minus: None,
        },
    }
}

fn c_int_expr(ty: Type, value: Int, location: Location) -> CheckedExpression {
    CheckedExpression {
        proof: 0,
        ty,
        value: Value::CIntegerLiteral { value, location },
    }
}

pub(super) fn exact_expr(n: Int, location: Location) -> CheckedExpression {
    CheckedExpression {
        proof: 0,
        ty: Type::Exact,
        value: Value::Exact(Box::new(exact::Exact {
            domains: None,
            arithmetic: false,
            kind: exact::ExactKind::Literal(n),
            range: Some(Range::point(n)),
            location,
            proven_nonzero: n != Int::ZERO,
        })),
    }
}

fn format_interval(ty: Type, lo: Int, hi: Int) -> String {
    if ty == Type::Char {
        let a = format_char(lo.magnitude as u32);
        if lo == hi {
            a
        } else {
            format!("{a}..={}", format_char(hi.magnitude as u32))
        }
    } else {
        format_int_interval(lo, hi)
    }
}

fn format_int_interval(lo: Int, hi: Int) -> String {
    if lo == hi {
        lo.to_string()
    } else {
        format!("{lo}..={hi}")
    }
}

fn format_char(v: u32) -> String {
    format!("\\u{{{v:x}}}")
}
