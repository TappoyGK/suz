//! 1つのモジュールの `.sif` と `.suz` を、1つのソースとして検査する。
//!
//! `.sif` の本文の後に `.suz` の本文を続けたバイト列を作り、行番号を通しにして読む。
//! 検査の後、診断と警告の位置を、それぞれのファイルの位置へ戻す。
//!
//! 主な対象規則: `[module.files]`、`[module.sif-items]`、`[module.diagnostics]`。

pub mod bundled;
pub(crate) mod qualify;

use crate::diagnostics::{Presentation, SourceId, Span};
use crate::{Diagnostic, Warning};

/// エントリの `.suz`（分割フォルダでは最初の構成ファイル）の識別子。単一ファイルの入力と
/// 同じく0とする。ほかのファイルの識別子は、つないだ順に1から振る（[`ordered`]）。
pub const SUZ: SourceId = SourceId(0);

/// 1つのモジュールのファイル。
#[derive(Clone, Copy)]
pub struct ModuleFiles<'a> {
    /// エントリのモジュール名（拡張子を除いたファイル名）。自身の `use` の検査に使う。
    pub name: Option<&'a str>,
    /// エントリのモジュール。`.suz` 側は1つ以上の構成ファイルを持つ。
    pub entry: &'a Module,
    /// `use` でたどったエントリ以外のモジュール（[`load`] の結果）。`name` が `None` の入口
    /// （単一ファイルの検査・コンパイル）では、空なら検査の側で [`load`] する。`name` を
    /// 渡す呼び出し側は、[`load`] した結果を渡す。
    pub others: &'a [Module],
}

/// モジュールの `.sif` または `.suz` を構成する1つのファイル。
#[derive(Clone, Debug)]
pub struct Unit {
    /// 分割フォルダ（[module.dir]）の中のファイル名。単一ファイルなら `None`。
    pub file: Option<String>,
    pub bytes: Vec<u8>,
}

/// 1つのモジュール。ほかのモジュールの並びは論理パスのバイト列の辞書順（[module.diagnostics]）。
/// 構成ファイルの並びは、ファイル名のバイト列の辞書順（[module.dir-order-diagnostics]）。
#[derive(Clone, Debug, Default)]
pub struct Module {
    /// 論理パスの部分（`util/log` なら `["util", "log"]`）。接頭辞のあるモジュールは、
    /// 最初の部分に接頭辞を含む（`std:text/fmt` なら `["std:text", "fmt"]`）。
    pub path: Vec<String>,
    /// `.sif` の構成ファイル。`.sif` がなければ空。
    pub sif: Vec<Unit>,
    /// `.suz` の構成ファイル。`.suz` がなければ空。
    pub suz: Vec<Unit>,
    /// `suz:` のモジュールの `.sif` に宣言した関数の名前と、コンパイラの実装
    /// （[`bundled::Bundled::implementations`]）。
    pub implementations: Vec<(String, String)>,
}

impl Module {
    /// 単一ファイルのエントリ。
    pub fn single(name: Option<&str>, sif: Option<&[u8]>, suz: &[u8]) -> Self {
        let unit = |bytes: &[u8]| Unit {
            file: None,
            bytes: bytes.to_vec(),
        };
        Self {
            path: name.map(|name| vec![name.to_owned()]).unwrap_or_default(),
            sif: sif.map(unit).into_iter().collect(),
            suz: vec![unit(suz)],
            implementations: Vec::new(),
        }
    }
    pub fn logical_path(&self) -> String {
        self.path.join("/")
    }
    /// ファイルまたは分割フォルダのパス（表示用）。
    pub fn file(&self, base: &std::path::Path, extension: &str) -> std::path::PathBuf {
        module_path(base, &self.path, extension)
    }
}

/// 分割フォルダの誤り（[module.dir-filename]・[module.dir-empty]）。
#[derive(Clone, Debug)]
pub struct DirError {
    pub rule: &'static str,
    pub message: String,
}

impl DirError {
    fn new(rule: &'static str, message: String) -> Self {
        Self { rule, message }
    }
}

/// 見つけた構成ファイルの、フォルダの中の名前（単一ファイルなら `None`）とパス。
pub type Found = Vec<(Option<String>, std::path::PathBuf)>;

/// `base` からの相対パス `relative`（拡張子を含む）にある `.sif`・`.suz` を探す。
/// 綴りどおりのファイルなら1つの構成ファイル、綴りどおりのフォルダなら、その中の構成ファイルの
/// パスを、ファイル名のバイト列の辞書順で返す（[module.dir]・[module.dir-filename]）。
/// どちらもなければ `None`。
pub fn scan(
    base: &std::path::Path,
    relative: &str,
    extension: &str,
) -> Result<Option<Found>, DirError> {
    let located = DIRECTORIES
        .with_borrow_mut(|directories| crate::embed::locate(base, relative, directories));
    let Ok(path) = located else {
        return Ok(None);
    };
    // 起点が現在のディレクトリなら、表示を `./a.suz` ではなく `a.suz` にする。
    let path = path
        .strip_prefix(".")
        .map_or(path.clone(), std::path::Path::to_path_buf);
    scan_at(&path, extension)
}

/// パス `path` のファイルまたは分割フォルダの構成ファイル。エントリの入力に使う
/// （[module.dir-entry]）。
pub fn scan_at(path: &std::path::Path, extension: &str) -> Result<Option<Found>, DirError> {
    let path = path.to_path_buf();
    if path.is_file() {
        return Ok(Some(vec![(None, path)]));
    }
    if !path.is_dir() {
        return Ok(None);
    }
    let display = |name: &str| path.join(name).display().to_string();
    let entries = std::fs::read_dir(&path)
        .map_err(|e| DirError::new("module.files", format!("{}: {e}", path.display())))?;
    let mut files = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|e| DirError::new("module.files", format!("{}: {e}", path.display())))?;
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        // 隠し項目と、対象の拡張子でない項目は、リンク先を調べずに無視する。
        let suffix = format!(".{extension}");
        if bytes.starts_with(b".") || !bytes.ends_with(suffix.as_bytes()) {
            continue;
        }
        let file = entry.path();
        // 実際のサブフォルダは、名前によらず無視する。
        let metadata = std::fs::symlink_metadata(&file)
            .map_err(|e| DirError::new("module.files", format!("{}: {e}", file.display())))?;
        if metadata.is_dir() {
            continue;
        }
        let name = name.to_string_lossy().into_owned();
        let stem = &name[..name.len() - suffix.len()];
        if !crate::parser::is_value_spelling(stem) {
            return Err(DirError::new(
                "module.dir-filename",
                format!(
                    "invalid module file name '{}': file names must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores",
                    display(&name)
                ),
            ));
        }
        if metadata.file_type().is_symlink() {
            match std::fs::metadata(&file) {
                Ok(target) if target.is_file() => {}
                Ok(_) => {
                    return Err(DirError::new(
                        "module.dir-filename",
                        format!(
                            "{}: a symbolic link in a module folder must refer to a file",
                            display(&name)
                        ),
                    ));
                }
                // リンク切れと循環するリンク。OSの文面は環境で変わるので含めない。
                Err(_) => {
                    return Err(DirError::new(
                        "module.dir-filename",
                        format!("{}: the symbolic link cannot be resolved", display(&name)),
                    ));
                }
            }
        } else if !metadata.is_file() {
            return Err(DirError::new(
                "module.dir-filename",
                format!("{}: a module folder can contain only files", display(&name)),
            ));
        }
        files.push((Some(name), file));
    }
    if files.is_empty() {
        return Err(DirError::new(
            "module.dir-empty",
            format!("module folder {} has no .{extension} file", path.display()),
        ));
    }
    files.sort_by(|a, b| {
        a.0.as_deref()
            .map(str::as_bytes)
            .cmp(&b.0.as_deref().map(str::as_bytes))
    });
    Ok(Some(files))
}

/// [`scan`] で見つけた構成ファイルを読む。
pub fn read_units(
    base: &std::path::Path,
    relative: &str,
    extension: &str,
) -> Result<Vec<Unit>, DirError> {
    read_found(scan(base, relative, extension)?)
}

/// パス `path` のファイルまたは分割フォルダの構成ファイルを読む。なければ空。
pub fn read_units_at(path: &std::path::Path, extension: &str) -> Result<Vec<Unit>, DirError> {
    read_found(scan_at(path, extension)?)
}

fn read_found(found: Option<Found>) -> Result<Vec<Unit>, DirError> {
    let Some(files) = found else {
        return Ok(Vec::new());
    };
    files
        .into_iter()
        .map(|(file, path)| {
            std::fs::read(&path)
                .map(|bytes| Unit { file, bytes })
                .map_err(|e| DirError::new("module.files", format!("{}: {e}", path.display())))
        })
        .collect()
}

/// 論理パス `path` のモジュールのファイルの、`base` からの相対パス。
fn relative(path: &[String], extension: &str) -> String {
    format!("{}.{extension}", path.join("/"))
}

/// エントリのファイルから `use` をたどり、ビルド起点のディレクトリにあるモジュールと、
/// コンパイラの持つ `suz:`・`std:` のモジュールを読む（[module.files]・[module.namespaces]・
/// [module.whole-check]）。見つからないモジュール、読めない `use`、分割フォルダの誤りは飛ばす。
/// それらの誤りは、つないだソースの検査で `use` の位置に報告する。エントリ自身のモジュール
/// （`name`）は読まない。
pub fn load(entry: &[&[u8]], name: Option<&str>, base: &std::path::Path) -> Vec<Module> {
    load_from(entry, name, base, bundled::BUNDLED)
}

/// 同梱のモジュールの表を指定して [`load`] を行う。接頭辞のあるパスは `bundled` だけから
/// 探し、プロジェクトのファイルからは探さない。
pub fn load_from(
    entry: &[&[u8]],
    name: Option<&str>,
    base: &std::path::Path,
    bundled: &[bundled::Bundled],
) -> Vec<Module> {
    forget_directories();
    let mut found: std::collections::BTreeMap<Vec<String>, Module> = Default::default();
    let mut queue: Vec<Vec<String>> = entry.iter().flat_map(|bytes| leading_uses(bytes)).collect();
    while let Some(path) = queue.pop() {
        if found.contains_key(&path) || name.is_some_and(|name| path == [name]) {
            continue;
        }
        let module = if bundled::prefixed(&path) {
            let logical = path.join("/");
            let Some(bundle) = bundled.iter().find(|module| module.path == logical) else {
                continue;
            };
            Module {
                sif: bundle.sif.units(),
                suz: bundle.suz.units(),
                implementations: bundle
                    .implementations
                    .iter()
                    .map(|(name, body)| ((*name).to_owned(), (*body).to_owned()))
                    .collect(),
                path: path.clone(),
            }
        } else {
            let read = |extension| read_units(base, &relative(&path, extension), extension);
            let (Ok(sif), Ok(suz)) = (read("sif"), read("suz")) else {
                found.insert(
                    path.clone(),
                    Module {
                        path,
                        ..Default::default()
                    },
                );
                continue;
            };
            Module {
                sif,
                suz,
                implementations: Vec::new(),
                path: path.clone(),
            }
        };
        for unit in module.sif.iter().chain(&module.suz) {
            queue.extend(leading_uses(&unit.bytes));
        }
        found.insert(path, module);
    }
    let mut modules: Vec<Module> = found.into_values().collect();
    modules.sort_by_key(Module::logical_path);
    modules
}

/// つなぐ順の構成ファイル。ほかのモジュールを並びの順に置き、エントリを最後に置く。
/// 同じモジュールでは `.sif` を先に置く（[module.diagnostics]）。
pub struct Ordered<'a> {
    pub source: SourceId,
    pub module: &'a Module,
    pub unit: &'a Unit,
    pub sif: bool,
    pub entry: bool,
}

/// [`ModuleFiles`] の構成ファイルを、つなぐ順に並べ、識別子を振る。
pub fn ordered<'a>(files: &ModuleFiles<'a>) -> Vec<Ordered<'a>> {
    let mut result = Vec::new();
    let mut next = 1;
    let modules = files
        .others
        .iter()
        .map(|module| (module, false))
        .chain([(files.entry, true)]);
    for (module, entry) in modules {
        for (sif, units) in [(true, &module.sif), (false, &module.suz)] {
            for (index, unit) in units.iter().enumerate() {
                let source = if entry && !sif && index == 0 {
                    SUZ
                } else {
                    next += 1;
                    SourceId(next - 1)
                };
                result.push(Ordered {
                    source,
                    module,
                    unit,
                    sif,
                    entry,
                });
            }
        }
    }
    result
}

/// 構成ファイルの表示名。エントリは、`.suz` の名前 `source_name` の拡張子を変えて作る。
/// ほかのモジュールは、起点からの相対パスとする（[module.diagnostics]）。
pub fn display_name(item: &Ordered<'_>, source_name: &str) -> String {
    let extension = if item.sif { "sif" } else { "suz" };
    let mut path = if item.entry {
        let path = std::path::Path::new(source_name);
        if item.unit.file.is_none() && !item.sif {
            path.to_path_buf()
        } else {
            path.with_extension(extension)
        }
    } else {
        item.module.file(std::path::Path::new("."), extension)
    };
    if let Some(file) = &item.unit.file {
        path.push(file);
    }
    path.display().to_string()
}

/// 診断の表示に使う、識別子の順のファイル名と本文。
pub fn sources<'a>(files: &ModuleFiles<'a>, source_name: &str) -> Vec<(String, &'a [u8])> {
    let mut items: Vec<_> = ordered(files)
        .into_iter()
        .map(|item| {
            (
                item.source.0,
                display_name(&item, source_name),
                item.unit.bytes.as_slice(),
            )
        })
        .collect();
    items.sort_by_key(|item| item.0);
    items
        .into_iter()
        .map(|(_, name, bytes)| (name, bytes))
        .collect()
}

/// ファイルの先頭の `use` のパス。読めない `use` は飛ばす（誤りは、つないだソースの検査で
/// 報告する）。`use` は宣言より前の行にしか書けないので（[module.use-syntax]）、先頭の空行・
/// コメント・`use` の行だけを字句解析し、ファイルの全体は読まない。
pub(crate) fn leading_uses(bytes: &[u8]) -> Vec<Vec<String>> {
    let mut end = 0;
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let text = line.trim_ascii_start();
        let blank = text.is_empty() || text.starts_with(b"//");
        let declaration = text
            .strip_prefix(b"use")
            .is_some_and(|rest| rest.first().is_some_and(u8::is_ascii_whitespace));
        if !blank && !declaration {
            break;
        }
        end += line.len();
    }
    let Ok(source) = crate::lexer::source::normalize(&bytes[..end]) else {
        return Vec::new();
    };
    let Ok(tokens) = crate::lexer::lex(&source) else {
        return Vec::new();
    };
    crate::parser::leading_uses(&tokens)
        .map(|uses| uses.into_iter().map(|d| d.key).collect())
        .unwrap_or_default()
}

/// ほかのモジュールの宣言の内部名で、モジュールと名前を区切る文字。利用者は書けない。
pub(crate) const QUALIFIER: char = '\u{2024}';

/// 内部名から、モジュールの修飾と、エントリの名前を隠す印を除いた名前。
pub(crate) fn local_name(name: &str) -> &str {
    // `extern` の項目のファイル内の名前（`番号\u{2027}名前`）も、名前だけにする。
    name.rsplit_once([QUALIFIER, qualify::FILE_LOCAL])
        .map_or(name, |(_, name)| name)
        .trim_start_matches(qualify::HIDDEN)
}

/// 型の内部名から、型引数の中も含めて、モジュールの修飾と印を除いた名前
/// （`lib․Box[lib․Item]` は `Box[Item]`）。実行時の表示と、文字列からの変換で照合する型名に使う。
pub(crate) fn type_name(name: &str) -> String {
    let mut result = String::with_capacity(name.len());
    // `result` の中の、今読んでいる名前の始まり。
    let mut start = 0;
    for c in name.chars() {
        match c {
            // 修飾の前は、モジュールの論理パスか、`extern` の項目のファイルの番号。
            QUALIFIER | qualify::FILE_LOCAL => result.truncate(start),
            qualify::HIDDEN => {}
            _ => {
                result.push(c);
                // 論理パスと名前に使う文字以外は、名前の区切り。
                if !(c.is_alphanumeric() || matches!(c, '_' | '/' | ':')) {
                    start = result.len();
                }
            }
        }
    }
    result
}

/// ファイルの最後の、閉じていないトップレベルの宣言が `sealed` で始まる場合の [sealed.decl]。
/// `sealed` の次が `struct` でなければその次の字句（ファイルの終わりでは `at`、改行を挟む場合は
/// `sealed` の直後）、`.suz` の
/// `sealed struct` なら `sealed` を主位置にする。`.sif` の `sealed struct` は、ほかの宣言と
/// 同じく閉じていない宣言とする。
fn sealed_end(
    body: &[&crate::lexer::Token<'_>],
    at: crate::ast::Location,
    sif: bool,
) -> Option<Diagnostic> {
    use crate::ErrorKind;
    use crate::lexer::Kind;
    let mut depth = 0isize;
    let mut sealed = None;
    for (index, token) in body.iter().enumerate() {
        match token.kind {
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol(")" | "]") => depth -= 1,
            // 本体を閉じた宣言は終わっている。
            Kind::Symbol("}") => {
                depth -= 1;
                if depth == 0 {
                    sealed = None;
                }
            }
            Kind::Keyword("sealed") if depth == 0 && sealed.is_none() => sealed = Some(index),
            _ => {}
        }
    }
    let index = sealed?;
    let location = |token: &crate::lexer::Token<'_>| crate::ast::Location {
        line: token.line,
        column: token.column,
    };
    let sealed_token = body[index];
    match body.get(index + 1) {
        // `sealed` と `struct` の間の改行は、`sealed` の直後を主位置にする。
        Some(next) if next.line != sealed_token.line => Some(
            crate::ast::Location {
                line: sealed_token.line,
                column: sealed_token.column + "sealed".len(),
            }
            .error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "sealed.decl",
                    "sealed must be followed by a struct declaration"
                ),
            ),
        ),
        Some(next) if next.kind != Kind::Keyword("struct") => Some(location(next).error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "sealed.decl",
                "sealed must be followed by a struct declaration"
            ),
        )),
        None => Some(at.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "sealed.decl",
                "sealed must be followed by a struct declaration"
            ),
        )),
        Some(_) if !sif => Some(location(body[index]).error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "sealed.decl",
                "a sealed struct must be declared in a .sif file"
            ),
        )),
        Some(_) => None,
    }
}

/// 最後のファイル以外が、そのファイルの中で宣言を閉じていることを確かめる（[module.files]）。
/// つないだソースでは、次のファイルの先頭が前のファイルの宣言の続きとして読めてしまう。
/// 括弧が閉じていない、続きを待つ記号で終わる、宣言の前の要求・契約で終わるファイルは、
/// そのファイルの末尾を主位置とする構文の誤りにする。
pub(crate) fn file_ends(
    tokens: &[crate::lexer::Token<'_>],
    layout: &Layout,
) -> Result<(), Diagnostic> {
    use crate::ErrorKind;
    use crate::lexer::Kind;
    let Some((_, files)) = layout.files.split_last() else {
        return Ok(());
    };
    for file in files {
        let start = tokens.partition_point(|token| token.line < file.first);
        let end = tokens.partition_point(|token| token.line <= file.last);
        let body: Vec<_> = tokens[start..end]
            .iter()
            .filter(|token| !token.kind.is_newline())
            .collect();
        let Some(last) = body.last() else {
            continue;
        };
        let at = crate::ast::Location {
            line: last.line,
            column: last.column + (last.span.end - last.span.start),
        };
        let depth = body.iter().fold(0isize, |depth, token| match token.kind {
            Kind::Symbol("{" | "(" | "[") => depth + 1,
            Kind::Symbol("}" | ")" | "]") => depth - 1,
            _ => depth,
        });
        let line_start = body
            .iter()
            .position(|token| token.line == last.line)
            .map(|index| body[index].kind);
        // 最後の行が `@` で始まれば、宣言の前の要求・契約で終わっている。
        let decorator = (line_start == Some(Kind::Symbol("@"))).then(|| {
            if body
                .iter()
                .rev()
                .take_while(|token| token.line == last.line)
                .any(|token| token.kind == Kind::Keyword("needs"))
            {
                crate::diagnostic!(
                    "generic.needs",
                    "a requirement must precede its declaration"
                )
            } else {
                crate::diagnostic!("contract.decl", "a contract must precede its declaration")
            }
        });
        // `]` の直後の `?` は、配列型の nil 許容の印（`.[u8]?`）で、宣言を終えられる。
        let nilable_array = last.kind == Kind::Symbol("?")
            && body.len() >= 2
            && body[body.len() - 2].kind == Kind::Symbol("]");
        let open = depth > 0
            // 値のキーワード（`fix B: bool = true` など）は、宣言を終えられる。
            || matches!(last.kind, Kind::Keyword(word)
                if !matches!(word, "true" | "false" | "nan" | "inf" | "nil"))
            || (matches!(last.kind, Kind::Symbol(symbol) if !matches!(symbol, ")" | "]" | "}"))
                && !nilable_array);
        // 閉じていない最後の宣言が `sealed` で始まれば、構文解析が1つのファイルで報告する
        // [sealed.decl] と同じ違反・位置にする（エントリとモジュールのファイルで同じ結果）。
        if open
            && decorator.is_none()
            && let Some(error) = sealed_end(&body, at, file.sif)
        {
            return Err(error);
        }
        let error = decorator.or_else(|| {
            open.then(|| {
                crate::diagnostic!(
                    "syntax.grammar",
                    "the declaration is not closed before the end of this file"
                )
            })
        });
        if let Some(message) = error {
            return Err(at.error(ErrorKind::InvalidSource, message));
        }
    }
    Ok(())
}

/// ファイルごとの、`use` したモジュールの鍵から参照名への表（[module.use-scope]）。
pub(crate) type Aliases = std::collections::BTreeMap<Vec<String>, String>;

/// 文面の内部名を、`module` のファイルから見た書き方へ直す（[module.qualified]）。同じ
/// モジュールの宣言は修飾なし、ほかのモジュールの宣言は、そのファイルの `use` の参照名で
/// 修飾した形にする。参照名のないモジュールは論理パスで修飾し、その綴りがそのファイルの参照名と
/// 重なれば `./` を付ける。参照できない名前の印は除く。
fn relative_text(text: &mut String, module: &[String], aliases: Option<&Aliases>) {
    if !text.contains([QUALIFIER, qualify::HIDDEN, qualify::FILE_LOCAL]) {
        return;
    }
    let mut result = String::with_capacity(text.len());
    // `result` の中の、今読んでいる名前の始まり。
    let mut start = 0;
    for c in text.chars() {
        match c {
            QUALIFIER => {
                let path = result.split_off(start);
                let key: Vec<String> = path.split('/').map(str::to_owned).collect();
                if key != module {
                    match aliases.and_then(|aliases| aliases.get(&key)) {
                        Some(alias) => result.push_str(alias),
                        None => {
                            // 論理パスが、そのファイルのほかのモジュールの参照名と同じ綴りなら、
                            // `./` を付けて区別する（[module.diagnostics]）。
                            if aliases.is_some_and(|aliases| aliases.values().any(|a| *a == path)) {
                                result.push_str("./");
                            }
                            result.push_str(&path);
                        }
                    }
                    result.push('.');
                }
                start = result.len();
            }
            qualify::HIDDEN => {}
            // `extern` の項目のファイル内の名前（`番号` と印）は、名前だけにする。
            qualify::FILE_LOCAL => result.truncate(start),
            _ => {
                result.push(c);
                // 論理パスと名前に使う文字以外は、名前の区切り。
                if !(c.is_alphanumeric() || matches!(c, '_' | '/' | ':')) {
                    start = result.len();
                }
            }
        }
    }
    *text = result;
}

/// 診断の文面・ラベル・助言の内部名を、診断の位置のファイルから見た書き方へ直す。
/// 位置はつないだソースの行。関連診断は、それぞれの位置のファイルで直す。
pub(crate) fn relative_names(error: &mut Diagnostic, layout: &Layout, aliases: &[Aliases]) {
    let index = layout.index(error.line);
    let module = index.map_or(&[][..], |index| layout.files[index].module.as_slice());
    let own = index.and_then(|index| aliases.get(index));
    relative_text(error.message.text_mut(), module, own);
    if let Some(presentation) = &mut error.presentation {
        if let Some(label) = &mut presentation.primary {
            relative_text(&mut label.text, module, own);
        }
        for help in &mut presentation.helps {
            relative_text(&mut help.message, module, own);
            for edit in &mut help.edits {
                relative_text(&mut edit.replacement, module, own);
            }
        }
    }
    for note in &mut error.related {
        relative_names(note, layout, aliases);
    }
}

/// 警告の文面と関連診断を、[`relative_names`] と同じく直す。
pub(crate) fn relative_warning(warning: &mut Warning, layout: &Layout, aliases: &[Aliases]) {
    let index = layout.index(warning.line);
    let module = index.map_or(&[][..], |index| layout.files[index].module.as_slice());
    relative_text(
        &mut warning.message,
        module,
        index.and_then(|index| aliases.get(index)),
    );
    for note in &mut warning.related {
        relative_names(note, layout, aliases);
    }
}

/// 文面の内部名を、利用者が書く綴り（`util/math.Pair`）へ直す。参照できない名前の印は除く。
pub(crate) fn display_names(text: &mut String) {
    if text.contains([QUALIFIER, qualify::HIDDEN, qualify::FILE_LOCAL]) {
        *text = text.replace(QUALIFIER, ".").replace(qualify::HIDDEN, "");
        // `extern` の項目のファイル内の名前は、ファイルの番号と印を除く。
        while let Some(at) = text.find(qualify::FILE_LOCAL) {
            let start = text[..at]
                .rfind(|c: char| !c.is_ascii_digit())
                .map_or(0, |i| i + 1);
            text.replace_range(start..at + qualify::FILE_LOCAL.len_utf8(), "");
        }
    }
}

/// つないだソースのファイルの配置。構文解析と検査が、行からファイルとモジュールを引く。
/// 空の配置は、単一ファイルのエントリ（`.sif` なし）を表す。
#[derive(Clone, Default, Debug)]
pub(crate) struct Layout {
    pub files: Vec<FileSpan>,
    /// `use` のパスの起点のディレクトリ（[module.files]）。
    pub base: Option<std::path::PathBuf>,
    /// `suz:` のモジュールの関数の、コンパイラの実装（[module.namespaces]）。
    /// モジュールの論理パスの部分と関数の名前から、生成Cの関数の本体を引く。
    pub implementations: std::collections::BTreeMap<(Vec<String>, String), std::rc::Rc<str>>,
}

/// 1つのファイルの行の範囲（通しの行、両端を含む）と所属。
#[derive(Clone, Debug)]
pub(crate) struct FileSpan {
    pub first: usize,
    pub last: usize,
    pub sif: bool,
    /// 所属するモジュールの論理パス。エントリは、名前が分かれば `[名前]`、なければ空。
    pub module: Vec<String>,
    pub entry: bool,
    /// 分割フォルダの中の構成ファイルか（[module.dir]）。
    pub folder: bool,
}

impl Layout {
    /// 行を含むファイルの番号。
    pub fn index(&self, line: usize) -> Option<usize> {
        // ファイルは行の順に並ぶ。
        let index = self.files.partition_point(|file| file.last < line);
        self.files
            .get(index)
            .is_some_and(|file| line >= file.first)
            .then_some(index)
    }
    pub fn at(&self, line: usize) -> Option<&FileSpan> {
        self.index(line).map(|index| &self.files[index])
    }
    pub fn in_sif(&self, line: usize) -> bool {
        self.at(line).is_some_and(|file| file.sif)
    }
    /// 埋め込みのパスを、起点からのパスにする。ほかのモジュールのファイルに書いたパスは、
    /// そのファイルのあるディレクトリを基準にする（[embed.path]）。
    pub fn embed_path(&self, line: usize, path: &str) -> String {
        match self.at(line) {
            // 分割フォルダの構成ファイルは、そのフォルダ（`audio/synth.suz/`）を基準にする。
            Some(file) if file.folder && !file.module.is_empty() => {
                let extension = if file.sif { "sif" } else { "suz" };
                format!("{}.{extension}/{path}", file.module.join("/"))
            }
            Some(file) if !file.entry && file.module.len() > 1 => {
                let directory = &file.module[..file.module.len() - 1];
                format!("{}/{path}", directory.join("/"))
            }
            _ => path.to_owned(),
        }
    }
    /// 行を含むファイルと同じモジュールの、すべてのファイルの行の範囲（[sealed.self-module]）。
    /// 範囲は行の順に並べ、続いている範囲はまとめる。空の配置では、単一ファイルの全体。
    pub fn module_lines(&self, line: usize) -> std::rc::Rc<[(usize, usize)]> {
        let Some(home) = self.at(line) else {
            return [(1, usize::MAX)].into();
        };
        let mut ranges: Vec<(usize, usize)> = self
            .files
            .iter()
            .filter(|file| file.entry == home.entry && file.module == home.module)
            .map(|file| (file.first, file.last))
            .collect();
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (first, last) in ranges {
            match merged.last_mut() {
                Some(previous) if first <= previous.1.saturating_add(1) => {
                    previous.1 = previous.1.max(last);
                }
                _ => merged.push((first, last)),
            }
        }
        merged.into()
    }
    /// 行を含むファイルのモジュールを表す鍵（エントリか、モジュールのパス）。
    pub fn module_key(&self, line: usize) -> Option<(bool, &[String])> {
        self.at(line)
            .map(|file| (file.entry, file.module.as_slice()))
    }
    /// 行がエントリのモジュールにあるか。空の配置ではすべてエントリ。
    pub fn in_entry(&self, line: usize) -> bool {
        self.at(line).is_none_or(|file| file.entry)
    }
    /// 行が、コンパイラの持つ `suz:`・`std:` のモジュールのファイルにあるか。
    pub fn in_bundled(&self, line: usize) -> bool {
        self.at(line)
            .is_some_and(|file| !file.entry && bundled::prefixed(&file.module))
    }
}

/// つないだソースの1つのファイルの範囲。
#[derive(Clone)]
pub(crate) struct Part {
    pub source: SourceId,
    /// 表示名（[`display_name`] に渡す前の形）。
    pub(crate) unit: Option<String>,
    pub module: Vec<String>,
    pub entry: bool,
    /// このファイルより前の行数。ファイルの1行目は通しの `start_line + 1` 行目。
    pub start_line: usize,
    pub lines: usize,
    start_byte: usize,
    pub sif: bool,
}

/// 複数のファイルをつないだソース。各ファイルの本文は改行で終わるように補う。
pub(crate) struct Joined {
    pub bytes: Vec<u8>,
    pub parts: Vec<Part>,
    /// `bytes` の改行の数。つなぐたびに全体を数え直さない。
    newlines: usize,
    implementations: std::collections::BTreeMap<(Vec<String>, String), std::rc::Rc<str>>,
}

impl Joined {
    pub(crate) fn new(files: ModuleFiles<'_>) -> Self {
        let mut joined = Self {
            newlines: 0,
            bytes: Vec::new(),
            parts: Vec::new(),
            implementations: Default::default(),
        };
        for module in files.others {
            for (name, body) in &module.implementations {
                joined
                    .implementations
                    .insert((module.path.clone(), name.clone()), body.as_str().into());
            }
        }
        for item in ordered(&files) {
            joined.push(
                item.source,
                &item.unit.bytes,
                item.sif,
                &item.module.path,
                item.entry,
            );
            joined.parts.last_mut().unwrap().unit = item.unit.file.clone();
        }
        joined
    }

    /// 各ファイルの行の範囲と表示名（[`display_name`]）。
    pub(crate) fn file_names(&self, source_name: &str) -> Vec<(usize, usize, String)> {
        self.parts
            .iter()
            .map(|part| {
                let module = Module {
                    path: part.module.clone(),
                    ..Default::default()
                };
                let unit = Unit {
                    file: part.unit.clone(),
                    bytes: Vec::new(),
                };
                let item = Ordered {
                    source: part.source,
                    module: &module,
                    unit: &unit,
                    sif: part.sif,
                    entry: part.entry,
                };
                (
                    part.start_line + 1,
                    part.start_line.saturating_add(part.lines),
                    display_name(&item, source_name),
                )
            })
            .collect()
    }

    pub(crate) fn layout(&self) -> Layout {
        Layout {
            base: None,
            implementations: self.implementations.clone(),
            files: self
                .parts
                .iter()
                .map(|part| FileSpan {
                    first: part.start_line + 1,
                    last: part.start_line.saturating_add(part.lines),
                    sif: part.sif,
                    module: part.module.clone(),
                    entry: part.entry,
                    folder: part.unit.is_some(),
                })
                .collect(),
        }
    }

    /// ファイルを後ろへつなぐ。最後のファイル以外は、改行で終わるように補う。
    pub(crate) fn push(
        &mut self,
        source: SourceId,
        bytes: &[u8],
        sif: bool,
        module: &[String],
        entry: bool,
    ) {
        if !self.bytes.is_empty() && self.bytes.last() != Some(&b'\n') {
            self.bytes.push(b'\n');
            self.newlines += 1;
        }
        let start_line = self.newlines;
        self.newlines += bytes.iter().filter(|byte| **byte == b'\n').count();
        if let Some(last) = self.parts.last_mut() {
            last.lines = start_line - last.start_line;
        }
        let start_byte = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        self.parts.push(Part {
            source,
            unit: None,
            module: module.to_vec(),
            entry,
            start_line,
            lines: usize::MAX - start_line,
            start_byte,
            sif,
        });
    }

    fn single(&self) -> bool {
        self.parts.len() == 1 && self.parts[0].source == SUZ
    }

    /// 通しの行を、ファイルとそのファイルの行へ戻す。
    fn file_line(&self, line: usize) -> (SourceId, usize) {
        // ファイルは `start_line` の昇順に並ぶ。`line` を含みうるのは、`start_line` が
        // `line` より前の最後のファイルだけである。
        let index = self.parts.partition_point(|part| part.start_line < line);
        match index
            .checked_sub(1)
            .map(|index| &self.parts[index])
            .filter(|part| line - part.start_line <= part.lines)
        {
            Some(part) => (part.source, line - part.start_line),
            None => (SUZ, line),
        }
    }

    fn span(&self, span: &mut Span) {
        if span.file != SUZ {
            return;
        }
        // ファイルは `start_byte` の昇順に並ぶ。
        let index = self
            .parts
            .partition_point(|part| part.start_byte <= span.range.start);
        if let Some(part) = index.checked_sub(1).map(|index| &self.parts[index]) {
            span.file = part.source;
            span.range = span.range.start - part.start_byte..span.range.end - part.start_byte;
        }
    }

    fn presentation(&self, presentation: &mut Option<Box<Presentation>>, line: usize) -> usize {
        let (file, line) = self.file_line(line);
        // 表示情報のない診断は、エントリのファイルの位置として表示される。位置のファイルを補う。
        // ファイルのない表示情報は、位置なしの診断なので変えない。
        let presentation = presentation.get_or_insert_with(|| {
            Box::new(Presentation {
                file: Some(SUZ),
                ..Default::default()
            })
        });
        if presentation.file == Some(SUZ) {
            presentation.file = Some(file);
        }
        if let Some(label) = &mut presentation.primary {
            self.span(&mut label.span);
        }
        for help in &mut presentation.helps {
            for edit in &mut help.edits {
                self.span(&mut edit.span);
            }
        }
        line
    }

    /// 診断と、その関連診断の位置を、それぞれのファイルへ戻す。
    pub(crate) fn diagnostic(&self, error: &mut Diagnostic) {
        if self.single() {
            return;
        }
        display_names(error.message.text_mut());
        if error.line != 0 {
            error.line = self.presentation(&mut error.presentation, error.line);
        }
        for note in &mut error.related {
            self.diagnostic(note);
        }
    }

    pub(crate) fn warning(&self, warning: &mut Warning) {
        if self.single() {
            return;
        }
        display_names(&mut warning.message);
        if warning.line != 0 {
            warning.line = self.presentation(&mut warning.presentation, warning.line);
        }
        for note in &mut warning.related {
            self.diagnostic(note);
        }
    }
}

thread_local! {
    /// 1回のビルドで読んだディレクトリの項目名。同じディレクトリを読み直さない。
    static DIRECTORIES: std::cell::RefCell<crate::embed::Directories> = Default::default();
}

/// 読んだディレクトリの項目名を忘れる。ビルドを始めるときに呼び、前のビルドの後に
/// 変わったディレクトリを読み直す。
pub(crate) fn forget_directories() {
    DIRECTORIES.with_borrow_mut(std::collections::BTreeMap::clear);
}

/// `use` のパスのファイル。接頭辞のないパスは、ビルド起点のディレクトリからの相対パス
/// （[module.files]）。
fn module_path(base: &std::path::Path, path: &[String], extension: &str) -> std::path::PathBuf {
    // 起点が現在のディレクトリなら、表示を `./a.sif` ではなく `a.sif` にする。
    let mut file = if base == std::path::Path::new(".") {
        std::path::PathBuf::new()
    } else {
        base.to_path_buf()
    };
    for part in path {
        file.push(part);
    }
    file.set_extension(extension);
    file
}

/// すべてのファイルの `use` を解決する（[module.files]・[module.namespaces]・
/// [module.use-unique]・[module.use-cycle]）。接頭辞のあるパスは、読み込んだ同梱の
/// モジュールを指すことを確かめ、接頭辞のないパスは、起点のディレクトリのファイルを確かめる。
/// `.sif` 同士の循環は、`.sif` の `use` から、ほかのモジュールの `.sif` の先頭の `use` を
/// たどって調べる。
pub(crate) fn resolve(
    uses: &[crate::ast::UseDeclaration],
    layout: &Layout,
) -> Result<(), Diagnostic> {
    let base = layout.base.as_deref();
    use crate::ErrorKind;
    let mut cycles = Cycles::default();
    // 読んだ `.sif` の `use` は、ファイルを読み直さずに使う。同梱のモジュールの `.sif` は、
    // ディレクトリにない。
    for declaration in uses {
        if let Some(file) = layout.at(declaration.location.line)
            && file.sif
        {
            cycles
                .uses
                .entry(file.module.clone())
                .or_default()
                .push(declaration.key.clone());
        }
    }
    let loaded: std::collections::BTreeSet<&[String]> = layout
        .files
        .iter()
        .map(|file| file.module.as_slice())
        .collect();
    // ファイルとフォルダを確かめ終えたモジュール。同じモジュールの `use` が多くても、
    // フォルダの走査は1回にする。
    let mut checked: std::collections::BTreeSet<&[String]> = Default::default();
    for declaration in uses {
        let at = declaration.path_location;
        if declaration.namespace.is_some() {
            if !loaded.contains(declaration.key.as_slice()) {
                return Err(at.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.namespaces",
                        "module '{}' is not bundled with this compiler",
                        declaration.logical_path()
                    ),
                ));
            }
        } else if checked.insert(declaration.key.as_slice()) {
            let Some(base) = base else {
                return Err(at.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.files",
                        "use requires the directory of the source file"
                    ),
                ));
            };
            let sif = module_path(base, &declaration.path, "sif");
            let suz = module_path(base, &declaration.path, "suz");
            // 分割フォルダの誤りは、そのモジュールを `use` した位置に報告する（[module.dir]）。
            let found = |extension| {
                scan(base, &relative(&declaration.path, extension), extension).map_err(|error| {
                    at.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(error.rule, "{}", error.message),
                    )
                })
            };
            let (sif_found, suz_found) = (found("sif")?, found("suz")?);
            if sif_found.is_none() && suz_found.is_none() {
                return Err(at.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.files",
                        "module '{}' not found: expected {} or {}",
                        declaration.logical_path(),
                        sif.display(),
                        suz.display()
                    ),
                ));
            }
        }
        if let Some(file) = layout.at(declaration.location.line)
            && file.sif
            && let Some(cycle) = sif_cycle(base, &file.module, &declaration.key, &mut cycles)
        {
            return Err(at.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.use-cycle",
                    "use cycle between .sif files: {}",
                    cycle.join(" -> ")
                ),
            ));
        }
    }
    Ok(())
}

/// `.sif` の `use` の循環の検査で、1回の検査の中で共有する状態。
#[derive(Default)]
struct Cycles {
    /// たどり終えて、循環がないと分かったモジュール。
    done: std::collections::BTreeSet<Vec<String>>,
    /// `.sif` の、先頭の `use` の先のモジュール。
    uses: std::collections::BTreeMap<Vec<String>, Vec<Vec<String>>>,
}

impl Cycles {
    fn sif_uses(&mut self, base: Option<&std::path::Path>, module: &[String]) -> &[Vec<String>] {
        self.uses.entry(module.to_vec()).or_insert_with(|| {
            // 同梱のモジュールは、ディレクトリから探さない（[module.namespaces]）。
            let Some(base) = base.filter(|_| !bundled::prefixed(module)) else {
                return Vec::new();
            };
            // 分割フォルダの `.sif` は、すべての構成ファイルの `use` を合わせる（[module.dir-cycle]）。
            let units = read_units(base, &relative(module, "sif"), "sif").unwrap_or_default();
            let mut paths = Vec::new();
            for unit in units {
                paths.extend(leading_uses(&unit.bytes));
            }
            paths
        })
    }
}

/// `owner` の `.sif` の `use` の先 `start` から `.sif` の `use` をたどり、循環があれば
/// その経路を返す。同じ `.sif` は1回の検査の中で1回だけ読み、1回だけたどる。
fn sif_cycle(
    base: Option<&std::path::Path>,
    owner: &[String],
    start: &[String],
    cycles: &mut Cycles,
) -> Option<Vec<String>> {
    fn visit(
        base: Option<&std::path::Path>,
        module: &[String],
        stack: &mut Vec<Vec<String>>,
        cycles: &mut Cycles,
    ) -> Option<Vec<String>> {
        if let Some(position) = stack.iter().position(|m| m.as_slice() == module) {
            let mut cycle: Vec<String> = stack[position..].iter().map(|m| m.join("/")).collect();
            cycle.push(module.join("/"));
            return Some(cycle);
        }
        if cycles.done.contains(module) {
            return None;
        }
        let next = cycles.sif_uses(base, module).to_vec();
        stack.push(module.to_vec());
        for path in &next {
            if let Some(cycle) = visit(base, path, stack, cycles) {
                return Some(cycle);
            }
        }
        stack.pop();
        cycles.done.insert(module.to_vec());
        None
    }
    let mut stack: Vec<Vec<String>> = Vec::new();
    if !owner.is_empty() {
        stack.push(owner.to_vec());
    }
    visit(base, start, &mut stack, cycles)
}
