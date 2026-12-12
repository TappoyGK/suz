//! 値域制限型の宣言を先に収集し、名前・基底型・上下限の構文を検査する。
//!
//! 利用元: [`crate::parser`]。
//! 主な対象規則: `[decl.duplicate]`、`[range.bounds]`、`[range.decl]`、`[src.ident]`。

use super::Parser;
use crate::{
    Diagnostic, ErrorKind,
    ast::{EnumDeclaration, IntegerType, RangeDeclaration, RangeType},
    lexer::Kind,
};

impl Parser<'_, '_> {
    fn range_declaration(&mut self, id: usize) -> Result<RangeDeclaration, Diagnostic> {
        let start = self.cursor;
        self.cursor += 1;
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("src.ident", "expected a range type name"),
            ));
        };
        self.check_name(super::names::Shape::Type, name, location);
        let name = name.to_owned();
        self.cursor += 1;
        if self.token().kind != Kind::Symbol(":") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "range.decl",
                    "range type requires a fixed-width integer base type"
                ),
            ));
        }
        self.cursor += 1;
        let base = match self.token().kind {
            Kind::TypeName(name) => {
                IntegerType::from_name(name).filter(|ty| *ty != IntegerType::Len)
            }
            _ => None,
        }
        .ok_or_else(|| {
            let error = self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "range.decl",
                    "range base must be a fixed-width integer type"
                ),
            );
            if matches!(self.token().kind, Kind::TypeName(_) | Kind::Ident(_)) {
                self.declaration_abort(error)
            } else {
                error
            }
        })?;
        self.cursor += 1;
        if self.token().kind != Kind::Symbol("=") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("range.decl", "range declaration requires '=' and bounds"),
            ));
        }
        self.cursor += 1;
        let start_expr = self.expression()?;
        let range_location = self.location();
        let inclusive = match self.token().kind {
            Kind::Symbol("..=") => true,
            Kind::Symbol("..<") => false,
            _ => {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "range.bounds",
                        "expected '..=' or '..<' in range declaration"
                    ),
                ));
            }
        };
        self.cursor += 1;
        if matches!(
            self.token().kind,
            Kind::End | Kind::Newline | Kind::BlankLine
        ) {
            return Err(range_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "range.bounds",
                    "expected an upper bound after range operator"
                ),
            ));
        }
        let end_expr = self.expression()?;
        Ok(RangeDeclaration {
            name,
            location,
            // 上下限は意味検査の定数評価で確定する。
            ty: RangeType::unresolved(id, base),
            start_expr,
            end_expr,
            inclusive,
            start,
            end: self.cursor,
        })
    }
}

// 後方の宣言も参照できるよう、構造体・関数・型注釈を解析する前に値域制限型を登録する。
pub(super) fn collect(
    tokens: &crate::lexer::source::Lexed<'_>,
    enums: &[EnumDeclaration],
    enum_names: &super::NameIndex,
    failures: super::ParseFailures,
    layout: &crate::modules::Layout,
) -> Result<
    (
        Vec<RangeDeclaration>,
        super::NameIndex,
        Vec<crate::embed::Use>,
    ),
    Diagnostic,
> {
    let mut p = Parser {
        failures,
        applications: Default::default(),
        type_parameters: Vec::new(),
        pending_needs: Vec::new(),
        pending_contracts: Vec::new(),
        in_ensures: false,
        need_groups: Default::default(),
        generic_functions: Default::default(),
        typeof_allowed: false,
        interrupt_type_allowed: false,
        atomic_type_allowed: false,
        c_data_allowed: false,
        type_pattern: false,
        index_parameters: Vec::new(),
        index_bindings: Vec::new(),
        allows: Vec::new(),
        tokens,
        fragments: &tokens.fragments,
        templates: &tokens.templates,
        enums,
        enum_names: enum_names.clone(),
        ranges: &[],
        range_names: Default::default(),
        structs: &[],
        struct_names: Default::default(),
        fnshapes: &[],
        fnshape_names: Default::default(),
        restricted_condition: false,
        cursor: 0,
        in_value: false,
        statement_start: None,
        depth: 0,
        limit_location: None,
        layout: std::rc::Rc::new(layout.clone()),
    };
    let mut ranges = Vec::<RangeDeclaration>::new();
    let mut range_names = std::collections::BTreeMap::new();
    let mut depth = 0usize;
    while p.token().kind != Kind::End {
        if p.skip_rejected_declaration() {
            continue;
        }
        if depth == 0 && p.token().kind == Kind::Keyword("range") {
            let start = p.cursor;
            let declaration = match p.range_declaration(ranges.len()) {
                Ok(declaration) => declaration,
                Err(error) => {
                    p.recover_type_declaration(start, error)?;
                    continue;
                }
            };
            range_names.insert(declaration.name.clone(), ranges.len());
            ranges.push(declaration);
            continue;
        }
        match p.token().kind {
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
            _ => {}
        }
        p.cursor += 1;
    }
    let embeds = std::mem::take(&mut p.applications.borrow_mut().embeds);
    Ok((ranges, std::rc::Rc::new(range_names), embeds))
}
