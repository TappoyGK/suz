//! 文字コードと改行の不正より前に、独立した字句違反があるかを調べる。
//! 不正位置以降の文字や閉じ記号を補わず、切断による未完の字句は候補にしない。

use crate::{Diagnostic, ErrorKind};

pub(super) type Input<'a> = (&'a str, usize, usize, usize);

/// 通常のトークンと、補間開始位置ごとの字句解析結果を共有する。
#[derive(Debug)]
pub(crate) struct Lexed<'s> {
    tokens: Vec<super::Token<'s>>,
    pub fragments: Fragments<'s>,
    pub templates: Templates<'s>,
}

/// 位置で検索する字句解析結果。連続した領域に置き、項目ごとの木ノードを確保しない。
#[derive(Debug, Default)]
pub(crate) struct Table<T> {
    entries: Vec<((usize, usize), T)>,
    lines: Vec<usize>,
}

pub(crate) type Fragments<'s> = Table<Vec<super::Token<'s>>>;
pub(crate) type Templates<'s> = Table<Vec<super::templates::Segment<'s>>>;

impl Lexed<'_> {
    /// 構文エラーの位置を含む最も内側の補間断片。通常の解析経路では呼ばない。
    pub(crate) fn diagnostic_tokens(&self, at: (usize, usize)) -> &[super::Token<'_>] {
        self.fragments
            .entries
            .iter()
            .filter(|(_, tokens)| {
                tokens.first().is_some_and(|t| (t.line, t.column) <= at)
                    && tokens.last().is_some_and(|t| at <= (t.line, t.column))
            })
            .max_by_key(|(start, _)| start)
            .map_or(&self.tokens, |(_, tokens)| tokens)
    }
    pub(crate) fn visit_tokens(&self, visitor: &mut impl FnMut(&super::Token<'_>)) {
        for token in &self.tokens {
            visitor(token);
        }
        for (_, tokens) in &self.fragments.entries {
            for token in tokens {
                visitor(token);
            }
        }
    }
}

impl<T> Table<T> {
    pub fn get(&self, (line, column): (usize, usize)) -> Option<&T> {
        let end = *self.lines.get(line + 1)?;
        let entries = &self.entries[self.lines[line]..end];
        entries
            .binary_search_by_key(&column, |item| item.0.1)
            .ok()
            .map(|index| &entries[index].1)
    }
    pub(super) fn push(&mut self, position: (usize, usize), value: T) {
        self.entries.push((position, value));
    }
    fn sort(&mut self) {
        self.entries.sort_unstable_by_key(|item| item.0);
        // 行から直接範囲を引き、列の検索をその行の補間だけに絞る。
        for (index, ((line, _), _)) in self.entries.iter().enumerate() {
            while self.lines.len() <= *line {
                self.lines.push(index);
            }
        }
        self.lines.push(self.entries.len());
    }
}

impl<'s> std::ops::Deref for Lexed<'s> {
    type Target = [super::Token<'s>];
    fn deref(&self) -> &Self::Target {
        &self.tokens
    }
}

/// 入力の改行は正規化済みでなければならない。補間の内外で同じ字句の位置順を使う。
pub(crate) fn lex(source: &str) -> Result<Lexed<'_>, Diagnostic> {
    lex_input(source, false)
}

fn lex_input(source: &str, partial: bool) -> Result<Lexed<'_>, Diagnostic> {
    let key = |error: &Diagnostic| (partial && error.incomplete_input, error.line, error.column);
    let mut pending = std::collections::VecDeque::new();
    let mut templates = Templates::default();
    let result = super::lex_part(source, 1, 1, 0, &mut pending, &mut templates);
    let (tokens, mut first) = match result {
        Ok(tokens) => (tokens, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    let mut fragments = Fragments::default();
    while let Some((source, line, column, depth)) = pending.pop_front() {
        // 上限の診断位置は構文解析が決める。到達不能な深さの走査はここで打ち切る。
        if depth > crate::parser::nesting::LIMIT {
            break;
        }
        match super::lex_part(source, line, column, depth, &mut pending, &mut templates) {
            Ok(tokens) => {
                fragments.push((line, column), tokens);
            }
            Err(error) if first.as_ref().is_none_or(|old| key(&error) < key(old)) => {
                first = Some(error);
            }
            Err(_) => {}
        }
    }
    fragments.sort();
    templates.sort();
    first.map_or(
        Ok(Lexed {
            tokens,
            fragments,
            templates,
        }),
        Err,
    )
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
