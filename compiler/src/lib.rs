//! Suzのソースを検査し、C23のソースへ変換するコンパイラ。
//!
//! [`compile_with_options`] と [`check_source_with_options`] が公開APIの入口となる。
//! 入力のUTF-8・改行（src.encoding、src.newline）を含む字句違反は位置順に選び、次の順に処理する。
//!
//! 1. [`lexer`] がソースを位置付きの [`lexer::Token`] に分解する。
//! 2. [`parser`] がトークンから [`ast::Program`] を構築する。
//! 3. [`check`] が名前・型・値を検査し、[`check::ir::CheckedProgram`] を作る。
//! 4. [`warnings`] が診断候補へ警告設定とallowを適用する。
//! 5. [`codegen`] が検査済みIRからCを生成する。検査だけのAPIはこの処理を省く。
//!
//! モジュールと型の内部リンクをたどるには、非公開項目も含めてrustdocを生成する。

// 内部実装の案内も公開入口に載せるため、非公開項目を含むrustdoc生成を前提とする。
#![allow(rustdoc::private_intra_doc_links)]

mod numeric;

mod ast;
mod check;
mod codegen;
pub mod diagnostics;
mod embed;
mod lexer;
mod parser;
mod warnings;

use std::{fmt, num::NonZeroU64};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidSource,
    Unsupported,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub presentation: Option<Box<diagnostics::Presentation>>,
    pub related: Vec<Diagnostic>,
    pub kind: ErrorKind,
    pub line: usize,
    pub column: usize,
    // 表示情報を追加しても再帰検査のResultを大きくしない。文面は生成後に変更しない。
    message: Box<diagnostics::Message>,
    rule_id: String,
    // 不正な入力の手前まで字句を読む際、切断点を本物のEOFとして診断しない。
    incomplete_input: bool,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)?;
        for related in &self.related {
            write!(f, "\n  note: {related}")?;
        }
        Ok(())
    }
}

impl Diagnostic {
    pub fn new(
        kind: ErrorKind,
        line: usize,
        column: usize,
        rule: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let rule_id = rule.into();
        Self {
            presentation: None,
            related: Vec::new(),
            kind,
            line,
            column,
            message: Box::new(diagnostics::Message::new(format!(
                "{} [{}]",
                message.into(),
                rule_id
            ))),
            rule_id,
            incomplete_input: false,
        }
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    /// 表示用の文面から独立した規則識別子を返す。
    pub fn rule(&self) -> &str {
        &self.rule_id
    }
    pub(crate) fn incomplete(mut self, incomplete: bool) -> Self {
        self.incomplete_input = incomplete;
        self
    }
}

#[derive(Clone)]
pub(crate) struct DiagnosticMessage {
    pub rule: &'static str,
    pub text: String,
}
macro_rules! diagnostic {
    ($rule:expr, $($message:tt)*) => {
        $crate::DiagnosticMessage { rule: $rule, text: format!($($message)*) }
    };
}
pub(crate) use diagnostic;

impl std::error::Error for Diagnostic {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArithmeticMode {
    #[default]
    Default,
    Warn,
    Deny,
}

/// 生成プログラムに埋め込む上限。Cランタイムでは0を無制限の指定に予約しているため、
/// 有限の上限として0は指定できない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolPoolLimit {
    Bytes(NonZeroU64),
    Unlimited,
}
impl Default for SymbolPoolLimit {
    fn default() -> Self {
        Self::Bytes(NonZeroU64::new(1_073_741_824).unwrap())
    }
}
impl SymbolPoolLimit {
    fn runtime_value(self) -> u64 {
        match self {
            Self::Bytes(bytes) => bytes.get(),
            Self::Unlimited => 0,
        }
    }
}

/// 作業領域の初期容量・追加容量・総容量の上限。0の初期容量は遅延確保、0の追加容量は拡張禁止。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaOptions {
    pub initial: u64,
    pub grow: u64,
    pub limit: Option<NonZeroU64>,
}
impl Default for ArenaOptions {
    fn default() -> Self {
        Self {
            initial: 64 * 1024 * 1024,
            grow: 64 * 1024 * 1024,
            limit: None,
        }
    }
}

impl Warning {
    pub fn rule(&self) -> &str {
        &self.rule_id
    }
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// 生成する通常ログの最低レベル。panicの生成には影響しない。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
    Off,
}

impl LogLevel {
    pub(crate) fn includes(self, level: ast::LogLevel) -> bool {
        use ast::LogLevel as Output;
        if matches!(level, Output::Panic) {
            return true;
        }
        match self {
            Self::Debug => true,
            Self::Info => !matches!(level, Output::Debug),
            Self::Warn => matches!(level, Output::Warn | Output::Error),
            Self::Error => matches!(level, Output::Error),
            Self::Off => false,
        }
    }
}

/// 作業領域の計測結果の表示形式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArenaReportFormat {
    Summary,
    #[default]
    Tree,
    TreeBytes,
    Csv,
}

/// 計測用ツリーの行数には根も含む。計測対象の容量とは別に確保する。
#[derive(Clone, Copy, Debug)]
pub struct ArenaReportOptions {
    pub format: ArenaReportFormat,
    pub capacity: std::num::NonZeroU16,
}
impl Default for ArenaReportOptions {
    fn default() -> Self {
        Self {
            format: ArenaReportFormat::Tree,
            capacity: std::num::NonZeroU16::new(256).unwrap(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CompilationOptions {
    pub log_level: LogLevel,
    /// 実行されたignoreの位置と理由を記録する。既定では記録しない。
    pub log_ignore: bool,
    /// 作業領域の使用量を計測し、正常終了時に出力する。
    pub log_arena: bool,
    pub arena_report: ArenaReportOptions,
    pub log_allow: bool,
    pub arithmetic_mode: ArithmeticMode,
    pub symbol_pool_limit: SymbolPoolLimit,
    pub arena: ArenaOptions,
    pub parallel: ParallelOptions,
}

/// `parallel` の並列度（[tool.parallel]）。`None` は実行時のオンラインのCPU数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParallelOptions {
    pub degree: Option<std::num::NonZeroU16>,
    pub prestart: bool,
}

#[derive(Debug)]
pub struct Warning {
    pub presentation: Option<Box<diagnostics::Presentation>>,
    /// 呼び出し経路などの注記。allowでは警告本体と一緒に抑制する。
    pub related: Vec<Diagnostic>,
    rule_id: String,
    pub allowed_reason: Option<String>,
    pub line: usize,
    pub column: usize,
    message: String,
}

pub struct Compilation {
    pub c: String,
    pub warnings: Vec<Warning>,
    /// 生成Cが `#embed` で読むファイル。出力ディレクトリからの相対パスと内容。
    pub embedded_files: Vec<EmbeddedFile>,
}

/// 生成Cと一緒に出力ディレクトリへ置く、埋め込みのデータ。
pub struct EmbeddedFile {
    pub path: String,
    /// 読み取った元のファイル。出力で上書きしないために使う。
    pub source: std::path::PathBuf,
    file: std::rc::Rc<embed::File>,
}

impl EmbeddedFile {
    /// ファイルの内容。検査で読んだ内容を複製せずに返す。
    pub fn bytes(&self) -> &[u8] {
        self.file.bytes()
    }
}

/// SuzのソースをC23へコンパイルする。
pub fn compile(bytes: &[u8]) -> Result<String, Diagnostic> {
    compile_with_mode(bytes, ArithmeticMode::Default).map(|result| result.c)
}

pub fn compile_with_mode(bytes: &[u8], mode: ArithmeticMode) -> Result<Compilation, Diagnostic> {
    compile_with_source_name(bytes, mode, "<input>")
}

/// 実行時の診断に使うソース名を指定してコンパイルする。
pub fn compile_with_source_name(
    bytes: &[u8],
    mode: ArithmeticMode,
    source_name: &str,
) -> Result<Compilation, Diagnostic> {
    compile_with_options(
        bytes,
        source_name,
        &CompilationOptions {
            arithmetic_mode: mode,
            ..CompilationOptions::default()
        },
    )
}

/// ランタイム設定を生成Cへ埋め込んでコンパイルする。
pub fn compile_with_options(
    bytes: &[u8],
    source_name: &str,
    options: &CompilationOptions,
) -> Result<Compilation, Diagnostic> {
    compile_in(bytes, source_name, options, None)
}

/// 埋め込みのパスの基準になる、ソースファイルのディレクトリを指定してコンパイルする。
/// `base` が `None` の場合、埋め込みはコンパイルエラーとなる。
pub fn compile_in(
    bytes: &[u8],
    source_name: &str,
    options: &CompilationOptions,
    base: Option<&std::path::Path>,
) -> Result<Compilation, Diagnostic> {
    let (checked, warnings) = analyze_in(bytes, options, base)?;
    embed::assign_names(&checked.embeds);
    let embedded_files = checked
        .embeds
        .iter()
        .map(|file| EmbeddedFile {
            path: file.name().to_owned(),
            source: file.source.clone(),
            file: file.clone(),
        })
        .collect();
    Ok(Compilation {
        embedded_files,
        c: codegen::generate_with_parallel(
            &checked,
            source_name,
            options.symbol_pool_limit,
            options.arena,
            options.log_level,
            options.log_ignore,
            options.log_arena.then_some(options.arena_report),
            options.parallel,
        ),
        warnings,
    })
}

/// ソースを検査し、Cを生成せず警告を返す。
pub fn check_source(bytes: &[u8], mode: ArithmeticMode) -> Result<Vec<Warning>, Diagnostic> {
    check_source_with_options(
        bytes,
        &CompilationOptions {
            arithmetic_mode: mode,
            ..CompilationOptions::default()
        },
    )
}

pub fn check_source_with_options(
    bytes: &[u8],
    options: &CompilationOptions,
) -> Result<Vec<Warning>, Diagnostic> {
    check_source_in(bytes, options, None)
}

/// 埋め込みのパスの基準ディレクトリを指定して検査する。
pub fn check_source_in(
    bytes: &[u8],
    options: &CompilationOptions,
    base: Option<&std::path::Path>,
) -> Result<Vec<Warning>, Diagnostic> {
    analyze_in(bytes, options, base).map(|(_, warnings)| warnings)
}

#[cfg(test)]
fn analyze(
    bytes: &[u8],
    options: &CompilationOptions,
) -> Result<(check::CheckedProgram, Vec<Warning>), Diagnostic> {
    analyze_in(bytes, options, None)
}

fn analyze_in(
    bytes: &[u8],
    options: &CompilationOptions,
    base: Option<&std::path::Path>,
) -> Result<(check::CheckedProgram, Vec<Warning>), Diagnostic> {
    use diagnostics::TokenSource;
    let lexical_error = |mut error| {
        diagnostics::attach(bytes, Some(&mut error), &mut [], TokenSource::Unavailable);
        error
    };
    let source = lexer::source::normalize(bytes).map_err(lexical_error)?;
    let tokens = lexer::lex(&source).map_err(lexical_error)?;
    let program = parser::parse(&tokens).map_err(|mut error| {
        diagnostics::basic::explain(&mut error);
        diagnostics::attach(
            bytes,
            Some(&mut error),
            &mut [],
            TokenSource::Known(&tokens),
        );
        error
    })?;
    // ASTは必要な名前や値を所有する。正常入力に診断用の全トークン表を残さない。
    drop(tokens);
    drop(source);
    let mut result = (|| {
        let embeds = embed::resolve(&program.embeds, base, embed::LIMIT)?;
        let checked = check::check_with_embeds(&program, embeds)?;
        let warnings = warnings::collect(&checked, &program.allows, options)?;
        Ok((checked, warnings))
    })();
    if let Err(error) = &mut result {
        diagnostics::basic::explain(error);
        diagnostics::basic::call_declaration(&program, error);
        diagnostics::readonly::enrich(&program, error, bytes);
    }
    // 診断用の再走査と、検査が終わったASTの保持期間を重ねない。
    drop(program);
    match &mut result {
        Err(error) => diagnostics::attach(bytes, Some(error), &mut [], TokenSource::Rescan),
        Ok((_, warnings)) if !warnings.is_empty() => {
            diagnostics::attach(bytes, None, warnings, TokenSource::Rescan);
        }
        _ => {}
    }
    result
}

#[cfg(test)]
#[path = "../tests/support/integer_bounds.rs"]
mod integer_bounds;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn statement_storage_stays_within_budget() {
        // ポインタの情報でTypeが大きくなると、ポインタを使わない式や文も肥大化する。
        // 大きな入力の検査速度を落とさないよう、型と文の格納サイズを制限する。
        // トークンは入力全体の分を保持するため、補助情報で全要素を肥大化させない。
        assert!(std::mem::size_of::<lexer::Token<'_>>() <= 56);
        assert!(std::mem::size_of::<ast::Type>() <= 48);
        assert!(std::mem::size_of::<ast::Statement>() <= 200);
        assert!(std::mem::size_of::<check::ir::CheckedStatement>() <= 208);
    }

    #[test]
    fn accepts_comments_crlf_and_decimal_separators() {
        for source in [
            "// 前置き\nfn main() -> u8 { return 2_5_5 } // 後置き",
            "fn main(\r\n) -> u8 {\r\n\treturn 255\r\n}\r\n",
            "fn main() -> u8 { return 000255 }",
        ] {
            assert!(compile(source.as_bytes()).unwrap().contains("return 255;"));
        }
    }

    #[test]
    fn diagnoses_encoding_newlines_and_literal_bounds() {
        for (source, position, rule) in [
            (b"//\xff".as_slice(), (1, 3), "src.encoding"),
            (b"//\r".as_slice(), (1, 3), "src.newline"),
            (
                b"fn main() -> u8 {\n    return 256\n}".as_slice(),
                (2, 12),
                "lit.range",
            ),
            (
                b"fn main() -> u8 {\n    return 1__0\n}".as_slice(),
                (2, 12),
                "lit.integer",
            ),
            (
                b"fn main() -> u8 {\n    return 1_\n}".as_slice(),
                (2, 12),
                "lit.integer",
            ),
        ] {
            let error = compile(source).unwrap_err();
            assert_eq!(error.kind, ErrorKind::InvalidSource);
            assert_eq!((error.line, error.column), position);
            assert!(error.message.contains(rule), "{error}");
        }
    }

    #[test]
    fn validates_the_main_signature() {
        for (source, column, rule) in [
            ("fn main() -> i32 { return 0 }", 4, "prog.main"),
            ("fn main() -> void {}", 4, "prog.main"),
            ("fn main(value: u8) -> u8 { return value }", 4, "prog.main"),
            ("fn main() { return 0 }", 11, "fn.return-type"),
            ("fn main -> u8 { return 0 }", 9, "syntax.grammar"),
        ] {
            let error = compile(source.as_bytes()).unwrap_err();
            assert_eq!(error.kind, ErrorKind::InvalidSource, "{source}");
            assert_eq!((error.line, error.column), (1, column), "{source}");
            assert_eq!(error.rule(), rule, "{error}");
        }
        let error = compile(b"fn helper() -> u8 { return 0 }").unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidSource);
        assert!(error.message.contains("[prog.main]"));
    }

    #[test]
    fn rejects_return_without_a_value() {
        let error = compile(b"fn main() -> u8 { return\n7 }").unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidSource);
        assert!(error.message.contains("fn.return"));
    }

    #[test]
    fn does_not_accept_only_a_prefix_of_a_program() {
        for (source, kind) in [
            (
                "fn main() -> u8 { return 7 } fn other() -> void {}",
                ErrorKind::InvalidSource,
            ),
            (
                "fn main() -> u8 { return 7 } garbage",
                ErrorKind::InvalidSource,
            ),
        ] {
            assert_eq!(compile(source.as_bytes()).unwrap_err().kind, kind);
        }
    }
}
