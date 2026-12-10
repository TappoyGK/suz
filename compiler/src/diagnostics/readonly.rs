//! 読み取り専用違反が選ばれた場合だけ、構文木から権限を狭めた位置をたどる。
//! 通常の型検査・束縛・スコープ複製には診断用の状態を追加しない。
//! 利用元: コンパイラAPIの解析処理。対象規則: `[array.readonly]`。

use super::{Applicability, Edit, Help, Label, Presentation, SourceFile, SourceId, Span};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Location, Program, Statement, Type},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Kind {
    Allocation,
    Constant,
    Annotation,
    Parameter,
}

#[derive(Clone, Copy)]
struct Origin {
    location: Location,
    kind: Kind,
    rank: usize,
}

/// 1つの表を共有し、ブロック内で変更した名前だけを終了時に戻す。
#[derive(Default)]
struct Origins<'a> {
    values: BTreeMap<&'a str, Option<Origin>>,
    undo: Vec<(&'a str, Option<Option<Origin>>)>,
}

impl<'a> Origins<'a> {
    fn insert(&mut self, name: &'a str, value: Option<Origin>) {
        let previous = self.values.insert(name, value);
        self.undo.push((name, previous));
    }

    fn scoped(&mut self, visit: impl FnOnce(&mut Self) -> Option<Origin>) -> Option<Origin> {
        let checkpoint = self.undo.len();
        let result = visit(self);
        while self.undo.len() > checkpoint {
            let (name, previous) = self.undo.pop().expect("scope has a recorded insertion");
            if let Some(previous) = previous {
                self.values.insert(name, previous);
            } else {
                self.values.remove(name);
            }
        }
        result
    }
}

fn origin(expression: &Expression, names: &Origins<'_>) -> Option<Origin> {
    match &expression.kind {
        ExpressionKind::Name(name) => names.values.get(name.as_str()).copied().flatten(),
        ExpressionKind::Group(inner) => origin(inner, names),
        ExpressionKind::Slice {
            target,
            index,
            fallback: None,
            ..
        } => {
            let mut found = origin(target, names)?;
            if *index {
                found.rank = found.rank.checked_sub(1)?;
                if found.rank == 0 {
                    return None;
                }
            }
            Some(found)
        }
        ExpressionKind::MultiIndex { .. } => None,
        ExpressionKind::New(inner) => match &inner.kind {
            ExpressionKind::ArrayInit {
                readonly: true,
                lengths,
                ..
            } => Some(Origin {
                location: inner.location,
                kind: Kind::Allocation,
                rank: lengths.len(),
            }),
            ExpressionKind::ArrayBulkInit {
                readonly: true,
                axes,
                ..
            } => Some(Origin {
                location: inner.location,
                kind: Kind::Allocation,
                rank: axes.len(),
            }),
            _ => None,
        },
        ExpressionKind::ArrayInit {
            readonly: true,
            lengths,
            ..
        } => Some(Origin {
            location: expression.location,
            kind: Kind::Constant,
            rank: lengths.len(),
        }),
        _ => None,
    }
}

fn binding(
    annotation: Option<Type>,
    location: Location,
    value: &Expression,
    names: &Origins<'_>,
    mutable: bool,
    arrays: &crate::ast::arrays::Types,
) -> Option<Origin> {
    if annotation.is_some_and(Type::is_readonly_array) {
        Some(Origin {
            location,
            kind: Kind::Annotation,
            rank: arrays.get(annotation?.array_id()?).rank(),
        })
    } else if mutable {
        // 再代入・分岐・反復をまたぐ参照の由来は、確証がない限り仮定しない。
        None
    } else {
        origin(value, names)
    }
}

fn target_origin(target: &Expression, at: Location, names: &Origins<'_>) -> Option<Origin> {
    if target.location == at {
        return match &target.kind {
            ExpressionKind::Slice { target, .. } | ExpressionKind::MultiIndex { target, .. } => {
                origin(target, names)
            }
            _ => None,
        };
    }
    match &target.kind {
        ExpressionKind::Group(inner) | ExpressionKind::Field { target: inner, .. } => {
            target_origin(inner, at, names)
        }
        _ => None,
    }
}

fn block<'a>(
    statements: &'a [Statement],
    names: &mut Origins<'a>,
    at: Location,
    arrays: &crate::ast::arrays::Types,
) -> Option<Origin> {
    names.scoped(|names| {
        for statement in statements {
            let found = match statement {
                Statement::Binding {
                    name,
                    location,
                    annotation,
                    initializer,
                    mutable,
                    ..
                } => {
                    names.insert(
                        name,
                        binding(*annotation, *location, initializer, names, *mutable, arrays),
                    );
                    None
                }
                Statement::Store { target, .. } => target_origin(target, at, names),
                Statement::ArrayBulkWrite(write) if write.access_location == at => {
                    origin(&write.target, names)
                }
                Statement::Block(body)
                | Statement::Trusted(body)
                | Statement::Objection(body)
                | Statement::Defer { body, .. }
                | Statement::Arena { body, .. }
                | Statement::Loop { body, .. } => block(body, names, at, arrays),
                Statement::If {
                    branches,
                    otherwise,
                } => {
                    let mut found = None;
                    for (_, body) in branches {
                        found = block(body, names, at, arrays);
                        if found.is_some() {
                            break;
                        }
                    }
                    found.or_else(|| {
                        otherwise
                            .as_ref()
                            .and_then(|body| block(body, names, at, arrays))
                    })
                }
                Statement::Match { arms, .. } => arms
                    .iter()
                    .find_map(|arm| block(&arm.body, names, at, arrays)),
                Statement::MatchType { arms, .. } => arms
                    .iter()
                    .find_map(|arm| block(&arm.body, names, at, arrays)),
                Statement::For(loop_) | Statement::ParallelFor { body: loop_, .. } => {
                    let source = match &loop_.target {
                        crate::ast::ForTarget::Expression(value) => {
                            origin(value, names).and_then(|mut source| {
                                source.rank = source.rank.checked_sub(1)?;
                                (source.rank > 0).then_some(source)
                            })
                        }
                        _ => None,
                    };
                    names.scoped(|names| {
                        names.insert(&loop_.name, source);
                        block(&loop_.body, names, at, arrays)
                    })
                }
                Statement::Let {
                    name,
                    value,
                    body,
                    otherwise,
                    ..
                } => names
                    .scoped(|names| {
                        names.insert(name, origin(value, names));
                        block(body, names, at, arrays)
                    })
                    .or_else(|| block(otherwise, names, at, arrays)),
                // バイナリ分解の束縛は新しい名前（[decl.shadowing]）で、外側の名前を隠さない。
                Statement::BinaryLet(binary) => block(&binary.body, names, at, arrays)
                    .or_else(|| block(&binary.otherwise, names, at, arrays)),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    })
}

/// エラー時のみ呼ぶ。型検査結果を変えず、確証のあるnoteとhelpだけを追加する。
pub(crate) fn enrich(program: &Program, error: &mut Diagnostic, bytes: &[u8]) {
    if error.rule() != "array.readonly" {
        return;
    }
    let at = Location {
        line: error.line,
        column: error.column,
    };
    let mut globals = Origins::default();
    for item in &program.bindings {
        globals.insert(
            &item.name,
            binding(
                item.annotation,
                item.location,
                &item.initializer,
                &globals,
                false,
                &program.arrays,
            ),
        );
    }
    let found = program.functions.iter().find_map(|function| {
        if at < function.location || at > function.end {
            return None;
        }
        globals.scoped(|names| {
            for parameter in &function.parameters {
                names.insert(
                    &parameter.name,
                    parameter.ty.is_readonly_array().then_some(Origin {
                        location: parameter.location,
                        kind: Kind::Parameter,
                        rank: parameter
                            .ty
                            .array_id()
                            .map_or(0, |id| program.arrays.get(id).rank()),
                    }),
                );
            }
            block(&function.statements, names, at, &program.arrays)
        })
    });
    let Some(found) = found else {
        return;
    };
    let source = SourceFile::new("", bytes);
    let Some(offset) = source.offset(found.location.line, found.location.column) else {
        return;
    };
    let marker = match found.kind {
        Kind::Allocation | Kind::Constant => bytes[..offset]
            .iter()
            .rposition(|byte| !byte.is_ascii_whitespace())
            .filter(|&i| bytes[i] == b'.')
            .map(|start| start..offset + 1),
        Kind::Annotation | Kind::Parameter => annotation_marker(bytes, offset),
    };
    let Some(marker) = marker else {
        return;
    };
    let Some((line, column)) = source.position(marker.start) else {
        return;
    };
    let message = match found.kind {
        Kind::Allocation | Kind::Constant => "this array is created as readonly here",
        Kind::Annotation => "this type annotation restricts the reference to readonly access",
        Kind::Parameter => "this parameter accepts only readonly array access",
    };
    let mut note = Diagnostic::new(
        ErrorKind::InvalidSource,
        line,
        column,
        "array.readonly",
        message,
    );
    note.presentation = Some(Box::new(Presentation {
        file: Some(SourceId(0)),
        primary: Some(Label {
            span: Span {
                file: SourceId(0),
                range: marker.clone(),
            },
            text: String::new(),
        }),
        helps: Vec::new(),
    }));
    error.related.push(note);
    let (message, edits) = match found.kind {
        Kind::Allocation => (
            "using new #[...] if this array is intended to be writable",
            vec![Edit {
                span: Span {
                    file: SourceId(0),
                    range: marker.start..marker.start + 1,
                },
                replacement: "#".into(),
            }],
        ),
        Kind::Annotation => (
            "using a writable #[...] type annotation only if mutation is intended and the source permits it",
            Vec::new(),
        ),
        Kind::Parameter => (
            "changing the parameter to #[...] only if callers can provide writable arrays; otherwise remove the write",
            Vec::new(),
        ),
        Kind::Constant => (
            "creating a writable copy with new #[...] if mutation is intended",
            Vec::new(),
        ),
    };
    // 主位置は共通attachで補い、関連位置の原文スパンと推測案を保持する。
    error.presentation = Some(Box::new(Presentation {
        file: Some(SourceId(0)),
        primary: None,
        helps: vec![Help {
            message: message.into(),
            applicability: Applicability::Maybe,
            edits,
        }],
    }));
}

/// 宣言名から型注釈の先頭だけを字句解析する。型の意味をソースから推測し直さない。
fn annotation_marker(bytes: &[u8], offset: usize) -> Option<std::ops::Range<usize>> {
    let tail = bytes.get(offset..)?;
    let end = tail.iter().position(|&b| b == b'\n').unwrap_or(tail.len());
    let text = std::str::from_utf8(&tail[..end]).ok()?;
    let tokens = crate::lexer::lex(text.trim_end_matches('\r')).ok()?;
    use crate::lexer::Kind as Token;
    let colon = tokens.iter().position(|t| t.kind == Token::Symbol(":"))?;
    let mut index = colon + 1;
    if tokens.get(index)?.kind == Token::Keyword("soa") {
        index += 1;
    }
    (tokens.get(index)?.kind == Token::Symbol(".")
        && tokens.get(index + 1)?.kind == Token::Symbol("["))
    .then_some(offset + tokens[index].span.start..offset + tokens[index + 1].span.end)
}

#[cfg(test)]
#[path = "readonly_tests.rs"]
mod tests;
