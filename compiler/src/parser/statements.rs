//! 束縛・代入・反復・returnなどの文を解析し、改行と制御構文の位置を検査する。
//!
//! 利用元: [`crate::parser::functions`]、[`crate::parser::branches`]。
//! 主な対象規則: `[decl.location]`、`[expr.jump-prohibited]`、`[for.range]`、`[if.elif]`、`[loop.break]`、`[loop.continue]`。

use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{BinaryOperator, Expression, ExpressionKind, Location, Statement, Type},
    lexer::Kind,
};

impl Parser<'_, '_> {
    // 文頭のfnは、宣言なら従来の位置のエラー、値なら式の規則で診断する。
    // fn pick(1)を宣言と取り違えないよう、仮引数の型・戻り値・本体を確認する。
    fn starts_function_declaration(&self) -> bool {
        let tail = &self.tokens[self.cursor + 1..];
        if tail.first().map(|t| t.kind) == Some(Kind::Symbol("[")) {
            return false;
        }
        if !matches!(tail.first().map(|t| t.kind), Some(Kind::Ident(_))) {
            return true;
        }
        if tail.get(1).map(|t| t.kind) != Some(Kind::Symbol("(")) {
            // 仮引数の括弧を欠く宣言も、関数値の式とは区別する。
            return matches!(tail.get(1).map(|t| t.kind), Some(Kind::Symbol("->" | "{")));
        }
        if matches!(tail.get(2).map(|t| t.kind), Some(Kind::Ident(_)))
            && tail.get(3).map(|t| t.kind) == Some(Kind::Symbol(":"))
        {
            return true;
        }
        let mut depth = 0usize;
        for (i, token) in tail.iter().enumerate().skip(1) {
            match token.kind {
                Kind::Symbol("(") => depth += 1,
                Kind::Symbol(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(
                            tail.get(i + 1).map(|t| t.kind),
                            Some(Kind::Symbol("->" | "{"))
                        );
                    }
                }
                Kind::End => break,
                _ => {}
            }
        }
        false
    }

    fn assignment_operator(&self) -> Option<Option<crate::ast::AssignmentOperator>> {
        let mut cursor = self.cursor + 1;
        while self
            .tokens
            .get(cursor)
            .is_some_and(|t| matches!(t.kind, Kind::Symbol("." | "#")))
        {
            if !self
                .tokens
                .get(cursor + 1)
                .is_some_and(|t| matches!(t.kind, Kind::Ident(_)))
            {
                return None;
            }
            cursor += 2;
        }
        match self.tokens.get(cursor)?.kind {
            Kind::Symbol("=") => Some(None),
            Kind::Symbol("<-") => Some(Some(crate::ast::AssignmentOperator::Append)),
            Kind::Symbol(symbol) => symbol
                .strip_suffix('=')
                .and_then(BinaryOperator::from_symbol)
                .map(crate::ast::AssignmentOperator::Binary)
                .map(Some),
            _ => None,
        }
    }

    pub(super) fn statement(&mut self) -> Result<Statement, Diagnostic> {
        let start = self.location();
        let previous = self.statement_start.replace(start);
        let result = self.statement_at_start(start);
        self.statement_start = previous;
        result
    }

    fn statement_at_start(&mut self, start: Location) -> Result<Statement, Diagnostic> {
        let statement = if matches!(self.token().kind, Kind::Keyword("fail" | "recover")) {
            self.error_value_statement()?
        } else if self.token().kind == Kind::Keyword("ignore") {
            Statement::Ignore(self.ignore_reason()?)
        } else {
            self.statement_inner()?
        };
        self.allow_clause(start, super::allows::statement_contains_block(&statement))?;
        Ok(statement)
    }

    fn error_value_statement(&mut self) -> Result<Statement, Diagnostic> {
        if self.in_value {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "expr.jump-prohibited",
                    "fail and recover are forbidden inside value expressions"
                ),
            ));
        }
        let recover = self.token().kind == Kind::Keyword("recover");
        let keyword = self.location();
        self.cursor += 1;
        let value = self.expression()?;
        Ok(if recover {
            Statement::Recover(value, keyword)
        } else {
            Statement::Fail(value, keyword)
        })
    }

    fn statement_inner(&mut self) -> Result<Statement, Diagnostic> {
        if self.in_value
            && matches!(
                self.token().kind,
                Kind::Keyword("return" | "break" | "continue")
            )
        {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "expr.jump-prohibited",
                    "control transfers are forbidden inside value expressions"
                ),
            ));
        }
        match self.token().kind {
            // 旧FFIブロックだけを案内し、unsafeという通常の名前は引き続き認める。
            Kind::Ident("unsafe")
                if self
                    .tokens
                    .get(self.cursor + 1)
                    .is_some_and(|t| t.kind == Kind::Symbol("{")) =>
            {
                Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "ffi.trusted",
                        "use trusted {{ ... }} instead of unsafe {{ ... }}"
                    ),
                ))
            }
            Kind::Keyword("allow") => self.allow_block(),
            Kind::Keyword("or") => Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "src.or-line",
                    "or cannot start a statement or continue the preceding line"
                ),
            )),
            Kind::Keyword("log") => self.log(),
            Kind::Keyword("panic") => self.panic(),
            Kind::Keyword("match") if self.type_match_follows() => {
                let location = self.location();
                self.cursor += 1;
                let (subject, arms) = self.type_match(Self::match_statement_body)?;
                Ok(Statement::MatchType {
                    subject,
                    arms,
                    location,
                })
            }
            Kind::Keyword("match") => {
                let location = self.location();
                self.cursor += 1;
                let target = self.condition()?;
                let arms = self.match_arms(Self::match_statement_body)?;
                Ok(Statement::Match {
                    target,
                    arms,
                    location,
                })
            }
            Kind::Keyword("for" | "rev") => self.for_statement(),
            Kind::Keyword("fn") if self.starts_function_declaration() => Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "decl.location",
                    "functions and types must be declared at top level"
                ),
            )),
            Kind::Keyword("enum" | "range" | "error" | "struct" | "fnshape" | "extern") => {
                Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "decl.location",
                        "functions and types must be declared at top level"
                    ),
                ))
            }
            Kind::Keyword("while" | "loop") => {
                let location = self.location();
                let conditional = self.token().kind == Kind::Keyword("while");
                self.cursor += 1;
                let condition = if conditional {
                    Some(self.condition()?)
                } else {
                    None
                };
                let (body, _) = self.block()?;
                Ok(Statement::Loop {
                    location,
                    condition,
                    body,
                })
            }
            Kind::Keyword("break" | "continue") => {
                let is_break = self.token().kind == Kind::Keyword("break");
                let location = self.location();
                self.cursor += 1;
                if !matches!(
                    self.token().kind,
                    Kind::Newline
                        | Kind::BlankLine
                        | Kind::Symbol("}")
                        | Kind::End
                        | Kind::Keyword("allow")
                ) {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        if is_break {
                            crate::diagnostic!("loop.break", "break does not accept a value")
                        } else {
                            crate::diagnostic!("loop.continue", "continue does not accept a value")
                        },
                    ));
                }
                Ok(if is_break {
                    Statement::Break(location)
                } else {
                    Statement::Continue(location)
                })
            }
            Kind::Keyword("let") => self.let_statement(),
            Kind::Keyword("if") => self.if_statement(),
            Kind::Keyword("objection") => {
                self.cursor += 1;
                if self.token().kind != Kind::ObjectionReason {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "arena.objection-reason",
                            "objection requires a non-empty reason in brackets"
                        ),
                    ));
                }
                self.cursor += 1;
                let (body, _) = self.block()?;
                Ok(Statement::Objection(body))
            }
            Kind::Keyword(keyword @ ("defer" | "errdefer")) => {
                let location = self.location();
                if keyword == "errdefer" && self.in_value {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "defer.errdefer",
                            "errdefer is forbidden inside value expressions"
                        ),
                    ));
                }
                self.cursor += 1;
                if self.token().kind != Kind::Symbol("{") {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("defer.decl", "{keyword} requires a block"),
                    ));
                }
                let (body, _) = self.block()?;
                Ok(Statement::Defer {
                    error: keyword == "errdefer",
                    location,
                    body,
                })
            }
            Kind::Keyword("parallel") => self.parallel(),
            Kind::Keyword("spawn") => Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.decl",
                    "spawn must be written directly inside a parallel block"
                ),
            )),
            Kind::Keyword("arena") => {
                let location = self.location();
                self.cursor += 1;
                let (body, end) = self.block()?;
                Ok(Statement::Arena {
                    location,
                    body,
                    end,
                })
            }
            Kind::Symbol("#" | "." | "(") => self.indirect_statement(),

            Kind::Keyword("elif" | "else") => Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("if.elif", "unexpected branch clause"),
            )),
            Kind::Symbol("{") => {
                let (statements, _) = self.block()?;
                Ok(Statement::Block(statements))
            }
            Kind::Keyword("fix" | "var") => {
                let mutable = self.token().kind == Kind::Keyword("var");
                self.cursor += 1;
                let location = self.location();
                let name = match self.token().kind {
                    Kind::Ident(name) => name.to_owned(),
                    Kind::Keyword(_) | Kind::TypeName(_) | Kind::Wildcard => {
                        return Err(self.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("src.ident", "expected a non-reserved identifier"),
                        ));
                    }
                    _ => {
                        return Err(self.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("var.decl", "expected a binding name"),
                        ));
                    }
                };
                self.cursor += 1;
                self.check_name(super::names::Shape::Value, &name, location);
                let mut dimensions = Vec::new();
                let annotation = if self.token().kind == Kind::Symbol(":") {
                    self.cursor += 1;
                    self.typeof_allowed = true;
                    let (ty, names) = self.annotated_array_type(!mutable, false)?;
                    dimensions = names;
                    if ty == Type::Void {
                        self.failures.record(location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("type.void", "bindings cannot have type void"),
                        ));
                    }
                    Some(ty)
                } else {
                    None
                };
                if self.token().kind != Kind::Symbol("=") {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("var.initializer", "a binding requires an initializer"),
                    ));
                }
                self.cursor += 1;
                let initializer = self.expression()?;
                Ok(Statement::Binding {
                    mutable,
                    name,
                    location,
                    annotation,
                    dimensions,
                    initializer: Box::new(initializer),
                })
            }
            Kind::Ident(name) | Kind::Keyword(name @ "self")
                if self.assignment_operator().is_some() =>
            {
                let operator = self.assignment_operator().unwrap();
                let name = name.to_owned();
                let location = self.location();
                self.cursor += 1;
                let mut fields = Vec::new();
                let mut target = Expression {
                    kind: ExpressionKind::Name(name.clone()),
                    location,
                    height: 1,
                };
                while matches!(self.token().kind, Kind::Symbol("." | "#")) {
                    let write_field = self.token().kind == Kind::Symbol("#");
                    self.cursor += 1;
                    let Kind::Ident(field) = self.token().kind else {
                        unreachable!()
                    };
                    fields.push(field.to_owned());
                    let height = target.height + 1;
                    self.check_height(height, self.location())?;
                    target = Expression {
                        height,
                        kind: ExpressionKind::Field {
                            target: Box::new(target),
                            name: field.to_owned(),
                        },
                        location: self.location(),
                    };
                    self.cursor += 1;
                    let last_field = !matches!(self.token().kind, Kind::Symbol("." | "#"));
                    if write_field != last_field {
                        return Err(self.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "assign.target",
                                "use # only before the final field of an assignment target"
                            ),
                        ));
                    }
                }
                let operator_location = self.location();
                self.cursor += 1;
                let right = self.expression()?;
                // 複合代入と追記は、右辺を評価する前に現在の代入先の値を読む。
                let value = if let Some(operator) = operator {
                    Expression {
                        height: 1 + target.height.max(right.height),
                        kind: operator.expression(target, right),
                        location: operator_location,
                    }
                } else {
                    right
                };
                Ok(Statement::Assign {
                    compound: operator.is_some(),
                    name,
                    fields,
                    location,
                    value,
                })
            }
            Kind::Keyword("return") => {
                let keyword = self.location();
                self.cursor += 1;
                if matches!(
                    self.token().kind,
                    Kind::Newline
                        | Kind::BlankLine
                        | Kind::Symbol("}")
                        | Kind::End
                        | Kind::Keyword("allow")
                ) {
                    return Ok(Statement::Return(
                        Expression {
                            kind: ExpressionKind::Void,
                            height: 0,
                            location: self.location(),
                        },
                        keyword,
                    ));
                }
                Ok(Statement::Return(self.expression()?, keyword))
            }
            Kind::Keyword("trusted") => {
                self.cursor += 1;
                self.nested(self.location(), |p| {
                    let (body, _) = p.block()?;
                    Ok(Statement::Trusted(body))
                })
            }
            _ => {
                let target = self.expression_before_assignment()?;
                if self.token().kind == Kind::Symbol("#") {
                    self.finish_indirect_statement(target, false)
                } else {
                    if let Err(error) = self.check_value_context() {
                        let mut place = &target;
                        while let ExpressionKind::Group(inner) = &place.kind {
                            place = inner;
                        }
                        if matches!(place.kind, ExpressionKind::Slice { .. }) {
                            return Err(self.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.write",
                                    "use a#[i] = value to write an element; assigning to an index or slice without # is not allowed"
                                ),
                            ));
                        }
                        return Err(error);
                    }
                    Ok(Statement::Expression(target))
                }
            }
        }
    }

    /// `parallel { spawn { ... } ... }`。本体には `spawn` だけを1個以上書ける（[parallel.decl]）。
    fn parallel(&mut self) -> Result<Statement, Diagnostic> {
        let location = self.location();
        if self.in_value {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.place",
                    "parallel is forbidden inside value expressions"
                ),
            ));
        }
        self.cursor += 1;
        if self.token().kind == Kind::Keyword("for") {
            let Statement::For(body) = self.for_statement()? else {
                unreachable!("for 文")
            };
            return Ok(Statement::ParallelFor { location, body });
        }
        let open = self.location();
        self.expect(FixedToken::Symbol("{"))?;
        self.newlines();
        let mut spawns = Vec::new();
        while self.token().kind != Kind::Symbol("}") {
            if self.token().kind != Kind::Keyword("spawn") {
                let mut error = self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "parallel.decl",
                        "a parallel block may contain only spawn blocks"
                    ),
                );
                if self.token().kind == Kind::End {
                    self.missing_closer(&mut error, open, super::diagnostic_help::Start::Name);
                }
                return Err(error);
            }
            self.cursor += 1;
            if self.token().kind != Kind::Symbol("{") {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("parallel.decl", "spawn requires a block"),
                ));
            }
            let spawn_start = self.location();
            let (body, _) = self.block()?;
            // 子の末尾の allow も、ブロックを含む文と同じく拒否する（[parallel.decl]）。
            self.allow_clause(spawn_start, true)?;
            spawns.push(crate::ast::Spawn { body });
            match self.token().kind {
                Kind::Newline | Kind::BlankLine => self.newlines(),
                Kind::Symbol("}") => {}
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "src.statement-end",
                            "expected a newline or '}}' after the statement"
                        ),
                    ));
                }
            }
        }
        if spawns.is_empty() {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "parallel.decl",
                    "a parallel block requires at least one spawn"
                ),
            ));
        }
        self.expect_close("}", open, super::diagnostic_help::Start::Name)?;
        Ok(Statement::Parallel { location, spawns })
    }

    pub(super) fn block(&mut self) -> Result<(Vec<Statement>, Location), Diagnostic> {
        self.nested(self.location(), Self::block_inner)
    }

    fn block_inner(&mut self) -> Result<(Vec<Statement>, Location), Diagnostic> {
        let open = self.location();
        self.expect(FixedToken::Symbol("{"))?;
        self.newlines();
        let mut statements = Vec::new();
        while self.token().kind != Kind::Symbol("}") {
            if self.token().kind == Kind::End {
                let mut error = self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("syntax.grammar", "expected '}}' to close the block"),
                );
                self.missing_closer(&mut error, open, super::diagnostic_help::Start::Name);
                return Err(error);
            }
            statements.push(self.statement()?);
            match self.token().kind {
                Kind::Newline | Kind::BlankLine => self.newlines(),
                Kind::Symbol("}") => {}
                Kind::Keyword(
                    "fix" | "var" | "return" | "if" | "while" | "loop" | "for" | "rev" | "break"
                    | "continue" | "log" | "panic" | "match" | "matchexpr" | "ifexpr" | "true"
                    | "false" | "not" | "nan" | "inf" | "expr",
                )
                | Kind::Ident(_)
                | Kind::Template(_)
                | Kind::Char(_)
                | Kind::Integer(_)
                | Kind::Float(_)
                | Kind::Symbol("{" | "~") => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "src.statement-end",
                            "statements must be separated by a newline"
                        ),
                    ));
                }
                Kind::Keyword("elif" | "else") => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("if.elif", "unexpected branch clause"),
                    ));
                }
                _ => {
                    let mut error = self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "src.statement-end",
                            "expected a newline or '}}' after the statement"
                        ),
                    );
                    if self.token().kind == Kind::End {
                        self.missing_closer(&mut error, open, super::diagnostic_help::Start::Name);
                    }
                    return Err(error);
                }
            }
        }
        let end = self.location();
        self.expect_close("}", open, super::diagnostic_help::Start::Name)?;
        Ok((statements, end))
    }

    #[inline(never)]
    fn for_statement(&mut self) -> Result<Statement, Diagnostic> {
        let loop_location = self.location();
        let reverse = self.token().kind == Kind::Keyword("rev");
        self.cursor += 1;
        let first_location = self.location();
        // `_`は名前を束縛しないループ変数を表す。
        let first_name = match self.token().kind {
            Kind::Wildcard => "_",
            Kind::Ident(name) => {
                self.check_name(super::names::Shape::Value, name, first_location);
                name
            }
            _ => {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("src.ident", "expected a loop variable name"),
                ));
            }
        };
        let first_name = first_name.to_owned();
        self.cursor += 1;
        let (index, name, location) = if self.token().kind == Kind::Symbol(",") {
            self.cursor += 1;
            let second_location = self.location();
            let second_name = match self.token().kind {
                Kind::Wildcard => "_",
                Kind::Ident(name) => {
                    self.check_name(super::names::Shape::Value, name, second_location);
                    name
                }
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("src.ident", "expected a loop variable name"),
                    ));
                }
            };
            let second_name = second_name.to_owned();
            self.cursor += 1;
            (
                Some((first_name, first_location)),
                second_name,
                second_location,
            )
        } else {
            (None, first_name, first_location)
        };
        self.expect(FixedToken::Keyword("in"))?;
        let target = if let Kind::Ident(type_name) = self.token().kind
            && super::names::is_type_spelling(type_name)
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|t| t.kind == Kind::Symbol("{"))
        {
            let type_location = self.location();
            let type_name = type_name.to_owned();
            self.cursor += 1;
            crate::ast::ForTarget::Type {
                name: type_name,
                location: type_location,
            }
        } else {
            let start = self.condition()?;
            let range_location = self.location();
            match self.token().kind {
                Kind::Symbol(operator @ ("..<" | "..=")) => {
                    self.cursor += 1;
                    if self.token().kind == Kind::End {
                        return Err(range_location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "for.range",
                                "expected an end bound after the range operator"
                            ),
                        ));
                    }
                    crate::ast::ForTarget::Range {
                        start,
                        end: Box::new(self.condition()?),
                        inclusive: operator == "..=",
                    }
                }
                Kind::Symbol("{") => crate::ast::ForTarget::Expression(start),
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("for.range", "expected a range operator or loop body"),
                    ));
                }
            }
        };
        let (body, _) = self.block()?;
        Ok(Statement::For(Box::new(crate::ast::ForStatement {
            loop_location,
            index,
            name,
            location,
            target,
            reverse,
            body,
        })))
    }
}
