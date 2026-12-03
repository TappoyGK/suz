//! 配列アクセスの記号漏れを、型引数と区別して診断する。
//! 利用元: 式の名前・後置構文の解析。対象規則: `[array.index]`・`[array.slice]`・`[array.write]`。

use super::Parser;
use crate::diagnostics::{Applicability, Edit, Help, Label, Presentation, SourceId, Span};
use crate::{Diagnostic, ErrorKind, lexer::Kind};

impl Parser<'_, '_> {
    /// リダクションの判定後に呼び、型適用を除外する。入力を受理するための回復はしない。
    pub(super) fn missing_array_marker(&self, name: Option<&str>) -> Option<Diagnostic> {
        if self.token().kind != Kind::Symbol("[") {
            return None;
        }
        if name.is_some_and(super::names::is_type_spelling) {
            return None;
        }
        let start = self.cursor;
        let mut cursor = start;
        let mut brackets = Vec::new();
        let mut certain = true;
        let mut positions = std::collections::BTreeMap::new();
        loop {
            let open = cursor;
            let mut stack = vec!["]"];
            cursor += 1;
            let mut slice = false;
            let mut type_like = false;
            while let Some(token) = self.tokens.get(cursor) {
                match token.kind {
                    Kind::End | Kind::Newline | Kind::BlankLine => break,
                    Kind::Symbol("[") => stack.push("]"),
                    Kind::Symbol("(") => stack.push(")"),
                    Kind::Symbol("{") => stack.push("}"),
                    Kind::Symbol(symbol @ ("]" | ")" | "}")) => {
                        if stack.last() != Some(&symbol) {
                            break;
                        }
                        stack.pop();
                        if stack.is_empty() {
                            break;
                        }
                    }
                    Kind::Symbol(":") if stack.len() == 1 => slice = true,
                    Kind::TypeName(_) | Kind::Keyword("fn" | "ref" | "mut" | "soa") => {
                        type_like = true
                    }
                    Kind::Ident(name)
                        if name.as_bytes().first().is_some_and(u8::is_ascii_uppercase) =>
                    {
                        type_like = true
                    }
                    _ => {}
                }
                cursor += 1;
            }
            let closed = stack.is_empty();
            if closed
                && self
                    .tokens
                    .get(cursor + 1)
                    .is_some_and(|t| t.kind == Kind::Symbol("("))
            {
                return None;
            }
            certain &= closed && !type_like && cursor > open + 1;
            let end = if closed {
                self.tokens[cursor].span.end
            } else {
                self.tokens[open].span.end
            };
            let first = &self.tokens[open];
            positions.insert(
                first.span.start,
                crate::ast::Location {
                    line: first.line,
                    column: first.column,
                },
            );
            let last = if closed { &self.tokens[cursor] } else { first };
            positions.insert(
                end,
                crate::ast::Location {
                    line: last.line,
                    column: last.column + 1,
                },
            );
            brackets.push((open, end, slice));
            if !closed {
                break;
            }
            cursor += 1;
            if self
                .tokens
                .get(cursor)
                .is_none_or(|t| t.kind != Kind::Symbol("["))
            {
                break;
            }
        }
        let write = self.tokens.get(cursor).is_some_and(|token| {
            matches!(token.kind, Kind::Symbol("=")) || matches!(token.kind, Kind::Symbol(s) if s.strip_suffix('=').and_then(crate::ast::BinaryOperator::from_symbol).is_some())
        });
        let rule = if write {
            "array.write"
        } else if brackets[0].2 {
            "array.slice"
        } else {
            "array.index"
        };
        let mut error = self.location().error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                rule,
                "array access requires . before [ to read, or # before [ to write"
            ),
        );
        let edits = if certain {
            brackets
                .iter()
                .enumerate()
                .map(|(i, (open, _, _))| Edit {
                    span: Span {
                        file: SourceId(0),
                        range: self.tokens[*open].span.start..self.tokens[*open].span.start,
                    },
                    replacement: if write && i + 1 == brackets.len() {
                        "#"
                    } else {
                        "."
                    }
                    .into(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let value = Presentation {
            file: Some(SourceId(0)),
            primary: Some(Label {
                span: Span { file: SourceId(0), range: self.tokens[start].span.start..brackets[0].1 },
                text: "missing array access marker".into(),
            }),
            helps: vec![Help {
                message: if certain {
                    if write { "insert . for intermediate indices and # for the final write target" }
                    else { "insert . before each array index or slice" }
                } else { "using .[...] to read or #[...] to write if this is array access, or fn name[Type] for a function value with type arguments" }.into(),
                applicability: if certain { Applicability::Certain } else { Applicability::Maybe },
                edits,
            }],
        };
        error.message.pending = Some(crate::diagnostics::TokenPresentation { value, positions });
        Some(error)
    }
}
