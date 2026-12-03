//! 文字コードと改行の不正より前に、独立した字句違反があるかを調べる。
//! 不正位置以降の文字や閉じ記号を補わず、切断による未完の字句は候補にしない。

use crate::{Diagnostic, ErrorKind};

pub(super) type Input<'a> = (&'a str, usize, usize, usize);

/// 全ソースの字句検査後、パーサーが補間のASTを作るために必要なトークンだけを返す。
pub(crate) fn fragment(source: &str) -> Result<Vec<super::Token<'_>>, Diagnostic> {
    super::lex_part(source, 1, 1, 0, &mut Vec::new())
}

/// 入力の改行は正規化済みでなければならない。補間の内外で同じ字句の位置順を使う。
pub(crate) fn lex(source: &str) -> Result<Vec<super::Token<'_>>, Diagnostic> {
    lex_input(source, false)
}

fn lex_input(source: &str, partial: bool) -> Result<Vec<super::Token<'_>>, Diagnostic> {
    let key = |error: &Diagnostic| (partial && error.incomplete_input, error.line, error.column);
    let mut pending = Vec::new();
    let result = super::lex_part(source, 1, 1, 0, &mut pending);
    if pending.is_empty() {
        return result;
    }
    let (tokens, mut first) = match result {
        Ok(tokens) => (tokens, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    while let Some((source, line, column, depth)) = pending.pop() {
        // 上限より深い領域は構文解析が既定の位置で拒否する。再走査を無制限に増やさない。
        if depth > crate::parser::nesting::LIMIT {
            continue;
        }
        if let Err(error) = super::lex_part(source, line, column, depth, &mut pending)
            && first.as_ref().is_none_or(|old| key(&error) < key(old))
        {
            first = Some(error);
        }
    }
    first.map_or(Ok(tokens), Err)
}

pub(crate) fn normalize(bytes: &[u8]) -> Result<String, Diagnostic> {
    let (source, mut fault) = match std::str::from_utf8(bytes) {
        Ok(source) => (source, None),
        Err(error) => {
            let source = std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap();
            (
                source,
                Some((source.len(), "src.encoding", "source is not valid UTF-8")),
            )
        }
    };
    if let Some((offset, _)) = source
        .match_indices('\r')
        .find(|&(offset, _)| source.as_bytes().get(offset + 1) != Some(&b'\n'))
    {
        fault = Some((offset, "src.newline", "CR must be followed by LF"));
    }
    if let Some((offset, rule, message)) = fault {
        let prefix = &source[..offset];
        let (line, column) = super::position(prefix);
        let normalized = prefix.replace("\r\n", "\n");
        if let Err(error) = lex_input(&normalized, true)
            && !error.incomplete_input
            && (error.line, error.column) < (line, column)
        {
            return Err(error);
        }
        return Err(Diagnostic::new(
            ErrorKind::InvalidSource,
            line,
            column,
            rule,
            message,
        ));
    }
    Ok(source.replace("\r\n", "\n"))
}
