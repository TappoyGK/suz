//! externブロックの関数宣言を解析し、先に収集したC構造体宣言を読み進める。
use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{ExternFunction, ExternParameter, Type},
    lexer::Kind,
};

impl Parser<'_, '_> {
    fn extern_parameter(&mut self) -> Result<ExternParameter, Diagnostic> {
        let modifier_location = self.location();
        // constと同じく文脈上の修飾語。keep: 型という従来の仮引数名は予約しない。
        let keep = self.token().kind == Kind::Ident("keep")
            && self
                .tokens
                .get(self.cursor + 1)
                .is_some_and(|t| matches!(t.kind, Kind::Ident(_)));
        if keep {
            self.cursor += 1;
        }
        let (name, location) = self.parameter_name()?;
        let mut read_only = false;
        let ty = if self.token().kind == Kind::Symbol("*") {
            self.cursor += 1;
            if self.token().kind == Kind::Ident("const") {
                read_only = true;
                self.cursor += 1;
            }
            let target = self.parse_type()?;
            // `?` を付けると `nil`（CのNULL）も渡せる（[ffi.nil-pointer]）。
            let nilable = self.token().kind == Kind::Symbol("?");
            if nilable {
                self.cursor += 1;
            }
            if read_only && target == Type::Void {
                if nilable {
                    self.failures.record(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "ffi.nil-pointer",
                            "*const void parameters cannot be nil-able"
                        ),
                    ));
                }
                Type::CPointer // 文字列のバイト列を渡す既存の契約を維持する。
            } else if target == Type::Void {
                // `*void` は書き込み可能な配列と、Suzの構造体の実体を受け取る（[ffi.arena-pointer]）。
                target.pointer().with_nilable(nilable)
            } else if target == Type::Unresolved
                || numeric_type(target)
                || matches!(target, Type::Struct(id) if self.structs[id].external.is_some())
            {
                target
                    .pointer()
                    .with_readonly(read_only)
                    .with_nilable(nilable)
            } else {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "ffi.pointer-type",
                        "C pointer parameters require a supported numeric type or an extern struct"
                    ),
                ));
                Type::Unresolved
            }
        } else {
            self.interrupt_type_allowed = true;
            let ty = self.function_parameter_type();
            self.interrupt_type_allowed = false;
            let ty = ty?;
            if ty.pointee().is_some() {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "ffi.pointer-type",
                        "use *const T or *T for an extern pointer parameter, not mut T or ref T"
                    ),
                ));
            }
            if ty == Type::Void {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("type.void", "parameters cannot have type void"),
                ));
            }
            ty
        };
        if keep && ty.pointee().is_none() && !matches!(ty, Type::CPointer | Type::Unresolved) {
            self.failures.record(modifier_location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("ffi.keep", "keep requires a C pointer parameter"),
            ));
        }
        // keepはABIを変えず、蓄積警告でCへの保持を判定するために残す。
        Ok(ExternParameter {
            keep,
            name,
            ty,
            location,
            read_only,
        })
    }

    pub(super) fn extern_block(&mut self) -> Result<Vec<ExternFunction>, Diagnostic> {
        self.cursor += 1;
        let Kind::Header(header) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("ffi.header", "extern requires a quoted C header name"),
            ));
        };
        let header = header.to_owned();
        self.cursor += 1;
        self.expect(FixedToken::Symbol("{"))?;
        self.newlines();
        let mut functions = Vec::new();
        let mut interrupt_safe = None;
        while self.token().kind != Kind::Symbol("}") {
            if self.skip_rejected_declaration() {
                self.newlines();
                continue;
            }
            // `@interrupt_safe` は直後の extern 関数の作用契約（[interrupt.safe]）。
            if self.token().kind == Kind::Symbol("@") && interrupt_safe.is_none() {
                let at = self.location();
                self.cursor += 1;
                if self.token().kind != Kind::Ident("interrupt_safe") {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "interrupt.safe",
                            "only @interrupt_safe can precede an extern function"
                        ),
                    ));
                }
                self.cursor += 1;
                if !matches!(self.token().kind, Kind::Newline) {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "interrupt.safe",
                            "@interrupt_safe must be on its own line before an extern function"
                        ),
                    ));
                }
                self.cursor += 1;
                if self.token().kind != Kind::Keyword("fn") {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "interrupt.safe",
                            "@interrupt_safe must directly precede an extern function"
                        ),
                    ));
                }
                interrupt_safe = Some(at);
                continue;
            }
            if self.token().kind == Kind::Keyword("struct") {
                let id = self
                    .structs
                    .binary_search_by_key(&self.cursor, |s| s.start)
                    .expect("collected extern struct");
                self.cursor = self.structs[id].end;
                if !matches!(
                    self.token().kind,
                    Kind::Newline | Kind::BlankLine | Kind::Symbol("}")
                ) {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "ffi.decl",
                            "extern declarations must be separated by a newline"
                        ),
                    ));
                }
                self.newlines();
                continue;
            }
            self.expect(FixedToken::Keyword("fn"))?;
            let location = self.location();
            // ほかのモジュールのファイルでは、名前のトークンがモジュールの内部名になっている。
            // Cの名前は、修飾を除いた綴りである（[module.qualified]）。
            let c_name = match self.token().kind {
                Kind::Ident(n) | Kind::Keyword(n) | Kind::TypeName(n) => {
                    crate::modules::local_name(n).to_owned()
                }
                _ => {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("ffi.decl", "expected a C function name"),
                    ));
                }
            };
            if c_name.starts_with("suz_") {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("ffi.name", "C names starting with suz_ are reserved"),
                ));
            }
            // 別名がなければ、Cの名前のトークンがSuzの名前を兼ねる。
            let unaliased = match self.token().kind {
                Kind::Ident(n) | Kind::Keyword(n) | Kind::TypeName(n) => n.to_owned(),
                _ => c_name.clone(),
            };
            self.cursor += 1;
            let name = if self.token().kind == Kind::Keyword("as") {
                self.cursor += 1;
                let Kind::Ident(n) = self.token().kind else {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("ffi.name", "expected a Suz alias"),
                    ));
                };
                self.cursor += 1;
                n.to_owned()
            } else {
                unaliased
            };
            self.check_name(super::names::Shape::Value, &name, location);
            // 予約語と型名をSuz側の呼び出し名にしない。
            let local = crate::modules::local_name(&name);
            if local == "main" || crate::lexer::reserved(local) {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("ffi.name", "C function requires a non-reserved Suz alias"),
                ));
            }
            let parameters =
                self.list(super::diagnostic_help::Start::Name, Self::extern_parameter)?;
            self.expect(FixedToken::Symbol("->"))?;
            let result = self.parse_type()?;
            let supported = |ty| numeric_type(ty) || matches!(ty, Type::Bool | Type::Unresolved);
            if !parameters.iter().all(|p| {
                p.ty == Type::CPointer
                    || p.ty.pointee().is_some()
                    || matches!(p.ty, Type::InterruptShape(..))
                    || supported(p.ty)
            }) || !(result == Type::Void || supported(result))
            {
                self.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("ffi.type", "unsupported C interface type"),
                ));
            }
            super::declarations::duplicates(
                parameters.iter().map(|p| (&p.name, p.location)),
                "fn.parameter-scope",
                &self.failures,
            );
            if !matches!(
                self.token().kind,
                Kind::Newline | Kind::BlankLine | Kind::Symbol("}")
            ) {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "ffi.decl",
                        "extern signatures have no body or error specification"
                    ),
                ));
            }
            functions.push(ExternFunction {
                header: header.clone(),
                c_name,
                name,
                file: self.layout.index(location.line),
                parameters,
                result,
                location,
                interrupt_safe: interrupt_safe.take(),
            });
            self.newlines();
        }
        self.cursor += 1;
        Ok(functions)
    }
}

/// extern関数とC構造体で共通の数値型。len_tやchar、汎用型はC ABIの型ではない。
pub(crate) fn numeric_type(ty: Type) -> bool {
    matches!(
        ty,
        Type::CInteger(_)
            | Type::Float(_)
            | Type::Integer(
                crate::ast::IntegerType::I8
                    | crate::ast::IntegerType::I16
                    | crate::ast::IntegerType::I32
                    | crate::ast::IntegerType::I64
                    | crate::ast::IntegerType::U8
                    | crate::ast::IntegerType::U16
                    | crate::ast::IntegerType::U32
                    | crate::ast::IntegerType::U64
            )
    )
}

/// `interrupt fn 名前` の `fnshape` は、Cから呼べる型だけを使い、失敗しない（[interrupt.pass]）。
/// 宣言の違反として、ほかの宣言の違反と位置で選ぶ。主位置は仮引数の名前とする。
pub(super) fn interrupt_shapes(program: &crate::ast::Program, failures: &super::ParseFailures) {
    let scalar = |ty: Type| numeric_type(ty) || matches!(ty, Type::Bool | Type::Unresolved);
    for function in &program.externs {
        for parameter in &function.parameters {
            let Type::InterruptShape(application, _) = parameter.ty else {
                continue;
            };
            let declaration = program.applications[application].declaration;
            let shape = &program.function_types[program.fnshapes[declaration].type_id];
            // 仮引数には [interrupt.pointer] のデータポインタも使える。
            if !shape.errors.is_empty()
                || !shape
                    .parameters
                    .iter()
                    .all(|&ty| scalar(ty) || matches!(ty, Type::CData(_)))
                || !(shape.result == Type::Void || scalar(shape.result))
            {
                failures.record(parameter.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "interrupt.pass",
                        "interrupt fn types passed to C must use C interface types and cannot fail"
                    ),
                ));
            }
        }
    }
}
