//! 列挙型の宣言を先に収集し、基底型・列挙子・名前の条件を検査する。
//!
//! 利用元: [`crate::parser`]。
//! 主な対象規則: `[decl.duplicate]`、`[enum.base]`、`[enum.nonempty]`、`[enum.variant]`、`[src.ident]`。

use super::Parser;
use crate::{
    Diagnostic, ErrorKind,
    ast::{EnumDeclaration, EnumType, IntegerType, Location},
    lexer::Kind,
};

impl Parser<'_, '_> {
    fn variant(&mut self) -> Result<(String, Location), Diagnostic> {
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            if let Some(error) = self.reserved_name("variant name") {
                return Err(error);
            }
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("enum.variant", "expected an enum variant name"),
            ));
        };
        self.check_name(super::names::Shape::Variant, name, location);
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
                crate::diagnostic!(
                    "src.ident",
                    "expected {}",
                    if error {
                        "an error type name"
                    } else {
                        "an enum name"
                    }
                ),
            ));
        };
        self.check_name(super::names::Shape::Type, name, location);
        let name = name.to_owned();
        self.cursor += 1;
        // 基底型を省略できるため、名前の直後の`[`は型引数の宣言として診断する。
        if self.token().kind == Kind::Symbol("[") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.parameters",
                    "{} types cannot declare type parameters",
                    if error { "error" } else { "enum" }
                ),
            ));
        }
        let base = if error {
            IntegerType::U32
        } else if self.token().kind != Kind::Symbol(":") {
            // 基底型を省略した列挙型は、宣言行から格納サイズが分かるよう常にu8とする。
            IntegerType::U8
        } else {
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
                    crate::diagnostic!("enum.base", "enum base must be an integer type"),
                );
                if matches!(self.token().kind, Kind::TypeName(_) | Kind::Ident(_)) {
                    self.declaration_abort(error)
                } else {
                    error
                }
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
        let variants =
            self.delimited_list("{", "}", super::diagnostic_help::Start::Name, Self::variant)?;
        if variants.is_empty() {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    if error { "error.decl" } else { "enum.nonempty" },
                    "type requires at least one variant"
                ),
            ));
        }
        super::declarations::duplicates(
            variants.iter().map(|(name, location)| (name, *location)),
            if error { "error.decl" } else { "enum.variant" },
            &self.failures,
        );
        for (index, (_, location)) in variants.iter().enumerate() {
            if index as i128 > base.bounds().1 {
                self.failures.record(location.error(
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
    tokens: &crate::lexer::source::Lexed<'_>,
    failures: super::ParseFailures,
) -> Result<(Vec<EnumDeclaration>, super::NameIndex), Diagnostic> {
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
        in_value: false,
        statement_start: None,
        depth: 0,
        limit_location: None,
        layout: Default::default(),
    };
    let mut enums = Vec::<EnumDeclaration>::new();
    let mut enum_names = std::collections::BTreeMap::new();
    let mut depth = 0usize;
    while p.token().kind != Kind::End {
        if p.skip_rejected_declaration() {
            continue;
        }
        if depth == 0 && matches!(p.token().kind, Kind::Keyword("enum" | "error")) {
            let start = p.cursor;
            let declaration = match p.enum_declaration(enums.len()) {
                Ok(declaration) => declaration,
                Err(error) => {
                    p.recover_type_declaration(start, error)?;
                    continue;
                }
            };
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
