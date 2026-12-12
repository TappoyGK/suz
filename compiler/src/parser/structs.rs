//! 構造体宣言を収集し、フィールドの名前・型・再帰とリテラルの構文を検査する。
//!
//! 利用元: [`crate::parser`]。
//! 主な対象規則: `[decl.duplicate]`、`[src.ident]`、`[struct.field]`、`[struct.literal]`、`[struct.nonempty]`、`[struct.recursion]`。

use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        EnumDeclaration, Expression, ExpressionKind, FieldInitializer, StructDeclaration,
        StructField, Type,
    },
    lexer::Kind,
};
use std::collections::BTreeSet;

impl Parser<'_, '_> {
    // with固有の解析を分離し、再帰する式解析のスタック使用量を増やさない。
    pub(super) fn with_expression(&mut self, target: Expression) -> Result<Expression, Diagnostic> {
        let location = self.location();
        // 丸括弧内では字句解析が改行トークンを省くため、物理行も確認する。
        if self.tokens[self.cursor - 1].line != location.line {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "struct.with-line",
                    "with must follow its target on the same line"
                ),
            ));
        }
        if self.restricted_condition {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "expr.struct-in-cond",
                    "with expressions in conditions require parentheses"
                ),
            ));
        }
        self.cursor += 1;
        self.check_height(target.height, location)?;
        let previous_limit = self.limit_location.replace(location);
        let fields = self.delimited_list(
            "{",
            "}",
            super::diagnostic_help::Start::Name,
            Self::with_field_initializer,
        );
        self.limit_location = previous_limit;
        let fields = fields?;
        if fields.is_empty() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("struct.with-fields", "with requires at least one field"),
            ));
        }
        self.primary_node(
            ExpressionKind::With {
                target: Box::new(target),
                fields,
            },
            location,
        )
    }

    pub(super) fn condition(&mut self) -> Result<Expression, Diagnostic> {
        self.restricted_expression(true)
    }

    fn with_field_initializer(&mut self) -> Result<FieldInitializer, Diagnostic> {
        // pos.x: 式は受け付けず、内側のwith式で更新するよう案内する。
        if self
            .tokens
            .get(self.cursor + 1)
            .is_some_and(|token| token.kind == Kind::Symbol("."))
        {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "struct.with-nested",
                    "with accepts direct fields only; use a nested with expression"
                ),
            ));
        }
        self.field_initializer()
    }

    pub(super) fn parenthesized_expression(&mut self) -> Result<Expression, Diagnostic> {
        self.restricted_expression(false)
    }

    fn restricted_expression(&mut self, restricted: bool) -> Result<Expression, Diagnostic> {
        let previous = std::mem::replace(&mut self.restricted_condition, restricted);
        let result = self.expression();
        self.restricted_condition = previous;
        result
    }

    fn field_declaration(&mut self) -> Result<StructField, Diagnostic> {
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            if let Some(error) = self.reserved_name("field name") {
                return Err(error);
            }
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("struct.field", "expected a field name"),
            ));
        };
        self.check_name(super::names::Shape::Value, name, location);
        let name = name.to_owned();
        self.cursor += 1;
        if self.token().kind != Kind::Symbol(":") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("struct.field", "field type is required"),
            ));
        }
        self.cursor += 1;
        let ty = if self.c_data_allowed {
            self.interrupt_type_allowed = true;
            let ty = self.function_parameter_type();
            self.interrupt_type_allowed = false;
            ty?
        } else {
            self.atomic_type_allowed = true;
            let ty = self.stored_type();
            self.atomic_type_allowed = false;
            ty?
        };
        if ty == Type::Void {
            self.failures.record(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("type.void", "field type cannot be void"),
            ));
        }
        Ok(StructField { name, ty, location })
    }
    pub(super) fn field_initializer(&mut self) -> Result<FieldInitializer, Diagnostic> {
        let location = self.location();
        let Kind::Ident(name) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("struct.literal", "expected a named field initializer"),
            ));
        };
        let name = name.to_owned();
        self.cursor += 1;
        let value = if self.token().kind == Kind::Symbol(":") {
            self.cursor += 1;
            self.expression()?
        } else {
            // 省略形も通常の名前参照にして、名前解決・型変換・評価順序を共通にする。
            self.node(ExpressionKind::Name(name.clone()), location)?
        };
        Ok(FieldInitializer {
            name,
            location,
            value,
        })
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect(
    tokens: &crate::lexer::source::Lexed<'_>,
    enums: &[EnumDeclaration],
    enum_names: &super::NameIndex,
    ranges: &[crate::ast::RangeDeclaration],
    range_names: &super::NameIndex,
    fnshapes: &[crate::ast::FnShapeDeclaration],
    fnshape_names: &super::NameIndex,
    applications: crate::ast::generics::Applications,
    need_groups: std::rc::Rc<super::need_groups::Groups>,
    failures: super::ParseFailures,
    layout: &crate::modules::Layout,
) -> Result<(Vec<StructDeclaration>, super::NameIndex), Diagnostic> {
    let mut p = Parser {
        failures,
        need_groups,
        applications,
        type_parameters: Vec::new(),
        pending_needs: Vec::new(),
        pending_contracts: Vec::new(),
        in_ensures: false,
        generic_functions: Default::default(),
        typeof_allowed: false,
        interrupt_type_allowed: false,
        atomic_type_allowed: false,
        c_data_allowed: false,
        type_pattern: false,
        index_parameters: Vec::new(),
        index_bindings: Vec::new(),
        allows: Vec::new(),
        tokens,
        fragments: &tokens.fragments,
        templates: &tokens.templates,
        enums,
        enum_names: enum_names.clone(),
        ranges,
        range_names: range_names.clone(),
        structs: &[],
        struct_names: Default::default(),
        fnshapes,
        fnshape_names: fnshape_names.clone(),
        restricted_condition: false,
        cursor: 0,
        in_value: false,
        statement_start: None,
        depth: 0,
        limit_location: None,
        layout: Default::default(),
    };
    let mut headers = Vec::<StructDeclaration>::new();
    let mut header_names = std::collections::BTreeMap::new();
    let mut requirement_ranges = Vec::new();
    let mut depth = 0usize;
    let mut external_header = None;
    let mut c_names = BTreeSet::new();
    while p.token().kind != Kind::End {
        if p.skip_rejected_declaration() {
            continue;
        }
        if depth == 0 && p.token().kind == Kind::Symbol("@") {
            p.collect_need()?;
            continue;
        }
        if depth == 0
            && matches!(
                p.token().kind,
                Kind::Keyword(
                    "fn" | "arena"
                        | "fnshape"
                        | "needs"
                        | "fix"
                        | "extern"
                        | "enum"
                        | "range"
                        | "error"
                )
            )
        {
            p.pending_needs.clear();
        }
        if depth == 0 && p.token().kind == Kind::Keyword("extern") {
            p.cursor += 1;
            let Kind::Header(header) = p.token().kind else {
                return Err(p.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("ffi.header", "extern requires a quoted C header name"),
                ));
            };
            external_header = Some(header.to_owned());
            p.cursor += 1;
            p.expect(FixedToken::Symbol("{"))?;
            depth = 1;
            continue;
        }
        if (depth == 0 || (depth == 1 && external_header.is_some()))
            && p.token().kind == Kind::Keyword("struct")
        {
            let start = p.cursor;
            let parsed = (|| {
                p.cursor += 1;
                let location = p.location();
                let external = if let Some(header) = &external_header {
                    // ほかのモジュールのファイルでは、タグのトークンがモジュールの内部名に
                    // なっていることがある。Cのタグは、修飾を除いた綴りである。
                    let c_name = match p.token().kind {
                        Kind::Ident(name) | Kind::Keyword(name) | Kind::TypeName(name) => {
                            crate::modules::local_name(name).to_owned()
                        }
                        _ => {
                            return Err(p.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!("ffi.struct", "expected a C struct tag"),
                            ));
                        }
                    };
                    if c_name.starts_with("suz_") {
                        p.failures.record(p.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "ffi.name",
                                "C names starting with suz_ are reserved"
                            ),
                        ));
                    }
                    // タグの重複は、ファイルごとに調べる（[ffi.duplicate]）。
                    if !c_names.insert((layout.index(p.token().line), c_name.clone())) {
                        p.failures.record(p.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("ffi.duplicate", "duplicate C struct tag"),
                        ));
                    }
                    if p.tokens
                        .get(p.cursor + 1)
                        .is_some_and(|t| t.kind == Kind::Keyword("as"))
                    {
                        p.cursor += 2;
                    }
                    Some(crate::ast::ExternStruct {
                        header: header.clone(),
                        c_name,
                    })
                } else {
                    None
                };
                let Kind::Ident(name) = p.token().kind else {
                    return Err(p.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("src.ident", "expected a struct name or Suz alias"),
                    ));
                };
                p.check_name(super::names::Shape::Type, name, p.location());
                let name = name.to_owned();
                p.cursor += 1;
                let type_parameters = if p.token().kind == Kind::Symbol("[") {
                    if external.is_some() {
                        p.failures.record(p.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "generic.parameters",
                                "extern structs cannot have type parameters"
                            ),
                        ));
                    }
                    p.generic_parameters()?
                } else {
                    Vec::new()
                };
                p.expect(FixedToken::Symbol("{"))?;
                let mut braces = 1;
                while braces != 0 {
                    match p.token().kind {
                        Kind::Symbol("{") => braces += 1,
                        Kind::Symbol("}") => braces -= 1,
                        // フィールドの解析で最初に不足する区切りを診断する。
                        // 先に EOF を報告すると、途中で遭遇した不正なトークンを隠す。
                        Kind::End => break,
                        _ => {}
                    }
                    p.cursor += 1;
                }
                Ok::<_, Diagnostic>(StructDeclaration {
                    symbolic: !type_parameters.is_empty(),
                    type_parameters,
                    needs: Vec::new(),
                    application: None,
                    // 行の範囲は、ファイルの配置が分かってから入れる（[sealed.self-module]）。
                    sealed: (external.is_none()
                        && start > 0
                        && p.tokens[start - 1].kind == Kind::Keyword("sealed"))
                    .then(Default::default),
                    external,
                    name,
                    location,
                    fields: Vec::new(),
                    start,
                    end: p.cursor,
                })
            })();
            match parsed {
                Ok(declaration) => {
                    requirement_ranges.push(std::mem::take(&mut p.pending_needs));
                    header_names.insert(declaration.name.clone(), headers.len());
                    headers.push(declaration);
                }
                Err(error) => {
                    p.recover_type_declaration(start, error)?;
                    p.pending_needs.clear();
                }
            }
            continue;
        }
        match p.token().kind {
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 {
            external_header = None;
        }
        p.cursor += 1;
    }
    let struct_names = std::rc::Rc::new(header_names);
    p.structs = &headers;
    p.struct_names = struct_names.clone();
    p.prepare_need_groups()?;
    let mut declarations = headers.clone();
    for (decl, ranges) in declarations.iter_mut().zip(requirement_ranges) {
        p.cursor = decl.start + 2;
        if decl.external.is_some() && p.token().kind == Kind::Keyword("as") {
            p.cursor += 2;
        }
        p.type_parameters = if p.token().kind == Kind::Symbol("[") {
            p.generic_parameters()?
        } else {
            Vec::new()
        };
        p.pending_needs = ranges;
        decl.needs = p.declaration_needs()?;
        // extern 構造体のフィールドには、Cのデータポインタと関数ポインタを書ける（[ffi.struct]）。
        p.c_data_allowed = decl.external.is_some();
        let fields = p.delimited_list(
            "{",
            "}",
            super::diagnostic_help::Start::Name,
            Parser::field_declaration,
        );
        p.c_data_allowed = false;
        decl.fields = match fields {
            Ok(fields) => fields,
            Err(error) => {
                p.recover_type_declaration(decl.start, error)?;
                continue;
            }
        };
        if decl.fields.is_empty() {
            p.failures.record(decl.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("struct.nonempty", "struct requires at least one field"),
            ));
        }
        for field in &decl.fields {
            if decl.external.is_some()
                && field.ty != Type::Unresolved
                && !super::ffi::numeric_type(field.ty)
                && !matches!(field.ty, Type::CData(_) | Type::InterruptShape(..))
            {
                p.failures.record(field.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "ffi.struct",
                        "C struct fields require supported numeric types"
                    ),
                ));
            }
        }
        super::declarations::duplicates(
            decl.fields.iter().map(|f| (&f.name, f.location)),
            "struct.field",
            &p.failures,
        );
    }
    Ok((declarations, struct_names))
}

/// 既存の宣言を変更しない具体化では、追加した宣言だけを検査する。
/// 既存部分から追加部分へ新しい辺は生じないため、既に検査した頂点は辿らない。
pub(crate) fn validate_layout_range<'a>(
    start: usize,
    end: usize,
    declaration: impl Fn(usize) -> &'a StructDeclaration,
    arrays: &crate::ast::arrays::Types,
) -> Result<(), Diagnostic> {
    if start == end {
        return Ok(());
    }
    let mut first: Option<Diagnostic> = None;
    for include_pointers in [false, true] {
        // 先に値だけの循環を調べ、その後に非nilポインタを含む初期化の循環を調べる。
        // nilableの辺は初期化をnilで打ち切れるため、後者の依存から除く。
        let dependencies: Vec<Vec<_>> = (start..end)
            .map(|id| {
                let decl = declaration(id);
                decl.fields
                    .iter()
                    .filter_map(|field| {
                        let mut ty = field.ty;
                        if include_pointers {
                            loop {
                                if let Some(inner) = ty.pointee() {
                                    if ty.is_nilable() {
                                        return None;
                                    }
                                    ty = inner;
                                } else if let Type::ArrayRef { id, nilable, .. } = ty {
                                    if nilable {
                                        return None;
                                    }
                                    let array = arrays.get(id);
                                    // 一次元はnew #[]や.[]で初期化を打ち切れる。多次元は初期値が必要。
                                    if array.rank() == 1 {
                                        return None;
                                    }
                                    ty = array.element;
                                } else {
                                    break;
                                }
                            }
                        }
                        // つまみは値のバッファを持つので、値による依存とする。
                        if let Type::Knob(crate::ast::KnobLeaf::Struct(child)) = ty {
                            ty = Type::Struct(child);
                        }
                        if let Type::Struct(child) = ty {
                            (child >= start).then_some((child, field))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .collect();
        let mut states = vec![0; end - start];
        for root in start..end {
            if states[root - start] != 0 {
                continue;
            }
            states[root - start] = 1;
            let mut stack = vec![(root, 0)];
            while let Some(&mut (id, ref mut next)) = stack.last_mut() {
                if *next == dependencies[id - start].len() {
                    states[id - start] = 2;
                    stack.pop();
                    continue;
                }
                let (child, field) = dependencies[id - start][*next];
                *next += 1;
                if states[child - start] == 1 {
                    let cycle_start = stack.iter().position(|&(id, _)| id == child).unwrap();
                    let location = stack[cycle_start..]
                        .iter()
                        .map(|&(id, _)| declaration(id).location)
                        .min_by_key(|location| (location.line, location.column))
                        .unwrap();
                    let mut error = if !include_pointers {
                        location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "struct.recursion",
                                "struct contains itself by value"
                            ),
                        )
                    } else {
                        let fields = stack[cycle_start..]
                            .iter()
                            .map(|&(id, next)| {
                                format!(
                                    "{}.{}",
                                    declaration(id).name,
                                    dependencies[id - start][next - 1].1.name
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" -> ");
                        location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "arena.recursive-struct",
                                "non-nil initialization cycle: {}",
                                fields
                            ),
                        )
                    };
                    error.related.push(field.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            if include_pointers {
                                "arena.recursive-struct"
                            } else {
                                "struct.recursion"
                            },
                            "field closes this type dependency cycle"
                        ),
                    ));
                    // 同じ宣言で値による循環と必須初期化の循環が成立すれば、値による循環を優先する。
                    if first
                        .as_ref()
                        .is_none_or(|old| (error.line, error.column) < (old.line, old.column))
                    {
                        first = Some(error);
                    }
                }
                if states[child - start] == 0 {
                    states[child - start] = 1;
                    stack.push((child, 0));
                }
            }
        }
    }
    first.map_or(Ok(()), Err)
}
