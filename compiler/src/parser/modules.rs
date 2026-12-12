//! ファイルの先頭の `use` 宣言を読む。
//!
//! 利用元: [`crate::parser`]。
//! 主な対象規則: `[module.use-syntax]`、`[module.name]`、`[module.namespaces]`。

use super::{Kind, Parser};
use crate::ast::{Location, UseDeclaration};
use crate::{Diagnostic, ErrorKind};

/// 探索先の接頭辞（[module.namespaces]）。
const NAMESPACES: &[&str] = &["suz", "std"];

impl<'a, 's> Parser<'a, 's> {
    /// `use パス` または `use パス as 別名`。現在のトークンは `use`。
    pub(super) fn use_declaration(&mut self) -> Result<UseDeclaration, Diagnostic> {
        let location = self.location();
        self.cursor += 1;
        let path_location = self.location();
        let mut namespace = None;
        if self.peek_kind(1) == Some(Kind::Symbol(":")) {
            let (name, at) = self.path_part()?;
            if !NAMESPACES.contains(&name.as_str()) {
                return Err(at.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.namespaces",
                        "unknown module namespace '{name}'; use suz: or std:"
                    ),
                ));
            }
            namespace = Some(name);
            self.cursor += 1;
        }
        let mut path = Vec::new();
        let mut name_location;
        loop {
            let (part, at) = self.path_part()?;
            path.push(part);
            name_location = at;
            if self.token().kind != Kind::Symbol("/") {
                break;
            }
            self.cursor += 1;
        }
        let mut alias = None;
        if self.token().kind == Kind::Keyword("as") {
            self.cursor += 1;
            name_location = self.location();
            let Kind::Ident(name) = self.token().kind else {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.use-syntax",
                        "a use alias must be an identifier, not a keyword or a built-in type name"
                    ),
                ));
            };
            super::names::check(super::names::Shape::Value, name, name_location)?;
            alias = Some(name.to_owned());
            self.cursor += 1;
        } else if !matches!(self.tokens[self.cursor - 1].kind, Kind::Ident(_)) {
            // パスの末尾がキーワード・組み込み型名なら、参照名にできない（[module.name]）。
            return Err(name_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.name",
                    "module name '{}' is a keyword or a built-in type name; give it an alias with as",
                    path.last().expect("a use path has a part")
                ),
            ));
        }
        Ok(UseDeclaration {
            key: UseDeclaration::module_key(namespace.as_deref(), &path),
            namespace,
            path,
            alias,
            location,
            path_location,
            name_location,
        })
    }

    /// パスの1つの部分。キーワード・組み込み型名の綴りも書ける（[module.name]）。
    fn path_part(&mut self) -> Result<(String, Location), Diagnostic> {
        let at = self.location();
        let (Kind::Ident(text) | Kind::Keyword(text) | Kind::TypeName(text)) = self.token().kind
        else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("module.use-syntax", "expected a module path"),
            ));
        };
        if !super::names::is_value_spelling(text) {
            return Err(at.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.name",
                    "invalid module path part '{text}': path parts must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores"
                ),
            ));
        }
        self.cursor += 1;
        Ok((text.to_owned(), at))
    }
}

/// 同じ関数またはメソッドを表すかの鍵。メソッドは受け手の型と名前で区別する。
fn key(function: &crate::ast::Function) -> (Option<crate::ast::Type>, String) {
    (
        function.method.map(|method| method.owner),
        function.name.clone(),
    )
}

/// `.sif` に宣言していない、`.suz` のメソッド（エントリのモジュールを含む）に、宣言したモジュールの
/// ファイルの行の範囲を付ける。ほかのモジュールと、同じモジュールの `.sif` の `typeof` の式からの
/// 呼び出しは、検査で拒否する（[module.qualified]・[module.sif-items]）。対応づけた `impl fn` は
/// 公開する。
pub(super) fn private_methods(
    functions: &mut [crate::ast::Function],
    layout: &crate::modules::Layout,
) {
    type Ranges = std::rc::Rc<[(usize, usize, bool)]>;
    let mut ranges: std::collections::BTreeMap<&[String], Ranges> = Default::default();
    for function in functions {
        if function.method.is_none() || function.signature || function.implementation.is_some() {
            continue;
        }
        let Some(file) = layout.at(function.location.line) else {
            continue;
        };
        if file.sif {
            continue;
        }
        let module = file.module.as_slice();
        let lines = ranges.entry(module).or_insert_with(|| {
            layout
                .files
                .iter()
                .filter(|other| other.module == module)
                .map(|other| (other.first, other.last, other.sif))
                .collect()
        });
        function.visible_lines = Some(std::rc::Rc::clone(lines));
    }
}

/// `.sif` の本体のない宣言と、同じモジュールの `impl fn` を対応づける（[module.impl-fn]）。
/// 対応した宣言の要求・契約は実装へ移し、宣言自体は取り除く。`suz:` のモジュールの宣言は、
/// `impl fn` ではなく、コンパイラの実装と対応づける（[module.namespaces]）。
pub(super) fn pair_implementations(
    functions: &mut Vec<crate::ast::Function>,
    layout: &crate::modules::Layout,
) -> Result<(), Diagnostic> {
    use std::collections::BTreeMap;
    let mut signatures: BTreeMap<_, usize> = BTreeMap::new();
    // `.sif` の同じ関数の2つ目の宣言は、`impl fn` との対応より先に、宣言の位置の
    // [decl.duplicate] とする。主位置は後の宣言、関連位置は先の宣言（[module.dir-order-diagnostics]）。
    let mut duplicate: Option<Diagnostic> = None;
    for (index, function) in functions.iter().enumerate() {
        if function.signature {
            if let Some(&earlier) = signatures.get(&key(function)) {
                if duplicate.is_none() {
                    let mut error = function.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "decl.duplicate",
                            "duplicate declaration '{}'",
                            crate::modules::local_name(&function.name)
                        ),
                    );
                    error.related.push(functions[earlier].location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("decl.duplicate", "first declared here"),
                    ));
                    duplicate = Some(error);
                }
                continue;
            }
            signatures.insert(key(function), index);
        }
    }
    if let Some(error) = duplicate {
        return Err(error);
    }
    let mut paired = vec![false; functions.len()];
    // 違反があっても、対応づけた宣言は取り除く。宣言と実装を [decl.duplicate] にしない。
    let mut first: Option<Diagnostic> = None;
    let mut report = |error: Diagnostic| {
        if first
            .as_ref()
            .is_none_or(|old| (error.line, error.column) < (old.line, old.column))
        {
            first = Some(error);
        }
    };
    for index in 0..functions.len() {
        let Some(implementation) = functions[index].implementation else {
            continue;
        };
        let Some(&declared) = signatures.get(&key(&functions[index])) else {
            report(implementation.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.impl-fn",
                    "impl fn '{}' has no matching declaration in the module's .sif file",
                    crate::modules::local_name(&functions[index].name)
                ),
            ));
            continue;
        };
        if paired[declared] {
            report(implementation.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.impl-fn",
                    "fn '{}' already has an impl fn",
                    crate::modules::local_name(&functions[index].name)
                ),
            ));
            continue;
        }
        paired[declared] = true;
        let (signature, function) = (&functions[declared], &functions[index]);
        if let Some(location) = function
            .needs
            .first()
            .map(|need| need.location)
            .or_else(|| function.contracts.first().map(|contract| contract.location))
        {
            report(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.impl-fn",
                    "write @needs, @expects and @ensures of a public fn only in the .sif file"
                ),
            ));
        } else if !same_signature(signature, function) {
            report(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.impl-fn",
                    "impl fn '{}' does not match its declaration in the .sif file",
                    crate::modules::local_name(&function.name)
                ),
            ));
        }
        let needs = signature.needs.clone();
        let contracts = signature.contracts.clone();
        // `.sif` の `interrupt fn` の宣言は、実装を割り込みの入口にする（[interrupt.effect]）。
        let interrupt = signature.interrupt;
        // 戻り値型の `typeof(式)` は、式の型を決めてから比べる。公開する型は宣言が決めるので、
        // 宣言の型を関数の戻り値型とし、定義に書いた型は検査で宣言の型と比べる。
        let declared = (typeof_result(signature) || typeof_result(function))
            .then_some((signature.result, function.result));
        functions[index].needs = needs;
        functions[index].contracts = contracts;
        functions[index].interrupt = interrupt;
        if let Some((declared, written)) = declared {
            functions[index].result = declared;
            functions[index].implemented_result = Some(written);
        }
    }
    // `suz:` のモジュールの宣言は、コンパイラの実装を本体とする関数として残す。
    for (index, function) in functions.iter_mut().enumerate() {
        if !function.signature || paired[index] {
            continue;
        }
        let Some(file) = layout.at(function.location.line) else {
            continue;
        };
        if !crate::modules::bundled::compiler_implemented(&file.module) {
            continue;
        }
        let name = crate::modules::local_name(&function.name);
        let body = function
            .method
            .is_none()
            .then(|| {
                layout
                    .implementations
                    .get(&(file.module.clone(), name.to_owned()))
            })
            .flatten();
        match body {
            Some(body) => function.builtin = Some(body.clone()),
            // 同梱の `.sif` と実装の表の食い違いで、利用者のソースの誤りではない。
            None => report(function.location.error(
                ErrorKind::Unsupported,
                crate::diagnostic!(
                    "module.namespaces",
                    "the compiler has no implementation of fn '{name}' declared in module '{}'",
                    file.module.join("/")
                ),
            )),
        }
    }
    // 実装のない宣言は、同名の非公開の関数があれば [decl.duplicate] に任せる。
    for (index, function) in functions.iter().enumerate() {
        if function.signature
            && !paired[index]
            // コンパイラの実装と対応づけた宣言は、ほかの関数と比べる前に除く。
            && function.builtin.is_none()
            && !functions
                .iter()
                .any(|other| !other.signature && key(other) == key(function))
            && layout
                .at(function.location.line)
                .is_none_or(|file| !crate::modules::bundled::compiler_implemented(&file.module))
        {
            report(function.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.impl-fn",
                    "fn '{}' declared in the .sif file requires an impl fn in the module's .suz file",
                    crate::modules::local_name(&function.name)
                ),
            ));
        }
    }
    let mut index = 0;
    functions.retain(|_| {
        index += 1;
        !paired[index - 1]
    });
    first.map_or(Ok(()), Err)
}

/// 戻り値型が `typeof(式)` か。
fn typeof_result(function: &crate::ast::Function) -> bool {
    matches!(function.result, crate::ast::Type::StaticOf(_))
}

/// 仮引数の個数・名前・型、型引数、戻り値型とエラー集合、受け手の更新の可否が一致するか。
/// どちらかの戻り値型が `typeof(式)` のときは、戻り値型をここでは比べない。式の型を決めた後に、
/// 検査で比べる（[module.impl-fn]）。
fn same_signature(a: &crate::ast::Function, b: &crate::ast::Function) -> bool {
    a.parameters.len() == b.parameters.len()
        && a.parameters.iter().zip(&b.parameters).all(|(x, y)| {
            x.name == y.name
                && x.ty == y.ty
                // 寸法名は本体で使う名前なので、宣言と実装でそろえる。
                && x.dimensions.len() == y.dimensions.len()
                && x
                    .dimensions
                    .iter()
                    .zip(&y.dimensions)
                    .all(|(m, n)| m.name == n.name && m.index == n.index)
        })
        && a.type_parameters.len() == b.type_parameters.len()
        && a.type_parameters
            .iter()
            .zip(&b.type_parameters)
            .all(|(x, y)| x.name == y.name)
        && (a.result == b.result || typeof_result(a) || typeof_result(b))
        && a.errors == b.errors
        && a.method.map(|m| (m.mutable, m.operator)) == b.method.map(|m| (m.mutable, m.operator))
}

/// 1つのファイルの `use` の重複と、参照名の衝突を検査する（[module.use-unique]）。
/// `.sif` の `use` は `.suz` へ引き継がないので、ファイルごとに比べる（[module.use-scope]）。
pub(super) fn check_uses(
    program: &crate::ast::Program,
    layout: &crate::modules::Layout,
) -> Result<(), Diagnostic> {
    use std::collections::BTreeMap;
    // `use` のないプログラムでは、比べる参照名がない。宣言の名前の表を作らない。
    if program.uses.is_empty() {
        return Ok(());
    }
    let files = layout.files.len().max(1);
    let mut seen: Vec<BTreeMap<String, ()>> = vec![Default::default(); files];
    let mut names: Vec<BTreeMap<String, ()>> = vec![Default::default(); files];
    // 宣言の名前は、`.sif` の公開宣言も `.suz` から見えるので、同じモジュールの両方の
    // ファイルで比べる。名前は、ほかのモジュールの内部名の修飾を除いた綴りで比べる。
    let module_of = |line: usize| layout.at(line).map(|file| file.module.clone());
    let mut declared: std::collections::BTreeSet<(Option<Vec<String>>, &str)> = Default::default();
    // 仮引数と `extern` の関数は、書いたファイルの中だけの名前なので、ファイルごとに比べる
    // （[module.dir-file-local]）。
    let file_of = |line: usize| layout.index(line).unwrap_or(0);
    let mut local: std::collections::BTreeSet<(usize, &str)> = Default::default();
    for function in &program.functions {
        let module = module_of(function.location.line);
        if function.method.is_none() {
            declared.insert((module.clone(), crate::modules::local_name(&function.name)));
        }
        for parameter in &function.parameters {
            local.insert((
                file_of(parameter.location.line),
                crate::modules::local_name(&parameter.name),
            ));
        }
    }
    for binding in &program.bindings {
        declared.insert((
            module_of(binding.location.line),
            crate::modules::local_name(&binding.name),
        ));
    }
    // `extern` の関数は、Suzの名前（別名があれば別名）で比べる。
    for function in &program.externs {
        local.insert((
            file_of(function.location.line),
            crate::modules::local_name(&function.name),
        ));
    }
    for declaration in &program.uses {
        let module = layout
            .at(declaration.location.line)
            .map(|file| &file.module);
        if module.is_some_and(|module| !module.is_empty() && declaration.key == *module) {
            return Err(declaration.path_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("module.use-unique", "a file cannot use its own module"),
            ));
        }
        let file = layout.index(declaration.location.line).unwrap_or(0);
        if seen[file].insert(declaration.logical_path(), ()).is_some() {
            return Err(declaration.path_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.use-unique",
                    "module '{}' is already used in this file",
                    declaration.logical_path()
                ),
            ));
        }
        let name = declaration.name();
        if names[file].insert(name.to_owned(), ()).is_some() {
            return Err(declaration.name_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.use-unique",
                    "module name '{name}' is already used by another use in this file; give it an alias with as"
                ),
            ));
        }
        if declared.contains(&(module_of(declaration.location.line), name))
            || local.contains(&(file, name))
        {
            return Err(declaration.name_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.use-unique",
                    "module name '{name}' conflicts with a declaration of the same name; give it an alias with as"
                ),
            ));
        }
    }
    Ok(())
}

/// ほかのモジュールのファイルの、先頭の `use` だけを読む（[module.use-cycle]）。
pub(crate) fn leading_uses(
    tokens: &crate::lexer::source::Lexed<'_>,
) -> Result<Vec<UseDeclaration>, Diagnostic> {
    let mut p = Parser {
        failures: Default::default(),
        applications: Default::default(),
        type_parameters: Vec::new(),
        pending_needs: Vec::new(),
        pending_contracts: Vec::new(),
        in_ensures: false,
        need_groups: Default::default(),
        generic_functions: Default::default(),
        typeof_allowed: false,
        interrupt_type_allowed: false,
        atomic_type_allowed: false,
        c_data_allowed: false,
        type_pattern: false,
        allows: Vec::new(),
        index_parameters: Vec::new(),
        index_bindings: Vec::new(),
        tokens,
        fragments: &tokens.fragments,
        templates: &tokens.templates,
        enums: &[],
        enum_names: Default::default(),
        ranges: &[],
        range_names: Default::default(),
        structs: &[],
        struct_names: Default::default(),
        fnshapes: &[],
        fnshape_names: Default::default(),
        restricted_condition: false,
        cursor: 0,
        in_value: false,
        statement_start: None,
        depth: 0,
        limit_location: None,
        layout: Default::default(),
    };
    let mut uses = Vec::new();
    p.newlines();
    while p.token().kind == Kind::Keyword("use") {
        uses.push(p.use_declaration()?);
        p.newlines();
    }
    Ok(uses)
}

/// `.sif` の `fix` の初期値と、`.sif` の宣言の戻り値型に書いた `typeof(式)` の式は、同じ
/// モジュールの非公開の宣言（`.suz` だけにある宣言）を参照できない（[module.sif-items]）。
pub(super) fn sif_bindings(
    program: &crate::ast::Program,
    layout: &crate::modules::Layout,
) -> Result<(), Diagnostic> {
    use crate::ast::visit::{Visitor, walk_expression};
    use crate::ast::{Expression, ExpressionKind};
    use std::collections::BTreeMap;
    // `.sif` のないプログラムでは、調べる式がない。名前の表を作らない。
    if !layout.files.iter().any(|file| file.sif) {
        return Ok(());
    }
    // 同じモジュールの `.suz` だけにあるトップレベルの名前。
    let mut public: std::collections::BTreeSet<(Vec<String>, &str)> = Default::default();
    let mut private: BTreeMap<(Vec<String>, &str), ()> = BTreeMap::new();
    // 名前、位置、`.sif` の宣言と対応づけた定義か。対応づけた宣言は取り除いてあるので、
    // 定義の `impl` で公開の関数と分かる。
    let mut entries: Vec<(&str, crate::ast::Location, bool)> = Vec::new();
    entries.extend(
        program
            .functions
            .iter()
            .filter(|f| f.method.is_none())
            .map(|f| (f.name.as_str(), f.location, f.implementation.is_some())),
    );
    entries.extend(
        program
            .bindings
            .iter()
            .map(|d| (d.name.as_str(), d.location, false)),
    );
    entries.extend(
        program
            .structs
            .iter()
            .map(|d| (d.name.as_str(), d.location, false)),
    );
    entries.extend(
        program
            .enums
            .iter()
            .map(|d| (d.name.as_str(), d.location, false)),
    );
    entries.extend(
        program
            .ranges
            .iter()
            .map(|d| (d.name.as_str(), d.location, false)),
    );
    for (name, location, implementation) in entries {
        let Some(file) = layout.at(location.line) else {
            continue;
        };
        if file.sif || implementation {
            public.insert((file.module.clone(), name));
        } else {
            private.insert((file.module.clone(), name), ());
        }
    }
    struct Names<'a> {
        module: Vec<String>,
        /// 診断の文の主語（`a fix`・`typeof`）。
        subject: &'static str,
        public: &'a std::collections::BTreeSet<(Vec<String>, &'a str)>,
        private: &'a BTreeMap<(Vec<String>, &'a str), ()>,
    }
    impl<'ast> Visitor<'ast> for Names<'_> {
        fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
            if let ExpressionKind::Name(name)
            | ExpressionKind::Call { name, .. }
            | ExpressionKind::FunctionValue { name, .. } = &expr.kind
            {
                let key = (self.module.clone(), name.as_str());
                if self.private.contains_key(&key) && !self.public.contains(&key) {
                    // 利用者が書いた、モジュールの修飾のない名前で示す。
                    let name = crate::modules::local_name(name);
                    let subject = self.subject;
                    return Err(expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "module.sif-items",
                            "{subject} in a .sif file cannot refer to '{name}', which is not declared in the .sif file"
                        ),
                    ));
                }
            }
            walk_expression(self, expr)
        }
    }
    for binding in &program.bindings {
        let Some(file) = layout.at(binding.location.line) else {
            continue;
        };
        if !file.sif {
            continue;
        }
        Names {
            module: file.module.clone(),
            subject: "a fix",
            public: &public,
            private: &private,
        }
        .expression(&binding.initializer)?;
    }
    for expression in &program.typeofs {
        let Some(file) = layout.at(expression.location.line) else {
            continue;
        };
        if !file.sif {
            continue;
        }
        Names {
            module: file.module.clone(),
            subject: "typeof",
            public: &public,
            private: &private,
        }
        .expression(expression)?;
    }
    Ok(())
}
