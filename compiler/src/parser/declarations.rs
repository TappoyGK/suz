//! 宣言の収集順と独立に、同じ名前空間の重複をソース順で検査する。

use super::ParseFailures;
use crate::{
    ErrorKind,
    ast::{Location, Program},
};
use std::collections::HashMap;

pub(super) fn names(program: &Program, failures: &ParseFailures) {
    let mut declarations = Vec::new();
    declarations.extend(program.enums.iter().map(|d| (&d.name, d.location)));
    declarations.extend(program.ranges.iter().map(|d| (&d.name, d.location)));
    declarations.extend(program.structs.iter().map(|d| (&d.name, d.location)));
    declarations.extend(program.fnshapes.iter().map(|d| (&d.name, d.location)));
    declarations.extend(program.need_groups.iter().map(|d| (&d.name, d.location)));
    declarations.extend(program.bindings.iter().map(|d| (&d.name, d.location)));
    declarations.extend(
        program
            .functions
            .iter()
            .filter(|d| d.method.is_none())
            .map(|d| (&d.name, d.location)),
    );
    declarations.extend(program.externs.iter().map(|d| (&d.name, d.location)));
    // 名前表は検索にだけ使い、重複の主位置と関連位置はソース順で決める。
    declarations.sort_by_key(|(_, location)| *location);
    duplicates(declarations, "decl.duplicate", failures);
    for function in &program.functions {
        duplicates(
            function.parameters.iter().map(|p| (&p.name, p.location)),
            "fn.parameter-scope",
            failures,
        );
    }
    methods(program, failures);
}

fn methods(program: &Program, failures: &ParseFailures) {
    use crate::ast::Type;
    let mut names: HashMap<&str, Location> = HashMap::new();
    for function in &program.functions {
        let Some(method) = function.method else {
            continue;
        };
        if method.owner == Type::Unresolved {
            continue;
        }
        let member = function.name.rsplit('.').next().unwrap();
        let field_collision = match method.owner {
            Type::Struct(id) => program.structs[id]
                .fields
                .iter()
                .any(|field| field.name == member),
            Type::Application(id) => program.structs[program.applications[id].declaration]
                .fields
                .iter()
                .any(|field| field.name == member),
            Type::Enum(ty) => program.enums[ty.id]
                .variants
                .iter()
                .any(|variant| variant == member),
            _ => false,
        };
        if field_collision {
            failures.record(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "method.name",
                    "method name conflicts with a field or variant"
                ),
            ));
        }
        if let Some(first) = names.get(function.name.as_str()) {
            let rule = if method.operator.is_some() {
                if function.parameters.len() == 1 {
                    "operator.unary"
                } else {
                    "operator.overload"
                }
            } else {
                "method.name"
            };
            let mut error = function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(rule, "duplicate method definition"),
            );
            error.related.push(first.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(rule, "first declared here"),
            ));
            failures.record_ranked(error, super::DeclarationPriority::Duplicate);
        } else {
            names.insert(function.name.as_str(), function.location);
        }
    }
}

pub(super) fn duplicates<'a>(
    declarations: impl IntoIterator<Item = (&'a String, Location)>,
    rule: &'static str,
    failures: &ParseFailures,
) {
    let mut names = HashMap::new();
    for (name, location) in declarations {
        let rule = if rule == "decl.duplicate" && name == "main" {
            "prog.main"
        } else {
            rule
        };
        match names.entry(name.as_str()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(location);
            }
            std::collections::hash_map::Entry::Occupied(entry) => {
                let mut error = location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(rule, "duplicate declaration '{name}'"),
                );
                error.related.push(entry.get().error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(rule, "first declared here"),
                ));
                failures.record_ranked(error, super::DeclarationPriority::Duplicate);
            }
        }
    }
}
