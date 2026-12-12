//! 配列型とnewの初期化を解析する。列挙の形をここで揃え、葉の評価順を保つ。
use super::{FixedToken, Parser};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Type},
    lexer::Kind,
};

impl Parser<'_, '_> {
    pub(super) fn array_type(&mut self, soa: bool) -> Result<Type, Diagnostic> {
        self.array_type_dimensions(false, soa).map(|(ty, _)| ty)
    }

    pub(super) fn array_type_dimensions(
        &mut self,
        names: bool,
        soa: bool,
    ) -> Result<(Type, Vec<crate::ast::arrays::Dimension>), Diagnostic> {
        let location = self.location();
        let mutable = match self.token().kind {
            Kind::Symbol("#") => true,
            Kind::Symbol(".") => false,
            _ => {
                return Err(self.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.type", "expected .[T] or #[T] array type"),
                ));
            }
        };
        self.cursor += 1;
        self.nested(location, |parser| {
            let open = parser.location();
            parser.expect(FixedToken::Symbol("["))?;
            let element = parser.parse_type()?;
            let mut invalid = element == Type::Unresolved;
            if element.leaf().generic() {
                parser.failures.record(location.error(ErrorKind::InvalidSource, crate::diagnostic!("num.places", "array element types require concrete types or named type parameters; use T instead of int or float")));
                invalid = true;
            }
            if element == Type::Void {
                parser.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.type", "array elements require a stored value type"),
                ));
                invalid = true;
            }
            if soa
                && !matches!(
                    element,
                    Type::Struct(_) | Type::Application(_) | Type::Parameter(_) | Type::Unresolved
                )
            {
                parser.failures.record(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.soa-type", "soa array elements must be structs"),
                ));
                invalid = true;
            }
            let mut dimensions = Vec::new();
            let mut dims = vec![None];
            let mut range_uses = Vec::new();
            let mut next_element = super::diagnostic_help::Start::Type;
            if parser.token().kind == Kind::Symbol(";") {
                next_element = super::diagnostic_help::Start::Dimension;
                parser.cursor += 1;
                dims.clear();
                loop {
                    match parser.token().kind {
                        Kind::Wildcard => {
                            dims.push(None);
                        }
                        Kind::Ident(name)
                            if let Some(index) =
                                parser.type_parameters.iter().position(|p| p.name == name) =>
                        {
                            // 型引数の次元には、添字の型である要求か事実が要る（[generic.needs-index]）。
                            if !parser.index_parameters.contains(&index)
                                && !parser.index_bindings.contains(&index)
                            {
                                parser.failures.record(parser.error(
                                    ErrorKind::InvalidSource,
                                    crate::diagnostic!(
                                        "generic.needs-index",
                                        "type parameter '{name}' in an array dimension requires @needs {name}: index"
                                    ),
                                ));
                            }
                            dims.push(Some(crate::ast::arrays::ArrayIndexType::Parameter(index)));
                        }
                        // `match type` のパターンでは、スコープにない型引数名を添字の型の束縛とする。
                        // 束縛した型引数は添字の型である事実を持つ（[match.type-pattern]）。
                        Kind::Ident(name)
                            if parser.type_pattern
                                && super::names::is_type_parameter_spelling(name) =>
                        {
                            parser.type_parameters.push(crate::ast::generics::TypeParameter {
                                name: name.into(),
                                location: parser.location(),
                            });
                            let index = parser.type_parameters.len() - 1;
                            parser.index_bindings.push(index);
                            dims.push(Some(crate::ast::arrays::ArrayIndexType::Parameter(index)));
                        }
                        Kind::Ident(name) if super::names::is_type_spelling(name) => {
                            if let Some(decl) = parser
                                .enum_names
                                .get(name)
                                .map(|&id| &parser.enums[id])
                                .filter(|d| !d.ty.is_error)
                            {
                                dims.push(Some(crate::ast::arrays::ArrayIndexType::Enum(decl.ty)));
                            } else if let Some(decl) =
                                parser.range_names.get(name).map(|&id| &parser.ranges[id])
                            {
                                range_uses.push((decl.ty.id, parser.location()));
                                dims.push(Some(crate::ast::arrays::ArrayIndexType::Range(decl.ty)));
                            } else {
                                if !parser.failures.invalid_types.borrow().contains_key(name) {
                                    parser.failures.record(parser.error(
                                    ErrorKind::InvalidSource,
                                    crate::diagnostic!(
                                        "array.enum-dimension",
                                        "unknown index type '{name}' in array dimension"
                                    ),
                                    ));
                                }
                                invalid = true;
                                dims.push(None);
                            }
                        }
                        Kind::Ident(name) if names => {
                            let location = parser.location();
                            parser.check_name(super::names::Shape::Value, name, location);
                            dimensions.push(crate::ast::arrays::Dimension {
                                name: name.into(),
                                index: dims.len(),
                                location,
                            });
                            dims.push(None);
                        }
                        _ => return Err(parser.error(ErrorKind::InvalidSource, crate::diagnostic!(
                            "array.dimension-bind", "dimension names require a non-nil array parameter or fix annotation; use _ here"
                        ))),
                    }
                    parser.cursor += 1;
                    let comma = parser.token().kind == Kind::Symbol(",");
                    if comma {
                        parser.cursor += 1;
                    }
                    if parser.token().kind == Kind::Symbol("]") {
                        if (location.line == parser.location().line) == comma {
                            return Err(parser.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "src.trailing-comma",
                                    "invalid trailing comma for array dimensions"
                                ),
                            ));
                        }
                        break;
                    }
                    if !comma {
                        let mut error = parser.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("src.list-comma", "array dimensions require commas"),
                        );
                        parser.missing_closer(&mut error, open, super::diagnostic_help::Start::Dimension);
                        return Err(error);
                    }
                }
            }
            parser.expect_close("]", open, next_element)?;
            let nilable = parser.token().kind == Kind::Symbol("?");
            if nilable {
                if !dimensions.is_empty() {
                    parser.failures.record(parser.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.dimension-bind",
                            "dimension names require a non-nil array type; use _ here"
                        ),
                    ));
                    invalid = true;
                }
                parser.cursor += 1;
            }
            if invalid {
                return Ok((Type::Unresolved, dimensions));
            }
            let arr_ty = {
                let mut apps = parser.applications.borrow_mut();
                apps.arrays.range_dim_uses.extend(range_uses);
                apps.arrays.intern_dims(element, dims, soa)
            };
            let Type::Array(id) = arr_ty else {
                unreachable!()
            };
            Ok((
                Type::ArrayRef {
                    id,
                    mutable,
                    nilable,
                },
                dimensions,
            ))
        })
    }

    pub(super) fn array_initializer(
        &mut self,
        readonly: bool,
        soa: bool,
        from_new: bool,
    ) -> Result<Expression, Diagnostic> {
        self.array_initializer_inner(readonly, true, soa, from_new)
    }

    fn has_top_level_fat_arrow(&self) -> bool {
        let mut idx = self.cursor;
        let mut depth = 0usize;
        while let Some(tok) = self.tokens.get(idx) {
            match tok.kind {
                Kind::Symbol("(" | "[" | "{") => depth += 1,
                Kind::Symbol(")" | "}") => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                Kind::Symbol("]") => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                Kind::Symbol("=>") if depth == 0 => return true,
                Kind::End => return false,
                _ => {}
            }
            idx += 1;
        }
        false
    }

    /// `名前[` の直後が `=>`、または軸名（`[name.value]`）に続く `,`・`:`・`=>` ならリダクションと識別する。
    pub(super) fn is_array_reduction(&self) -> bool {
        if self.token().kind != Kind::Symbol("[") {
            return false;
        }
        let Some(first) = self.tokens.get(self.cursor + 1) else {
            return false;
        };
        if first.kind == Kind::Symbol("=>") {
            return true;
        }
        if let Kind::Ident(axis_name) = first.kind
            && super::names::is_value_spelling(axis_name)
            && let Some(second) = self.tokens.get(self.cursor + 2)
            && matches!(second.kind, Kind::Symbol("," | ":" | "=>"))
        {
            return true;
        }
        false
    }

    fn parse_bulk_init_axes(&mut self) -> Result<Vec<crate::ast::BulkInitAxis>, Diagnostic> {
        let mut axes = Vec::new();
        if self.token().kind != Kind::Symbol("=>") {
            loop {
                let axis_loc = self.location();
                let Kind::Ident(axis_name) = self.token().kind else {
                    return Err(self.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("array.bulk", "bulk array axis must be an identifier"),
                    ));
                };
                self.check_name(super::names::Shape::Value, axis_name, axis_loc);
                self.cursor += 1;
                let length = if self.token().kind == Kind::Symbol(":") {
                    self.cursor += 1;
                    Some(self.expression()?)
                } else {
                    None
                };
                axes.push(crate::ast::BulkInitAxis {
                    name: axis_name.into(),
                    location: axis_loc,
                    length,
                });
                if self.token().kind == Kind::Symbol(",") {
                    self.cursor += 1;
                    if self.token().kind == Kind::Symbol("=>") {
                        return Err(self.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.bulk",
                                "trailing comma is not allowed in bulk array axes"
                            ),
                        ));
                    }
                } else {
                    break;
                }
            }
        }
        Ok(axes)
    }

    #[inline(never)]
    pub(super) fn array_reduction(
        &mut self,
        kind: crate::ast::ArrayReductionKind,
        location: crate::ast::Location,
    ) -> Result<Expression, Diagnostic> {
        let bracket_location = self.location();
        let (axes, value) = self.nested(bracket_location, |parser| {
            parser.expect(FixedToken::Symbol("["))?;
            let axes = parser.parse_bulk_init_axes()?;
            parser.expect(FixedToken::Symbol("=>"))?;
            let value = parser.expression()?;
            parser.expect_close(
                "]",
                bracket_location,
                super::diagnostic_help::Start::Expression,
            )?;
            Ok((axes, value))
        })?;
        let base_height = 1 + value.height.max(
            axes.iter()
                .filter_map(|a| a.length.as_ref().map(|e| e.height))
                .max()
                .unwrap_or(0),
        );
        self.check_height(base_height, location)?;
        let (fallback, fallback_location) =
            if kind.is_extremum() && self.token().kind == Kind::Keyword("or") {
                let or_location = self.location();
                self.check_height(base_height + 1, or_location)?;
                let previous_limit = self.limit_location.replace(or_location);
                self.cursor += 1;
                let handler = self.failure_handler();
                self.limit_location = previous_limit;
                (Some(handler?), Some(or_location))
            } else {
                (None, None)
            };
        let result = self.primary_node(
            ExpressionKind::ArrayReduction(Box::new(crate::ast::ArrayReduction {
                kind,
                axes,
                value: Box::new(value),
                bracket_location,
                fallback,
                fallback_location,
            })),
            location,
        )?;
        self.postfix(result)
    }

    fn array_initializer_inner(
        &mut self,
        readonly: bool,
        is_top_level: bool,
        soa: bool,
        from_new: bool,
    ) -> Result<Expression, Diagnostic> {
        let location = self.location();
        self.nested(location, |parser| {
            let open = parser.location();
            parser.expect(FixedToken::Symbol("["))?;
            if is_top_level && parser.has_top_level_fat_arrow() {
                if !from_new {
                    return Err(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.bulk",
                            "bulk array initialization requires 'new'"
                        ),
                    ));
                }
                let axes = parser.parse_bulk_init_axes()?;
                parser.expect(FixedToken::Symbol("=>"))?;
                let value = parser.expression()?;
                parser.expect_close("]", open, super::diagnostic_help::Start::Expression)?;
                let height = 1 + value.height.max(
                    axes.iter()
                        .filter_map(|a| a.length.as_ref().map(|e| e.height))
                        .max()
                        .unwrap_or(0),
                );
                parser.check_height(height, location)?;
                return Ok(Expression {
                    kind: ExpressionKind::ArrayBulkInit {
                        axes,
                        value: Box::new(value),
                        readonly,
                        soa,
                    },
                    location,
                    height,
                });
            }
            let mut items = Vec::new();
            let mut lengths = Vec::new();
            let mut keys = Vec::new();
            let mut repeated = false;
            let mut keyed = false;
            if parser.token().kind != Kind::Symbol("]") {
                items.push(parser.array_item()?);
                if parser.token().kind == Kind::Symbol(":") {
                    if items[0].1 {
                        return Err(location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.enum-init",
                                "enum array key must be an enum variant"
                            ),
                        ));
                    }
                    keyed = true;
                    let key = items.pop().unwrap().0;
                    parser.cursor += 1;
                    let value = parser.array_item()?;
                    keys.push(key);
                    items.push(value);
                } else if parser.token().kind == Kind::Symbol(";") {
                    if !is_top_level {
                        return Err(location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.enumeration",
                                "nested array rows cannot use repeated syntax"
                            ),
                        ));
                    }
                    if items[0].1 {
                        return Err(location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.enumeration",
                                "repeated initializer must be a value"
                            ),
                        ));
                    }
                    repeated = true;
                    parser.cursor += 1;
                    lengths.push(parser.expression()?);
                }
                loop {
                    let comma = parser.token().kind == Kind::Symbol(",");
                    if comma {
                        parser.cursor += 1;
                    }
                    if parser.token().kind == Kind::Symbol("]") {
                        if (open.line == parser.location().line) == comma {
                            return Err(parser.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "src.trailing-comma",
                                    "invalid trailing comma for array layout"
                                ),
                            ));
                        }
                        break;
                    }
                    if !comma {
                        let mut error = parser.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("src.list-comma", "array items require commas"),
                        );
                        parser.missing_closer(&mut error, open, super::diagnostic_help::Start::Expression);
                        return Err(error);
                    }
                    if repeated {
                        lengths.push(parser.expression()?);
                    } else if keyed {
                        let key = parser.expression()?;
                        if parser.token().kind != Kind::Symbol(":") {
                            return Err(parser.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enum-init",
                                    "expected ':' after enum array key"
                                ),
                            ));
                        }
                        parser.cursor += 1;
                        let value = parser.array_item()?;
                        keys.push(key);
                        items.push(value);
                    } else {
                        items.push(parser.array_item()?);
                        if parser.token().kind == Kind::Symbol(":") {
                            return Err(parser.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enum-init",
                                    "cannot mix keyed and unkeyed array items"
                                ),
                            ));
                        }
                    }
                }
            }
            parser.expect_close("]", open, super::diagnostic_help::Start::Expression)?;
            // 列挙を平坦化しても、元の角括弧の深さは後続の構文検査へ残す。
            let height = 1 + items
                .iter()
                .map(|(v, _)| v)
                .chain(&lengths)
                .chain(&keys)
                .map(|v| v.height)
                .max()
                .unwrap_or(0);
            parser.check_height(height, location)?;
            let mut key_groups = Vec::new();
            let values = if !repeated {
                let count = items.len();
                let mut flattened = Vec::new();
                let mut shape: Option<Vec<Expression>> = None;
                let mut child_key_groups: Option<Vec<Option<Vec<Vec<Expression>>>>> = None;
                let nested = items.first().is_some_and(|(_, is_row)| *is_row);
                for (value, is_row) in items {
                    if is_row {
                        if !nested {
                            return Err(location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enumeration",
                                    "cannot mix rows and values"
                                ),
                            ));
                        }
                        match value.kind {
                            ExpressionKind::ArrayInit {
                                values,
                                lengths,
                                key_groups: sub_keys,
                                repeated: false,
                                ..
                            } if !values.is_empty() => {
                                if let Some(previous) = &shape {
                                    let prev_keys = child_key_groups.as_mut().unwrap();
                                    if previous.len() != lengths.len() {
                                        return Err(location.error(
                                            ErrorKind::InvalidSource,
                                            crate::diagnostic!(
                                                "array.enumeration",
                                                "array rows must have equal shapes"
                                            ),
                                        ));
                                    }
                                    for (d, (slot, sub)) in
                                        prev_keys.iter_mut().zip(sub_keys).enumerate()
                                    {
                                        match (slot, sub) {
                                            (Some(acc), Some(more)) => acc.extend(more),
                                            (None, None) => {
                                                if dimension(&previous[d])
                                                    != dimension(&lengths[d])
                                                {
                                                    return Err(location.error(
                                                        ErrorKind::InvalidSource,
                                                        crate::diagnostic!(
                                                            "array.enumeration",
                                                            "array rows must have equal shapes"
                                                        ),
                                                    ));
                                                }
                                            }
                                            _ => {
                                                return Err(location.error(
                                                    ErrorKind::InvalidSource,
                                                    crate::diagnostic!(
                                                        "array.enumeration",
                                                        "cannot mix keyed and unkeyed rows at the same depth"
                                                    ),
                                                ));
                                            }
                                        }
                                    }
                                } else {
                                    shape = Some(lengths);
                                    child_key_groups = Some(sub_keys);
                                }
                                flattened.extend(values);
                            }
                            _ => {
                                return Err(location.error(
                                    ErrorKind::InvalidSource,
                                    crate::diagnostic!(
                                        "array.enumeration",
                                        "array rows must be nonempty rectangular enumerations"
                                    ),
                                ));
                            }
                        }
                    } else if nested {
                        return Err(location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!("array.enumeration", "cannot mix rows and values"),
                        ));
                    } else {
                        flattened.push(value);
                    }
                }
                lengths.push(parser.node(
                    ExpressionKind::Integer {
                        digits: count.to_string(),
                        negative: false,
                    },
                    location,
                )?);
                lengths.extend(shape.unwrap_or_default());
                key_groups.push(keyed.then_some(vec![keys]));
                key_groups.extend(child_key_groups.unwrap_or_default());
                flattened
            } else {
                items.into_iter().map(|(v, _)| v).collect()
            };
            Ok(Expression {
                kind: ExpressionKind::ArrayInit {
                    values,
                    lengths,
                    key_groups,
                    repeated,
                    readonly,
                    soa,
                },
                location,
                height,
            })
        })
    }
    fn array_item(&mut self) -> Result<(Expression, bool), Diagnostic> {
        if self.token().kind == Kind::Symbol("[") {
            Ok((
                self.array_initializer_inner(false, false, false, false)?,
                true,
            ))
        } else {
            Ok((self.expression()?, false))
        }
    }
}
fn dimension(expr: &Expression) -> &str {
    let ExpressionKind::Integer { digits, .. } = &expr.kind else {
        unreachable!()
    };
    digits
}
