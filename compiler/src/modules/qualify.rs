//! ほかのモジュールの宣言を、トークンの段階で内部名へ付け替える（[module.qualified]）。
//!
//! エントリ以外のモジュール M のトップレベルの宣言 `X` は、内部名 `m/パス\u{2024}X` にする。
//! M のファイルの修飾のない `X` と、`use` の参照名を使った `別名.X` を、この内部名へ置き換える。
//! エントリの宣言は付け替えない。エントリ以外のファイルで、M が宣言せずエントリが宣言した
//! 名前は、参照できない名前へ付け替え、見つからない名前として報告させる。

use super::{FileSpan, Layout, QUALIFIER};
use crate::lexer::{Kind, Token};
use crate::{Diagnostic, ErrorKind, ast::Location};
use std::collections::{BTreeMap, BTreeSet};

/// 参照できない名前の印。エントリの名前を、ほかのモジュールから見えなくする。
pub(crate) const HIDDEN: char = '\u{2025}';

/// 公開宣言でない修飾名を置き換える、どこでも宣言されない名前。
const MISSING: &str = "\u{2025}";

/// 公開宣言でない修飾名の違反。置き換えた名前の位置で後の段階のエラーが出たら、
/// その位置の違反をこの診断に差し替える（[module.qualified]）。
#[derive(Debug, Default)]
pub(crate) struct Pending(
    Vec<((usize, usize), Diagnostic)>,
    /// 読めないモジュールを指す修飾名を置き換えた位置。
    pub(crate) std::collections::BTreeSet<(usize, usize)>,
    /// ファイルごとの、`use` の参照名。診断の名前の表示に使う（[module.qualified]）。
    pub(crate) Vec<super::Aliases>,
);

impl Pending {
    /// `error` が置き換えた名前の位置のエラーなら、修飾名の違反に差し替える。
    pub(crate) fn replace(&self, error: &mut Diagnostic) {
        if let Some((_, pending)) = self
            .0
            .iter()
            .find(|(at, _)| *at == (error.line, error.column))
        {
            *error = pending.clone();
        }
    }
    /// 後の段階がどの名前も報告しなかったときの、最初の違反。
    pub(crate) fn first(&self) -> Option<Diagnostic> {
        self.0.first().map(|(_, error)| error.clone())
    }
}

/// 1つのモジュールの宣言。
#[derive(Default, Debug)]
struct Declarations {
    /// 元の名前から内部名と、公開（`.sif` にある）か。
    names: BTreeMap<String, (String, bool)>,
}

/// 付け替えに使う名前の表。トークンはこの表の文字列を借りる。
#[derive(Default, Debug)]
pub(crate) struct Names {
    modules: BTreeMap<Vec<String>, Declarations>,
    entry: BTreeSet<String>,
    hidden: BTreeMap<String, String>,
    /// `extern` ブロックの項目の名前から、それを書いたファイルの番号ごとの内部名と、ほかの
    /// ファイルから参照できない名前（[module.dir-file-local]）。
    externs: BTreeMap<String, (BTreeMap<usize, String>, String)>,
    /// `extern` の項目の名前のトークンの位置と、`as` を補うか（C名がSuz名を兼ねる場合）。
    extern_names: BTreeMap<(usize, usize), bool>,
}

/// `extern` の項目のファイル内の名前の印。表示では、この印までを除く。
pub(crate) const FILE_LOCAL: char = '\u{2027}';

/// `extern` の項目。名前、名前のトークンの行・列、`as` を補うか。
struct ExternItem<'s> {
    name: &'s str,
    line: usize,
    column: usize,
    alias: bool,
}

/// `extern` ブロックの項目（関数と構造体）の、Suzでの名前と行を集める。
fn extern_items<'s>(tokens: &[Token<'s>]) -> Vec<ExternItem<'s>> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if tokens[index].kind != Kind::Keyword("extern") || !is_top_level_start(tokens, index) {
            index += 1;
            continue;
        }
        // ブロックの `{` から対応する `}` までの、深さ1の `fn`・`struct` を読む。
        let mut depth = 0usize;
        index += 1;
        while index < tokens.len() {
            match tokens[index].kind {
                Kind::Symbol("{" | "(" | "[") => depth += 1,
                Kind::Symbol("}" | ")" | "]") => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                Kind::Keyword("fn" | "struct") if depth == 1 => {
                    let name = |at: usize| match tokens.get(at).map(|t| t.kind) {
                        Some(Kind::Ident(name) | Kind::TypeName(name)) => Some(name),
                        _ => None,
                    };
                    let alias = matches!(
                        tokens.get(index + 2).map(|t| t.kind),
                        Some(Kind::Keyword("as"))
                    );
                    let at = if alias { index + 3 } else { index + 1 };
                    if let Some(name) = name(at) {
                        found.push(ExternItem {
                            name,
                            line: tokens[at].line,
                            column: tokens[at].column,
                            alias: !alias,
                        });
                    }
                }
                _ => {}
            }
            index += 1;
        }
    }
    found
}

fn is_top_level_start(tokens: &[Token<'_>], index: usize) -> bool {
    index == 0 || tokens[index - 1].kind.is_newline()
}

/// トップレベルの宣言の名前と、その位置の行を集める。`extern` ブロックの関数と構造体は、
/// Suzの名前（`as` の後の名前。なければCの名前）を集める。メソッドは含めない。
fn declarations<'s>(tokens: &[Token<'s>]) -> Vec<(&'s str, usize)> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    // `extern "ヘッダー" {` の `{` を待っているか、そのブロックの中か。
    let mut extern_pending = false;
    let mut in_extern = false;
    let name = |at: usize| match tokens.get(at).map(|t| t.kind) {
        Some(Kind::Ident(name) | Kind::TypeName(name)) => Some(name),
        _ => None,
    };
    for index in 0..tokens.len() {
        match tokens[index].kind {
            Kind::Symbol("{") if depth == 0 && extern_pending => {
                extern_pending = false;
                in_extern = true;
                depth += 1;
                continue;
            }
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol("}" | ")" | "]") => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    in_extern = false;
                }
            }
            _ => {}
        }
        if in_extern && depth == 1 {
            // 項目の `fn`・`struct`。戻り値型の中の `fn` は、項目の始まりではない。
            let item = match tokens[index].kind {
                Kind::Keyword("struct") => true,
                Kind::Keyword("fn") => !matches!(
                    index.checked_sub(1).map(|at| tokens[at].kind),
                    Some(Kind::Symbol("->") | Kind::Keyword("static" | "interrupt"))
                ),
                _ => false,
            };
            if item {
                // `fn C名 as Suz名`・`struct タグ as Suz名`。別名がなければ、Cの名前がSuzの名前。
                let aliased = matches!(
                    tokens.get(index + 2).map(|t| t.kind),
                    Some(Kind::Keyword("as"))
                );
                // `extern` の項目は、書いたファイルの中だけの名前で、モジュールの宣言ではない
                // （[module.dir-file-local]。`collect` がファイルごとの内部名を作る）。
                let _ = name(if aliased { index + 3 } else { index + 1 });
            }
            continue;
        }
        if depth != 0 || !is_top_level_start(tokens, index) {
            continue;
        }
        if tokens[index].kind == Kind::Keyword("extern") {
            extern_pending = true;
            continue;
        }
        let mut cursor = index;
        while matches!(
            tokens[cursor].kind,
            Kind::Keyword("impl" | "interrupt" | "sealed")
        ) {
            cursor += 1;
        }
        let declared = match tokens[cursor].kind {
            Kind::Keyword("fn") => {
                // `fn 型.メソッド` は型の名前の付け替えで足りる。
                if matches!(
                    tokens.get(cursor + 2).map(|t| t.kind),
                    Some(Kind::Symbol("." | "#"))
                ) {
                    None
                } else {
                    name(cursor + 1)
                }
            }
            Kind::Keyword(
                "fix" | "var" | "struct" | "enum" | "error" | "range" | "fnshape" | "needs",
            ) => name(cursor + 1),
            _ => None,
        };
        if let Some(declared) = declared {
            found.push((declared, tokens[cursor].line));
        }
    }
    found
}

/// 宣言の名前を集め、内部名を作る。
pub(crate) fn collect(tokens: &[Token<'_>], layout: &Layout) -> Names {
    let mut names = Names::default();
    for (name, line) in declarations(tokens) {
        let Some(file) = layout.at(line) else {
            continue;
        };
        if file.entry {
            names.entry.insert(name.to_owned());
            // エントリの宣言は付け替えないので、修飾名は元の名前へ置き換える。
            let entry = names
                .modules
                .entry(file.module.clone())
                .or_default()
                .names
                .entry(name.to_owned())
                .or_insert((name.to_owned(), false));
            entry.1 |= file.sif;
            continue;
        }
        let internal = format!("{}{QUALIFIER}{name}", file.module.join("/"));
        let entry = names
            .modules
            .entry(file.module.clone())
            .or_default()
            .names
            .entry(name.to_owned())
            .or_insert((internal, false));
        entry.1 |= file.sif;
    }
    for name in &names.entry {
        names.hidden.insert(name.clone(), format!("{HIDDEN}{name}"));
    }
    // ファイルが1つなら、`extern` の項目の名前を付け替えない。
    if layout.files.len() > 1 {
        // 共有の宣言と同じ名前の `extern` は、最初の `extern` があるファイルのものを、すべて
        // 付け替えずに残す（同じファイルの中の重複は [decl.duplicate] で報告する）。ほかの
        // ファイルの `extern` はファイルごとの名前にし、`extern` どうしを重複にしない
        // （[ffi.duplicate]）。
        let mut bare = BTreeMap::new();
        for item in extern_items(tokens) {
            let Some(file) = layout.index(item.line) else {
                continue;
            };
            let name = item.name;
            // 書いたファイルからは、同じモジュールの共有の宣言も見える。同じ名前の宣言があれば
            // 付け替えず、[decl.duplicate] で報告する（[ffi.duplicate]・[module.dir-file-local]）。
            let shared = names
                .modules
                .get(&layout.files[file].module)
                .is_some_and(|module| module.names.contains_key(name));
            if shared
                && *bare
                    .entry((layout.files[file].module.clone(), name.to_owned()))
                    .or_insert(file)
                    == file
            {
                continue;
            }
            names
                .externs
                .entry(name.to_owned())
                .or_insert_with(|| (BTreeMap::new(), format!("{HIDDEN}{name}")))
                .0
                .insert(file, format!("{file}{FILE_LOCAL}{name}"));
            names
                .extern_names
                .insert((item.line, item.column), item.alias);
        }
    }
    names
}

/// ファイルの先頭の `use` の参照名から、モジュールの論理パスを引く表（[module.use-scope]）。
fn uses<'s>(
    tokens: &[Token<'s>],
    file: &FileSpan,
) -> BTreeMap<&'s str, crate::ast::UseDeclaration> {
    let mut found = BTreeMap::new();
    let mut index = tokens.partition_point(|token| token.line < file.first);
    while index < tokens.len() && tokens[index].line <= file.last {
        let token = &tokens[index];
        if token.kind.is_newline() {
            index += 1;
            continue;
        }
        if token.kind != Kind::Keyword("use") {
            break;
        }
        let mut cursor = index + 1;
        let mut path = Vec::new();
        let mut alias = None;
        let mut namespace = None;
        let at = |token: &Token<'_>| Location {
            line: token.line,
            column: token.column,
        };
        let location = at(token);
        let path_location = tokens.get(index + 1).map_or(location, at);
        while let Some(token) = tokens.get(cursor) {
            match token.kind {
                Kind::Keyword("as") => {
                    if let Some(Kind::Ident(name)) = tokens.get(cursor + 1).map(|t| t.kind) {
                        alias = Some(name);
                    }
                    cursor += 2;
                    break;
                }
                Kind::Ident(text) | Kind::Keyword(text) | Kind::TypeName(text) => {
                    path.push(text.to_owned());
                }
                Kind::Symbol(":") => namespace = path.pop(),
                Kind::Symbol("/") => {}
                _ => break,
            }
            cursor += 1;
        }
        let name = alias.or_else(
            || match tokens.get(cursor.saturating_sub(1)).map(|t| t.kind) {
                Some(Kind::Ident(text) | Kind::Keyword(text) | Kind::TypeName(text)) => Some(text),
                _ => None,
            },
        );
        if let Some(name) = name {
            found.insert(
                name,
                crate::ast::UseDeclaration {
                    key: crate::ast::UseDeclaration::module_key(namespace.as_deref(), &path),
                    namespace,
                    path,
                    alias: alias.map(str::to_owned),
                    location,
                    path_location,
                    name_location: path_location,
                },
            );
        }
        while index < tokens.len() && !tokens[index].kind.is_newline() {
            index += 1;
        }
    }
    found
}

fn renamed<'s>(kind: Kind<'s>, name: &'s str) -> Kind<'s> {
    match kind {
        Kind::TypeName(_) => Kind::TypeName(name),
        _ => Kind::Ident(name),
    }
}

/// トークン列の名前を付け替える。`file_of` は行からファイルを引く。
fn rewrite<'s>(
    tokens: &mut Vec<Token<'s>>,
    layout: &Layout,
    names: &'s Names,
    file_uses: &[BTreeMap<&'s str, crate::ast::UseDeclaration>],
    loaded: &BTreeSet<&Vec<String>>,
    pending: &mut Pending,
) {
    let old = std::mem::take(tokens);
    let mut index = 0;
    // 開いている括弧。`名前:` がフィールド名か（`{` の直下か）を見分ける。
    let mut brackets: Vec<&str> = Vec::new();
    while index < old.len() {
        let token = &old[index];
        match token.kind {
            Kind::Symbol(open @ ("{" | "(" | "[")) => brackets.push(open),
            Kind::Symbol("}" | ")" | "]") => {
                brackets.pop();
            }
            _ => {}
        }
        // `use` の行のパスと参照名は、宣言の名前ではないので付け替えない。
        if token.kind == Kind::Keyword("use") && is_top_level_start(&old, index) {
            while index < old.len() && !old[index].kind.is_newline() {
                tokens.push(old[index].clone());
                index += 1;
            }
            continue;
        }
        let after_dot = index > 0 && matches!(old[index - 1].kind, Kind::Symbol("."));
        // `@interrupt_safe` などの `@` の後の語は、宣言の名前ではない。
        let after_at = index > 0 && matches!(old[index - 1].kind, Kind::Symbol("@"));
        let (Kind::Ident(name) | Kind::TypeName(name)) = token.kind else {
            tokens.push(token.clone());
            index += 1;
            continue;
        };
        if after_at {
            tokens.push(token.clone());
            index += 1;
            continue;
        }
        let Some(file_index) = layout.index(token.line) else {
            tokens.push(token.clone());
            index += 1;
            continue;
        };
        let file = &layout.files[file_index];
        // 修飾名 `別名.X`。
        if !after_dot
            && let Kind::Ident(alias) = token.kind
            && let Some(declaration) = file_uses[file_index].get(alias)
            && matches!(old.get(index + 1).map(|t| t.kind), Some(Kind::Symbol(".")))
            && let Some(target) = old.get(index + 2)
            && let Kind::Ident(member) | Kind::TypeName(member) = target.kind
        {
            // 修飾名は、内部名か、どこでも宣言されない名前の1つのトークンにまとめる。
            let missing = |pending: Option<&mut Pending>| {
                if let Some(pending) = pending {
                    let error = Location {
                        line: target.line,
                        column: target.column,
                    }
                    .error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "module.qualified",
                            "module '{}' has no public declaration '{member}'",
                            declaration.logical_path()
                        ),
                    );
                    pending.0.push(((token.line, token.column), error));
                }
                Token {
                    kind: renamed(target.kind, MISSING),
                    line: token.line,
                    column: token.column,
                    span: token.span.start..target.span.end,
                }
            };
            // 読めなかったモジュールの修飾名は、その `use` の解決の誤り（[module.files]・
            // [module.namespaces]）として、`use` の検査で報告する。
            let unreadable = !loaded.contains(&declaration.key);
            if unreadable {
                pending.1.insert((token.line, token.column));
            }
            let replacement = match names.modules.get(&declaration.key) {
                _ if unreadable => missing(None),
                Some(module) => match module.names.get(member) {
                    Some((internal, true)) => Token {
                        kind: renamed(target.kind, internal),
                        line: token.line,
                        column: token.column,
                        span: token.span.start..target.span.end,
                    },
                    _ => missing(Some(pending)),
                },
                None => missing(Some(pending)),
            };
            tokens.push(replacement);
            index += 3;
            continue;
        }
        // 構造体の宣言・構造体リテラル・`with` のフィールド名（`{` の直下の `名前:`）は、
        // 宣言の名前ではないので付け替えない。仮引数（`(` の直下）と、`[` の中の束縛・式は、
        // 本体の中の同じ名前と同じに付け替える。
        let field_name = matches!(token.kind, Kind::Ident(_))
            && matches!(old.get(index + 1).map(|t| t.kind), Some(Kind::Symbol(":")))
            && brackets.last() == Some(&"{")
            && !(index > 0
                && matches!(
                    old[index - 1].kind,
                    Kind::Keyword("fix" | "var" | "range" | "enum")
                ));
        // `extern` の項目は、それを書いたファイルの中だけで使える（[module.dir-file-local]）。
        // ほかのファイルからの参照は、参照できない名前へ付け替え、見つからない名前とする。
        let externs = !names.externs.is_empty();
        let own = externs
            && if file.entry {
                names.entry.contains(name)
            } else {
                names
                    .modules
                    .get(&file.module)
                    .is_some_and(|m| m.names.contains_key(name))
            };
        // 書いたファイルの中では、ファイルごとの内部名にする。ほかのファイルの同じ名前の項目と
        // 衝突させない。C名を兼ねる名前には `as 内部名` を補い、C名を変えない。
        if externs
            && let Some(&alias) = names.extern_names.get(&(token.line, token.column))
            && let Some(internal) = names
                .externs
                .get(name)
                .and_then(|(files, _)| files.get(&file_index))
        {
            if alias {
                tokens.push(token.clone());
                tokens.push(Token {
                    kind: Kind::Keyword("as"),
                    ..token.clone()
                });
            }
            tokens.push(Token {
                kind: renamed(token.kind, internal),
                ..token.clone()
            });
            index += 1;
            continue;
        }
        if externs
            && !after_dot
            && !field_name
            && !own
            && let Some((files, hidden)) = names.externs.get(name)
        {
            let replacement = files.get(&file_index).unwrap_or(hidden);
            tokens.push(Token {
                kind: renamed(token.kind, replacement),
                ..token.clone()
            });
            index += 1;
            continue;
        }
        if !file.entry && !after_dot && !field_name {
            let own = names
                .modules
                .get(&file.module)
                .and_then(|m| m.names.get(name));
            let replacement = match own {
                Some((internal, _)) => Some(internal.as_str()),
                None => names.hidden.get(name).map(String::as_str),
            };
            if let Some(replacement) = replacement {
                tokens.push(Token {
                    kind: renamed(token.kind, replacement),
                    ..token.clone()
                });
                index += 1;
                continue;
            }
        }
        tokens.push(token.clone());
        index += 1;
    }
}

/// つないだソースのトークンの名前を付け替える。エントリだけのソースでは、修飾名だけを置き換える。
pub(crate) fn apply<'s>(
    tokens: &mut crate::lexer::source::Lexed<'s>,
    layout: &Layout,
    names: &'s Names,
) -> Pending {
    let mut pending = Pending::default();
    let file_uses: Vec<_> = layout.files.iter().map(|file| uses(tokens, file)).collect();
    pending.2 = file_uses
        .iter()
        .map(|uses| {
            uses.iter()
                .map(|(name, declaration)| (declaration.key.clone(), (*name).to_owned()))
                .collect()
        })
        .collect();
    if file_uses.iter().all(BTreeMap::is_empty)
        && layout.files.iter().all(|file| file.entry)
        && (names.externs.is_empty() || layout.files.len() <= 1)
    {
        return pending;
    }
    let loaded: BTreeSet<_> = layout.files.iter().map(|file| &file.module).collect();
    for list in tokens.token_lists_mut() {
        rewrite(list, layout, names, &file_uses, &loaded, &mut pending);
    }
    pending
}
