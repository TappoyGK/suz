//! 意味検査の診断候補へ警告設定とallowを適用する。allowの入れ子・未使用も確認し、警告またはエラーを返す。
//!
//! 利用元: [`crate::analyze_in`]。
//! 主な対象規則: `[allow.nested]`、`[allow.unused]`、`[diagnostic.arithmetic]`、`[diagnostic.constant-comparison]`、`[diagnostic.integer-division-to-float]`。

use crate::{ArithmeticMode, Diagnostic, ErrorKind, Warning, ast::Location};

#[derive(Clone)]
pub(crate) struct AllowItem {
    pub rule: String,
    pub reason: String,
    pub location: Location,
}

#[derive(Clone)]
pub(crate) struct AllowScope {
    pub start: Location,
    pub end: Location,
    pub items: Vec<AllowItem>,
}

fn position(location: Location) -> (usize, usize) {
    (location.line, location.column)
}

impl AllowScope {
    fn contains(&self, location: Location) -> bool {
        position(self.start) <= position(location) && position(location) < position(self.end)
    }
}

pub(crate) fn collect(
    checked: &crate::check::CheckedProgram,
    scopes: &[AllowScope],
    options: &crate::CompilationOptions,
) -> Result<Vec<Warning>, Diagnostic> {
    let mode = options.arithmetic_mode;
    let locations = &checked.unhandled_arithmetic;
    let mut candidates: Vec<_> = locations
        .iter()
        .map(|&location| {
            (
                location,
                "diagnostic.arithmetic",
                "integer arithmetic has no 'or' handler".to_string(),
                mode == ArithmeticMode::Warn,
            )
        })
        .collect();
    candidates.extend(
        checked
            .comparison_warnings
            .iter()
            .map(|&(location, value)| {
                (
                    location,
                    "diagnostic.constant-comparison",
                    format!("comparison is always {value}"),
                    true,
                )
            }),
    );
    candidates.extend(checked.division_warnings.iter().map(|&location| {
        (
            location,
            "diagnostic.integer-division-to-float",
            "integer division truncates before floating-point arithmetic".to_string(),
            true,
        )
    }));
    candidates.extend(checked.float_sat_nan_warnings.iter().map(|&location| {
        (
            location,
            "diagnostic.float-sat-nan",
            "floating-point saturating cast turns NaN into 0".to_string(),
            true,
        )
    }));
    candidates.extend(checked.arena_warnings.iter().map(|warning| {
        (
            warning.location,
            "arena.loop-allocation",
            warning.message.clone(),
            true,
        )
    }));
    candidates.extend(checked.array_handler_warnings.iter().map(|(location, _)| {
        (
            *location,
            "array.redundant-handler",
            "statically proven array access does not need or".to_string(),
            true,
        )
    }));
    candidates.sort_by_key(|(location, ..)| position(*location));
    for scope in scopes {
        for item in &scope.items {
            if scopes.iter().any(|outer| {
                !std::ptr::eq(scope, outer)
                    && outer.contains(item.location)
                    && outer.items.iter().any(|other| other.rule == item.rule)
            }) {
                return Err(item.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "allow.nested",
                        "an enclosing allow already suppresses this rule"
                    ),
                ));
            }
            if !candidates
                .iter()
                .any(|(location, rule, ..)| *rule == item.rule && scope.contains(*location))
            {
                return Err(item.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("allow.unused", "allow has no matching warning sites"),
                ));
            }
        }
    }
    if mode == ArithmeticMode::Deny
        && let Some(location) = locations.first()
    {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "diagnostic.arithmetic",
                "integer arithmetic has no 'or' handler"
            ),
        ));
    }
    Ok(candidates
        .into_iter()
        .filter_map(|(location, rule, message, enabled)| {
            if !enabled {
                return None;
            }
            let reason = scopes
                .iter()
                .filter(|scope| scope.contains(location))
                .flat_map(|scope| &scope.items)
                .find(|item| item.rule == rule)
                .map(|item| item.reason.clone());
            if reason.is_some() && !options.log_allow {
                return None;
            }
            Some(Warning {
                presentation: (rule == "arena.loop-allocation" && checked.arena_warnings.binary_search_by_key(&location, |warning| warning.location).is_ok_and(|index| checked.arena_warnings[index].suggest_inner_arena)).then(|| Box::new(crate::diagnostics::Presentation {
                    helps: vec![crate::diagnostics::Help {
                        message: "placing arena { ... } inside the loop to reclaim allocations on each iteration; wrapping the whole loop does not reclaim them per iteration".into(),
                        applicability: crate::diagnostics::Applicability::Maybe,
                        edits: Vec::new(),
                    }],
                    ..Default::default()
                })),
                related: if rule == "arena.loop-allocation" {
                    checked
                        .arena_warnings
                        .binary_search_by_key(&location, |warning| warning.location)
                        .map(|index| checked.arena_warnings[index].related.clone())
                        .unwrap_or_default()
                } else if rule == "array.redundant-handler" {
                    checked
                        .array_handler_warnings
                        .binary_search_by_key(&location, |warning| warning.0)
                        .map(|index| checked.array_handler_warnings[index].1.clone())
                        .unwrap_or_default()
                } else {
                    Vec::new()
                },
                rule_id: rule.to_owned(),
                line: location.line,
                column: location.column,
                message: format!("{message} [{rule}]"),
                allowed_reason: reason,
            })
        })
        .collect())
}
