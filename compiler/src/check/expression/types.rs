//! 式の型推論（`operand_type`・`default_type`・`branch_type`）とリテラル検査を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[expr.operator-types]`、`[lit.float-range]`、`[lit.range]`、`[type.literal-default]`。
use super::super::{
    generic::domain,
    ir::{CheckedExpression, Value},
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FloatType, IntegerType, Location, Type},
};

// 比較結果のboolをオペランドの型として使わない。
pub(in crate::check) fn operand_type(expr: &Expression, bindings: &Scope) -> Option<Type> {
    let key = std::ptr::from_ref(expr) as usize;
    if bindings.hint_depth.get() > 0
        && let Some(ty) = bindings.type_hints.borrow().get(&key)
    {
        return *ty;
    }
    let ty = operand_type_inner(expr, bindings).filter(|ty| {
        bindings.invalid_ranges.is_empty() || bindings.require_type_ranges(*ty).is_ok()
    });
    if bindings.hint_depth.get() > 0 {
        bindings.type_hints.borrow_mut().insert(key, ty);
    }
    ty
}

fn operand_type_inner(expr: &Expression, bindings: &Scope) -> Option<Type> {
    if !bindings.named.needs.is_empty()
        && bindings.named.type_arguments.is_none()
        && let Some(ty) = super::super::type_parameters::hint(expr, bindings)
    {
        return Some(ty);
    }
    #[cfg(test)]
    super::super::generic::work();
    match &expr.kind {
        ExpressionKind::ArrayInit {
            values,
            lengths,
            key_groups,
            repeated,
            soa,
            ..
        } => {
            let element = values
                .first()
                .map(|v| operand_type(v, bindings).unwrap_or_else(|| default_type(v, bindings)))?;
            let dims: Vec<Option<crate::ast::arrays::ArrayIndexType>> = if *repeated {
                lengths
                    .iter()
                    .map(|length| match &length.kind {
                        ExpressionKind::Name(name)
                            if crate::parser::names::is_type_spelling(name) =>
                        {
                            bindings
                                .enum_names
                                .get(name.as_str())
                                .map(|&id| &bindings.enums[id])
                                .filter(|d| !d.ty.is_error)
                                .map(|d| crate::ast::arrays::ArrayIndexType::Enum(d.ty))
                                .or_else(|| {
                                    bindings.range_names.get(name.as_str()).map(|&id| {
                                        crate::ast::arrays::ArrayIndexType::Range(
                                            bindings.ranges[id].ty,
                                        )
                                    })
                                })
                        }
                        _ => None,
                    })
                    .collect()
            } else {
                key_groups
                    .iter()
                    .map(|group| {
                        group
                            .as_ref()
                            .and_then(|brackets| brackets.first())
                            .and_then(|keys| keys.first())
                            .and_then(|key| match &key.kind {
                                ExpressionKind::Variant { enum_name, .. } => bindings
                                    .enums
                                    .iter()
                                    .find(|d| &d.name == enum_name && !d.ty.is_error)
                                    .map(|d| crate::ast::arrays::ArrayIndexType::Enum(d.ty)),
                                _ => None,
                            })
                    })
                    .collect()
            };
            Some(
                bindings
                    .structs
                    .arrays
                    .borrow_mut()
                    .intern_dims(element, dims, *soa)
                    .array_reference(true),
            )
        }
        ExpressionKind::MethodCall {
            target,
            name,
            arguments,
            ..
        } => super::super::methods::hint(target, name, arguments, bindings),
        ExpressionKind::Receiver { target, .. } => {
            operand_type(target, bindings).map(|t| t.pointee().unwrap_or(t))
        }
        ExpressionKind::Closure(_) | ExpressionKind::Panic(_) => None,
        ExpressionKind::FunctionValue {
            name,
            type_arguments,
        } => {
            let signature = bindings.functions.get(name)?;
            if signature.type_parameters != 0 || !type_arguments.is_empty() {
                return super::super::type_parameters::function_value_type(
                    signature,
                    type_arguments,
                    bindings,
                    expr.location,
                )
                .ok();
            }
            if signature.is_generic() || name == "main" {
                return None;
            }
            Some(bindings.intern_function(crate::ast::FunctionType {
                parameters: signature.parameters.clone(),
                result: signature.result,
                errors: signature.errors.clone(),
            }))
        }
        ExpressionKind::Invoke { target, .. } => {
            let (Type::StaticFunction(id) | Type::Function(id)) = operand_type(target, bindings)?
            else {
                return None;
            };
            Some(bindings.function_types.borrow()[id].result)
        }
        ExpressionKind::ArrayBulkInit {
            axes, value, soa, ..
        } => super::super::arrays::bulk_init::infer_type(axes, value, *soa, bindings),
        ExpressionKind::ArrayReduction(red) => {
            super::super::arrays::reduction::infer_type(red.kind, &red.axes, &red.value, bindings)
        }
        ExpressionKind::MultiIndex { target, .. } => operand_type(target, bindings)
            .and_then(Type::array_id)
            .map(|id| bindings.structs.arrays.borrow().get(id).element),
        ExpressionKind::Slice { target, index, .. } => {
            let target_type = operand_type(target, bindings);
            if let Some(id) = target_type.and_then(Type::array_id) {
                let readonly = target_type.is_some_and(Type::is_readonly_array);
                let (rank, element, sub_dims, soa) = {
                    let arrays = bindings.structs.arrays.borrow();
                    let a = arrays.get(id);
                    (
                        a.rank(),
                        a.element,
                        (a.rank() > 1).then(|| a.sub_dims()),
                        a.soa,
                    )
                };
                return Some(if !index {
                    Type::Array(id).array_reference(readonly)
                } else if rank == 1 {
                    element
                } else {
                    bindings
                        .structs
                        .arrays
                        .borrow_mut()
                        .intern_dims(element, sub_dims.unwrap(), soa)
                        .array_reference(readonly)
                });
            }
            Some(if *index { Type::Char } else { Type::Text })
        }
        ExpressionKind::New(value) => operand_type(value, bindings).map(|ty| {
            if let ExpressionKind::ArrayInit { readonly, .. }
            | ExpressionKind::ArrayBulkInit { readonly, .. } = &value.kind
            {
                Type::Array(ty.array_id().unwrap()).array_reference(*readonly)
            } else {
                ty.pointer()
            }
        }),
        ExpressionKind::Deref(value) => operand_type(value, bindings).and_then(Type::pointee),
        ExpressionKind::AtomicInit(value) => operand_type(value, bindings)
            .and_then(crate::ast::AtomicLeaf::from_type)
            .map(Type::Atomic),
        ExpressionKind::KnobInit(value) => operand_type(value, bindings)
            .and_then(crate::ast::KnobLeaf::from_type)
            .map(Type::Knob),
        ExpressionKind::Nil => None,
        ExpressionKind::CBytes(_) => Some(Type::CPointer),
        ExpressionKind::Disjoint(..) => Some(Type::Bool),
        ExpressionKind::CByteLen(_) => Some(Type::CInteger(crate::ast::CIntegerType::Size)),
        ExpressionKind::Len(inner) => {
            if bindings.has_operator_methods
                && super::super::operator_methods::owner(inner, bindings).is_some()
            {
                super::super::operator_methods::unary_hint("len", inner, bindings)
            } else {
                Some(Type::Integer(IntegerType::Len))
            }
        }
        ExpressionKind::TextAppend { .. }
        | ExpressionKind::Template(_)
        | ExpressionKind::TextBuffer { .. } => Some(Type::Text),
        ExpressionKind::Struct { ty, .. } => bindings.resolve_type_at(*ty, expr.location).ok(),
        ExpressionKind::With { target, .. } => operand_type(target, bindings),
        ExpressionKind::Field { target, name } => {
            let known = operand_type(target, bindings)?;
            if let Some(array_id) = known.array_id()
                && !known.is_nilable()
            {
                let soa_struct = {
                    let arrays = bindings.structs.arrays.borrow();
                    let array = arrays.get(array_id);
                    if array.soa
                        && let Type::Struct(id) = array.element
                    {
                        Some((id, array.dims.clone()))
                    } else {
                        None
                    }
                };
                if let Some((id, dims)) = soa_struct {
                    let field_ty = bindings
                        .structs
                        .get(id)
                        .fields
                        .iter()
                        .find(|field| &field.name == name)
                        .map(|field| field.ty)?;
                    let col_soa = matches!(field_ty, Type::Struct(_));
                    return Some(
                        bindings
                            .structs
                            .arrays
                            .borrow_mut()
                            .intern_dims(field_ty, dims, col_soa)
                            .array_reference(known.is_readonly_array()),
                    );
                }
            }
            let Type::Struct(id) = known.pointee().unwrap_or(known) else {
                return None;
            };
            bindings
                .structs
                .get(id)
                .fields
                .iter()
                .find(|field| &field.name == name)
                .map(|field| field.ty)
        }
        ExpressionKind::Variant { enum_name, .. } => bindings
            .enums
            .iter()
            .find(|e| &e.name == enum_name)
            .map(|e| Type::Enum(e.ty)),
        ExpressionKind::Void => Some(Type::Void),
        ExpressionKind::Call {
            name,
            arguments,
            type_arguments,
        } => {
            if let Some(signature) = bindings
                .functions
                .get(name)
                .filter(|s| s.type_parameters != 0)
            {
                return super::super::type_parameters::call_hint(
                    signature,
                    type_arguments,
                    arguments,
                    bindings,
                    expr.location,
                );
            }
            super::super::generic::call_operand_type(name, arguments, bindings)
        }
        ExpressionKind::Block { statements, value } => {
            super::blocks::operand_type(statements, value, bindings)
        }
        ExpressionKind::Match { arms, .. } => {
            branch_type(arms.iter().map(|arm| &arm.body), bindings)
        }
        // 分岐ごとに型引数を置き換えるため、外側へ型を推測しない。
        ExpressionKind::MatchType { .. } => None,
        ExpressionKind::Cast { target, .. } => {
            bindings.resolve_type_at(*target, expr.location).ok()
        }
        ExpressionKind::If {
            branches,
            otherwise,
        } => branch_type(
            branches
                .iter()
                .map(|(_, value)| value)
                .chain(std::iter::once(otherwise.as_ref())),
            bindings,
        ),
        ExpressionKind::Char(_) => Some(Type::Char),
        ExpressionKind::Embed { text, .. } => Some(super::super::embed::ty(*text, bindings)),
        ExpressionKind::Integer { .. } | ExpressionKind::Float(_) => None,
        ExpressionKind::Name(name) => bindings.get_type(name),
        ExpressionKind::Negate(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::Not(inner)
            if bindings.has_operator_methods
                && super::super::operator_methods::owner(inner, bindings).is_some() =>
        {
            super::super::operator_methods::unary_hint(
                super::super::operator_methods::unary(expr).unwrap().0,
                inner,
                bindings,
            )
        }
        ExpressionKind::ArithmeticHandler { operand: inner, .. }
        | ExpressionKind::Group(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::Negate(inner) => operand_type(inner, bindings),
        ExpressionKind::Binary {
            operator,
            left,
            right,
        } => {
            let a = operand_type(left, bindings);
            if bindings.has_operator_methods
                && super::super::operator_methods::supported(*operator)
                && matches!(a, Some(Type::Struct(_) | Type::Enum(_)))
            {
                return super::super::operator_methods::hint(
                    operator.symbol(),
                    left,
                    right,
                    bindings,
                );
            }
            let b = operand_type(right, bindings);
            if operator.is_shift() {
                return a;
            }
            if operator.is_arithmetic() {
                let floats = [a, b].into_iter().flatten().filter(|t| t.is_float());
                if let Some(ty) = joined_type(floats.map(Some)) {
                    return Some(ty);
                }
                if has_float_source(left, bindings) || has_float_source(right, bindings) {
                    return None;
                }
            }
            match (a, b) {
                (Some(a), Some(b)) => Some(joined_or_first(a, b)),
                _ => a.or(b),
            }
        }

        ExpressionKind::Bool(_)
        | ExpressionKind::Not(_)
        | ExpressionKind::Logical { .. }
        | ExpressionKind::Comparison { .. } => Some(Type::Bool),
    }
}

// 浮動小数点リテラルと汎用floatの結果は、浮動小数点演算を選択する。
// 結果を作るオペランドだけを調べ、条件や型変換前の値は含めない。
pub(in crate::check) fn has_float_source(expr: &Expression, bindings: &Scope) -> bool {
    // 算術式の型ヒントから繰り返し呼ばれる探索。再帰中の判定と呼び出し枠を
    // 既存の整数式へ持ち込まないよう、定義の有無は入口で一度だけ選ぶ。
    if bindings.has_operator_methods {
        float_source::<true>(expr, bindings)
    } else {
        float_source::<false>(expr, bindings)
    }
}

fn float_source<const OPERATOR_METHODS: bool>(expr: &Expression, bindings: &Scope) -> bool {
    let key = std::ptr::from_ref(expr) as usize;
    if bindings.hint_depth.get() > 0
        && let Some(found) = bindings.float_hints.borrow().get(&key)
    {
        return *found;
    }
    let found = has_float_source_inner::<OPERATOR_METHODS>(expr, bindings);
    if bindings.hint_depth.get() > 0 {
        bindings.float_hints.borrow_mut().insert(key, found);
    }
    found
}

fn has_float_source_inner<const OPERATOR_METHODS: bool>(
    expr: &Expression,
    bindings: &Scope,
) -> bool {
    match &expr.kind {
        ExpressionKind::MethodCall { .. }
        | ExpressionKind::Receiver { .. }
        | ExpressionKind::Invoke { .. }
        | ExpressionKind::Name(_)
        | ExpressionKind::Field { .. }
        | ExpressionKind::Cast { .. }
        | ExpressionKind::ArrayReduction(_) => {
            operand_type(expr, bindings).is_some_and(Type::is_float)
        }
        ExpressionKind::Call { name, .. } => {
            if bindings.contains_key(name) {
                operand_type(expr, bindings).is_some_and(Type::is_float)
            } else {
                bindings
                    .functions
                    .get(name)
                    .is_some_and(|f| f.result.is_float())
            }
        }
        ExpressionKind::Match { arms, .. } => arms
            .iter()
            .any(|arm| float_source::<OPERATOR_METHODS>(&arm.body, bindings)),
        ExpressionKind::Block { statements, value } => {
            super::blocks::has_float_source(statements, value, bindings)
        }
        ExpressionKind::Float(_) => true,
        ExpressionKind::Negate(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::Not(inner)
            if OPERATOR_METHODS
                && super::super::operator_methods::owner(inner, bindings).is_some() =>
        {
            super::super::operator_methods::unary_hint(
                super::super::operator_methods::unary(expr).unwrap().0,
                inner,
                bindings,
            )
            .is_some_and(Type::is_float)
        }
        ExpressionKind::ArithmeticHandler { operand: inner, .. }
        | ExpressionKind::Group(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::Negate(inner) => float_source::<OPERATOR_METHODS>(inner, bindings),
        ExpressionKind::Binary {
            operator,
            left,
            right,
        } => {
            if OPERATOR_METHODS
                && super::super::operator_methods::supported(*operator)
                && super::super::operator_methods::owner(left, bindings).is_some()
            {
                return super::super::operator_methods::hint(
                    operator.symbol(),
                    left,
                    right,
                    bindings,
                )
                .is_some_and(Type::is_float);
            }
            float_source::<OPERATOR_METHODS>(left, bindings)
                || (!operator.is_shift() && float_source::<OPERATOR_METHODS>(right, bindings))
        }
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            branches
                .iter()
                .any(|(_, value)| float_source::<OPERATOR_METHODS>(value, bindings))
                || float_source::<OPERATOR_METHODS>(otherwise, bindings)
        }
        _ => false,
    }
}
pub(in crate::check) fn default_type(expr: &Expression, bindings: &Scope) -> Type {
    if has_float_source(expr, bindings) {
        Type::Float(FloatType::F64)
    } else {
        Type::Integer(IntegerType::I64)
    }
}
pub(in crate::check) fn float_literal(
    text: &str,
    ty: FloatType,
    location: Location,
) -> Result<CheckedExpression, Diagnostic> {
    let invalid = || {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("lit.float-range", "floating-point literal is out of range"),
        )
    };
    let bits = float_bits(text, ty).ok_or_else(invalid)?;
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Float(ty),
        value: Value::Float(bits),
    })
}

pub(in crate::check) fn float_bits(text: &str, ty: FloatType) -> Option<u64> {
    let special = matches!(text, "nan" | "-nan" | "inf" | "-inf");
    let text = text.replace('_', "");
    let bits = match ty {
        FloatType::F32 => {
            let value = text.parse::<f32>().ok()?;
            if value.is_infinite() && !special {
                return None;
            }
            u64::from(value.to_bits())
        }
        FloatType::F64 => {
            let value = text.parse::<f64>().ok()?;
            if value.is_infinite() && !special {
                return None;
            }
            value.to_bits()
        }
    };
    Some(bits)
}

// 型のヒントは、生存している1つのAST式の検査中だけ共有する。境界で消去し、

fn allocation_type(value: &Expression, bindings: &Scope) -> Option<Type> {
    match &value.kind {
        ExpressionKind::New(inner) => Some(
            operand_type(inner, bindings)
                .or_else(|| allocation_type(inner, bindings))
                .unwrap_or_else(|| default_type(inner, bindings))
                .pointer(),
        ),
        ExpressionKind::Group(inner) | ExpressionKind::Block { value: inner, .. } => {
            allocation_type(inner, bindings)
        }
        _ => None,
    }
}

fn has_nil_branch(value: &Expression) -> bool {
    match &value.kind {
        ExpressionKind::Nil => true,
        ExpressionKind::Group(inner) | ExpressionKind::Block { value: inner, .. } => {
            has_nil_branch(inner)
        }
        ExpressionKind::If {
            branches,
            otherwise,
        } => branches.iter().any(|(_, v)| has_nil_branch(v)) || has_nil_branch(otherwise),
        ExpressionKind::Match { arms, .. } => arms.iter().any(|a| has_nil_branch(&a.body)),
        _ => false,
    }
}

// nilの分岐には、他の分岐から決めた参照先の型を要求する。
fn branch_type<'a>(
    values: impl Iterator<Item = &'a Expression> + Clone,
    bindings: &Scope,
) -> Option<Type> {
    let ty = joined_type(values.clone().map(|v| operand_type(v, bindings))).or_else(|| {
        let mut result: Option<Type> = None;
        for ty in values.clone().filter_map(|v| allocation_type(v, bindings)) {
            if result.is_some_and(|previous| previous != ty) {
                return None;
            }
            result = Some(ty);
        }
        result
    })?;
    if ty.is_reference() && values.clone().any(has_nil_branch) {
        if matches!(ty, Type::Pointer { shape, .. } if shape.depth() > 256) {
            return None;
        }
        Some(ty.with_nilable(true))
    } else {
        Some(ty)
    }
}

pub(in crate::check) fn joined_type(types: impl Iterator<Item = Option<Type>>) -> Option<Type> {
    types.flatten().reduce(joined_or_first)
}

// 代替の型選択も型の代入ごとに適用する。共通型がなくても、
// 先頭オペランドの型への通常の変換判定まで進む。
fn joined_or_first(a: Type, b: Type) -> Type {
    if a.is_text() && b.is_text() && a != b {
        return Type::Text;
    }
    // `fn 名前` の腕は、ほかの腕の `interrupt fn` 型をとる。腕の順によらない
    // （[type.branch-inference]）。名前が合わなければ、腕の検査が [interrupt.pass] にする。
    match (a, b) {
        (Type::StaticFunction(_), Type::Interrupt(..)) => return b,
        (Type::Interrupt(..), Type::StaticFunction(_)) => return a,
        _ => {}
    }
    if let (Type::Pointer { .. }, Type::Pointer { .. }) = (a, b)
        && a.pointee() == b.pointee()
    {
        return a
            .with_readonly(a.is_readonly_pointer() || b.is_readonly_pointer())
            .with_nilable(a.is_nilable() || b.is_nilable());
    }
    if let (
        Type::ArrayRef {
            id: a_id,
            mutable: a_mut,
            nilable: a_nil,
        },
        Type::ArrayRef {
            id: b_id,
            mutable: b_mut,
            nilable: b_nil,
        },
    ) = (a, b)
        && a_id == b_id
    {
        return Type::ArrayRef {
            id: a_id,
            mutable: a_mut && b_mut,
            nilable: a_nil || b_nil,
        };
    }
    if a.lifts_to(b) {
        return b;
    }
    if b.lifts_to(a) {
        return a;
    }
    if a.symbolic() || b.symbolic() {
        return domain::from_types(std::array::from_fn(|i| {
            let (a, b) = (domain::at(a, i)?, domain::at(b, i)?);
            Some(super::super::exact::join(a, b).unwrap_or(a))
        }))
        .unwrap_or(a);
    }
    super::super::exact::join(a, b).unwrap_or(a)
}

pub(in crate::check) fn integer_literal(
    digits: &str,
    negative: bool,
    ty: IntegerType,
    location: Location,
) -> Result<CheckedExpression, Diagnostic> {
    let value = digits
        .parse::<i128>()
        .ok()
        .and_then(|n| if negative { n.checked_neg() } else { Some(n) });
    let value = integer_literal_value(value, negative, ty, location)?;
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Integer(ty),
        value: Value::Integer {
            value,
            minus: negative.then_some(location),
        },
    })
}
fn range_literal(
    text: &str,
    negative: bool,
    ty: crate::ast::RangeType,
    location: Location,
) -> Result<CheckedExpression, Diagnostic> {
    let digits = text.replace('_', "");
    let value = digits
        .parse::<i128>()
        .ok()
        .and_then(|n| if negative { n.checked_neg() } else { Some(n) });
    let fail = || {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "lit.range",
                "integer literal is out of range for range type"
            ),
        )
    };
    let value = value.ok_or_else(fail)?;
    let (min, max) = ty.bounds();
    if value < min || value > max {
        return Err(fail());
    }
    if negative && ty.base.bounds().0 == 0 {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "expr.operator-types",
                "integer negation requires a signed type"
            ),
        ));
    }
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Range(ty),
        value: Value::Integer {
            value,
            minus: negative.then_some(location),
        },
    })
}
fn integer_literal_value(
    value: Option<i128>,
    negative: bool,
    ty: IntegerType,
    location: Location,
) -> Result<i128, Diagnostic> {
    let fail = || {
        location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "lit.range",
                "integer literal is out of range for {}",
                ty.name()
            ),
        )
    };
    let value = value.ok_or_else(fail)?;
    let (min, max) = ty.bounds();
    if value < min || value > max {
        return Err(fail());
    }
    if negative && min == 0 {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "expr.operator-types",
                "integer negation requires a signed type"
            ),
        ));
    }
    Ok(value)
}

// リテラルの規則は通常検査と記号的な検査で同じスカラー検査を使う。
// 型によって表現が変わる場合は、具体化まで元の綴りを保持する。
pub(super) fn literal(
    text: &str,
    negative: bool,
    floating: bool,
    ty: Type,
    location: Location,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    if !ty.symbolic() {
        return scalar_literal(text, negative, floating, ty, location);
    }
    let results: [_; domain::NUMERIC_COMBINATIONS] = std::array::from_fn(|i| {
        domain::at(ty, i).map(|ty| scalar_literal(text, negative, floating, ty, location))
    });
    let representative = results.iter().flatten().find_map(|r| r.as_ref().ok());
    let Some(representative) = representative else {
        // 宣言の診断に任意のスカラー型名を使わず、記号的な名前を保つ。
        // 値域の判定には通常のリテラル規則を使う。
        let mut diagnostic = location.error(
            ErrorKind::InvalidSource,
            if floating && !ty.is_float() {
                crate::diagnostic!(
                    "type.expected",
                    "a floating-point literal requires a floating-point type"
                )
                .to_owned()
            } else if ty.is_integer() {
                crate::diagnostic!("lit.range", "integer literal is out of range for int")
                    .to_owned()
            } else if !floating
                && results.iter().flatten().any(|result| {
                    result
                        .as_ref()
                        .is_err_and(|error| error.rule() == "lit.integer-as-float")
                })
            {
                crate::diagnostic!(
                    "lit.integer-as-float",
                    "{}{} cannot be represented exactly as float; write {}{}.0 or use as",
                    if negative { "-" } else { "" },
                    text,
                    if negative { "-" } else { "" },
                    text
                )
                .to_owned()
            } else {
                crate::diagnostic!(
                    "lit.float-range",
                    "floating-point literal is out of range for float"
                )
                .to_owned()
            },
        );
        if diagnostic.rule() == "lit.integer-as-float" {
            // 記号的なfloatを任意の具体型で代表させず、各候補の診断を示す。
            // 他の数値型との組み合わせで同じfloat型が現れても、一度だけ示す。
            let mut seen = Vec::new();
            for (i, result) in results.iter().enumerate() {
                let Some(Type::Float(concrete)) = domain::at(ty, i) else {
                    continue;
                };
                if seen.contains(&concrete) {
                    continue;
                }
                seen.push(concrete);
                if let Some(Err(cause)) = result {
                    diagnostic
                        .related
                        .push(if cause.rule() == "lit.float-range" {
                            location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "lit.float-range",
                                    "{}{} is out of range for {}",
                                    if negative { "-" } else { "" },
                                    text,
                                    concrete.name()
                                ),
                            )
                        } else {
                            cause.clone()
                        });
                }
            }
        }
        return Err(diagnostic);
    };
    bindings.defer_rule(|i| results[i].as_ref()?.as_ref().err().cloned());
    Ok(CheckedExpression {
        proof: 0,
        ty,
        value: if ty.is_integer() {
            representative.value.clone()
        } else {
            Value::GenericNumericLiteral {
                text: text.to_owned(),
                negative,
                floating,
                location,
            }
        },
    })
}

pub(in crate::check) fn scalar_literal(
    text: &str,
    negative: bool,
    floating: bool,
    ty: Type,
    location: Location,
) -> Result<CheckedExpression, Diagnostic> {
    match ty {
        Type::Integer(ty) if !floating => integer_literal(text, negative, ty, location),
        Type::Range(ty) if !floating => range_literal(text, negative, ty, location),
        Type::Float(ty) => {
            let spelling = if negative {
                format!("-{text}")
            } else {
                text.to_owned()
            };
            let checked = float_literal(&spelling, ty, location)?;
            if !floating {
                let Value::Float(bits) = checked.value else {
                    unreachable!()
                };
                let value = match ty {
                    FloatType::F32 => f64::from(f32::from_bits(bits as u32)),
                    FloatType::F64 => f64::from_bits(bits),
                };
                // 整数型へのキャストは大きな値を飽和させるため使わない。
                // 整数リテラルを丸めた値は整数なので、小数点以下0桁で
                // 正確な十進表記を取り出し、元の桁列と比較できる。
                let digits = text.replace('_', "");
                if format!("{:.0}", value.abs()).trim_start_matches('0')
                    != digits.trim_start_matches('0')
                {
                    return Err(location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "lit.integer-as-float",
                            "{} cannot be represented exactly as {} (nearest is {:.1}); write {}.0 or use as",
                            spelling,
                            ty.name(),
                            value,
                            spelling
                        ),
                    ));
                }
            }
            Ok(checked)
        }
        _ => Err(location.error(
            ErrorKind::InvalidSource,
            if floating {
                crate::diagnostic!(
                    "type.expected",
                    "a floating-point literal requires a floating-point type"
                )
            } else {
                crate::diagnostic!(
                    "type.expected",
                    "an integer literal requires a numeric type"
                )
            },
        )),
    }
}
