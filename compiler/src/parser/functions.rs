//! 関数の引数・戻り値型・本体を解析し、mainの形と型名を検査する。
//!
//! 利用元: [`crate::parser`]。
//! 主な対象規則: `[fn.parameter]`、`[fn.return-type]`、`[prog.main]`、`[src.ident]`、`[src.list-comma]`、`[src.trailing-comma]`。

use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Function, Method, Parameter, Type},
    lexer::Kind,
};

impl Parser<'_, '_> {
    pub(super) fn list<T>(
        &mut self,
        start_kind: super::diagnostic_help::Start,
        item: fn(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<Vec<T>, Diagnostic> {
        self.delimited_list("(", ")", start_kind, item)
    }

    pub(super) fn delimited_list<T>(
        &mut self,
        opening: &'static str,
        closing: &'static str,
        start_kind: super::diagnostic_help::Start,
        item: fn(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<Vec<T>, Diagnostic> {
        let open = self.location();
        self.expect(FixedToken::Symbol(opening))?;
        self.newlines();
        let mut items = Vec::new();
        if self.token().kind == Kind::Symbol(closing) {
            self.cursor += 1;
            return Ok(items);
        }
        loop {
            let start = self.cursor;
            match item(self) {
                Ok(value) => items.push(value),
                Err(error) => {
                    if !matches!(
                        error.rule(),
                        "syntax.grammar"
                            | "src.list-comma"
                            | "src.trailing-comma"
                            | "src.ident"
                            | "fn.parameter"
                            | "struct.field"
                            | "enum.variant"
                    ) {
                        return Err(error);
                    }
                    self.failures.record_syntax(error);
                    self.recover_list_item(start);
                    if self.token().kind == Kind::Symbol(",") {
                        self.cursor += 1;
                        self.newlines();
                        continue;
                    }
                    if self.token().kind == Kind::Symbol(closing) {
                        self.cursor += 1;
                    }
                    return Ok(items);
                }
            }
            let end_line = self.tokens[self.cursor - 1].line;
            let separated = self.token().kind.is_newline();
            self.newlines();
            let comma = self.token().kind == Kind::Symbol(",");
            if separated && comma {
                self.failures.record_syntax(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "syntax.grammar",
                        "a list comma cannot follow a statement newline"
                    ),
                ));
            }
            if comma {
                self.cursor += 1;
            }
            self.newlines();
            if self.token().kind == Kind::Symbol(closing) {
                let close = self.location();
                if (open.line == close.line && comma)
                    || (open.line != close.line
                        && (closing != ")" || end_line != close.line)
                        && !comma)
                {
                    self.failures.record_syntax(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "src.trailing-comma",
                            "invalid trailing comma for the list layout"
                        ),
                    ));
                }
                self.cursor += 1;
                return Ok(items);
            }
            if !comma {
                let mut error = self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("src.list-comma", "list elements require commas"),
                );
                self.missing_closer(&mut error, open, start_kind);
                self.failures.record_syntax(error);
            }
        }
    }

    /// 不正な要素をASTに補わず、同じリストの区切りまで進める。
    /// 内側の括弧を越えて外側のコンマを取り違えない。閉じられない領域はEOFまでとする。
    fn recover_list_item(&mut self, start: usize) {
        self.cursor = start;
        let mut delimiters = Vec::new();
        while self.token().kind != Kind::End {
            match self.token().kind {
                Kind::Symbol("(") => delimiters.push(")"),
                Kind::Symbol("[") => delimiters.push("]"),
                Kind::Symbol("{") => delimiters.push("}"),
                Kind::Symbol(",") if delimiters.is_empty() => break,
                Kind::Symbol(close @ (")" | "]" | "}")) => {
                    if delimiters.last().copied() == Some(close) {
                        delimiters.pop();
                    } else {
                        break;
                    }
                }
                _ => {}
            }
            self.cursor += 1;
        }
    }

    pub(super) fn parameter_name(&mut self) -> Result<(String, crate::ast::Location), Diagnostic> {
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("src.ident", "expected a parameter name"),
            ));
        };
        self.check_name(super::names::Shape::Value, name, location);
        let name = name.to_owned();
        self.cursor += 1;
        if self.token().kind != Kind::Symbol(":") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("fn.parameter", "parameter type is required"),
            ));
        }
        self.cursor += 1;
        Ok((name, location))
    }

    pub(super) fn parameter(&mut self) -> Result<Parameter, Diagnostic> {
        // keep: 型は通常の名前。keep 名前: 型だけをextern専用の修飾語として診断する。
        if self.token().kind == Kind::Ident("keep")
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|t| matches!(t.kind, Kind::Ident(_)))
        {
            self.failures.record(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "ffi.keep",
                    "keep is only allowed on extern C pointer parameters"
                ),
            ));
            self.cursor += 1;
        }
        let (name, location) = self.parameter_name()?;
        let (ty, dimensions) = self.annotated_array_type(true, true)?;
        if ty == Type::Void {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("type.void", "parameters cannot have type void"),
            ));
        }
        Ok(Parameter {
            name,
            ty,
            location,
            dimensions,
        })
    }

    /// 名前付き寸法は宣言の最外側だけで受け付ける。入れ子の型は通常の型解析へ任せる。
    pub(super) fn annotated_array_type(
        &mut self,
        names: bool,
        parameter: bool,
    ) -> Result<(Type, Vec<crate::ast::arrays::Dimension>), Diagnostic> {
        if names && self.token().kind == Kind::Keyword("soa") {
            self.typeof_allowed = false;
            self.cursor += 1;
            let (ty, dimensions) = self.array_type_dimensions(true, true)?;
            self.reject_error_spec()?;
            return Ok((ty, dimensions));
        }
        if names
            && matches!(self.token().kind, Kind::Symbol("." | "#"))
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|t| t.kind == Kind::Symbol("["))
        {
            self.typeof_allowed = false;
            let (ty, dimensions) = self.array_type_dimensions(true, false)?;
            self.reject_error_spec()?;
            return Ok((ty, dimensions));
        }
        let ty = if parameter {
            self.function_parameter_type()?
        } else {
            self.stored_type()?
        };
        Ok((ty, Vec::new()))
    }

    pub(super) fn parse_type(&mut self) -> Result<Type, Diagnostic> {
        let location = self.location();
        let ty = self.type_atom()?;
        if matches!(ty, Type::Function(_) | Type::Shape(_)) {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "fn.type-call",
                    "fn types are only allowed on function parameters and fnshape parameters; use static fn here"
                ),
            ));
            return Ok(Type::Unresolved);
        }
        Ok(ty)
    }

    /// 束縛とフィールドの型にはエラー集合を保存できない。
    pub(super) fn stored_type(&mut self) -> Result<Type, Diagnostic> {
        let ty = self.parse_type()?;
        self.reject_error_spec()?;
        Ok(ty)
    }

    pub(super) fn function_parameter_type(&mut self) -> Result<Type, Diagnostic> {
        if self.c_data_allowed && self.token().kind == Kind::Symbol("*") {
            return self.c_data_type();
        }
        let ty = self.type_atom()?;
        self.reject_error_spec()?;
        Ok(ty)
    }

    /// Cから受け取るデータポインタの型。指す先はC ABIの数値型・extern構造体・voidに限る。
    fn c_data_type(&mut self) -> Result<Type, Diagnostic> {
        let location = self.location();
        self.cursor += 1;
        let readonly = self.token().kind == Kind::Ident("const");
        if readonly {
            self.cursor += 1;
        }
        let target = if self.token().kind == Kind::TypeName("void") {
            self.cursor += 1;
            Type::Void
        } else if self.token().kind == Kind::Symbol("*") {
            // 多段のポインタも `T` の制約の違反とする（[interrupt.pointer]）。
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "interrupt.pointer",
                    "C pointer targets must be a C numeric type, an extern struct or void"
                ),
            ));
            while self.token().kind == Kind::Symbol("*")
                || self.token().kind == Kind::Ident("const")
            {
                self.cursor += 1;
            }
            if self.token().kind == Kind::TypeName("void") {
                self.cursor += 1;
            } else {
                self.type_atom()?;
            }
            if self.token().kind == Kind::Symbol("?") {
                self.cursor += 1;
            }
            return Ok(Type::Unresolved);
        } else {
            self.type_atom()?
        };
        let nilable = self.token().kind == Kind::Symbol("?");
        if nilable {
            self.cursor += 1;
        }
        let target = match target {
            Type::Struct(id) if self.structs[id].external.is_none() => None,
            Type::Integer(crate::ast::IntegerType::Len) => None,
            Type::Unresolved => return Ok(Type::Unresolved),
            ty => crate::ast::CDataTarget::from_type(ty),
        };
        let Some(target) = target else {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "interrupt.pointer",
                    "C pointer targets must be a C numeric type, an extern struct or void"
                ),
            ));
            return Ok(Type::Unresolved);
        };
        Ok(Type::CData(crate::ast::CDataLeaf {
            target,
            readonly,
            nilable,
        }))
    }

    fn reject_error_spec(&self) -> Result<(), Diagnostic> {
        if self.token().kind == Kind::Keyword("or") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "err.no-first-class",
                    "error specifications are only allowed on function and fnshape return types"
                ),
            ));
        }
        Ok(())
    }

    // 戻り値に続くエラー指定と、変換に続くorハンドラーは呼び出し側で解析する。
    pub(super) fn type_atom(&mut self) -> Result<Type, Diagnostic> {
        // 入れ子の型やポインタの参照先には `typeof` を書けない。
        let typeof_allowed = std::mem::take(&mut self.typeof_allowed);
        let mut layers = Vec::new();
        while matches!(self.token().kind, Kind::Keyword("mut" | "ref")) {
            let readonly = self.token().kind == Kind::Keyword("ref");
            if layers.len() == 256 {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.ptr-type", "pointer type nesting exceeds 256"),
                ));
            }
            self.cursor += 1;
            let nilable = self.token().kind == Kind::Symbol("?");
            if nilable {
                self.cursor += 1;
            }
            layers.push((readonly, nilable));
        }
        let type_location = self.location();
        let atomic_allowed = std::mem::take(&mut self.atomic_type_allowed) || !layers.is_empty();
        let mut ty = if self.token().kind == Kind::Keyword("knob") {
            // つまみも原子セルと同じ位置にだけ置ける。構造体のフィールドの制約は意味検査で
            // 確かめる（[knob.type]）。
            if !atomic_allowed {
                self.failures.record(type_location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "knob.type",
                        "knob types are only allowed as struct field types and behind mut or ref"
                    ),
                ));
            }
            self.cursor += 1;
            let value_location = self.location();
            let value = self.type_atom()?;
            match crate::ast::KnobLeaf::from_type(value) {
                Some(leaf) => Type::Knob(leaf),
                None if value == Type::Unresolved => Type::Unresolved,
                None => {
                    self.failures.record(value_location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "knob.type",
                            "knob requires a scalar, symbol, static fn or a struct of them"
                        ),
                    ));
                    Type::Unresolved
                }
            }
        } else if self.token().kind == Kind::Keyword("atomic") {
            // 原子セルは、Suzの構造体のフィールドか参照の先にだけ置ける。
            // 値は64ビット以下のスカラに限る（[atomic.type]）。
            if !atomic_allowed {
                self.failures.record(type_location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "atomic.type",
                        "atomic types are only allowed as struct field types and behind mut or ref"
                    ),
                ));
            }
            self.cursor += 1;
            let value_location = self.location();
            let value = self.type_atom()?;
            match crate::ast::AtomicLeaf::from_type(value) {
                Some(leaf) => Type::Atomic(leaf),
                None if value == Type::Unresolved => Type::Unresolved,
                None => {
                    self.failures.record(value_location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "atomic.type",
                            "atomic requires a fixed-width integer, f32, f64, bool, char, enum or range type of at most 64 bits"
                        ),
                    ));
                    Type::Unresolved
                }
            }
        } else if self.token().kind == Kind::Keyword("soa") {
            self.cursor += 1;
            self.array_type(true)?
        } else if matches!(self.token().kind, Kind::Symbol("." | "#"))
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|t| t.kind == Kind::Symbol("["))
        {
            self.array_type(false)?
        } else {
            self.typeof_allowed = typeof_allowed && layers.is_empty();
            self.type_leaf()?
        };
        if !self.type_parameters.is_empty() && ty.generic() {
            self.failures.record(type_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.numeric-existing",
                    "named type parameters cannot be combined with int or float"
                ),
            ));
            ty = Type::Unresolved;
        }
        if !layers.is_empty()
            && (ty == Type::Void || matches!(ty, Type::Function(_) | Type::Shape(_)))
        {
            self.failures.record(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arena.ptr-type", "pointer requires a stored value type"),
            ));
            ty = Type::Unresolved;
        }
        for (readonly, nilable) in layers.into_iter().rev() {
            ty = ty.pointer().with_readonly(readonly).with_nilable(nilable);
        }
        Ok(ty)
    }

    fn type_leaf(&mut self) -> Result<Type, Diagnostic> {
        // `typeof(式)`：式は評価せず、意味検査で式の静的な型に置き換える。
        if self.token().kind == Kind::Ident("typeof")
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|t| t.kind == Kind::Symbol("("))
        {
            let open = self.location();
            if !std::mem::take(&mut self.typeof_allowed) {
                return Err(open.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "type.typeof",
                        "typeof can only be the whole type of a local binding, a cast, a return type or a match type subject"
                    ),
                ));
            }
            self.cursor += 2;
            let expression = self.expression()?;
            self.expect_close(")", open, super::diagnostic_help::Start::Expression)?;
            let mut table = self.applications.borrow_mut();
            table.typeofs.push(expression);
            return Ok(Type::StaticOf(table.typeofs.len() - 1));
        }
        self.typeof_allowed = false;
        if self.token().kind == Kind::Symbol("*") {
            let location = self.location();
            self.cursor += 1;
            let readonly = self.token().kind == Kind::Ident("const");
            if !readonly && self.token().kind != Kind::Keyword("mut") {
                // 主位置は、進んだ先の型名ではなく、禁止された表記の `*` とする（[ffi.pointer-type]）。
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("ffi.pointer-type", "typed C pointers are only allowed on extern parameters, extern struct fields, and interrupt fn and fnshape parameters; use mut T for Suz pointers"),
                ));
            }
            self.cursor += 1;
            if !readonly || self.token().kind != Kind::TypeName("void") {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("ffi.pointer-type", "typed C pointers are only allowed on extern parameters, extern struct fields, and interrupt fn and fnshape parameters; use mut T for Suz pointers"),
                ));
                self.parse_type()?;
                // nil 許容の形（`*const T?`）の `?` も、同じ表記の一部として読み飛ばす。
                if self.token().kind == Kind::Symbol("?") {
                    self.cursor += 1;
                }
                return Ok(Type::Unresolved);
            }
            self.cursor += 1;
            return Ok(Type::CPointer);
        }

        let interrupt = self.token().kind == Kind::Keyword("interrupt");
        if interrupt && !std::mem::take(&mut self.interrupt_type_allowed) {
            // 書けない位置の `interrupt fn` 型は構文の違反とする（[interrupt.pass]）。
            self.failures.record_syntax(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "interrupt.pass",
                    "interrupt fn types are only allowed on extern function parameters and extern struct fields"
                ),
            ));
        }
        self.interrupt_type_allowed = false;
        let persistent = interrupt || self.token().kind == Kind::Keyword("static");
        if persistent {
            self.cursor += 1;
            if interrupt && self.token().kind != Kind::Keyword("fn") {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "interrupt.pass",
                        "interrupt must be followed by fn and a declared fnshape name"
                    ),
                ));
            }
            if self.token().kind != Kind::Keyword("fn") {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "fn.type-mark",
                        "static must be followed by fn and a declared fnshape name"
                    ),
                ));
            }
        }
        let marked = self.token().kind == Kind::Keyword("fn");
        if marked {
            self.cursor += 1;
        }
        if let Kind::Ident(name) = self.token().kind
            && let Some(&id) = self.fnshape_names.get(name)
        {
            let decl = &self.fnshapes[id];
            if !marked {
                self.failures.record(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "fn.type-mark",
                        "function value types require fn before the type name"
                    ),
                ));
            }
            let count = decl.type_parameters.len();
            if interrupt && count > 0 {
                // Cへ渡す関数ポインタの形は、型引数のない `fnshape` に限る（[interrupt.pass]）。
                self.failures.record(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "interrupt.pass",
                        "interrupt fn types require a fnshape without type parameters"
                    ),
                ));
                self.cursor += 1;
                if self.token().kind == Kind::Symbol("[") {
                    self.delimited_list(
                        "[",
                        "]",
                        super::diagnostic_help::Start::Type,
                        Self::type_argument,
                    )?;
                }
                if self.token().kind == Kind::Symbol("?") {
                    self.cursor += 1;
                }
                return Ok(Type::Unresolved);
            }
            self.cursor += 1;
            let plain_application = decl.plain_application;
            let arguments = if self.token().kind == Kind::Symbol("[") {
                if count == 0 {
                    self.failures.record(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.type-arguments",
                            "this fnshape has no type parameters"
                        ),
                    ));
                }
                self.delimited_list(
                    "[",
                    "]",
                    super::diagnostic_help::Start::Type,
                    Self::type_argument,
                )?
            } else {
                Vec::new()
            };
            if arguments.len() != count {
                self.failures.record(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "generic.type-arguments",
                        "expected {} explicit type arguments, found {}",
                        count,
                        arguments.len()
                    ),
                ));
                return Ok(Type::Unresolved);
            }
            if !marked || arguments.contains(&Type::Unresolved) {
                return Ok(Type::Unresolved);
            }
            let application = plain_application.unwrap_or_else(|| self.apply_type(id, arguments));
            if interrupt {
                let nilable = self.token().kind == Kind::Symbol("?");
                if nilable {
                    self.cursor += 1;
                }
                return Ok(Type::InterruptShape(application, nilable));
            }
            return Ok(if persistent {
                Type::StaticShape(application)
            } else {
                Type::Shape(application)
            });
        }
        if marked {
            let error = self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("fn.type-mark", "fn requires a declared fnshape name"),
            );
            if matches!(self.token().kind, Kind::Ident(_) | Kind::TypeName(_)) {
                self.failures.record(error);
                self.cursor += 1;
                if self.token().kind == Kind::Symbol("[") {
                    self.delimited_list(
                        "[",
                        "]",
                        super::diagnostic_help::Start::Type,
                        Self::type_argument,
                    )?;
                }
                return Ok(Type::Unresolved);
            }
            return Err(error);
        }
        if let Kind::Ident(name) = self.token().kind
            && let Some(index) = self.type_parameters.iter().position(|p| p.name == name)
        {
            self.cursor += 1;
            return Ok(Type::Parameter(index));
        }
        if let Kind::Ident(name) = self.token().kind
            && self.type_pattern
            && super::names::is_type_parameter_spelling(name)
        {
            self.type_parameters
                .push(crate::ast::generics::TypeParameter {
                    name: name.into(),
                    location: self.location(),
                });
            self.cursor += 1;
            return Ok(Type::Parameter(self.type_parameters.len() - 1));
        }
        if let Kind::Ident(name) = self.token().kind
            && let Some(&id) = self.struct_names.get(name)
        {
            self.cursor += 1;
            return self.struct_type(id);
        }
        if let Kind::Ident(name) = self.token().kind
            && self.failures.invalid_types.borrow().contains_key(name)
        {
            self.cursor += 1;
            return Ok(Type::Unresolved);
        }
        let ty = match self.token().kind {
            Kind::TypeName(name) => Type::from_name(name).unwrap(),
            Kind::Ident(name) => self
                .enum_names
                .get(name)
                .map(|&id| Type::Enum(self.enums[id].ty))
                .or_else(|| {
                    self.range_names
                        .get(name)
                        .map(|&id| Type::Range(self.ranges[id].ty))
                })
                .unwrap_or_else(|| {
                    self.failures.record(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("type.name", "unknown type '{name}'"),
                    ));
                    Type::Unresolved
                }),
            _ => {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("syntax.grammar", "expected a type"),
                ));
            }
        };
        self.cursor += 1;
        Ok(ty)
    }

    pub(super) fn function(&mut self) -> Result<Function, Diagnostic> {
        let keyword_location = self.location();
        self.cursor += 1;
        let location = self.location();
        let (Kind::Ident(name) | Kind::TypeName(name)) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("src.ident", "expected a function name"),
            ));
        };
        let owner_name = name;
        let ordinary_name = matches!(self.token().kind, Kind::Ident(_));
        self.cursor += 1;
        self.type_parameters = if self.token().kind == Kind::Symbol("[") {
            self.generic_parameters()?
        } else {
            Vec::new()
        };
        let mut method_parameters = Vec::new();
        let (mut name, method) = if matches!(self.token().kind, Kind::Symbol("." | "#")) {
            let mutable = self.token().kind == Kind::Symbol("#");
            let owner = self
                .struct_names
                .get(owner_name)
                .copied()
                .map(Type::Struct)
                .or_else(|| {
                    self.enum_names
                        .get(owner_name)
                        .map(|&id| &self.enums[id])
                        .filter(|e| !e.ty.is_error)
                        .map(|e| Type::Enum(e.ty))
                })
                .or_else(|| {
                    self.range_names
                        .get(owner_name)
                        .map(|&id| Type::Range(self.ranges[id].ty))
                })
                .or_else(|| {
                    self.failures
                        .invalid_types
                        .borrow()
                        .contains_key(owner_name)
                        .then_some(Type::Unresolved)
                })
                .unwrap_or_else(|| {
                    self.failures.record(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "method.target-type",
                            "methods require a struct, enum, or range declared in this source"
                        ),
                    ));
                    Type::Unresolved
                });
            let owner_token = &self.tokens[self.cursor - 1];
            let separator = self.token();
            self.cursor += 1;
            let (method_name, operator) = match self.token().kind {
                Kind::Ident(name) => (name, None),
                Kind::Symbol(
                    op @ ("+" | "-" | "*" | "/" | "%" | "%%" | "+%" | "-%" | "*%" | "+|" | "-|"
                    | "*|" | "&" | "|" | "^" | "<<" | ">>" | ">>>" | "<<%" | ">>%" | ">>>%"
                    | "<<|" | "~" | "<" | "<=" | ">" | ">="),
                )
                | Kind::Keyword(op @ ("not" | "len")) => {
                    let symbol = match op {
                        "+" => "+",
                        "-" => "-",
                        "*" => "*",
                        "/" => "/",
                        "%" => "%",
                        "%%" => "%%",
                        "+%" => "+%",
                        "-%" => "-%",
                        "*%" => "*%",
                        "+|" => "+|",
                        "-|" => "-|",
                        "*|" => "*|",
                        "&" => "&",
                        "|" => "|",
                        "^" => "^",
                        "<<" => "<<",
                        ">>" => ">>",
                        ">>>" => ">>>",
                        "<<%" => "<<%",
                        ">>%" => ">>%",
                        ">>>%" => ">>>%",
                        "<<|" => "<<|",
                        "~" => "~",
                        "not" => "not",
                        "len" => "len",
                        "<" => "<",
                        "<=" => "<=",
                        ">" => ">",
                        ">=" => ">=",
                        _ => unreachable!(),
                    };
                    (op, Some(symbol))
                }
                Kind::Symbol(op @ ("==" | "!=")) => {
                    self.failures.record(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "operator.no-equality",
                            "equality operators cannot be defined"
                        ),
                    ));
                    (op, Some(if op == "==" { "==" } else { "!=" }))
                }
                _ => {
                    // `as` は `as%`・`as|` と同じく変換の演算子なので、定義できない演算子として扱う。
                    if self.token().kind != Kind::Keyword("as")
                        && let Some(error) = self.reserved_name("method name")
                    {
                        return Err(error);
                    }
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "operator.method",
                            "expected a method name or a supported operator"
                        ),
                    ));
                }
            };
            if owner_token.span.end != separator.span.start
                || separator.span.end != self.token().span.start
            {
                return Err(self.error(ErrorKind::InvalidSource, crate::diagnostic!("method.decl", "method declarations cannot separate the type, receiver symbol and method name")));
            }
            if operator.is_none() {
                self.check_name(super::names::Shape::Value, method_name, self.location());
            } else if matches!(owner, Type::Range(_)) && !matches!(method_name, "==" | "!=") {
                // 値域制限型は組み込みの算術・比較を持つため、演算子の意味を重ねて定義させない。
                self.failures.record(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "operator.method",
                        "operator methods require a struct or enum; range types keep their built-in operators"
                    ),
                ));
            }
            let name = format!("{owner_name}.{method_name}");
            self.cursor += 1;
            // [generic.receiver-parameters] 読み取り・書き換えメソッドは、受け手の型引数の後に
            // メソッド固有の型引数を宣言できる。演算子メソッドは呼び出し位置で型引数を書けない。
            if self.token().kind == Kind::Symbol("[") {
                let own_location = self.location();
                let own = self.generic_parameters()?;
                if operator.is_some() {
                    self.failures.record(own_location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.receiver-parameters",
                            "operator methods cannot declare their own type parameters"
                        ),
                    ));
                }
                method_parameters = own;
            }
            (
                name,
                Some(Method {
                    owner,
                    mutable,
                    operator,
                }),
            )
        } else {
            if !ordinary_name {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("src.ident", "expected a function name"),
                ));
            }
            self.check_name(super::names::Shape::Value, owner_name, location);
            (owner_name.to_owned(), None)
        };
        let mut method = method;
        let mut inherited = Vec::new();
        if let Some(receiver) = &mut method {
            let declared = if let Type::Struct(id) = receiver.owner {
                self.structs[id].type_parameters.as_slice()
            } else {
                &[]
            };
            if receiver.owner != Type::Unresolved
                && !declared
                    .iter()
                    .map(|p| &p.name)
                    .eq(self.type_parameters.iter().map(|p| &p.name))
            {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "generic.receiver-parameters",
                        "receiver parameters must match the struct declaration"
                    ),
                ));
            }
            for parameter in &method_parameters {
                if let Some(previous) = self
                    .type_parameters
                    .iter()
                    .find(|p| p.name == parameter.name)
                {
                    let mut error = parameter.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.receiver-parameters",
                            "method type parameter {} conflicts with a receiver type parameter",
                            parameter.name
                        ),
                    );
                    error.related.push(previous.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.receiver-parameters",
                            "receiver type parameter declared here"
                        ),
                    ));
                    self.failures.record(error);
                }
            }
            if let Type::Struct(id) = receiver.owner {
                inherited = self.structs[id].needs.clone();
                if !declared.is_empty() {
                    receiver.owner =
                        self.apply_struct(id, (0..declared.len()).map(Type::Parameter).collect());
                }
            }
        }
        // メソッド固有の型引数は、受け手の型引数の後ろの添字を使う。
        self.type_parameters.extend(method_parameters);
        let mut needs = self.declaration_needs()?;
        let contracts = self.declaration_contracts()?;
        // 継承がなければ、解析済みの要求を再び確保・重複除去しない。
        if !inherited.is_empty() {
            let mut combined = crate::ast::generics::NeedList::default();
            for need in needs.into_iter().chain(inherited) {
                combined.insert(need);
            }
            needs = combined.into_vec();
            self.set_index_parameters(&needs);
        }
        if name == "main" && !self.type_parameters.is_empty() {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("generic.parameters", "main cannot have type parameters"),
            ));
        }
        let mut parameters = self.list(super::diagnostic_help::Start::Name, Self::parameter)?;
        if self.token().kind != Kind::Symbol("->") {
            let mut error = self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("fn.return-type", "function return type is required"),
            );
            if name == "main"
                && parameters.is_empty()
                && self.type_parameters.is_empty()
                && self.token().kind == Kind::Symbol("{")
            {
                use crate::diagnostics::{
                    Applicability, Edit, Help, Presentation, SourceId, Span, TokenPresentation,
                };
                let at = self.token().span.start;
                error.message.pending = Some(TokenPresentation {
                    value: Presentation {
                        file: Some(SourceId(0)),
                        primary: None,
                        helps: vec![Help {
                            message: "add the required u8 return type to main".into(),
                            applicability: Applicability::Certain,
                            edits: vec![Edit {
                                span: Span {
                                    file: SourceId(0),
                                    range: at..at,
                                },
                                replacement: "-> u8 ".into(),
                            }],
                        }],
                    },
                    positions: [(at, self.location())].into_iter().collect(),
                });
            }
            return Err(error);
        }
        self.cursor += 1;
        self.typeof_allowed = true;
        let result = self.parse_type()?;
        if name == "main"
            && (!parameters.is_empty()
                || (result != Type::Unresolved && result != Type::from_name("u8").unwrap()))
        {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("prog.main", "main must have the signature fn main() -> u8"),
            ));
        }
        if let Some(method) = method {
            if let Some(operator) = method.operator {
                if method.mutable
                    || !match operator {
                        "~" | "not" | "len" => parameters.is_empty(),
                        "-" | "-%" | "-|" => parameters.len() <= 1,
                        _ => parameters.len() == 1,
                    }
                    || result == Type::Void
                    || (result != Type::Unresolved
                        && ((matches!(operator, "<" | "<=" | ">" | ">=" | "not")
                            && result != Type::Bool)
                            || (operator == "len"
                                && result != Type::Integer(crate::ast::IntegerType::Len))))
                {
                    self.failures.record(location.error(ErrorKind::InvalidSource, crate::diagnostic!(
                        "operator.method", "operator methods require a read receiver and a value result; binary operators take one parameter, unary operators take none, comparisons and not return bool, len returns len_t")));
                }
                // 引数のない単項と二項を区別する。二項の数値は種類ごと、その他は型ごとに一意にする。
                let key = if parameters.is_empty() {
                    "unary".into()
                } else if parameters[0].ty.is_integer() {
                    "integer".into()
                } else if parameters[0].ty.is_float() {
                    "float".into()
                } else {
                    format!("{:?}", parameters[0].ty)
                };
                name.push_str(&format!("@{key}"));
            }
            parameters.insert(
                0,
                Parameter {
                    dimensions: Vec::new(),
                    name: "self".into(),
                    ty: method.owner,
                    location,
                },
            );
        }
        let errors = self.error_spec()?;
        // 失敗する戻り値型は、結果の型を固定した比較・not・lenには認めない。
        if let Some(op) = method.and_then(|m| m.operator)
            && !errors.is_empty()
        {
            match op {
                "<" | "<=" | ">" | ">=" => self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "operator.method",
                        "comparison operator methods cannot return errors"
                    ),
                )),
                "not" | "len" => self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "operator.unary",
                        "unary operator {op} cannot return errors"
                    ),
                )),
                _ => {}
            }
        }
        if name == "main" && !errors.is_empty() {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("prog.main", "main cannot return errors"),
            ));
        }
        if name == "main" && !contracts.is_empty() {
            self.failures.record(contracts[0].location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("contract.decl", "main cannot have contracts"),
            ));
        }
        // `.sif` の関数は本体を持たない宣言とする（[module.sif-items]）。
        let signature = self.in_sif();
        // `.sif` の `fn main` は、本体の有無によらず宣言の名前で報告する（[module.entry]）。
        if signature && name == "main" && method.is_none() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("module.entry", "fn main cannot be declared in a .sif file"),
            ));
        }
        let (statements, end) = if signature {
            if self.token().kind == Kind::Symbol("{") {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "module.sif-items",
                        "functions in a .sif file are declarations without a body"
                    ),
                ));
            }
            (Vec::new(), self.location())
        } else {
            self.block()?
        };
        Ok(Function {
            type_parameters: std::mem::take(&mut self.type_parameters),
            needs,
            contracts,
            method,
            interrupt: None,
            implementation: None,
            signature,
            implemented_result: None,
            visible_lines: None,
            builtin: None,
            keyword_location,
            name,
            location,
            parameters,
            result,
            errors,
            statements,
            end,
        })
    }
}

impl Parser<'_, '_> {
    /// 型全体の指定を展開し、重複を拒否してから順序に依存しない集合にする。
    pub(super) fn error_spec(&mut self) -> Result<Vec<crate::ast::ErrorVariant>, Diagnostic> {
        let mut errors = std::collections::BTreeSet::new();
        if self.token().kind != Kind::Keyword("or") {
            return Ok(Vec::new());
        }
        self.cursor += 1;
        loop {
            let location = self.location();
            let Kind::Ident(name) = self.token().kind else {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("err.fn-return", "expected an error type"),
                ));
            };
            let declaration = self
                .enum_names
                .get(name)
                .map(|&id| &self.enums[id])
                .filter(|d| d.ty.is_error);
            if declaration.is_none() && !self.failures.invalid_types.borrow().contains_key(name) {
                self.failures.record(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("err.fn-return", "expected an error type"),
                ));
            }
            self.cursor += 1;
            let variants = if self.token().kind == Kind::Symbol(".") {
                self.cursor += 1;
                let Kind::Ident(name) = self.token().kind else {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("err.fn-return", "expected an error variant"),
                    ));
                };
                let index = declaration
                    .and_then(|declaration| declaration.variants.iter().position(|v| v == name));
                if declaration.is_some() && index.is_none() {
                    self.failures.record(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("err.fn-return", "unknown error variant"),
                    ));
                }
                self.cursor += 1;
                index.map_or(0..0, |index| index..index + 1)
            } else {
                0..declaration.map_or(0, |declaration| declaration.ty.count)
            };
            let Some(declaration) = declaration else {
                if self.token().kind == Kind::Symbol(",") {
                    self.cursor += 1;
                    continue;
                }
                break;
            };
            for variant in variants {
                if !errors.insert(crate::ast::ErrorVariant {
                    type_id: declaration.ty.id,
                    variant,
                }) {
                    self.failures.record(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("err.fn-return", "duplicate error variant"),
                    ));
                }
            }
            if self.token().kind != Kind::Symbol(",") {
                break;
            }
            self.cursor += 1;
        }
        Ok(errors.into_iter().collect())
    }
}
