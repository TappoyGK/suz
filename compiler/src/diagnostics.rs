//! 診断の表示情報と共通レンダラー。意味検査の主位置と表示用のバイト範囲を分離する。
//!
//! 利用元: 公開コンパイラAPIとCLI。表示は診断の選択・順序を変更しない。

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

/// 選択された診断だけに元ソースの範囲を付ける。正常・警告なしの経路には追加走査をしない。
/// ASTとトークンの通常格納サイズを増やさず、意味検査中にトークンを保持しない。
pub(crate) fn attach(
    bytes: &[u8],
    error: Option<&mut crate::Diagnostic>,
    warnings: &mut [crate::Warning],
) {
    use std::collections::BTreeMap;
    let source = SourceFile::new("<input>", bytes);
    let mut locations = BTreeMap::new();
    fn gather(error: &crate::Diagnostic, locations: &mut BTreeMap<(usize, usize), usize>) {
        locations.insert((error.line, error.column), 0);
        for note in &error.related {
            gather(note, locations);
        }
    }
    if let Some(error) = error.as_deref() {
        gather(error, &mut locations);
    }
    for warning in warnings.iter() {
        locations.insert((warning.line, warning.column), 0);
        for note in &warning.related {
            gather(note, &mut locations);
        }
    }
    // 字句が完成している場合は、推測ではなく実際のトークン長を利用する。
    // 不正な字句・UTF-8の場合は主位置の1スカラー値（不正バイトなら1バイト）を示す。
    if let Ok(normalized) = crate::lexer::source::normalize(bytes)
        && let Ok(tokens) = crate::lexer::lex(&normalized)
    {
        tokens.visit_tokens(&mut |token| {
            if let Some(length) = locations.get_mut(&(token.line, token.column)) {
                *length = token.span.len();
            }
        });
    }
    let presentation = |line, column| {
        let start = source.offset(line, column)?;
        let length = locations.get(&(line, column)).copied().unwrap_or(0);
        let end = if length == 0 {
            source.scalar_end(start)
        } else {
            source.normalized_end(start, length)
        };
        Some(Box::new(Presentation {
            file: Some(SourceId(0)),
            primary: Some(Label {
                span: Span {
                    file: SourceId(0),
                    range: start..end,
                },
                text: String::new(),
            }),
            helps: Vec::new(),
        }))
    };
    fn fill(
        error: &mut crate::Diagnostic,
        make: &impl Fn(usize, usize) -> Option<Box<Presentation>>,
    ) {
        if error.presentation.is_none() {
            error.presentation = make(error.line, error.column);
        }
        for note in &mut error.related {
            fill(note, make);
        }
    }
    if let Some(error) = error {
        fill(error, &presentation);
    }
    for warning in warnings {
        warning.presentation = presentation(warning.line, warning.column);
        for note in &mut warning.related {
            fill(note, &presentation);
        }
    }
}
