//! log文とpanic文のテンプレートを解析し、出力文のASTを作る。
//!
//! 利用元: [`crate::parser::statements`]。
//! 主な対象規則: `[log.level]`、`[log.syntax]`、`[symbol.interpolation]`。

use super::Parser;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Statement, TemplatePart},
    lexer::{
        Kind,
        templates::{self, Segment},
    },
};

impl Parser<'_, '_> {
    pub(super) fn log(&mut self) -> Result<Statement, Diagnostic> {
        let location = self.location();
        self.cursor += 1;
        let level = match self.token().kind {
            Kind::Ident("debug") => crate::ast::LogLevel::Debug,
            Kind::Keyword("error") => crate::ast::LogLevel::Error,
            Kind::Ident("info") => crate::ast::LogLevel::Info,
            Kind::Ident("warn") => crate::ast::LogLevel::Warn,
            _ => {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("log.level", "expected debug, info, warn, or error"),
                ));
            }
        };
        self.cursor += 1;
        let Kind::Template(_) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("log.syntax", "expected a log template"),
            ));
        };
        let parts = self.output_template()?;
        Ok(Statement::Log {
            parts,
            location,
            level,
        })
    }

    pub(super) fn panic(&mut self) -> Result<Statement, Diagnostic> {
        let location = self.location();
        self.cursor += 1;
        let Kind::Template(raw) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "panic.stmt",
                    "expected a panic template without parentheses"
                ),
            ));
        };
        if raw == "\"\"" {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("panic.stmt", "panic requires a non-empty template"),
            ));
        }
        let parts = self.output_template()?;
        // テンプレートの検査・走査はlogと共通。Panicレベルが終了する文であることを表す。
        Ok(Statement::Log {
            parts,
            location,
            level: crate::ast::LogLevel::Panic,
        })
    }

    // 出力用テンプレートだけを制限し、値を作るsymbolテンプレートは通常の式を許可する。
    fn output_template(&mut self) -> Result<Vec<TemplatePart<Expression>>, Diagnostic> {
        fn readable(value: &Expression) -> bool {
            match &value.kind {
                ExpressionKind::Name(_) | ExpressionKind::Variant { .. } => true,
                ExpressionKind::Field { target, .. } => readable(target),
                _ => false,
            }
        }
        let parts = self.nested(self.location(), Self::template)?;
        for part in &parts {
            if let TemplatePart::Value(value) = part
                && !readable(value)
            {
                return Err(value.start_location().error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "output.embed-value",
                        "output interpolation requires a name or its field access"
                    ),
                ));
            }
        }
        Ok(parts)
    }

    pub(super) fn template(&mut self) -> Result<Vec<TemplatePart<Expression>>, Diagnostic> {
        let token = self.token();
        let mut parts = Vec::new();
        for segment in self
            .templates
            .get((token.line, token.column))
            .expect("template segments were scanned before parsing")
        {
            match segment {
                Segment::Text(text) => parts.push(TemplatePart::Text(templates::decode(text))),
                Segment::Expression { column } => {
                    let column = *column;
                    if self.depth == super::nesting::LIMIT {
                        return Err(super::nesting::error(self.limit_location.unwrap_or(
                            crate::ast::Location {
                                line: token.line,
                                column: column - 2,
                            },
                        )));
                    }
                    let tokens = self
                        .fragments
                        .get((token.line, column))
                        .expect("reachable interpolations were lexed before parsing");
                    let mut parser = Parser {
                        failures: self.failures.clone(),
                        applications: self.applications.clone(),
                        type_parameters: self.type_parameters.clone(),
                        pending_needs: Vec::new(),
                        pending_contracts: Vec::new(),
                        in_ensures: false,
                        need_groups: self.need_groups.clone(),
                        generic_functions: self.generic_functions.clone(),
                        allows: Vec::new(),
                        tokens,
                        fragments: self.fragments,
                        templates: self.templates,
                        enums: self.enums,
                        enum_names: self.enum_names.clone(),
                        ranges: self.ranges,
                        range_names: self.range_names.clone(),
                        structs: self.structs,
                        struct_names: self.struct_names.clone(),
                        fnshapes: self.fnshapes,
                        fnshape_names: self.fnshape_names.clone(),
                        restricted_condition: self.restricted_condition,
                        cursor: 0,
                        in_value: self.in_value,
                        statement_start: None,
                        depth: self.depth,
                        limit_location: self.limit_location,
                    };
                    if parser.token().kind == Kind::End {
                        return Err(parser.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("symbol.interpolation", "empty interpolation"),
                        ));
                    }
                    let value = parser.expression()?;
                    if parser.token().kind != Kind::End {
                        return Err(parser.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "symbol.interpolation",
                                "expected one interpolation expression"
                            ),
                        ));
                    }
                    self.allows.extend(parser.allows);
                    parts.push(TemplatePart::Value(value));
                }
            }
        }
        self.cursor += 1;
        Ok(parts)
    }
}
