//! log文とpanic文の本文式を解析し、出力文のASTを作る。
//!
//! 利用元: [`crate::parser::statements`]。
//! 主な対象規則: `[log.level]`、`[log.syntax]`、`[symbol.interpolation]`。

use super::Parser;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, Statement, TemplatePart},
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
        if matches!(
            self.token().kind,
            Kind::Newline | Kind::BlankLine | Kind::End | Kind::Symbol("}")
        ) {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("log.syntax", "expected a log body expression"),
            ));
        }
        let body = self.expression()?;
        Ok(Statement::Log {
            body,
            location,
            level,
        })
    }

    pub(super) fn panic(&mut self) -> Result<Statement, Diagnostic> {
        let location = self.location();
        self.cursor += 1;
        if matches!(
            self.token().kind,
            Kind::Newline | Kind::BlankLine | Kind::End | Kind::Symbol("}")
        ) {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("panic.stmt", "expected a panic reason expression"),
            ));
        }
        let body = self.expression()?;
        // 本文の検査・走査はlogと共通。Panicレベルが終了する文であることを表す。
        Ok(Statement::Log {
            body,
            location,
            level: crate::ast::LogLevel::Panic,
        })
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
                        layout: Default::default(),
                        failures: self.failures.clone(),
                        applications: self.applications.clone(),
                        type_parameters: self.type_parameters.clone(),
                        pending_needs: Vec::new(),
                        pending_contracts: Vec::new(),
                        in_ensures: false,
                        need_groups: self.need_groups.clone(),
                        generic_functions: self.generic_functions.clone(),
                        typeof_allowed: false,
                        interrupt_type_allowed: false,
                        atomic_type_allowed: false,
                        c_data_allowed: false,
                        type_pattern: false,
                        index_parameters: Vec::new(),
                        index_bindings: Vec::new(),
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
