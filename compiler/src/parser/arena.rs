//! arenaの補助構文。前置演算そのものは通常の式解析で扱う。
use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{BinaryOperator, Expression, ExpressionKind, Statement},
    lexer::Kind,
};

impl Parser<'_, '_> {
    pub(super) fn let_statement(&mut self) -> Result<Statement, Diagnostic> {
        self.cursor += 1;
        if self.token().kind == Kind::Symbol("[") {
            return self.binary_let();
        }
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("src.ident", "expected a let binding"),
            ));
        };
        let name = name.to_owned();
        self.check_name(super::names::Shape::Value, &name, location);
        self.cursor += 1;
        self.expect(FixedToken::Symbol("="))?;
        let value = self.condition()?;
        let (body, _) = self.block()?;
        let saved = self.cursor;
        self.newlines();
        let otherwise = if self.token().kind == Kind::Keyword("else") {
            self.cursor += 1;
            self.block()?.0
        } else {
            self.cursor = saved;
            Vec::new()
        };
        Ok(Statement::Let {
            name,
            location,
            value: Box::new(value),
            body,
            otherwise,
        })
    }

    /// `let [要素, ...] = 式 { ... } else { ... }`。要素の並びだけを読み、書式は検査で解釈する。
    fn binary_let(&mut self) -> Result<Statement, Diagnostic> {
        let location = self.location();
        let elements = self.delimited_list(
            "[",
            "]",
            super::diagnostic_help::Start::Expression,
            Self::binary_element,
        )?;
        self.expect(FixedToken::Symbol("="))?;
        let value = self.condition()?;
        let (body, _) = self.block()?;
        let saved = self.cursor;
        self.newlines();
        let otherwise = if self.token().kind == Kind::Keyword("else") {
            self.cursor += 1;
            self.block()?.0
        } else {
            self.cursor = saved;
            Vec::new()
        };
        Ok(Statement::BinaryLet(Box::new(crate::ast::BinaryLet {
            location,
            elements,
            value,
            body,
            otherwise,
        })))
    }

    fn binary_element(&mut self) -> Result<crate::ast::BinaryElement, Diagnostic> {
        use crate::ast::{BinaryElement, BinaryTarget};
        let location = self.location();
        // `..` は隣接した2つの `.` である。
        if self.token().kind == Kind::Symbol(".") && self.peek_kind(1) == Some(Kind::Symbol(".")) {
            self.cursor += 2;
            let name = if let Kind::Ident(name) = self.token().kind {
                let name = name.to_owned();
                self.check_name(super::names::Shape::Value, &name, self.location());
                self.cursor += 1;
                Some(name)
            } else {
                None
            };
            return Ok(BinaryElement::Rest { name, location });
        }
        let target = match self.token().kind {
            Kind::Ident(name)
                if self.peek_kind(1) == Some(Kind::Symbol(":"))
                    && name.starts_with(|c: char| c.is_ascii_lowercase()) =>
            {
                let name = name.to_owned();
                self.check_name(super::names::Shape::Value, &name, location);
                self.cursor += 1;
                BinaryTarget::Bind(name)
            }
            Kind::Wildcard if self.peek_kind(1) == Some(Kind::Symbol(":")) => {
                self.cursor += 1;
                BinaryTarget::Skip
            }
            _ => BinaryTarget::Value(Box::new(self.expression()?)),
        };
        let format = if self.token().kind == Kind::Symbol(":") {
            self.cursor += 1;
            Some(self.binary_format()?)
        } else {
            None
        };
        if format.is_none() && !matches!(target, BinaryTarget::Value(_)) {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "binary.decl",
                    "a binding in a binary pattern requires a format"
                ),
            ));
        }
        Ok(BinaryElement::Field {
            target,
            format,
            location,
        })
    }

    fn binary_format(&mut self) -> Result<crate::ast::BinaryFormat, Diagnostic> {
        let location = self.location();
        let (Kind::Ident(name) | Kind::TypeName(name)) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "binary.decl",
                    "expected a binary format such as u8, u16be or bytes(n)"
                ),
            ));
        };
        let name = name.to_owned();
        self.cursor += 1;
        let length = if name == "bytes" {
            self.expect(FixedToken::Symbol("("))?;
            let length = self.expression()?;
            self.expect(FixedToken::Symbol(")"))?;
            Some(Box::new(length))
        } else {
            None
        };
        Ok(crate::ast::BinaryFormat {
            name,
            location,
            length,
        })
    }

    pub(super) fn indirect_statement(&mut self) -> Result<Statement, Diagnostic> {
        // 前置の#は式の演算子にせず、代入文の先頭でだけ受け付ける。
        // 型検査以降は従来の参照解除の代入先として扱う。
        let write_deref = self.token().kind == Kind::Symbol("#");
        let target = if write_deref {
            let location = self.location();
            self.cursor += 1;
            let pointer = self.unary()?;
            self.node(ExpressionKind::Deref(Box::new(pointer)), location)?
        } else {
            self.expression_before_assignment()?
        };
        self.finish_indirect_statement(target, write_deref)
    }

    pub(super) fn finish_indirect_statement(
        &mut self,
        mut target: Expression,
        mut write_target: bool,
    ) -> Result<Statement, Diagnostic> {
        // 関数の返したポインタや括弧付きの対象にも、最後の#fieldだけを認める。
        let mut bulk_selector = None;
        let mut access_location = target.location;
        if !write_target && self.token().kind == Kind::Symbol("#") {
            let location = self.location();
            self.cursor += 1;
            if self.token().kind == Kind::Symbol("[") {
                let location = self.location();
                access_location = location;
                self.cursor += 1;
                if self.token().kind == Kind::Symbol("]") {
                    self.cursor += 1;
                    bulk_selector = Some(crate::ast::BulkSelector::All);
                    write_target = true;
                } else if self.token().kind == Kind::Symbol(":") {
                    self.cursor += 1;
                    let end = if self.token().kind == Kind::Symbol("]") {
                        None
                    } else {
                        Some(Box::new(self.expression()?))
                    };
                    self.expect_close("]", location, super::diagnostic_help::Start::Expression)?;
                    bulk_selector = Some(crate::ast::BulkSelector::Slice { start: None, end });
                    write_target = true;
                } else {
                    let first = self.expression()?;
                    if self.token().kind == Kind::Symbol(":") {
                        self.cursor += 1;
                        let end = if self.token().kind == Kind::Symbol("]") {
                            None
                        } else {
                            Some(Box::new(self.expression()?))
                        };
                        self.expect_close(
                            "]",
                            location,
                            super::diagnostic_help::Start::Expression,
                        )?;
                        bulk_selector = Some(crate::ast::BulkSelector::Slice {
                            start: Some(Box::new(first)),
                            end,
                        });
                        write_target = true;
                    } else if self.token().kind == Kind::Symbol(",") {
                        let ExpressionKind::Name(first_name) = first.kind else {
                            return Err(first.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.bulk",
                                    "bulk write axis must be an identifier"
                                ),
                            ));
                        };
                        self.check_name(super::names::Shape::Value, &first_name, first.location);
                        let mut axes = vec![(first_name, first.location)];
                        while self.token().kind == Kind::Symbol(",") {
                            self.cursor += 1;
                            let axis_loc = self.location();
                            let Kind::Ident(axis_name) = self.token().kind else {
                                return Err(self.error(
                                    ErrorKind::InvalidSource,
                                    crate::diagnostic!(
                                        "array.bulk",
                                        "bulk write axis must be an identifier"
                                    ),
                                ));
                            };
                            self.check_name(super::names::Shape::Value, axis_name, axis_loc);
                            self.cursor += 1;
                            axes.push((axis_name.into(), axis_loc));
                        }
                        self.expect_close("]", location, super::diagnostic_help::Start::Name)?;
                        bulk_selector = Some(crate::ast::BulkSelector::Axes(axes));
                        write_target = true;
                    } else {
                        self.expect_close(
                            "]",
                            location,
                            super::diagnostic_help::Start::Expression,
                        )?;
                        target = self.node(
                            ExpressionKind::Slice {
                                target: Box::new(target),
                                start: Some(Box::new(first)),
                                end: None,
                                index: true,
                                fallback: None,
                                fallback_location: None,
                            },
                            location,
                        )?;
                        write_target = true;
                    }
                }
            } else {
                let Kind::Ident(name) = self.token().kind else {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("assign.target", "expected a field name after #"),
                    ));
                };
                self.cursor += 1;
                target = self.node(
                    ExpressionKind::Field {
                        target: Box::new(target),
                        name: name.into(),
                    },
                    location,
                )?;
                write_target = true;
            }
        }
        let location = self.location();
        let operator = match self.token().kind {
            Kind::Symbol("=") => Some(None),
            Kind::Symbol("<-") => Some(Some(crate::ast::AssignmentOperator::Append)),
            Kind::Symbol(symbol) => symbol
                .strip_suffix('=')
                .and_then(BinaryOperator::from_symbol)
                .map(crate::ast::AssignmentOperator::Binary)
                .map(Some),
            _ => None,
        };
        let Some(operator) = operator else {
            return if write_target {
                Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "arena.ptr-operations",
                        "# requires an assignment or compound assignment"
                    ),
                ))
            } else {
                Ok(Statement::Expression(target))
            };
        };
        let mut ungrouped = &target;
        while let ExpressionKind::Group(inner) = &ungrouped.kind {
            ungrouped = inner;
        }
        if !write_target
            && matches!(
                ungrouped.kind,
                ExpressionKind::Deref(_) | ExpressionKind::Field { .. }
            )
        {
            return Err(target.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arena.ptr-operations",
                    "use #p or target#field to specify an assignment target"
                ),
            ));
        }
        self.cursor += 1;
        let value = self.expression()?;
        if let Some(selector) = bulk_selector {
            return Ok(Statement::ArrayBulkWrite(Box::new(
                crate::ast::ArrayBulkWrite {
                    access_location,
                    target,
                    selector,
                    value,
                    operator,
                    location,
                },
            )));
        }
        Ok(Statement::Store {
            target: Box::new(target),
            value: Box::new(value),
            operator,
            location,
        })
    }
}
