//! 区切りを要求した構文と停止トークンから、閉じ忘れの補足を選ぶ。
//! 利用元: リスト・括弧・ブロックの解析。対象規則: `[syntax.grammar]`・`[src.list-comma]`。
use super::{FixedToken, Parser};
use crate::{Diagnostic, ErrorKind, ast::Location, lexer::Kind};

/// 要素の解析関数と組にして渡す。診断のために要素を再解析しない。
#[derive(Clone, Copy)]
pub(super) enum Start {
    Expression,
    Name,
    Type,
    Dimension,
    Capture,
}

impl Start {
    fn accepts(self, kind: Kind<'_>, in_ensures: bool) -> bool {
        match self {
            Self::Expression => {
                matches!(
                    kind,
                    Kind::Ident(_)
                        | Kind::Integer(_)
                        | Kind::Float(_)
                        | Kind::Char(_)
                        | Kind::Template(_)
                        | Kind::Symbol("(" | "." | "-" | "-%" | "-|" | "~")
                        | Kind::Keyword(
                            "fn" | "ifexpr"
                                | "matchexpr"
                                | "expr"
                                | "nil"
                                | "true"
                                | "false"
                                | "nan"
                                | "inf"
                                | "soa"
                                | "textbuf"
                                | "new"
                                | "len"
                                | "not"
                                | "c_bytes"
                                | "c_array"
                                | "c_byte_len"
                                | "embed_text"
                                | "embed_bytes"
                                | "self"
                        )
                ) || in_ensures && kind == Kind::Keyword("return")
            }
            Self::Name => matches!(kind, Kind::Ident(_)),
            Self::Type => matches!(
                kind,
                Kind::Ident(_)
                    | Kind::TypeName(_)
                    | Kind::Symbol("." | "#" | "*")
                    | Kind::Keyword("mut" | "ref" | "soa" | "static" | "fn")
            ),
            Self::Dimension => matches!(kind, Kind::Ident(_) | Kind::Wildcard),
            Self::Capture => matches!(kind, Kind::Ident(_) | Kind::Keyword("var")),
        }
    }
}

impl Parser<'_, '_> {
    /// 次の要素を始められる場合は、コンマ・演算子不足とも解釈できるので補足しない。
    pub(super) fn missing_closer(&self, error: &mut Diagnostic, open: Location, start: Start) {
        if !matches!(
            error.rule(),
            "syntax.grammar" | "src.list-comma" | "src.statement-end"
        ) || start.accepts(self.token().kind, self.in_ensures)
        {
            return;
        }
        error.related.push(open.error(ErrorKind::InvalidSource, crate::diagnostic!(
            "syntax.grammar", "this delimiter opens the list or expression that requires a closing delimiter before the reported token"
        )));
        crate::diagnostics::advise(
            error,
            "checking the closing delimiter before this token; it cannot start the next element here",
        );
    }

    pub(super) fn expect_close(
        &mut self,
        close: &'static str,
        open: Location,
        start: Start,
    ) -> Result<(), Diagnostic> {
        self.expect(FixedToken::Symbol(close)).map_err(|mut error| {
            self.missing_closer(&mut error, open, start);
            error
        })
    }
}
