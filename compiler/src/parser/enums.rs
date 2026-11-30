//! 列挙型の宣言を先に収集し、基底型・列挙子・名前の条件を検査する。
//!
//! 利用元: [`crate::parser`]。
//! 主な対象規則: `[decl.duplicate]`、`[enum.base]`、`[enum.nonempty]`、`[enum.variant]`、`[src.ident]`。

use super::Parser;
use crate::{
    Diagnostic, ErrorKind,
    ast::{EnumDeclaration, EnumType, IntegerType, Location},
    lexer::{Kind, Token},
};
use std::collections::BTreeSet;

impl Parser<'_, '_> {
    fn variant(&mut self) -> Result<(String, Location), Diagnostic> {
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("enum.variant", "expected an enum variant name"),
            ));
        };
        super::names::check(super::names::Shape::Variant, name, location)?;
        self.cursor += 1;
        if self.token().kind == Kind::Symbol("=") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("enum.variant", "enum variants are numbered automatically"),
            ));
        }
        Ok((name.into(), location))
    }
    fn enum_declaration(&mut self, id: usize) -> Result<EnumDeclaration, Diagnostic> {
        let start = self.cursor;
        let error = self.token().kind == Kind::Keyword("error");
        self.cursor += 1;
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("src.ident", "expected an enum name"),
            ));
        };
        super::names::check(super::names::Shape::Type, name, location)?;
        let name = name.to_owned();
        self.cursor += 1;
        let base = if error {
            IntegerType::U32
        } else {
            if self.token().kind != Kind::Symbol(":") {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("enum.base", "enum requires an integer base type"),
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
                self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("enum.base", "enum base must be an integer type"),
                )
            })?;
            self.cursor += 1;
            base
        };
        if error && self.token().kind == Kind::Symbol(":") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("error.decl", "error types have no integer base"),
            ));
        }
        let variants = self.delimited_list("{", "}", Self::variant)?;
        if variants.is_empty() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    if error { "error.decl" } else { "enum.nonempty" },
                    "type requires at least one variant"
                ),
            ));
        }
        let mut seen = BTreeSet::new();
        for (index, (name, location)) in variants.iter().enumerate() {
            if !seen.insert(name) {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        if error { "error.decl" } else { "enum.variant" },
                        "duplicate variant"
                    ),
                ));
            }
            if index as i128 > base.bounds().1 {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "enum.variant",
                        "enum variant exceeds the base type's range"
                    ),
                ));
            }
        }
        Ok(EnumDeclaration {
            name,
            location,
            ty: EnumType {
                id,
                base,
                is_error: error,
                count: variants.len(),
            },
            variants: variants.into_iter().map(|(name, _)| name).collect(),
            start,
            end: self.cursor,
        })
    }
}

// 後方の宣言も参照できるよう、型注釈を解析する前に列挙型を登録する。
// 関数と式のブロックは区切りの深さを使って読み飛ばす。
pub(super) fn collect(
    tokens: &[Token<'_>],
) -> Result<(Vec<EnumDeclaration>, super::NameIndex), Diagnostic> {
    let mut p = Parser {
        applications: Default::default(),
        type_parameters: Vec::new(),
        pending_needs: Vec::new(),
        pending_contracts: Vec::new(),
        in_ensures: false,
        need_groups: Default::default(),
        generic_functions: Default::default(),
        allows: Vec::new(),
        tokens,
        enums: &[],
        enum_names: Default::default(),
        ranges: &[],
        range_names: Default::default(),
        structs: &[],
        struct_names: Default::default(),
        fnshapes: &[],
        fnshape_names: Default::default(),
        restricted_condition: false,
        cursor: 0,
        constant_expression: false,
        in_value: false,
        depth: 0,
        limit_location: None,
    };
    let mut enums = Vec::<EnumDeclaration>::new();
    let mut enum_names = std::collections::BTreeMap::new();
    let mut depth = 0usize;
    while p.token().kind != Kind::End {
        if depth == 0 && matches!(p.token().kind, Kind::Keyword("enum" | "error")) {
            let declaration = p.enum_declaration(enums.len())?;
            if enum_names.contains_key(&declaration.name) {
                return Err(declaration.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("decl.duplicate", "duplicate enum name"),
                ));
            }
            enum_names.insert(declaration.name.clone(), enums.len());
            enums.push(declaration);
            continue;
        }
        match p.token().kind {
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
            _ => {}
        }
        p.cursor += 1;
    }
    Ok((enums, std::rc::Rc::new(enum_names)))
}
