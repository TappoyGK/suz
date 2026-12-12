//! 診断の表示情報と共通レンダラー。意味検査の主位置と表示用のバイト範囲を分離する。
//!
//! 利用元: 公開コンパイラAPIとCLI。表示は診断の選択・順序を変更しない。

pub(crate) mod basic;
pub(crate) mod readonly;
mod render;
mod source;
pub use render::{ColorChoice, Renderer};
pub use source::SourceFile;

/// 呼び出し側のソース一覧におけるファイル識別子。単一入力のコンパイラAPIでは0。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceId(pub usize);

/// 元の入力バイト列上の半開区間。CRLFを正規化する前の位置を使う。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub file: SourceId,
    pub range: std::ops::Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applicability {
    Certain,
    Maybe,
}

/// 1つの修正案に含まれる置換。複数のEditはまとめて適用する案を表す。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub span: Span,
    pub replacement: String,
}

/// helpsの各要素は代替案。editsが空なら機械的な置換を伴わない助言。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Help {
    pub message: String,
    pub applicability: Applicability,
    pub edits: Vec<Edit>,
}

/// 関連診断もそれぞれこの情報を持つ。Noneのfileは位置なし診断。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presentation {
    pub file: Option<SourceId>,
    pub primary: Option<Label>,
    pub helps: Vec<Help>,
}

/// 意図の選択を必要とする助言。型検査の結果や主診断位置は変えない。
pub(crate) fn advise(error: &mut crate::Diagnostic, message: impl Into<String>) {
    error
        .presentation
        .get_or_insert_with(Default::default)
        .helps
        .push(Help {
            message: message.into(),
            applicability: Applicability::Maybe,
            edits: Vec::new(),
        });
}

/// 診断の文面と、原文座標への変換前の表示情報。診断本体の格納サイズを増やさない。
#[derive(Clone, Debug)]
pub(crate) struct Message {
    text: String,
    pub pending: Option<TokenPresentation>,
}

/// スパンは同じトークン断片内の座標。各端点の行・列を使って原文へ対応付ける。
/// 補間内のトークンは別の断片を参照するため、そのバイト位置を原文へ直接使わない。
#[derive(Clone, Debug)]
pub(crate) struct TokenPresentation {
    pub value: Presentation,
    pub positions: std::collections::BTreeMap<usize, crate::ast::Location>,
}

impl TokenPresentation {
    fn resolve(
        mut self,
        ranges: &std::collections::BTreeMap<(usize, usize), std::ops::Range<usize>>,
    ) -> Option<Presentation> {
        let remap = |span: &mut Span| -> Option<()> {
            let start = self.positions.get(&span.range.start)?;
            let end = self.positions.get(&span.range.end)?;
            span.range = ranges.get(&(start.line, start.column))?.start
                ..ranges.get(&(end.line, end.column))?.start;
            Some(())
        };
        if let Some(label) = &mut self.value.primary {
            remap(&mut label.span)?;
        }
        for help in &mut self.value.helps {
            for edit in &mut help.edits {
                remap(&mut edit.span)?;
            }
        }
        Some(self.value)
    }
}

impl Message {
    /// 文面を書き換える。ほかのモジュールの内部名を表示用の綴りへ直す（[module.qualified]）。
    pub(crate) fn text_mut(&mut self) -> &mut String {
        &mut self.text
    }
    pub fn new(text: String) -> Self {
        Self {
            text,
            pending: None,
        }
    }
}

impl std::ops::Deref for Message {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// 構文エラーは生存中のトークンを使い、意味検査後だけ必要な行まで再走査する。
pub(crate) enum TokenSource<'a, 's> {
    Unavailable,
    Known(&'a crate::lexer::source::Lexed<'s>),
    Rescan,
}

/// 選択された診断の位置だけを保持する。表示幅や行索引は表示側で作る。
/// 数値の綴りとして読むバイト数。識別子文字と、数字が続く小数点・指数の符号を含める。
fn numeric_spelling(bytes: &[u8]) -> usize {
    let mut end = 0;
    while let Some(&byte) = bytes.get(end) {
        let next_digit = bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
        let exponent_sign =
            matches!(byte, b'+' | b'-') && end > 0 && matches!(bytes[end - 1], b'e' | b'E');
        let part = byte.is_ascii_alphanumeric() || byte == b'_';
        if !(part || ((byte == b'.' || exponent_sign) && next_digit)) {
            break;
        }
        end += 1;
    }
    end.max(1)
}

pub(crate) fn attach(
    bytes: &[u8],
    error: Option<&mut crate::Diagnostic>,
    warnings: &mut [crate::Warning],
    tokens: TokenSource<'_, '_>,
) {
    use std::collections::BTreeMap;
    let mut locations = BTreeMap::new();
    fn gather(error: &crate::Diagnostic, locations: &mut BTreeMap<(usize, usize), Option<usize>>) {
        locations.insert((error.line, error.column), None);
        if let Some(pending) = &error.message.pending {
            for location in pending.positions.values() {
                locations.insert((location.line, location.column), None);
            }
        }
        for note in &error.related {
            gather(note, locations);
        }
    }
    if let Some(error) = error.as_deref() {
        gather(error, &mut locations);
    }
    // 数値の字句エラーは、トークンにならなかった綴り全体に下線を引く。
    let numeric = error
        .as_deref()
        .filter(|e| matches!(e.rule(), "lit.integer" | "lit.float"))
        .filter(|_| matches!(tokens, TokenSource::Unavailable))
        .map(|e| (e.line, e.column));
    for warning in warnings.iter() {
        locations.insert((warning.line, warning.column), None);
        for note in &warning.related {
            gather(note, &mut locations);
        }
    }
    let last_line = locations
        .last_key_value()
        .map_or(0, |(position, _)| position.0);
    let mut lengths = |tokens: &crate::lexer::source::Lexed<'_>| {
        // 主トークン列は位置順なので、選択した位置だけを二分探索する。
        for (position, length) in &mut locations {
            *length = tokens
                .binary_search_by_key(position, |token| (token.line, token.column))
                .ok()
                .map(|index| tokens[index].span.len());
        }
        // 補間内の位置は別の断片列にある。未解決の位置がある場合だけ全断片を調べる。
        if locations.values().any(Option::is_none) {
            tokens.visit_tokens(&mut |token| {
                if let Some(length) = locations.get_mut(&(token.line, token.column))
                    && length.is_none()
                {
                    *length = Some(token.span.len());
                }
            });
        }
    };
    match tokens {
        TokenSource::Known(tokens) => {
            lengths(tokens);
            basic::redundant_handlers(bytes, warnings, tokens);
        }
        TokenSource::Rescan if last_line > 0 => {
            // 字句は行をまたがない。改行を含めて切り、最後のトークンと補間を完成させる。
            let mut line = 0;
            let end = bytes
                .iter()
                .position(|byte| {
                    line += usize::from(*byte == b'\n');
                    line == last_line
                })
                .map_or(bytes.len(), |at| at + 1);
            if let Ok(normalized) = crate::lexer::source::normalize(&bytes[..end])
                && let Ok(tokens) = crate::lexer::lex(&normalized)
            {
                lengths(&tokens);
                basic::redundant_handlers(bytes, warnings, &tokens);
            }
        }
        TokenSource::Unavailable | TokenSource::Rescan => {}
    }
    // 位置順に1回進める。CRLFは2バイトで1改行、不正UTF-8は1バイトで1列。
    let (mut at, mut line, mut column) = (0, 1, 1);
    let mut ranges = BTreeMap::new();
    for (&target, &length) in &locations {
        while (line, column) < target && at < bytes.len() {
            if bytes.get(at..at.saturating_add(2)) == Some(b"\r\n") {
                at += 2;
                line += 1;
                column = 1;
            } else if bytes[at] == b'\n' {
                at += 1;
                line += 1;
                column = 1;
            } else {
                at += source::scalar(&bytes[at..]).unwrap().1;
                column += 1;
            }
        }
        if (line, column) == target {
            let end = match length {
                Some(length) => raw_end(bytes, at, length),
                None if numeric == Some(target) => at + numeric_spelling(&bytes[at..]),
                None => at + source::scalar(&bytes[at..]).map_or(0, |(_, length)| length),
            };
            ranges.insert(target, at..end);
        }
    }
    let presentation = |line, column| {
        Some(Box::new(Presentation {
            file: Some(SourceId(0)),
            primary: Some(Label {
                span: Span {
                    file: SourceId(0),
                    range: ranges.get(&(line, column))?.clone(),
                },
                text: String::new(),
            }),
            helps: Vec::new(),
        }))
    };
    fn fill(
        error: &mut crate::Diagnostic,
        make: &impl Fn(usize, usize) -> Option<Box<Presentation>>,
        ranges: &std::collections::BTreeMap<(usize, usize), std::ops::Range<usize>>,
    ) {
        if let Some(pending) = error.message.pending.take() {
            error.presentation = pending.resolve(ranges).map(Box::new);
        }
        if error.presentation.is_none() {
            error.presentation = make(error.line, error.column);
        } else if let Some(presentation) = &mut error.presentation
            && presentation.primary.is_none()
            && let Some(default) = make(error.line, error.column)
        {
            presentation.file = presentation.file.or(default.file);
            presentation.primary = default.primary;
        }
        for note in &mut error.related {
            fill(note, make, ranges);
        }
    }
    if let Some(error) = error {
        fill(error, &presentation, &ranges);
    }
    for warning in warnings {
        let helps = warning
            .presentation
            .take()
            .map(|p| p.helps)
            .unwrap_or_default();
        warning.presentation = presentation(warning.line, warning.column);
        if let Some(presentation) = &mut warning.presentation {
            presentation.helps = helps;
        }
        for note in &mut warning.related {
            fill(note, &presentation, &ranges);
        }
    }
}

/// 正規化後の字句の長さを、元ソースの半開区間の終端へ戻す。
fn raw_end(bytes: &[u8], start: usize, length: usize) -> usize {
    let mut at = start;
    for _ in 0..length {
        if bytes.get(at..at.saturating_add(2)) == Some(b"\r\n") {
            at += 2;
        } else if at < bytes.len() {
            at += 1;
        }
    }
    at
}

#[cfg(test)]
#[path = "diagnostics/attach_tests.rs"]
mod tests;
