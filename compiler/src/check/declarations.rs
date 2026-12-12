//! トップレベル宣言の初期値を定数式として検査する。fixの依存を解決し、評価済みの定数を作る。
//!
//! 利用元: [`crate::check::functions`]。
//! 主な対象規則: `[const.expression]`、`[const.initializer]`、`[decl.duplicate]`。

use super::{
    constants, diagnostics, expression::coerced as expression, ir::CheckedExpression,
    statements::Binding,
};
use crate::check::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FailureHandler, Location, TopLevelBinding},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn dependencies(
    expr: &Expression,
    names: &mut Vec<(String, Location)>,
) -> Result<(), Diagnostic> {
    match &expr.kind {
        ExpressionKind::ArrayInit {
            values,
            lengths,
            repeated,
            ..
        } => {
            for value in values {
                dependencies(value, names)?;
            }
            for length in lengths {
                if *repeated
                    && matches!(
                        &length.kind,
                        ExpressionKind::Name(name) if crate::parser::names::is_type_spelling(name)
                    )
                {
                    continue;
                }
                dependencies(length, names)?;
            }
        }
        ExpressionKind::ArrayBulkInit { .. } => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "array allocation is not a constant expression"
                ),
            ));
        }
        ExpressionKind::ArrayReduction(_) => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "array reduction is not a constant expression"
                ),
            ));
        }
        ExpressionKind::TextBuffer { .. } => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.expression", "textbuf is not a constant expression"),
            ));
        }
        ExpressionKind::New(inner) => {
            let message = if matches!(
                inner.kind,
                ExpressionKind::ArrayInit { .. } | ExpressionKind::ArrayBulkInit { .. }
            ) {
                crate::diagnostic!(
                    "const.expression",
                    "array allocation is not a constant expression"
                )
            } else {
                crate::diagnostic!("const.expression", "new is not a constant expression")
            };
            return Err(expr.location.error(ErrorKind::InvalidSource, message));
        }
        ExpressionKind::AtomicInit(_) => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.expression", "atomic is not a constant expression"),
            ));
        }
        ExpressionKind::KnobInit(_) => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.expression", "knob is not a constant expression"),
            ));
        }
        ExpressionKind::MethodCall { .. } | ExpressionKind::Receiver { .. } => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "method calls are not constant expressions"
                ),
            ));
        }
        ExpressionKind::Panic(_) => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.expression", "panic is not constant"),
            ));
        }
        ExpressionKind::Closure(_) => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("fn.value-const", "closures are not constant expressions"),
            ));
        }
        ExpressionKind::Slice {
            target,
            start,
            end,
            fallback,
            ..
        } => {
            dependencies(target, names)?;
            for bound in [start, end].into_iter().flatten() {
                dependencies(bound, names)?;
            }
            handler_dependencies(fallback, names)?;
        }
        ExpressionKind::MultiIndex {
            target,
            indices,
            fallback,
            ..
        } => {
            dependencies(target, names)?;
            for index in indices {
                dependencies(index, names)?;
            }
            handler_dependencies(fallback, names)?;
        }
        ExpressionKind::Template(parts) => {
            for part in parts {
                if let crate::ast::TemplatePart::Value(value) = part {
                    dependencies(value, names)?;
                }
            }
        }
        ExpressionKind::With { target, fields } => {
            dependencies(target, names)?;
            for field in fields {
                dependencies(&field.value, names)?;
            }
        }
        ExpressionKind::Struct { fields, .. } => {
            for field in fields {
                dependencies(&field.value, names)?;
            }
        }
        ExpressionKind::Field { target, .. } => dependencies(target, names)?,
        ExpressionKind::Name(name) => names.push((name.clone(), expr.location)),
        ExpressionKind::Nil
        | ExpressionKind::FunctionValue { .. }
        | ExpressionKind::Integer { .. }
        | ExpressionKind::Float(_)
        | ExpressionKind::Char(_)
        | ExpressionKind::Bool(_)
        | ExpressionKind::Embed { .. }
        | ExpressionKind::Variant { .. } => {}
        ExpressionKind::Group(inner)
        | ExpressionKind::Negate(inner)
        | ExpressionKind::Deref(inner)
        | ExpressionKind::CBytes(inner)
        | ExpressionKind::CByteLen(inner)
        | ExpressionKind::Len(inner)
        | ExpressionKind::Not(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner) => dependencies(inner, names)?,
        ExpressionKind::TextAppend { left, right }
        | ExpressionKind::Disjoint(left, right)
        | ExpressionKind::Binary { left, right, .. }
        | ExpressionKind::Logical { left, right, .. } => {
            dependencies(left, names)?;
            dependencies(right, names)?;
        }
        ExpressionKind::Comparison { operands, .. } => {
            for operand in operands {
                dependencies(operand, names)?;
            }
        }
        ExpressionKind::ArithmeticHandler { operand, fallback }
        | ExpressionKind::Cast {
            operand, fallback, ..
        } => {
            dependencies(operand, names)?;
            handler_dependencies(fallback, names)?;
        }
        ExpressionKind::Void
        | ExpressionKind::Call { .. }
        | ExpressionKind::Invoke { .. }
        | ExpressionKind::Block { .. }
        | ExpressionKind::If { .. }
        | ExpressionKind::Match { .. }
        | ExpressionKind::MatchType { .. } => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "value blocks are not constant expressions"
                ),
            ));
        }
    }
    Ok(())
}

fn handler_dependencies(
    fallback: &Option<FailureHandler>,
    names: &mut Vec<(String, Location)>,
) -> Result<(), Diagnostic> {
    match fallback {
        Some(FailureHandler::Errors(handler)) => Err(handler.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "const.expression",
                "error handlers are not constant expressions"
            ),
        )),
        Some(FailureHandler::Value(value)) => dependencies(value, names),
        Some(FailureHandler::Return { location, .. } | FailureHandler::Fail { location, .. }) => {
            Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "control transfers are not constant expressions"
                ),
            ))
        }
        Some(FailureHandler::Ignore(ignore)) => Err(ignore.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "const.expression",
                "control transfers are not constant expressions"
            ),
        )),
        None => Ok(()),
    }
}

struct Resolver<'a> {
    declarations: BTreeMap<String, &'a TopLevelBinding>,
    ranges: Vec<crate::ast::RangeDeclaration>,
    resolved_ranges: Vec<bool>,
    visiting_ranges: BTreeSet<usize>,
    bindings: Scope,
    visiting: BTreeSet<String>,
    warnings: Vec<Location>,
}

impl Resolver<'_> {
    fn resolve_dependencies(&mut self, expr: &Expression) -> Result<(), Diagnostic> {
        let mut names = Vec::new();
        let mut failures = super::failures::Failures::default();
        failures.accept(dependencies(expr, &mut names));
        // 非定数の構文を見つける前に読んだ名前にも、独立した違反があり得る。
        for (dependency, location) in names {
            failures.accept(self.resolve(&dependency, location));
        }
        failures.finish()
    }

    fn resolve_range(&mut self, id: usize) -> Result<(), Diagnostic> {
        if let Some(error) = self.bindings.invalid_ranges.get(&id) {
            return Err(error.clone());
        }
        if self.resolved_ranges[id] {
            return Ok(());
        }
        if !self.visiting_ranges.insert(id) {
            return Err(self.ranges[id].location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.initializer", "cyclic constant dependency"),
            ));
        }
        let result = self.range_initializer(id);
        self.visiting_ranges.remove(&id);
        if let Err(error) = &result {
            std::rc::Rc::make_mut(&mut self.bindings.invalid_ranges).insert(id, error.clone());
        }
        result
    }

    fn range_initializer(&mut self, id: usize) -> Result<(), Diagnostic> {
        let decl = self.ranges[id].clone();
        let lo = self.evaluate_range_bound(&decl.start_expr)?;
        let hi_raw = self.evaluate_range_bound(&decl.end_expr)?;
        let hi = if decl.inclusive {
            hi_raw
        } else {
            hi_raw
                .sub(crate::numeric::Int::from_i128(1))
                .ok_or_else(|| {
                    decl.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("range.bounds", "range bounds exceed base type"),
                    )
                })?
        };
        if lo > hi {
            return Err(decl.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("range.bounds", "range must contain at least one value"),
            ));
        }
        let (base_min, base_max) = decl.ty.base.bounds();
        if lo < crate::numeric::Int::from_i128(base_min)
            || hi > crate::numeric::Int::from_i128(base_max)
        {
            return Err(decl.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "range.bounds",
                    "range bounds exceed base type {}",
                    decl.ty.base.name()
                ),
            ));
        }
        let min = lo.to_i128().expect("range min fits in i128");
        let max = hi.to_i128().expect("range max fits in i128");
        self.ranges[id].ty.set_bounds(min, max);
        self.resolved_ranges[id] = true;
        debug_assert_eq!(std::rc::Rc::strong_count(&self.bindings.ranges), 1);
        std::rc::Rc::make_mut(&mut self.bindings.ranges)[id]
            .ty
            .set_bounds(min, max);
        self.bindings
            .structs
            .arrays
            .borrow_mut()
            .patch_ranges(&self.ranges);
        Ok(())
    }

    fn resolve_type_ranges(
        &mut self,
        ty: crate::ast::Type,
        location: Location,
    ) -> Result<(), Diagnostic> {
        match ty.leaf() {
            crate::ast::Type::Range(r)
            | crate::ast::Type::Atomic(crate::ast::AtomicLeaf::Range(r))
            | crate::ast::Type::Knob(crate::ast::KnobLeaf::Scalar(
                crate::ast::AtomicLeaf::Range(r),
            )) => self.resolve_range(r.id)?,
            crate::ast::Type::Array(id) | crate::ast::Type::ArrayRef { id, .. } => {
                let (element, dims) = {
                    let arrays = self.bindings.structs.arrays.borrow();
                    let arr = arrays.get(id);
                    (arr.element, arr.dims.clone())
                };
                self.resolve_type_ranges(element, location)?;
                for dim in dims.into_iter().flatten() {
                    if let crate::ast::arrays::ArrayIndexType::Range(r) = dim {
                        self.resolve_range(r.id)?;
                        let resolved_dim =
                            crate::ast::arrays::ArrayIndexType::Range(self.ranges[r.id].ty);
                        if resolved_dim.count_len().is_none() {
                            let dim_loc = self
                                .bindings
                                .structs
                                .arrays
                                .borrow()
                                .range_dim_uses
                                .iter()
                                .find(|&&(rid, loc)| {
                                    rid == r.id
                                        && (loc.line > location.line
                                            || (loc.line == location.line
                                                && loc.column >= location.column))
                                })
                                .map(|&(_, loc)| loc)
                                .unwrap_or(location);
                            return Err(dim_loc.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.layout",
                                    "range type '{}' has too many elements for an array dimension",
                                    self.ranges[r.id].name
                                ),
                            ));
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn resolve_expr_range_dims(&mut self, expr: &Expression) -> Result<(), Diagnostic> {
        match &expr.kind {
            ExpressionKind::ArrayInit {
                values,
                lengths,
                repeated,
                ..
            } => {
                for value in values {
                    self.resolve_expr_range_dims(value)?;
                }
                for length in lengths {
                    if *repeated
                        && let ExpressionKind::Name(name) = &length.kind
                        && crate::parser::names::is_type_spelling(name)
                        && let Some(&id) = self.bindings.range_names.get(name.as_str())
                    {
                        self.resolve_range(id)?;
                        continue;
                    }
                    self.resolve_expr_range_dims(length)?;
                }
            }
            ExpressionKind::Group(inner)
            | ExpressionKind::Len(inner)
            | ExpressionKind::Negate(inner)
            | ExpressionKind::Not(inner)
            | ExpressionKind::BitNot(inner)
            | ExpressionKind::WrapNegate(inner)
            | ExpressionKind::SaturatingNegate(inner)
            | ExpressionKind::Deref(inner)
            | ExpressionKind::CBytes(inner)
            | ExpressionKind::CByteLen(inner) => self.resolve_expr_range_dims(inner)?,
            ExpressionKind::Binary { left, right, .. }
            | ExpressionKind::Disjoint(left, right)
            | ExpressionKind::Logical { left, right, .. }
            | ExpressionKind::TextAppend { left, right } => {
                self.resolve_expr_range_dims(left)?;
                self.resolve_expr_range_dims(right)?;
            }
            ExpressionKind::Slice {
                target,
                start,
                end,
                fallback,
                ..
            } => {
                self.resolve_expr_range_dims(target)?;
                for bound in [start, end].into_iter().flatten() {
                    self.resolve_expr_range_dims(bound)?;
                }
                if let Some(FailureHandler::Value(v)) = fallback {
                    self.resolve_expr_range_dims(v)?;
                }
            }
            ExpressionKind::Field { target, .. } => self.resolve_expr_range_dims(target)?,
            ExpressionKind::Struct { fields, .. } => {
                for field in fields {
                    self.resolve_expr_range_dims(&field.value)?;
                }
            }
            ExpressionKind::With { target, fields } => {
                self.resolve_expr_range_dims(target)?;
                for field in fields {
                    self.resolve_expr_range_dims(&field.value)?;
                }
            }
            ExpressionKind::Cast {
                operand, fallback, ..
            }
            | ExpressionKind::ArithmeticHandler { operand, fallback } => {
                self.resolve_expr_range_dims(operand)?;
                if let Some(FailureHandler::Value(v)) = fallback {
                    self.resolve_expr_range_dims(v)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn evaluate_range_bound(
        &mut self,
        expr: &Expression,
    ) -> Result<crate::numeric::Int, Diagnostic> {
        self.resolve_dependencies(expr)?;
        let mut scope = self.bindings.clone();
        scope.constant_initializer = true;
        let checked = super::exact::comparison_value(expr, &scope)?;
        if super::ffi::uses_c_environment(&checked) {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "C-dependent values are not constant expressions"
                ),
            ));
        }
        if checked.ty != crate::ast::Type::Exact && !checked.ty.is_integer() {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("range.bounds", "range bounds must be integer constants"),
            ));
        }
        diagnostics::collect(&checked, &mut self.warnings);
        let evaluated = constants::evaluate(&checked)?.ok_or_else(|| {
            expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("range.bounds", "range bounds must be constant expressions"),
            )
        })?;
        super::exact::constant(&evaluated).ok_or_else(|| {
            expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("range.bounds", "range bounds must be integer constants"),
            )
        })
    }

    fn resolve(&mut self, name: &str, location: Location) -> Result<(), Diagnostic> {
        if let Some(error) = self.bindings.invalid_constants.get(name) {
            return Err(error.clone());
        }
        if self.bindings.contains_key(name) {
            return Ok(());
        }
        let declaration = *self.declarations.get(name).ok_or_else(|| {
            location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.expression", "'{name}' is not a constant"),
            )
        })?;
        if !self.visiting.insert(name.to_owned()) {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("const.initializer", "cyclic constant dependency"),
            ));
        }
        let value = match self.initializer(declaration) {
            Ok(value) => value,
            Err(error) => {
                self.visiting.remove(name);
                std::rc::Rc::make_mut(&mut self.bindings.invalid_constants)
                    .insert(name.to_owned(), error.clone());
                if let Some(annotation) = declaration.annotation
                    && let Ok(ty) = self
                        .bindings
                        .resolve_type_at(annotation, declaration.location)
                {
                    std::rc::Rc::make_mut(&mut self.bindings.unavailable_types)
                        .insert(name.to_owned(), ty);
                }
                return Err(error);
            }
        };
        // initializer の一時スコープは戻り時に破棄済み。共有表の全件コピーを起こさない。
        debug_assert_eq!(std::rc::Rc::strong_count(&self.bindings.constants), 1);
        std::rc::Rc::make_mut(&mut self.bindings.constants).insert(
            name.to_owned(),
            Binding {
                loop_variable: false,
                // 定数はローカル変数の格納先ではなく、評価済みの値として置き換える。
                id: 0,
                ty: value.ty,
                mutable: false,
                parameter: false,
                assigned: Default::default(),
                location: declaration.location,
                constant: Some(value),
            },
        );
        self.visiting.remove(name);
        Ok(())
    }
    fn initializer(
        &mut self,
        declaration: &TopLevelBinding,
    ) -> Result<CheckedExpression, Diagnostic> {
        // C固有整数型の注釈を付けたfixは、整数リテラルだけを初期値にする。
        // 範囲は生成Cのコンパイル時に検査し、Suzの定数式には含めない。初期値の依存を解決する前に
        // 判定し、関数呼び出しなどの初期値も同じ規則で拒否する。
        if let Some(ty @ crate::ast::Type::CInteger(_)) = declaration.annotation {
            let Some(value) = super::ffi::literal(&declaration.initializer, ty)? else {
                return Err(declaration.initializer.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "const.initializer",
                        "a top-level fix of a C integer type requires an integer literal initializer"
                    ),
                ));
            };
            self.bindings
                .outputs
                .c_integer_constants
                .borrow_mut()
                .push(value.clone());
            return Ok(value);
        }
        // 選択されない分岐も含めて、すべての依存を解決する。
        // 定数式の文法・型・循環の判定は短絡評価に左右されない。
        self.resolve_dependencies(&declaration.initializer)?;
        if let Some(ty) = declaration.annotation {
            self.resolve_type_ranges(ty, declaration.location)?;
        }
        self.resolve_expr_range_dims(&declaration.initializer)?;
        let mut scope = self.bindings.clone();
        scope.constant_initializer = true;
        let annotation = declaration
            .annotation
            .map(|ty| scope.resolve_type_at(ty, declaration.location))
            .transpose()?;
        let checked = expression(&declaration.initializer, annotation, &scope)?;
        if super::ffi::uses_c_environment(&checked) {
            return Err(declaration.initializer.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "C-dependent values are not constant expressions"
                ),
            ));
        }
        diagnostics::collect(&checked, &mut self.warnings);
        let value = constants::evaluate(&checked)?.ok_or_else(|| {
            declaration.location.error(
                ErrorKind::Unsupported,
                crate::diagnostic!(
                    "const.initializer",
                    "this constant expression is not implemented"
                ),
            )
        })?;
        super::text::register_constants(&value, &self.bindings);
        Ok(value)
    }
}

fn prepare_ranges<'a>(
    declarations: &'a [TopLevelBinding],
    enums: &[crate::ast::EnumDeclaration],
    ranges: &[crate::ast::RangeDeclaration],
    scope: Scope,
) -> Result<Resolver<'a>, Diagnostic> {
    let mut resolver = Resolver {
        declarations: BTreeMap::new(),
        ranges: ranges.to_vec(),
        resolved_ranges: vec![false; ranges.len()],
        visiting_ranges: BTreeSet::new(),
        bindings: Scope {
            enums: std::rc::Rc::new(enums.to_vec()),
            ranges: std::rc::Rc::new(ranges.to_vec()),
            ..scope
        },
        visiting: BTreeSet::new(),
        warnings: Vec::new(),
    };
    for declaration in declarations {
        if resolver.bindings.is_type_name(&declaration.name)
            || declaration.name == "main"
            || resolver
                .declarations
                .insert(declaration.name.clone(), declaration)
                .is_some()
        {
            return Err(declaration.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "decl.duplicate",
                    "duplicate declaration '{}'",
                    declaration.name
                ),
            ));
        }
    }
    for id in 0..ranges.len() {
        // 不正な上下限は未確定のまま残し、利用時には原因の診断を返す。
        let _ = resolver.resolve_range(id);
    }
    Ok(resolver)
}

/// 値域の確定前には、その上下限から参照される定数だけを評価する。
pub(super) fn resolve_ranges(
    declarations: &[TopLevelBinding],
    enums: &[crate::ast::EnumDeclaration],
    ranges: &[crate::ast::RangeDeclaration],
    scope: Scope,
) -> Result<Vec<crate::ast::RangeDeclaration>, Diagnostic> {
    Ok(prepare_ranges(declarations, enums, ranges, scope)?.ranges)
}

pub(super) fn resolve(
    declarations: &[TopLevelBinding],
    enums: &[crate::ast::EnumDeclaration],
    ranges: &[crate::ast::RangeDeclaration],
    scope: Scope,
) -> Result<(Scope, Vec<crate::ast::RangeDeclaration>, Vec<Location>), Diagnostic> {
    let mut resolver = prepare_ranges(declarations, enums, ranges, scope)?;
    for declaration in declarations {
        // 失敗した定数は別表に保持し、独立した定数と関数本体の検査を続ける。
        // 不正な値を定数表へ挿入しないので、その値に依存する判定は行わない。
        let _ = resolver.resolve(&declaration.name, declaration.location);
    }
    Ok((resolver.bindings, resolver.ranges, resolver.warnings))
}

#[cfg(test)]
mod tests;
