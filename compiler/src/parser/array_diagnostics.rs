//! 配列アクセスの記号漏れを、型引数と区別して診断する。
//! 利用元: 式の名前・後置構文の解析。対象規則: `[array.index]`・`[array.slice]`・`[array.write]`。

use super::Parser;
use crate::diagnostics::{Applicability, Edit, Help, Label, Presentation, SourceId, Span};
use crate::{Diagnostic, ErrorKind, lexer::Kind};

/// 記号の有無と、連鎖の最後が配列かフィールドかを保持する。
struct Access {
    marker: Option<usize>,
    selector: usize,
    array: bool,
    bulk: bool,
}

impl Parser<'_, '_> {
    /// リダクションの判定後に呼び、型適用を除外する。入力を受理するための回復はしない。
    pub(super) fn missing_array_marker(
        &self,
        name: Option<&str>,
        expression_start: crate::ast::Location,
    ) -> Option<Diagnostic> {
        if self.token().kind != Kind::Symbol("[")
            || name.is_some_and(super::names::is_type_spelling)
        {
            return None;
        }
        let start = self.cursor;
        let mut cursor = start;
        let mut accesses = Vec::new();
        let mut marker = None;
        let mut certain = true;
        let mut positions = std::collections::BTreeMap::new();
        let mut primary_end = self.token().span.end;
        let mut first_slice = false;
        loop {
            let open = cursor;
            if self.tokens.get(open)?.kind == Kind::Symbol("[") {
                let mut stack = vec!["]"];
                cursor += 1;
                let mut slice = false;
                let mut type_like = false;
                let mut arrow = false;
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
                        Kind::Symbol("=>") if stack.len() == 1 => arrow = true,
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
                // 軸の区切りが欠けていても、集約の本体を示す=>を記号漏れへ横取りしない。
                if open == start
                    && arrow
                    && name
                        .and_then(crate::ast::ArrayReductionKind::from_name)
                        .is_some()
                {
                    return None;
                }
                let closed = stack.is_empty();
                // 空の[]はarray.bulkの形。読み取りの規則選択と追記の判定で同じ分類を使う。
                let slice = slice || (closed && cursor == open + 1);
                if open == start
                    && closed
                    && self
                        .tokens
                        .get(cursor + 1)
                        .is_some_and(|t| t.kind == Kind::Symbol("("))
                {
                    return None;
                }
                certain &= closed && !type_like && !arrow && cursor > open + 1;
                if open == start {
                    first_slice = slice;
                    let last = if closed {
                        &self.tokens[cursor]
                    } else {
                        &self.tokens[open]
                    };
                    primary_end = last.span.end;
                    positions.insert(
                        primary_end,
                        crate::ast::Location {
                            line: last.line,
                            column: last.column + 1,
                        },
                    );
                }
                accesses.push(Access {
                    marker,
                    selector: open,
                    array: true,
                    bulk: slice,
                });
                if !closed {
                    break;
                }
                cursor += 1;
            } else {
                accesses.push(Access {
                    marker,
                    selector: open,
                    array: false,
                    bulk: false,
                });
                cursor += 1;
            }
            match self.tokens.get(cursor).map(|t| t.kind) {
                Some(Kind::Symbol("[")) => marker = None,
                Some(Kind::Symbol("." | "#"))
                    if self
                        .tokens
                        .get(cursor + 1)
                        .is_some_and(|t| matches!(t.kind, Kind::Symbol("[") | Kind::Ident(_))) =>
                {
                    marker = Some(cursor);
                    cursor += 1;
                }
                Some(Kind::Symbol("(" | "." | "#")) => {
                    // 呼び出し以降の値や壊れた後置構文について書き込み先を仮定しない。
                    certain = false;
                    break;
                }
                _ => break,
            }
        }
        let assignment = self.tokens.get(cursor).is_some_and(|token| {
            matches!(token.kind, Kind::Symbol("=" | "<-")) || matches!(token.kind, Kind::Symbol(s) if s.strip_suffix('=').and_then(crate::ast::BinaryOperator::from_symbol).is_some())
        });
        // 値の中の演算子は代入文ではなく、比較などの書き間違いかもしれない。
        let statement_target = self.statement_start == Some(expression_start);
        certain &= !assignment || statement_target;
        let assignment = assignment && statement_target;
        // 一括書き込みへの追記は禁止なので、記号を補っても受理されない。
        let bulk_append = self
            .tokens
            .get(cursor)
            .is_some_and(|t| t.kind == Kind::Symbol("<-"))
            && accesses.last().is_some_and(|access| access.bulk);
        certain &= !bulk_append;
        let write = assignment && accesses.last().is_some_and(|access| access.array);
        let rule = if bulk_append {
            "array.slice"
        } else if write {
            "array.write"
        } else if first_slice {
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
        let first = &self.tokens[start];
        positions.insert(
            first.span.start,
            crate::ast::Location {
                line: first.line,
                column: first.column,
            },
        );
        let mut edits = Vec::new();
        if certain {
            for (index, access) in accesses.iter().enumerate() {
                let replacement = if assignment && index + 1 == accesses.len() {
                    "#"
                } else {
                    "."
                };
                let token = &self.tokens[access.marker.unwrap_or(access.selector)];
                let range = if access.marker.is_some() {
                    if !assignment || token.kind == Kind::Symbol(replacement) {
                        continue;
                    }
                    positions.insert(
                        token.span.end,
                        crate::ast::Location {
                            line: token.line,
                            column: token.column + 1,
                        },
                    );
                    token.span.clone()
                } else {
                    token.span.start..token.span.start
                };
                positions.insert(
                    range.start,
                    crate::ast::Location {
                        line: token.line,
                        column: token.column,
                    },
                );
                edits.push(Edit {
                    span: Span {
                        file: SourceId(0),
                        range,
                    },
                    replacement: replacement.into(),
                });
            }
        }
        let value = Presentation {
            file: Some(SourceId(0)),
            primary: Some(Label {
                span: Span { file: SourceId(0), range: first.span.start..primary_end },
                text: "missing array access marker".into(),
            }),
            helps: vec![Help {
                message: if certain {
                    if assignment { "use . for intermediate accesses and # for the final write target" }
                    else { "insert . before each array index or slice" }
                } else { "using .[...] to read or #[...] to write if this is array access; for a generic function, use fn name[Type] for a function value, or add (...) to call it" }.into(),
                applicability: if certain { Applicability::Certain } else { Applicability::Maybe },
                edits,
            }],
        };
        error.message.pending = Some(crate::diagnostics::TokenPresentation { value, positions });
        Some(error)
    }
}
