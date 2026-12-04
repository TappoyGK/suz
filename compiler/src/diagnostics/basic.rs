//! 構文・基本診断の補足。選択済みの診断にだけ助言を加え、受理・拒否の判定には使わない。
//! 利用元: コンパイラAPI。対象規則: `[syntax.grammar]`・`[name.type]`・`[log.level]`・`[expr.or-return-position]`。

use super::{Applicability, Edit, Help, Presentation, SourceFile, SourceId, Span, advise};
use crate::{
    Diagnostic, ErrorKind,
    ast::Location,
    lexer::{Kind, source::Lexed},
};

/// 選択された名前付き呼び出しだけを宣言へ結び付ける。正常入力では走査しない。
pub(crate) fn call_declaration(program: &crate::ast::Program, error: &mut Diagnostic) {
    use crate::ast::{
        Expression, ExpressionKind,
        visit::{Visitor, walk_expression},
    };
    if error.rule() != "err.must-handle" || error.related.is_empty() {
        return;
    }
    struct Find<'a> {
        at: Location,
        name: Option<&'a str>,
    }
    impl<'a> Visitor<'a> for Find<'a> {
        fn expression(&mut self, expr: &'a Expression) -> Result<(), Diagnostic> {
            if self.name.is_some() {
                return Ok(());
            }
            if expr.location == self.at
                && let ExpressionKind::Call { name, .. } = &expr.kind
            {
                self.name = Some(name);
                return Ok(());
            }
            walk_expression(self, expr)
        }
    }
    let mut find = Find {
        at: Location {
            line: error.line,
            column: error.column,
        },
        name: None,
    };
    for function in &program.functions {
        let _ = find.scope(&function.statements, None);
    }
    if let Some(name) = find.name
        && let Some(function) = program
            .functions
            .iter()
            .find(|f| f.name == name && !f.errors.is_empty())
    {
        error.related.insert(0,function.location.error(ErrorKind::InvalidSource,crate::diagnostic!("err.must-handle","fallible function {name} is declared here; its declared error types must be handled")));
    }
}

/// 診断IDだけで決められる、編集を伴わない案内。
pub(crate) fn explain(error: &mut Diagnostic) {
    let message = match error.rule() {
        "name.type" => {
            "a name like Point or ParseError, starting with an uppercase letter and including lowercase letters"
        }
        "log.level" => "log info \"...\", or choose debug, warn, or error to match the message",
        "assign.target" | "assign.statement" => {
            "using . to read a field and # only before the final field to update it; assignment is a statement, not a value"
        }
        "prog.main" => "the entry point fn main() -> u8, with no parameters and no declared errors",
        "expr.or-return-position" => {
            "handling failure locally with a type-correct fallback or a permitted error handler, or using a separate initializer only at the same evaluation point; preserve short-circuiting, branches, fallback paths, loop iterations, and earlier argument side effects; or return exits successfully, while or fail propagates failure"
        }
        "expr.jump-prohibited" => {
            "a type-correct fallback or an error handler that completes locally in this value expression; adding a local fix does not permit return, fail, break, or continue inside ifexpr, matchexpr, or expr"
        }
        _ => return,
    };
    advise(error, message);
}

/// 構文解析が失敗した時だけ、まだ閉じていない区切りの開き位置を示す。
pub(crate) fn syntax(error: &mut Diagnostic, tokens: &Lexed<'_>) {
    explain(error);
    let Some(close) = error.message.expected_closer else {
        return;
    };
    let expected_open = match close {
        ")" => "(",
        "]" => "[",
        _ => "{",
    };
    let at = (error.line, error.column);
    let tokens = tokens.diagnostic_tokens(at);
    let mut stack = Vec::new();
    for (index, token) in tokens
        .iter()
        .enumerate()
        .take_while(|(_, t)| (t.line, t.column) < at)
    {
        match token.kind {
            Kind::Symbol("(" | "[" | "{") => stack.push(index),
            Kind::Symbol(close @ (")" | "]" | "}")) => {
                let open = match close {
                    ")" => "(",
                    "]" => "[",
                    _ => "{",
                };
                if stack
                    .last()
                    .is_some_and(|&i| tokens[i].kind == Kind::Symbol(open))
                {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
    if let Some(&index) = stack
        .iter()
        .rev()
        .find(|&&i| tokens[i].kind == Kind::Symbol(expected_open))
    {
        // 内側からだけ数えると、外側のブロック用の閉じ記号を借りて不足を隠してしまう。
        // 字句列全体の同種の区切りを数え、補足先は報告位置で未閉鎖の最内側に限定する。
        let (opens, closes) = tokens
            .iter()
            .fold((0usize, 0usize), |(opens, closes), token| {
                (
                    opens + usize::from(token.kind == Kind::Symbol(expected_open)),
                    closes + usize::from(token.kind == Kind::Symbol(close)),
                )
            });
        if opens <= closes {
            return;
        }
        let open = &tokens[index];
        let Kind::Symbol(symbol) = open.kind else {
            unreachable!()
        };
        error.related.push(
            Location {
                line: open.line,
                column: open.column,
            }
            .error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "syntax.grammar",
                    "this '{symbol}' has not been closed before the reported position"
                ),
            ),
        );
        advise(
            error,
            "checking the matching closing delimiter and the expression before it",
        );
    }
}

/// 安全に端点を特定できる単純なハンドラーだけを削除候補にする。
/// 複合式や括弧の所有関係が曖昧な場合は文章だけの案内に留める。
pub(crate) fn redundant_handlers(
    bytes: &[u8],
    warnings: &mut [crate::Warning],
    tokens: &Lexed<'_>,
) {
    if !warnings
        .iter()
        .any(|w| w.rule_id == "array.redundant-handler")
    {
        return;
    }
    let file = SourceFile::new("", bytes);
    for warning in warnings
        .iter_mut()
        .filter(|w| w.rule_id == "array.redundant-handler")
    {
        let mut help = Help { message: "removing this redundant handler while preserving the surrounding parentheses and expression grouping".into(), applicability: Applicability::Maybe, edits: Vec::new() };
        if let Ok(index) =
            tokens.binary_search_by_key(&(warning.line, warning.column), |t| (t.line, t.column))
        {
            let mut end = index + 1;
            if tokens
                .get(end)
                .is_some_and(|t| t.kind == Kind::Keyword("return"))
            {
                end += 1;
            }
            if tokens
                .get(end)
                .is_some_and(|t| matches!(t.kind, Kind::Symbol("-")))
            {
                end += 1;
            }
            if tokens
                .get(index)
                .is_some_and(|t| t.kind == Kind::Keyword("or"))
                && tokens.get(end).is_some_and(|t| {
                    matches!(
                        t.kind,
                        Kind::Integer(_)
                            | Kind::Float(_)
                            | Kind::Char(_)
                            | Kind::Keyword("true" | "false" | "nil")
                    )
                })
                && tokens.get(end + 1).is_some_and(|t| {
                    matches!(
                        t.kind,
                        Kind::End
                            | Kind::Newline
                            | Kind::BlankLine
                            | Kind::Symbol(")" | "]" | "}" | ",")
                    )
                })
                && let (Some(start), Some(last)) = (
                    file.offset(warning.line, warning.column),
                    file.offset(tokens[end].line, tokens[end].column)
                        .map(|at| at + tokens[end].span.len()),
                )
            {
                help.applicability = Applicability::Certain;
                help.edits.push(Edit {
                    span: Span {
                        file: SourceId(0),
                        range: start..last,
                    },
                    replacement: String::new(),
                });
            }
        }
        warning
            .presentation
            .get_or_insert_with(|| Box::new(Presentation::default()))
            .helps
            .push(help);
    }
}
