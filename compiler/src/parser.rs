//! 字句解析済みトークンからASTを作る。宣言を収集し、文・式・型注釈の構文を解析する。
//!
//! 利用元: [`crate::analyze_in`]。
//! 主な対象規則: `[const.decl]`、`[decl.location]`、`[decl.top-level]`、`[fn.return]`、`[for.range]`、`[prog.main]`。

mod allows;
mod arena;
mod array_diagnostics;
mod arrays;
mod branches;
mod closures;
mod declarations;
mod diagnostic_help;
mod enums;
mod errors;
mod expressions;
#[cfg(test)]
pub(crate) use expressions::decimal_digits;
pub(crate) mod ffi;
pub(crate) use ffi::numeric_type as numeric_c_type;
mod function_types;
mod functions;
mod generics;
mod local_names;
mod logs;
mod modules;
pub(crate) mod names;
mod need_groups;
pub(crate) mod nesting;
mod ranges;
mod recovery;
mod statements;
pub(crate) mod structs;

use crate::{
    Diagnostic, ErrorKind,
    ast::{Location, Program, TopLevelBinding, Type},
    lexer::{Kind, Token},
};

enum FixedToken {
    Keyword(&'static str),
    Symbol(&'static str),
}

type NameIndex = std::rc::Rc<std::collections::BTreeMap<String, usize>>;

/// 同段階・同位置の宣言違反を、仕様の優先表の順で選ぶ。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DeclarationPriority {
    Name,
    Duplicate,
    Void,
    GenericParameters,
    Main,
    Other,
}

/// 回復可能な構文違反と宣言違反を分け、未検査の型を意味検査へ渡さない。
#[derive(Clone, Default)]
struct ParseFailures {
    declarations: std::rc::Rc<std::cell::RefCell<Option<(DeclarationPriority, Diagnostic)>>>,
    syntax: std::rc::Rc<std::cell::RefCell<Option<Diagnostic>>>,
    skipped: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<usize, usize>>>,
    invalid_types: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, bool>>>,
    declaration_abort: std::rc::Rc<std::cell::Cell<bool>>,
    /// `use` のモジュールの解決の違反（段階4）。宣言の違反とは別に持つ。
    resolution: std::rc::Rc<std::cell::RefCell<Option<Diagnostic>>>,
}

impl ParseFailures {
    fn record(&self, error: Diagnostic) {
        let priority = match error.rule() {
            rule if rule.starts_with("name.") => DeclarationPriority::Name,
            "type.void" => DeclarationPriority::Void,
            "generic.parameters" => DeclarationPriority::GenericParameters,
            "prog.main" => DeclarationPriority::Main,
            _ => DeclarationPriority::Other,
        };
        self.record_ranked(error, priority);
    }

    /// 同じ規則IDの別条件（列挙子の重複と個数超過等）も、発見順から切り離す。
    fn record_ranked(&self, error: Diagnostic, priority: DeclarationPriority) {
        let mut first = self.declarations.borrow_mut();
        if first.as_ref().is_none_or(|(old_priority, old)| {
            (error.line, error.column, priority) < (old.line, old.column, *old_priority)
        }) {
            *first = Some((priority, error));
        }
    }

    fn record_syntax(&self, error: Diagnostic) {
        let mut first = self.syntax.borrow_mut();
        if first
            .as_ref()
            .is_none_or(|old| (error.line, error.column) < (old.line, old.column))
        {
            *first = Some(error);
        }
    }
}

struct Parser<'a, 's> {
    /// つないだソースのファイルの配置（[module.sif-items]）。
    layout: std::rc::Rc<crate::modules::Layout>,
    failures: ParseFailures,
    applications: crate::ast::generics::Applications,
    type_parameters: Vec<crate::ast::generics::TypeParameter>,
    pending_needs: Vec<(usize, usize)>,
    pending_contracts: Vec<(usize, usize)>,
    in_ensures: bool,
    need_groups: std::rc::Rc<need_groups::Groups>,
    generic_functions: std::rc::Rc<std::collections::BTreeSet<String>>,
    /// 次に読む型の全体に `typeof(式)` を書けるか。局所変数の型注釈・変換先・戻り値型だけで立てる。
    typeof_allowed: bool,
    /// 次に読む型に `interrupt fn Shape` を書けるか。extern関数の仮引数だけで立てる（[interrupt.pass]）。
    interrupt_type_allowed: bool,
    /// 次に読む型が、Suzの構造体のフィールドの型全体か（[atomic.type]）。
    atomic_type_allowed: bool,
    /// 仮引数の型に、Cから受け取るデータポインタ `*T`・`*const T`・`*void`（`?` 付きを含む）を書けるか。
    /// `interrupt fn` の宣言と `fnshape` の仮引数を読む間だけ立てる（[interrupt.pointer]）。
    c_data_allowed: bool,
    /// `match type` のパターンを読んでいる間は真。スコープにない型引数名を新しい束縛として登録する。
    type_pattern: bool,
    /// 宣言の `@needs K: index` を持つ型引数の添字。配列の添字の型の次元に書ける（[generic.needs-index]）。
    index_parameters: Vec<usize>,
    /// `match type` の `.[E; K]` で束縛し、添字の型である事実を持つ型引数の添字。
    index_bindings: Vec<usize>,
    allows: Vec<crate::warnings::AllowScope>,
    tokens: &'a [Token<'s>],
    fragments: &'a crate::lexer::source::Fragments<'s>,
    templates: &'a crate::lexer::source::Templates<'s>,
    enums: &'a [crate::ast::EnumDeclaration],
    enum_names: NameIndex,
    ranges: &'a [crate::ast::RangeDeclaration],
    range_names: NameIndex,
    structs: &'a [crate::ast::StructDeclaration],
    struct_names: NameIndex,
    fnshapes: &'a [crate::ast::FnShapeDeclaration],
    fnshape_names: NameIndex,
    restricted_condition: bool,
    cursor: usize,
    in_value: bool,
    statement_start: Option<Location>,
    depth: usize,
    limit_location: Option<Location>,
}

impl<'a, 's> Parser<'a, 's> {
    fn check_name(&self, shape: names::Shape, name: &str, location: Location) {
        if let Err(error) = names::check(shape, name, location) {
            self.failures.record(error);
        }
        // `c_array(p, n)` は変換の被演算子に書く組み込みの形なので、宣言の名前にできない。
        if name == "c_array" {
            self.failures.record(location.error(
                crate::ErrorKind::InvalidSource,
                crate::diagnostic!("src.ident", "expected a non-reserved identifier"),
            ));
        }
    }

    /// [src.ident] キーワードと組み込み型名を、名前を書く位置に書いた違反。
    /// 宣言の種類によらず、その名前のトークンを主位置とする構文の違反にする。
    fn reserved_name(&self, what: &str) -> Option<Diagnostic> {
        match self.token().kind {
            Kind::Keyword(word) | Kind::TypeName(word) => Some(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "src.ident",
                    "'{word}' is reserved and cannot be used as a {what}"
                ),
            )),
            _ => None,
        }
    }

    /// 現在のトークンが `.sif` の本文にあるか（[module.sif-items]）。
    fn in_sif(&self) -> bool {
        self.layout.in_sif(self.token().line)
    }

    fn token(&self) -> &'a Token<'s> {
        &self.tokens[self.cursor]
    }

    /// 現在から `offset` 個先のトークンの種類。末尾を越えればNone。
    fn peek_kind(&self, offset: usize) -> Option<Kind<'s>> {
        self.tokens
            .get(self.cursor + offset)
            .map(|token| token.kind)
    }

    fn location(&self) -> Location {
        Location {
            line: self.token().line,
            column: self.token().column,
        }
    }

    fn error(&self, kind: ErrorKind, message: crate::DiagnosticMessage) -> Diagnostic {
        // 有効な範囲演算子はforのヘッダーで消費する。それ以外で解析に失敗した場合は、
        // トークンの欠落ではなく、使用場所の制約を報告する。
        let message = if kind == ErrorKind::InvalidSource
            && matches!(self.token().kind, Kind::Symbol("..<" | "..="))
        {
            crate::diagnostic!("for.range", "range notation is only allowed in for or rev")
        } else {
            message
        };
        self.location().error(kind, message)
    }

    fn expect(&mut self, expected: FixedToken) -> Result<(), Diagnostic> {
        let (kind, text) = match expected {
            FixedToken::Keyword(text) => (Kind::Keyword(text), text),
            FixedToken::Symbol(text) => (Kind::Symbol(text), text),
        };
        if self.token().kind != kind {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("syntax.grammar", "expected '{text}'"),
            ));
        }
        self.cursor += 1;
        Ok(())
    }

    fn newlines(&mut self) {
        while self.token().kind.is_newline() {
            self.cursor += 1;
        }
    }

    fn top_level_binding(&mut self) -> Result<TopLevelBinding, Diagnostic> {
        let start = self.location();
        self.cursor += 1;
        let location = self.location();
        let name = match self.token().kind {
            Kind::Ident(name) => name.to_owned(),
            _ => {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "src.ident",
                        "expected a non-reserved top-level binding name"
                    ),
                ));
            }
        };
        self.check_name(names::Shape::TopLevelBinding, &name, location);
        self.cursor += 1;
        let annotation = if self.token().kind == Kind::Symbol(":") {
            self.cursor += 1;
            let ty = self.stored_type()?;
            if ty == Type::Void {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("type.void", "bindings cannot have type void"),
                ));
            }
            Some(ty)
        } else {
            None
        };
        if self.token().kind != Kind::Symbol("=") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.decl", "a top-level binding requires an initializer"),
            ));
        }
        self.cursor += 1;
        let initializer = self.expression()?;
        self.allow_clause(start, allows::expression_contains_block(&initializer))?;
        Ok(TopLevelBinding {
            name,
            location,
            annotation,
            initializer,
        })
    }
}

pub(crate) use modules::leading_uses;
pub(crate) use names::is_value_spelling;

/// 単一ファイルのソースを読む。テストから使う。
#[cfg(test)]
pub(crate) fn parse(tokens: &crate::lexer::source::Lexed<'_>) -> Result<Program, Diagnostic> {
    parse_module(tokens, &Default::default(), &Default::default())
}

/// 複数のファイルをつないだソースを、ファイルの配置 `layout` に従って読む。
/// `unreadable` は、読めないモジュールを指す修飾名を置き換えた位置。その位置の宣言の段階の
/// 違反は、その `use` の解決の違反として報告する（[module.qualified]）。
pub(crate) fn parse_module(
    tokens: &crate::lexer::source::Lexed<'_>,
    layout: &crate::modules::Layout,
    unreadable: &std::collections::BTreeSet<(usize, usize)>,
) -> Result<Program, Diagnostic> {
    let failures = ParseFailures::default();
    let program = match parse_program(tokens, failures.clone(), layout) {
        Ok(program) => Some(program),
        Err(error) => {
            if error.rule() == "src.nesting-limit" {
                return Err(error);
            }
            failures.record_syntax(error);
            None
        }
    };
    if let Some(error) = failures.syntax.borrow_mut().take() {
        return Err(error);
    }
    let resolution = failures.resolution.borrow_mut().take();
    if let Some((_, error)) = failures.declarations.borrow_mut().take() {
        return Err(match resolution {
            Some(resolution) if unreadable.contains(&(error.line, error.column)) => resolution,
            _ => error,
        });
    }
    let mut program = program.expect("a failed parse records a diagnostic");
    program.resolution = resolution;
    Ok(program)
}

fn parse_program(
    tokens: &crate::lexer::source::Lexed<'_>,
    failures: ParseFailures,
    layout: &crate::modules::Layout,
) -> Result<Program, Diagnostic> {
    let need_groups = need_groups::collect(tokens, failures.clone())?;
    let (enums, enum_names) = enums::collect(tokens, failures.clone())?;
    let (ranges, range_names, range_embeds) =
        ranges::collect(tokens, &enums, &enum_names, failures.clone(), layout)?;
    let mut fnshapes = function_types::headers(tokens, failures.clone())?;
    let fnshape_names = function_types::name_index(&fnshapes);
    let applications = crate::ast::generics::Applications::default();
    // 値域の上下限は先に解析するため、そこに書いた埋め込みを引き継ぐ。
    applications.borrow_mut().embeds = range_embeds;
    for (id, declaration) in fnshapes.iter_mut().enumerate() {
        if declaration.type_parameters.is_empty() {
            declaration.plain_application = Some(applications.borrow_mut().intern(
                crate::ast::generics::Application {
                    declaration: id,
                    arguments: Vec::new(),
                },
            ));
        }
    }
    let (mut structs, struct_names) = structs::collect(
        tokens,
        &enums,
        &enum_names,
        &ranges,
        &range_names,
        &fnshapes,
        &fnshape_names,
        applications.clone(),
        need_groups.clone(),
        failures.clone(),
        layout,
    )?;
    // 範囲はモジュールごとに1回だけ作り、同じモジュールの構造体で共有する。
    let mut module_lines = std::collections::BTreeMap::new();
    for declaration in &mut structs {
        if declaration.sealed.is_some() {
            let line = declaration.location.line;
            let lines = module_lines
                .entry(layout.module_key(line))
                .or_insert_with(|| layout.module_lines(line))
                .clone();
            declaration.sealed = Some(crate::ast::Sealed(lines));
        }
    }
    let function_types = function_types::resolve(
        tokens,
        &enums,
        &enum_names,
        &ranges,
        &range_names,
        &mut structs,
        &struct_names,
        &mut fnshapes,
        &fnshape_names,
        applications.clone(),
        need_groups.clone(),
        failures.clone(),
    )?;
    let mut p = Parser {
        failures: failures.clone(),
        need_groups: need_groups.clone(),
        applications: applications.clone(),
        type_parameters: Vec::new(),
        pending_needs: Vec::new(),
        pending_contracts: Vec::new(),
        in_ensures: false,
        generic_functions: std::rc::Rc::new(generics::function_names(tokens)),
        typeof_allowed: false,
        interrupt_type_allowed: false,
        atomic_type_allowed: false,
        c_data_allowed: false,
        type_pattern: false,
        index_parameters: Vec::new(),
        index_bindings: Vec::new(),
        allows: Vec::new(),
        enums: &enums,
        enum_names,
        ranges: &ranges,
        range_names,
        structs: &structs,
        struct_names,
        fnshapes: &fnshapes,
        fnshape_names,
        restricted_condition: false,
        tokens,
        fragments: &tokens.fragments,
        templates: &tokens.templates,
        cursor: 0,
        in_value: false,
        statement_start: None,
        depth: 0,
        limit_location: None,
        layout: std::rc::Rc::new(layout.clone()),
    };
    let groups = p.validate_need_groups()?;
    let mut externs = Vec::new();
    let mut bindings = Vec::new();
    let mut functions = Vec::new();
    let mut main = false;
    p.newlines();
    // `use` は、それを書いたファイルのすべての宣言より前に置く（[module.use-syntax]）。
    // `.sif` と `.suz` をつないだソースでは、ファイルごとに宣言が始まったかを覚える。
    let mut uses = Vec::new();
    let mut declared = vec![false; layout.files.len().max(1)];
    while p.token().kind != Kind::End {
        let file = layout.index(p.token().line).unwrap_or(0);
        if p.token().kind == Kind::Keyword("use") && !declared[file] {
            uses.push(p.use_declaration()?);
            // `use audio/synth.sif`・`as x.y` の `.` は、修飾名ではなく `use` の形の誤り。
            if p.token().kind == Kind::Symbol(".") {
                return Err(p.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.use-syntax",
                        "a use path and its alias cannot contain '.'; write the module path without the extension"
                    ),
                ));
            }
            if !matches!(p.token().kind, Kind::Newline | Kind::BlankLine | Kind::End) {
                return Err(p.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "src.statement-end",
                        "declarations must be separated by a newline"
                    ),
                ));
            }
            p.newlines();
            continue;
        }
        declared[file] = true;
        // `.sif` に書けるのは公開宣言だけ（[module.sif-items]）。
        if p.in_sif()
            && let Kind::Keyword(keyword @ ("var" | "extern" | "impl")) = p.token().kind
        {
            return Err(p.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.sif-items",
                    "{keyword} declarations are not allowed in a .sif file"
                ),
            ));
        }
        if p.skip_rejected_declaration() {
            p.pending_needs.clear();
            p.pending_contracts.clear();
            p.newlines();
            continue;
        }
        if !p.pending_needs.is_empty()
            && !matches!(
                p.token().kind,
                Kind::Symbol("@")
                    | Kind::Keyword("fn" | "impl" | "arena" | "struct" | "sealed" | "fnshape")
            )
        {
            return Err(p.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.needs",
                    "requirements must precede a generic declaration"
                ),
            ));
        }
        if !p.pending_contracts.is_empty()
            && !matches!(
                p.token().kind,
                Kind::Symbol("@") | Kind::Keyword("fn" | "impl" | "interrupt")
            )
        {
            return Err(p.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "contract.decl",
                    "@expects and @ensures must precede a function or method declaration"
                ),
            ));
        }
        match p.token().kind {
            Kind::Symbol("@") => {
                p.collect_need()?;
                continue;
            }
            Kind::Keyword("needs") => {
                let id = p.need_groups.starts[&p.cursor];
                p.cursor = p.need_groups.declarations[id].end;
            }
            Kind::Keyword("extern") => externs.extend(p.extern_block()?),
            Kind::Keyword("fix") => bindings.push(p.top_level_binding()?),
            Kind::Keyword("fnshape") => {
                p.pending_needs.clear();
                let id = fnshapes
                    .binary_search_by_key(&p.cursor, |d| d.start)
                    .unwrap();
                p.cursor = fnshapes[id].end;
            }
            Kind::Keyword("sealed") => {
                // `sealed` は `.sif` の構造体の宣言だけに付く（[sealed.decl]）。
                if p.peek_kind(1) != Some(Kind::Keyword("struct")) {
                    // `sealed` の後で改行する形は、次が `struct` かによらず、`sealed` の直後を
                    // 主位置にする。後ろの空白・行コメントは含めない。
                    let sealed = p.location();
                    p.cursor += 1;
                    if p.location().line != sealed.line || p.token().kind.is_newline() {
                        return Err(crate::ast::Location {
                            line: sealed.line,
                            column: sealed.column + "sealed".len(),
                        }
                        .error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "sealed.decl",
                                "sealed must be followed by a struct declaration"
                            ),
                        ));
                    }
                    return Err(p.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "sealed.decl",
                            "sealed must be followed by a struct declaration"
                        ),
                    ));
                }
                if !p.in_sif() {
                    return Err(p.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "sealed.decl",
                            "a sealed struct must be declared in a .sif file"
                        ),
                    ));
                }
                p.cursor += 1;
                continue;
            }
            Kind::Keyword("struct") => {
                // 構造体の要求は前方宣言の収集時に、その型引数のスコープで解析済み。
                p.pending_needs.clear();
                let id = structs
                    .binary_search_by_key(&p.cursor, |decl| decl.start)
                    .unwrap();
                p.cursor = structs[id].end;
            }
            Kind::Keyword("enum" | "error") => {
                let id = enums
                    .binary_search_by_key(&p.cursor, |decl| decl.start)
                    .unwrap();
                p.cursor = enums[id].end;
            }
            Kind::Keyword("range") => {
                let id = ranges
                    .binary_search_by_key(&p.cursor, |decl| decl.start)
                    .unwrap();
                p.cursor = ranges[id].end;
            }
            Kind::Keyword("arena") => {
                return Err(p.location().error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "arena.default",
                        "arena fn has been removed; declare fn instead"
                    ),
                ));
            }
            Kind::Keyword("fn") => {
                let function = p.function()?;
                if function.signature && function.name == "main" {
                    return Err(function.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "module.entry",
                            "fn main cannot be declared in a .sif file"
                        ),
                    ));
                }
                main |= function.name == "main";
                functions.push(function);
            }
            Kind::Keyword("use") => {
                return Err(p.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.use-syntax",
                        "use must precede all declarations in a file"
                    ),
                ));
            }
            Kind::Keyword("impl") => {
                let implementation = p.location();
                p.cursor += 1;
                if p.token().kind != Kind::Keyword("fn") {
                    return Err(implementation.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("module.impl-fn", "impl must be followed by fn"),
                    ));
                }
                let mut function = p.function()?;
                main |= function.name == "main";
                function.implementation = Some(implementation);
                functions.push(function);
            }
            Kind::Keyword("interrupt") => {
                let interrupt = p.location();
                p.cursor += 1;
                if p.token().kind != Kind::Keyword("fn") {
                    return Err(interrupt.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("interrupt.decl", "interrupt must be followed by fn"),
                    ));
                }
                p.c_data_allowed = true;
                let function = p.function();
                p.c_data_allowed = false;
                let mut function = function?;
                if function.name == "main" {
                    // [prog.main] の署名の違反より先に、宣言の段階の [interrupt.decl] で報告する。
                    p.failures.record(interrupt.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("interrupt.decl", "main cannot be an interrupt fn"),
                    ));
                }
                main |= function.name == "main";
                function.interrupt = Some(interrupt);
                functions.push(function);
            }
            Kind::Keyword("return") => {
                return Err(p.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("fn.return", "return requires an enclosing function"),
                ));
            }
            _ => {
                return Err(p.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "decl.top-level",
                        "expected a fix, fn, fnshape, needs, struct, enum, range, error or extern declaration"
                    ),
                ));
            }
        }
        if !matches!(p.token().kind, Kind::Newline | Kind::BlankLine | Kind::End) {
            return Err(p.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "src.statement-end",
                    "declarations must be separated by a newline"
                ),
            ));
        }
        p.newlines();
    }
    let end = p.location();
    // 宣言の段階の違反として記録し、ほかの宣言の違反と位置の順で選ぶ（[diagnostic.stage]）。
    if let Err(error) = modules::pair_implementations(&mut functions, layout) {
        failures.record(error);
    }
    modules::private_methods(&mut functions, layout);
    let program = Program {
        uses,
        need_groups: groups,
        arrays: applications.borrow().arrays.clone(),
        applications: applications.borrow().entries.clone(),
        typeofs: applications.borrow().typeofs.clone(),
        externs,
        allows: p.allows,
        embeds: applications.borrow().embeds.clone(),
        fnshapes,
        function_types,
        structs,
        enums,
        ranges,
        bindings,
        functions,
        resolution: None,
    };
    declarations::names(&program, &failures);
    if let Err(error) = modules::check_uses(&program, layout) {
        failures.record(error);
    }
    if let Err(error) = modules::sif_bindings(&program, layout) {
        failures.record(error);
    }
    // `use` の解決の誤りは、宣言の段階より後の段階4とする（[diagnostic.stage]）。
    if let Err(error) = crate::modules::resolve(&program.uses, layout) {
        *failures.resolution.borrow_mut() = Some(error);
    }
    // `fn main` はエントリのモジュールにだけ書ける（[module.entry]）。
    for function in &program.functions {
        if crate::modules::local_name(&function.name) == "main"
            && function.method.is_none()
            && !layout.in_entry(function.location.line)
        {
            failures.record(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.entry",
                    "fn main can only be declared in the entry module"
                ),
            ));
        }
    }
    local_names::check(&program, &failures, layout);
    if let Err(error) = crate::check::validate_declarations(&program) {
        failures.record(error);
    }
    ffi::interrupt_shapes(&program, &failures);
    if !main {
        failures.record(end.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("prog.main", "main must be declared exactly once"),
        ));
    }
    if let Err(error) = structs::validate_layout_range(
        0,
        program.structs.len(),
        |id| &program.structs[id],
        &program.arrays,
    ) {
        failures.record(error);
    }
    Ok(program)
}
