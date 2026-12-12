//! fnshapeの前方宣言と型引数・要求を解析する。関数型の同一性は具体化後に決める。
use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{EnumDeclaration, FnShapeDeclaration, FunctionType, StructDeclaration, Type},
    lexer::Kind,
};

/// 型引数などの情報が増えても、名前の解決で宣言を毎回全件走査しない。
pub(super) fn name_index(declarations: &[FnShapeDeclaration]) -> super::NameIndex {
    std::rc::Rc::new(
        declarations
            .iter()
            .enumerate()
            .map(|(id, d)| (d.name.clone(), id))
            .collect(),
    )
}

#[allow(clippy::too_many_arguments)]
fn parser<'a, 's>(
    tokens: &'a crate::lexer::source::Lexed<'s>,
    enums: &'a [EnumDeclaration],
    enum_names: super::NameIndex,
    ranges: &'a [crate::ast::RangeDeclaration],
    range_names: super::NameIndex,
    structs: &'a [StructDeclaration],
    struct_names: super::NameIndex,
    declarations: &'a [FnShapeDeclaration],
    fnshape_names: super::NameIndex,
    applications: crate::ast::generics::Applications,
    need_groups: std::rc::Rc<super::need_groups::Groups>,
    failures: super::ParseFailures,
) -> Parser<'a, 's> {
    Parser {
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
        enum_names,
        ranges,
        range_names,
        structs,
        struct_names,
        fnshapes: declarations,
        fnshape_names,
        restricted_condition: false,
        cursor: 0,
        in_value: false,
        statement_start: None,
        depth: 0,
        limit_location: None,
        layout: Default::default(),
    }
}

pub(super) fn headers(
    tokens: &crate::lexer::source::Lexed<'_>,
    failures: super::ParseFailures,
) -> Result<Vec<FnShapeDeclaration>, Diagnostic> {
    let mut result = Vec::new();
    let mut p = parser(
        tokens,
        &[],
        Default::default(),
        &[],
        Default::default(),
        &[],
        Default::default(),
        &[],
        Default::default(),
        Default::default(),
        Default::default(),
        failures,
    );
    let mut depth = 0usize;
    while p.token().kind != Kind::End {
        if p.skip_rejected_declaration() {
            continue;
        }
        if depth == 0 && p.token().kind == Kind::Keyword("fnshape") {
            let start = p.cursor;
            p.cursor += 1;
            let location = p.location();
            let Kind::Ident(name) = p.token().kind else {
                let error = p.reserved_name("function type name").unwrap_or_else(|| {
                    location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("fnshape.decl", "expected a function type name"),
                    )
                });
                p.recover_type_declaration(start, error)?;
                continue;
            };
            p.check_name(super::names::Shape::Type, name, location);
            p.cursor += 1;
            let type_parameters = if p.token().kind == Kind::Symbol("[") {
                match p.generic_parameters() {
                    Ok(parameters) => parameters,
                    Err(error) => {
                        p.recover_type_declaration(start, error)?;
                        continue;
                    }
                }
            } else {
                Vec::new()
            };
            result.push(FnShapeDeclaration {
                plain_application: None,
                name: name.into(),
                location,
                start,
                end: 0,
                type_id: result.len(),
                type_parameters,
                needs: Vec::new(),
            });
            continue;
        }
        match p.token().kind {
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
            _ => {}
        }
        p.cursor += 1;
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve(
    tokens: &crate::lexer::source::Lexed<'_>,
    enums: &[EnumDeclaration],
    enum_names: &super::NameIndex,
    ranges: &[crate::ast::RangeDeclaration],
    range_names: &super::NameIndex,
    structs: &mut [StructDeclaration],
    struct_names: &super::NameIndex,
    declarations: &mut [FnShapeDeclaration],
    fnshape_names: &super::NameIndex,
    applications: crate::ast::generics::Applications,
    need_groups: std::rc::Rc<super::need_groups::Groups>,
    failures: super::ParseFailures,
) -> Result<Vec<FunctionType>, Diagnostic> {
    if declarations.is_empty() {
        return Ok(Vec::new());
    }
    let mut p = parser(
        tokens,
        enums,
        enum_names.clone(),
        ranges,
        range_names.clone(),
        structs,
        struct_names.clone(),
        declarations,
        fnshape_names.clone(),
        applications.clone(),
        need_groups,
        failures,
    );
    let mut ranges = std::collections::BTreeMap::new();
    // @needsを持たないソースでは、要求の位置を探す二度目の構文走査を行わない。
    if tokens.iter().any(|token| token.kind == Kind::Symbol("@")) {
        let mut depth = 0usize;
        while p.token().kind != Kind::End {
            if depth == 0 && p.token().kind == Kind::Symbol("@") {
                p.collect_need()?;
                continue;
            }
            if depth == 0 && p.token().kind == Kind::Keyword("fnshape") {
                ranges.insert(p.cursor, std::mem::take(&mut p.pending_needs));
            } else if depth == 0 && matches!(p.token().kind, Kind::Keyword(_)) {
                p.pending_needs.clear();
            }
            match p.token().kind {
                Kind::Symbol("{" | "(" | "[") => depth += 1,
                Kind::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
                _ => {}
            }
            p.cursor += 1;
        }
    }
    let mut raw = Vec::new();
    let mut metadata = Vec::new();
    for d in declarations.iter() {
        let parsed = (|| {
            p.cursor = d.start + 2;
            p.type_parameters = if p.token().kind == Kind::Symbol("[") {
                p.generic_parameters()?
            } else {
                Vec::new()
            };
            p.pending_needs = ranges.remove(&d.start).unwrap_or_default();
            let needs = p.declaration_needs()?;
            p.c_data_allowed = true;
            let parameters = p.list(
                super::diagnostic_help::Start::Type,
                Parser::function_parameter_type,
            );
            p.c_data_allowed = false;
            let parameters = parameters?;
            p.expect(FixedToken::Symbol("->"))?;
            let result = p.parse_type()?;
            let errors = p.error_spec()?;
            if parameters
                .iter()
                .chain([&result])
                .any(|ty| ty.leaf().generic())
            {
                p.failures.record(d.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "num.places",
                        "fnshape requires concrete types; int and float are not allowed"
                    ),
                ));
            }
            if parameters.contains(&Type::Void) {
                p.failures.record(d.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("type.void", "parameters cannot have type void"),
                ));
            }
            Ok::<_, Diagnostic>((
                FunctionType {
                    parameters,
                    result,
                    errors,
                },
                needs,
            ))
        })();
        match parsed {
            Ok((signature, needs)) => {
                raw.push(signature);
                metadata.push((p.cursor, needs));
            }
            Err(error) => {
                p.recover_type_declaration(d.start, error)?;
                // 宣言番号を保つだけの未解決署名。構文違反があるため意味検査には渡さない。
                raw.push(FunctionType {
                    parameters: Vec::new(),
                    result: Type::Unresolved,
                    errors: Vec::new(),
                });
                metadata.push((p.cursor, Vec::new()));
            }
        }
    }
    // 構造体を経由しない関数型の循環は、型引数の有無によらず拒否する。
    let applications = applications.borrow();
    let mut pending = vec![0; raw.len()];
    let mut parents = vec![Vec::new(); raw.len()];
    for (id, signature) in raw.iter().enumerate() {
        let mut types: Vec<_> = signature
            .parameters
            .iter()
            .copied()
            .chain([signature.result])
            .collect();
        while let Some(ty) = types.pop() {
            if let Type::StaticShape(app) | Type::Shape(app) = ty.leaf() {
                let app = &applications.entries[app];
                pending[id] += 1;
                parents[app.declaration].push(id);
                types.extend(&app.arguments);
            }
        }
    }
    let mut ready: std::collections::VecDeque<_> =
        (0..raw.len()).filter(|id| pending[*id] == 0).collect();
    let mut visited = vec![false; raw.len()];
    let mut order = Vec::new();
    while let Some(id) = ready.pop_front() {
        visited[id] = true;
        order.push(id);
        for &parent in &parents[id] {
            pending[parent] -= 1;
            if pending[parent] == 0 {
                ready.push_back(parent);
            }
        }
    }
    if let Some(id) = visited.iter().position(|done| !done) {
        p.failures.record(declarations[id].location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "fnshape.recursion",
                "function value type contains itself without passing through a struct"
            ),
        ));
        // 循環する署名を確定せず、後続の構文検査に必要な宣言番号だけを保つ。
        order.extend((0..raw.len()).filter(|&id| !visited[id]));
    }
    for (d, (end, needs)) in declarations.iter_mut().zip(metadata) {
        d.end = end;
        d.needs = needs;
    }
    for (type_id, &declaration) in order.iter().enumerate() {
        declarations[declaration].type_id = type_id;
    }
    Ok(order.into_iter().map(|id| raw[id].clone()).collect())
}
