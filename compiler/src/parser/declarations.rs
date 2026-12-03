//! 宣言の収集順と独立に、同じ名前空間の重複をソース順で検査する。

use super::ParseFailures;
use crate::{
    ErrorKind,
    ast::{Location, Program},
};
use std::collections::BTreeMap;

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
    declarations.sort_by_key(|(_, location)| *location);
    duplicates(declarations, "decl.duplicate", failures);
    for function in &program.functions {
        duplicates(
            function.parameters.iter().map(|p| (&p.name, p.location)),
            "fn.parameter-scope",
            failures,
        );
    }
}

pub(super) fn duplicates<'a>(
    declarations: impl IntoIterator<Item = (&'a String, Location)>,
    rule: &'static str,
    failures: &ParseFailures,
) {
    let mut names = BTreeMap::new();
    for (name, location) in declarations {
        let rule = if rule == "decl.duplicate" && name == "main" {
            "prog.main"
        } else {
            rule
        };
        match names.entry(name) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(location);
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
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
