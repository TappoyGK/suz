//! if・match・値ブロックの構文を解析し、分岐と末尾の値をASTへまとめる。
//!
//! 利用元: [`crate::parser::expressions`]、[`crate::parser::statements`]。
//! 主な対象規則: `[block.value]`、`[expr.else-line]`、`[expr.if-value]`、`[expr.jump-prohibited]`、`[if.elif]`、`[match.separator]`。

use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Location, MatchArm, Statement},
    lexer::Kind,
};

impl Parser<'_, '_> {
    pub(super) fn value_block(&mut self) -> Result<(Expression, Location), Diagnostic> {
        let location = self.location();
        let saved = self.in_value;
        self.in_value = true;
        let (mut statements, end) = self.block()?;
        self.in_value = saved;
        let Some(Statement::Expression(value)) = statements.pop() else {
            return Err(end.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("block.value", "a value block requires a final expression"),
            ));
        };
        Ok((
            Expression {
                height: super::nesting::block_height(&statements).max(1 + value.height),
                kind: ExpressionKind::Block {
                    statements,
                    value: Box::new(value),
                },
                location,
            },
            end,
        ))
    }

    pub(super) fn if_expression(&mut self) -> Result<ExpressionKind, Diagnostic> {
        self.cursor += 1;
        let condition = self.condition()?;
        let (value, mut end) = self.value_block()?;
        let mut branches = vec![(condition, value)];
        loop {
            self.check_branch_line(end)?;
            match self.token().kind {
                Kind::Keyword("elif") => {
                    self.cursor += 1;
                    let condition = self.condition()?;
                    let (value, location) = self.value_block()?;
                    end = location;
                    branches.push((condition, value));
                }
                Kind::Keyword("else") => {
                    self.cursor += 1;
                    let (otherwise, _) = self.value_block()?;
                    return Ok(ExpressionKind::If {
                        branches,
                        otherwise: Box::new(otherwise),
                    });
                }
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("expr.if-value", "ifexpr requires an else branch"),
                    ));
                }
            }
        }
    }

    fn check_branch_line(&self, end: Location) -> Result<(), Diagnostic> {
        let next = self.tokens[self.cursor..]
            .iter()
            .find(|t| !t.kind.is_newline())
            .unwrap();
        if matches!(next.kind, Kind::Keyword("elif" | "else")) && next.line != end.line {
            return Err(Location {
                line: next.line,
                column: next.column,
            }
            .error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "expr.else-line",
                    "elif and else must follow '}}' on the same line"
                ),
            ));
        }
        Ok(())
    }

    pub(super) fn if_statement(&mut self) -> Result<Statement, Diagnostic> {
        self.cursor += 1;
        let condition = self.condition()?;
        let (body, mut end) = self.block()?;
        let mut branches = vec![(condition, body)];
        loop {
            self.check_branch_line(end)?;
            match self.token().kind {
                Kind::Keyword("elif") => {
                    self.cursor += 1;
                    let condition = self.condition()?;
                    let (body, location) = self.block()?;
                    end = location;
                    branches.push((condition, body));
                }
                Kind::Keyword("else") => {
                    self.cursor += 1;
                    if self.token().kind == Kind::Keyword("if") {
                        return Err(self.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("if.elif", "use elif for another condition"),
                        ));
                    }
                    let (otherwise, _) = self.block()?;
                    return Ok(Statement::If {
                        branches,
                        otherwise: Some(otherwise),
                    });
                }
                _ => {
                    return Ok(Statement::If {
                        branches,
                        otherwise: None,
                    });
                }
            }
        }
    }

    pub(super) fn match_arms<T>(
        &mut self,
        parse_body: fn(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<Vec<MatchArm<T>>, Diagnostic> {
        self.expect(FixedToken::Symbol("{"))?;
        self.newlines();
        let mut arms = Vec::new();
        while self.token().kind != Kind::Symbol("}") {
            let location = self.location();
            let pattern = if self.token().kind == Kind::Wildcard {
                self.cursor += 1;
                crate::ast::MatchPattern::Wildcard
            } else {
                let start = self.expression();
                let pattern = match start {
                    Ok(start) if matches!(self.token().kind, Kind::Symbol("..=" | "..<")) => {
                        let inclusive = self.token().kind == Kind::Symbol("..=");
                        self.cursor += 1;
                        self.expression()
                            .map(|end| crate::ast::MatchPattern::Range {
                                start: Box::new(start),
                                end: Box::new(end),
                                inclusive,
                            })
                    }
                    Ok(start) => Ok(crate::ast::MatchPattern::Value(start)),
                    Err(err) => Err(err),
                };
                pattern?
            };
            self.expect(FixedToken::Symbol("=>"))?;
            let body = parse_body(self)?;
            arms.push(MatchArm {
                pattern,
                location,
                body,
            });
            match self.token().kind {
                Kind::Newline | Kind::BlankLine => self.newlines(),
                Kind::Symbol("}") => {}
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "match.separator",
                            "match arms must be separated by a newline"
                        ),
                    ));
                }
            }
        }
        self.cursor += 1;
        Ok(arms)
    }

    /// `match`・`matchexpr` の直後の `type` は、続く字句が `{` でなければ修飾語とする。
    pub(super) fn type_match_follows(&self) -> bool {
        self.tokens
            .get(self.cursor + 1)
            .is_some_and(|t| t.kind == Kind::Ident("type"))
            && self
                .tokens
                .get(self.cursor + 2)
                .is_some_and(|t| t.kind != Kind::Symbol("{"))
    }

    /// `type` から分岐の終わりまでを読む。パターンが束縛した型引数は、その分岐の本体でだけ有効にする。
    pub(super) fn type_match<T>(
        &mut self,
        parse_body: fn(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<(crate::ast::Type, Vec<crate::ast::TypeArm<T>>), Diagnostic> {
        self.cursor += 1;
        self.typeof_allowed = true;
        let subject = self.parse_type()?;
        self.expect(FixedToken::Symbol("{"))?;
        self.newlines();
        let mut arms = Vec::new();
        while self.token().kind != Kind::Symbol("}") {
            let location = self.location();
            let first = self.type_parameters.len();
            let pattern = if self.token().kind == Kind::Wildcard {
                self.cursor += 1;
                None
            } else {
                self.type_pattern = true;
                let pattern = self.parse_type();
                self.type_pattern = false;
                let pattern = pattern?;
                if let Err(error) = self.check_type_pattern(pattern, first, location) {
                    self.type_parameters.truncate(first);
                    self.index_bindings.retain(|&index| index < first);
                    return Err(error);
                }
                Some(pattern)
            };
            let bindings = self.type_parameters[first..].to_vec();
            let body = self
                .expect(FixedToken::Symbol("=>"))
                .and_then(|()| parse_body(self));
            self.type_parameters.truncate(first);
            self.index_bindings.retain(|&index| index < first);
            arms.push(crate::ast::TypeArm {
                pattern,
                bindings,
                first,
                location,
                body: body?,
            });
            match self.token().kind {
                Kind::Newline | Kind::BlankLine => self.newlines(),
                Kind::Symbol("}") => {}
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "match.separator",
                            "match arms must be separated by a newline"
                        ),
                    ));
                }
            }
        }
        self.cursor += 1;
        Ok((subject, arms))
    }

    /// 新しい型の束縛は、1次元配列の要素型の位置にだけ書ける。
    fn check_type_pattern(
        &self,
        pattern: crate::ast::Type,
        first: usize,
        location: crate::ast::Location,
    ) -> Result<(), Diagnostic> {
        use crate::ast::Type;
        let error = |message: &str| {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("match.type-pattern", "{message}"),
            )
        };
        if let Type::Parameter(index) = pattern
            && index >= first
        {
            return Err(error(&format!(
                "type parameter '{}' is not in scope; use _ to match any type",
                self.type_parameters[index].name
            )));
        }
        let mut ty = pattern;
        while let Type::ArrayRef { id, .. } | Type::Array(id) = ty {
            let (element, rank, binds_dim) = {
                let table = self.applications.borrow();
                let array = table.arrays.get(id);
                let binds_dim = array.dims.iter().flatten().any(|d| {
                    matches!(d, crate::ast::arrays::ArrayIndexType::Parameter(index) if *index >= first)
                });
                (array.element, array.rank(), binds_dim)
            };
            if (self.binds_new(element, first) || binds_dim) && rank > 1 {
                return Err(error(
                    "multi-dimensional array patterns cannot bind an element type or an index type",
                ));
            }
            if binds_dim && !self.binds_new(element, first) {
                return Ok(());
            }
            if let Type::Parameter(index) = element
                && index >= first
            {
                return Ok(());
            }
            ty = element;
        }
        if self.binds_new(ty, first) {
            return Err(error(
                "a type pattern can bind a type parameter only as an array element type or index type",
            ));
        }
        Ok(())
    }

    pub(super) fn binds_new(&self, ty: crate::ast::Type, first: usize) -> bool {
        use crate::ast::Type;
        match ty {
            Type::Parameter(index) => index >= first,
            Type::ArrayRef { id, .. } | Type::Array(id) => {
                let (element, dim) = {
                    let table = self.applications.borrow();
                    let array = table.arrays.get(id);
                    let dim = array.dims.iter().flatten().any(|d| {
                        matches!(d, crate::ast::arrays::ArrayIndexType::Parameter(index) if *index >= first)
                    });
                    (array.element, dim)
                };
                dim || self.binds_new(element, first)
            }
            Type::Application(id) | Type::Shape(id) | Type::StaticShape(id) => {
                let arguments = self.applications.borrow().entries[id].arguments.clone();
                arguments.iter().any(|t| self.binds_new(*t, first))
            }
            Type::Pointer { .. } => ty.pointee().is_some_and(|t| self.binds_new(t, first)),
            _ => false,
        }
    }

    pub(super) fn match_statement_body(&mut self) -> Result<Vec<Statement>, Diagnostic> {
        if self.token().kind == Kind::Symbol("{") {
            Ok(self.block()?.0)
        } else {
            Ok(vec![Statement::Expression(
                self.nested(self.location(), Self::expression)?,
            )])
        }
    }

    pub(super) fn match_value_body(&mut self) -> Result<Expression, Diagnostic> {
        if self.token().kind == Kind::Symbol("{") {
            Ok(self.value_block()?.0)
        } else {
            if matches!(
                self.token().kind,
                Kind::Keyword("return" | "break" | "continue")
            ) {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "expr.jump-prohibited",
                        "control transfers are forbidden inside value expressions"
                    ),
                ));
            }
            let mut value = self.nested(self.location(), Self::expression)?;
            value.height += 1;
            Ok(value)
        }
    }
}
