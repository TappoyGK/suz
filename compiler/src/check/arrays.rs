//! 配列の初期化と要素へのアクセスを検査する。要素の保存先は寿命解析でも元の配列へ結ぶ。
//! 利用元: 式・代入の意味検査。定数配列は[array.constant]、書き込み可否は[array.readonly]に従う。
pub(super) mod bounds;
pub(super) mod bulk;
mod bulk_axes;
pub(in crate::check) mod bulk_init;
mod bulk_init_axes;
pub(super) mod dimensions;
pub(super) mod facts;
pub(in crate::check) mod reduction;

use super::{
    constants, expression,
    ir::{CheckedExpression, CheckedHandler, Value},
    scope::Scope,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FailureHandler, Location, Type, arrays::ArrayIndexType},
};

/// スコープの型引数の名前なら、その添字を返す。
fn type_parameter(name: &str, scope: &Scope) -> Option<usize> {
    if !crate::parser::names::is_type_parameter_spelling(name) {
        return None;
    }
    scope
        .named
        .type_parameters
        .iter()
        .position(|p| p.name == name)
}

/// 寸法・軸の位置に書いた名前を添字の型として読むか（[array.enum-dimension]・[generic.needs-index]）。
pub(super) fn index_type_spelling(name: &str, scope: &Scope) -> bool {
    crate::parser::names::is_type_spelling(name) || type_parameter(name, scope).is_some()
}

/// 型ヒントのために、診断を作らずに添字の型を引く。
pub(super) fn lookup_index_type(name: &str, scope: &Scope) -> Option<ArrayIndexType> {
    if let Some(id) = type_parameter(name, scope) {
        // 型引数の置き換えは位置に依存しない。診断は捨てるので、位置は仮に置く。
        let location = Location { line: 1, column: 1 };
        let ty = scope.resolve_type_at(Type::Parameter(id), location).ok()?;
        return ArrayIndexType::from_type(ty);
    }
    if !crate::parser::names::is_type_spelling(name) {
        return None;
    }
    scope
        .enum_names
        .get(name)
        .map(|&id| &scope.enums[id])
        .filter(|d| !d.ty.is_error)
        .map(|d| ArrayIndexType::Enum(d.ty))
        .or_else(|| {
            scope
                .range_names
                .get(name)
                .map(|&id| ArrayIndexType::Range(scope.ranges[id].ty))
        })
}

pub(super) fn resolve_index_type(
    name: &str,
    location: Location,
    scope: &Scope,
) -> Result<ArrayIndexType, Diagnostic> {
    // 型引数は、具体化では置き換えた具体型、定義時検査では `index` の要求か事実を持つ型引数とする。
    if let Some(id) = type_parameter(name, scope) {
        let ty = scope.resolve_type_at(Type::Parameter(id), location)?;
        let valid = match ty {
            Type::Parameter(parameter) => super::type_parameters::declares_index(parameter, scope),
            _ => ArrayIndexType::from_type(ty).is_some_and(|d| d.count_len().is_some()),
        };
        return match ArrayIndexType::from_type(ty).filter(|_| valid) {
            Some(dim) => Ok(dim),
            None => Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "generic.needs-index",
                    "type parameter '{name}' in an array dimension requires @needs {name}: index"
                ),
            )),
        };
    }
    if let Some(&id) = scope.enum_names.get(name)
        && !scope.enums[id].ty.is_error
    {
        return Ok(ArrayIndexType::Enum(scope.enums[id].ty));
    }
    if let Some(&id) = scope.range_names.get(name) {
        scope.require_range(id)?;
        let dim = ArrayIndexType::Range(scope.ranges[id].ty);
        if dim.count_len().is_none() {
            return Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.layout",
                    "range type '{name}' has too many elements for an array dimension"
                ),
            ));
        }
        return Ok(dim);
    }
    Err(location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "array.enum-dimension",
            "unknown index type '{name}' in array dimension"
        ),
    ))
}

pub(super) fn check_typed_index(
    index_expr: &Expression,
    dim_ty: ArrayIndexType,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    match dim_ty {
        ArrayIndexType::Enum(enum_ty) => {
            let value = expression::expression(index_expr, None, scope)?;
            if value.ty != Type::Enum(enum_ty) {
                return Err(index_expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.enum-index",
                        "enum-indexed array requires an index of type '{}'",
                        scope.enums[enum_ty.id].name
                    ),
                ));
            }
            Ok(value)
        }
        ArrayIndexType::Range(range_ty) => {
            expression::coerced(index_expr, Some(Type::Range(range_ty)), scope)
        }
        // 型引数の次元の添字は、同じ型引数の値に限る（[generic.needs-index]）。
        ArrayIndexType::Parameter(id) => {
            let value = expression::expression(index_expr, None, scope)?;
            if value.ty != Type::Parameter(id) {
                return Err(index_expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.enum-index",
                        "array indexed by type parameter requires an index of type '{}'",
                        scope.type_name(Type::Parameter(id))
                    ),
                ));
            }
            Ok(value)
        }
    }
}

pub(super) fn initializer(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::ArrayInit {
        values,
        lengths,
        key_groups,
        repeated,
        soa,
        ..
    } = &expr.kind
    else {
        unreachable!()
    };
    let expected_array = match expected {
        Some(Type::Array(id) | Type::ArrayRef { id, .. }) => {
            Some(scope.structs.arrays.borrow().get(id).clone())
        }
        _ => None,
    };

    let mut dim_types: Vec<Option<ArrayIndexType>> = Vec::new();
    let mut depth_bracket_slots: Vec<Option<Vec<Vec<usize>>>> = Vec::new();
    let mut checked_lengths = Vec::new();

    if *repeated {
        for length in lengths {
            if let ExpressionKind::Name(name) = &length.kind
                && index_type_spelling(name, scope)
            {
                let dim = resolve_index_type(name, length.location, scope)?;
                dim_types.push(Some(dim));
                checked_lengths.push(CheckedExpression {
                    proof: 0,
                    ty: Type::Integer(crate::ast::IntegerType::Len),
                    value: Value::Integer {
                        // 型引数の次元は定義時の検査だけに現れ、C生成へは渡さない。
                        // 有効な添字の型の最小の要素数を置く（[generic.needs-index]）。
                        value: if dim.is_parameter() {
                            1
                        } else {
                            dim.count_i128()
                        },
                        minus: None,
                    },
                });
            } else {
                let v = expression::expression(length, None, scope)?;
                if !v.ty.is_integer() {
                    return Err(length.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("array.layout", "array dimensions require integers"),
                    ));
                }
                if constants::constant_integer(&v)?
                    .is_some_and(|n| !(0..=i32::MAX as i128).contains(&n))
                {
                    return Err(expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("array.layout", "array dimension is outside len_t"),
                    ));
                }
                dim_types.push(None);
                checked_lengths.push(v);
            }
        }
    } else {
        for (depth, group) in key_groups.iter().enumerate() {
            if let Some(brackets) = group {
                let mut enum_ty: Option<crate::ast::EnumType> = None;
                let mut all_slots = Vec::with_capacity(brackets.len());
                for keys in brackets {
                    let mut seen = Vec::new();
                    let mut bracket_slots = Vec::with_capacity(keys.len());
                    for key in keys {
                        let ExpressionKind::Variant {
                            enum_name,
                            variant: name,
                        } = &key.kind
                        else {
                            return Err(key.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enum-init",
                                    "enum array key must be an enum variant (Enum.Variant)"
                                ),
                            ));
                        };
                        let Some(decl) = scope
                            .enums
                            .iter()
                            .find(|d| &d.name == enum_name && !d.ty.is_error)
                        else {
                            return Err(key.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enum-init",
                                    "unknown enum type '{enum_name}' in array key"
                                ),
                            ));
                        };
                        let current = decl.ty;
                        if let Some(previous) = enum_ty {
                            if previous.id != current.id {
                                return Err(key.location.error(
                                    ErrorKind::InvalidSource,
                                    crate::diagnostic!(
                                        "array.enum-init",
                                        "all enum array keys must belong to the same enum type"
                                    ),
                                ));
                            }
                            if seen.is_empty() {
                                seen = vec![false; decl.variants.len()];
                            }
                        } else {
                            enum_ty = Some(current);
                            seen = vec![false; decl.variants.len()];
                        }
                        let Some(variant_index) = decl.variants.iter().position(|v| v == name)
                        else {
                            return Err(key.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enum-init",
                                    "unknown variant '{name}' for enum '{enum_name}'"
                                ),
                            ));
                        };
                        if seen[variant_index] {
                            return Err(key.location.error(
                                ErrorKind::InvalidSource,
                                crate::diagnostic!(
                                    "array.enum-init",
                                    "duplicate enum array key '{enum_name}.{name}'"
                                ),
                            ));
                        }
                        seen[variant_index] = true;
                        bracket_slots.push(variant_index);
                    }
                    let enum_ty = enum_ty.unwrap();
                    if let Some(missing) = seen.iter().position(|&present| !present) {
                        let decl = &scope.enums[enum_ty.id];
                        let missing_name = &decl.variants[missing];
                        return Err(expr.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.enum-init",
                                "missing enum array key '{}.{missing_name}'",
                                decl.name
                            ),
                        ));
                    }
                    all_slots.push(bracket_slots);
                }
                let enum_ty = enum_ty.unwrap();
                dim_types.push(Some(ArrayIndexType::Enum(enum_ty)));
                depth_bracket_slots.push(Some(all_slots));
                checked_lengths.push(CheckedExpression {
                    proof: 0,
                    ty: Type::Integer(crate::ast::IntegerType::Len),
                    value: Value::Integer {
                        value: enum_ty.count as i128,
                        minus: None,
                    },
                });
            } else {
                let length = &lengths[depth];
                let v = expression::expression(length, None, scope)?;
                let expected_range = expected_array
                    .as_ref()
                    .filter(|arr| arr.rank() == key_groups.len())
                    .and_then(|arr| arr.dims[depth])
                    .filter(|d| matches!(d, ArrayIndexType::Range(_)));
                if let Some(dim @ ArrayIndexType::Range(r)) = expected_range {
                    let actual = constants::constant_integer(&v)?;
                    let expected_count = dim.count_i128();
                    if actual != Some(expected_count) {
                        return Err(expr.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "array.enum-init",
                                "array initializer has {} elements, expected {} for range '{}'",
                                actual.unwrap_or(0),
                                expected_count,
                                scope.ranges[r.id].name
                            ),
                        ));
                    }
                    dim_types.push(Some(dim));
                } else {
                    dim_types.push(None);
                }
                depth_bracket_slots.push(None);
                checked_lengths.push(v);
            }
        }
    }

    let slots = if !*repeated && depth_bracket_slots.iter().any(Option::is_some) {
        let rank = checked_lengths.len();
        let dim_lens: Vec<usize> = checked_lengths
            .iter()
            .map(|l| match l.value {
                Value::Integer { value, .. } => value as usize,
                _ => unreachable!(),
            })
            .collect();
        let mut strides = vec![1_usize; rank];
        for d in (0..rank.saturating_sub(1)).rev() {
            strides[d] = strides[d + 1] * dim_lens[d + 1];
        }
        let mut flat_slots = Vec::with_capacity(values.len());
        let mut coords = vec![0_usize; rank];
        for leaf_idx in 0..values.len() {
            let mut rem = leaf_idx;
            for d in 0..rank {
                coords[d] = rem / strides[d];
                rem %= strides[d];
            }
            let mut dst = 0_usize;
            let mut bracket_idx = 0_usize;
            for d in 0..rank {
                let coord = match &depth_bracket_slots[d] {
                    Some(brackets) => brackets[bracket_idx][coords[d]],
                    None => coords[d],
                };
                dst += coord * strides[d];
                bracket_idx = bracket_idx * dim_lens[d] + coords[d];
            }
            flat_slots.push(dst);
        }
        flat_slots
    } else {
        Vec::new()
    };

    let required = if let Some(array) = expected_array {
        if array.soa != *soa {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.soa-type",
                    "soa array initializer does not match required array layout"
                ),
            ));
        }
        if array.dims != dim_types {
            let has_typed_dim =
                array.dims.iter().any(Option::is_some) || dim_types.iter().any(Option::is_some);
            if !has_typed_dim && array.rank() != dim_types.len() {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.type", "array rank does not match the required type"),
                ));
            }
            let message = if dim_types.iter().any(Option::is_some) {
                crate::diagnostic!(
                    "array.enum-init",
                    "index-typed array does not match the required type"
                )
            } else if *repeated {
                crate::diagnostic!(
                    "array.enum-init",
                    "index-typed arrays require '; TypeName' in repeated initializers"
                )
            } else if array.has_parameter_dim() {
                // 型引数の次元は要素数・列挙子が決まらない（[generic.needs-index]）。
                crate::diagnostic!(
                    "array.enum-init",
                    "arrays indexed by a type parameter require '; K' or a bulk initializer"
                )
            } else {
                crate::diagnostic!(
                    "array.enum-init",
                    "enum-indexed arrays require explicit enum keys or '; EnumName'"
                )
            };
            return Err(expr.location.error(ErrorKind::InvalidSource, message));
        }
        Some(array.element)
    } else {
        None
    };
    let mut initial = Vec::new();
    for v in values {
        initial.push(expression::coerced(v, required, scope)?);
    }
    let element = required
        .or_else(|| initial.first().map(|v| v.ty))
        .ok_or_else(|| {
            expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.initializer-type",
                    "empty array requires an element type"
                ),
            )
        })?;
    if element == Type::Void
        || matches!(
            element,
            Type::Function(_) | Type::Interrupt(..) | Type::CData(_)
        )
    {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("array.type", "array elements must be stored values"),
        ));
    }
    if *soa && !matches!(element, Type::Struct(_)) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("array.soa-type", "soa array elements must be structs"),
        ));
    }
    if initial.iter().any(|v| v.ty != element) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.initializer-type",
                "array elements must have the same type"
            ),
        ));
    }
    // 内側の積も表せることを確認する。外側が0でも内側の配置のあふれを隠さない。
    let mut count = Some(1_u64);
    let mut constant_counts = Vec::new();
    let minimum = minimum_size(element, scope);
    for length in checked_lengths.iter().rev() {
        count = match (count, constants::constant_integer(length)?) {
            (Some(n), Some(m)) => Some(n.checked_mul(m as u64).ok_or_else(|| {
                expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.layout", "array element count overflows size_t"),
                )
            })?),
            _ => None,
        };
        if let Some(count) = count {
            if count.checked_mul(minimum).is_none() {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.layout", "array byte size overflows size_t"),
                ));
            }
            constant_counts.push(count);
        }
    }
    let rank = checked_lengths.len();
    let dim_offsets = dim_types
        .iter()
        .map(|d| {
            d.filter(|d| !d.is_parameter())
                .map_or(0, ArrayIndexType::min_value)
        })
        .collect();
    let ty = scope
        .structs
        .arrays
        .borrow_mut()
        .intern_dims(element, dim_types, *soa);
    Ok(CheckedExpression {
        proof: 0,
        ty,
        value: Value::Array {
            values: initial,
            lengths: checked_lengths,
            repeated: *repeated,
            metadata: Box::new(super::ir::ArrayMetadata {
                origins: (0..rank).map(|axis| (expr.location, axis)).collect(),
                constant_counts,
                slots,
                dim_offsets,
            }),
        },
    })
}

/// 明示的なorで区切られるまで、括弧をまたぐアクセスを一つの失敗単位にする。
fn chain<'a>(expr: &'a Expression, steps: &mut Vec<&'a Expression>, outer: bool) -> &'a Expression {
    match &expr.kind {
        ExpressionKind::Group(v) => chain(v, steps, outer),
        ExpressionKind::Slice {
            target, fallback, ..
        } if outer || fallback.is_none() => {
            let root = chain(target, steps, false);
            steps.push(expr);
            root
        }
        _ => expr,
    }
}

// 定数名から構造体のフィールドだけをたどった式か。値は評価済みの定数で、副作用も未評価の部分もない。
fn constant_path(expr: &Expression, scope: &Scope) -> bool {
    match &expr.kind {
        ExpressionKind::Group(v) => constant_path(v, scope),
        ExpressionKind::Field { target, .. } => constant_path(target, scope),
        ExpressionKind::Name(name) => {
            !scope.locals.contains_key(name) && scope.constants.contains_key(name)
        }
        _ => false,
    }
}

// 定数の構造体のフィールド参照から、フィールドの値を取り出す。構造体の全体は評価し直さない。
fn constant_field(expr: CheckedExpression) -> CheckedExpression {
    let CheckedExpression {
        proof: _,
        ty,
        value,
    } = expr;
    let Value::Field { target, index } = value else {
        return CheckedExpression {
            proof: 0,
            ty,
            value,
        };
    };
    let inner = constant_field(*target);
    match inner.value {
        Value::Struct { mut fields } if fields.iter().any(|(id, _)| *id == index) => {
            let position = fields.iter().position(|(id, _)| *id == index).unwrap();
            fields.swap_remove(position).1
        }
        value => CheckedExpression {
            proof: 0,
            ty,
            value: Value::Field {
                target: Box::new(CheckedExpression {
                    proof: 0,
                    ty: inner.ty,
                    value,
                }),
                index,
            },
        },
    }
}

pub(super) fn bound(expr: &Expression, scope: &Scope) -> Result<CheckedExpression, Diagnostic> {
    let value = expression::expression(expr, None, scope)?;
    if !value.ty.is_integer() {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("array.index", "array bounds require integers"),
        ));
    }
    Ok(value)
}

fn access(
    expr: &Expression,
    scope: &Scope,
) -> Result<(CheckedExpression, bool, bounds::Proof), Diagnostic> {
    let mut steps = Vec::new();
    let root = chain(expr, &mut steps, true);
    let has_handler = matches!(
        expr.kind,
        ExpressionKind::Slice {
            fallback: Some(_),
            ..
        }
    );
    let mut target = expression::expression(root, None, scope)?;
    // 定数名とそのフィールドの根は、検査の時点で評価済みの値になっている。畳み直すと、利用箇所ごとに全要素を評価し直す。
    if constant_path(root, scope) {
        target = constant_field(target);
    }
    if !matches!(target.value, Value::Array { .. }) {
        target = constants::evaluate(&target)?.unwrap_or(target);
    }
    let mut position = 0;
    let mut fallible = false;
    let mut proof = bounds::Proof::default();
    while position < steps.len() {
        // 対象の型の誤りは、読み取り・書き込みとも対象の式の先頭を指す（[array.index]）。
        let id = target.ty.array_id().ok_or_else(|| {
            let message = if target
                .ty
                .pointee()
                .is_some_and(|inner| inner.array_id().is_some() || inner.is_text())
            {
                crate::diagnostic!(
                    "array.index",
                    "array indexing requires an array reference, found {}; to index through a pointer, write (.p).[i] or (.p)#[i]",
                    scope.type_name(target.ty)
                )
            } else {
                crate::diagnostic!("array.index", "array indexing requires an array reference")
            };
            expr.start_location().error(ErrorKind::InvalidSource, message)
        })?;
        if target.ty.is_nilable() {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.value", "use let before accessing a nilable array"),
            ));
        }
        let array = scope.structs.arrays.borrow().get(id).clone();
        let rank = array.rank();
        let indices = steps[position..]
            .iter()
            .take_while(|s| matches!(s.kind, ExpressionKind::Slice { index: true, .. }))
            .count();
        if indices >= rank {
            let mut checked = Vec::new();
            for (axis, step) in steps[position..position + rank].iter().enumerate() {
                let ExpressionKind::Slice { start: Some(i), .. } = &step.kind else {
                    unreachable!()
                };
                if let Some(dim_ty) = array.dims[axis] {
                    let value = check_typed_index(i, dim_ty, scope)?;
                    checked.push((value, step.location, true));
                    continue;
                }
                let mut value = bound(i, scope)?;
                if !has_handler
                    && target.ty.is_readonly_array()
                    && bounds::invalid_constant_index(&target, &value, axis, scope)
                {
                    return Err(step.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.constant-index",
                            "constant array index is out of bounds"
                        ),
                    ));
                }
                let step_proof = bounds::index(&target, &value, axis, has_handler, scope);
                let proven = step_proof.is_some();
                if let Some(p) = step_proof {
                    proof.merge(p);
                    bounds::narrow(&mut value, scope);
                }
                fallible |= !proven;
                checked.push((value, step.location, proven));
            }
            let address = CheckedExpression {
                proof: 0,
                ty: array.element.pointer(),
                value: Value::ArrayElement {
                    target: Box::new(target),
                    indices: checked,
                },
            };
            target = CheckedExpression {
                proof: 0,
                ty: array.element,
                value: Value::ArrayRead {
                    address: Box::new(address),
                    handler: None,
                },
            };
            position += rank;
            // 最後の段は畳まない。読み出しはread_or_textが畳み、書き込みは要素の位置をそのまま使う。
            if !fallible && position < steps.len() {
                target = constants::evaluate(&target)?.unwrap_or(target);
            }
        } else {
            let step = steps[position];
            let ExpressionKind::Slice {
                start, end, index, ..
            } = &step.kind
            else {
                unreachable!()
            };
            if !*index && array.first_index_type().is_some() {
                return Err(step.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "array.enum-index",
                        "slicing is not supported for index-typed arrays"
                    ),
                ));
            }
            let ty = if *index {
                scope
                    .structs
                    .arrays
                    .borrow_mut()
                    .intern_dims(array.element, array.sub_dims(), array.soa)
                    .array_reference(target.ty.is_readonly_array())
            } else {
                target.ty
            };
            let (start, end, proven) = if *index && let Some(dim_ty) = array.first_index_type() {
                let index_expr = start.as_ref().unwrap();
                let value = check_typed_index(index_expr, dim_ty, scope)?;
                (Some(Box::new(value)), None, true)
            } else {
                let start = start
                    .as_ref()
                    .map(|v| bound(v, scope).map(Box::new))
                    .transpose()?;
                let end = end
                    .as_ref()
                    .map(|v| bound(v, scope).map(Box::new))
                    .transpose()?;
                if *index
                    && !has_handler
                    && target.ty.is_readonly_array()
                    && bounds::invalid_constant_index(&target, start.as_ref().unwrap(), 0, scope)
                {
                    return Err(step.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "array.constant-index",
                            "constant array index is out of bounds"
                        ),
                    ));
                }
                let step_proof = if *index {
                    bounds::index(&target, start.as_ref().unwrap(), 0, has_handler, scope)
                } else {
                    bounds::slice(&target, start.as_deref(), end.as_deref(), scope)
                };
                let proven = step_proof.is_some();
                if let Some(p) = step_proof {
                    proof.merge(p);
                }
                fallible |= !proven;
                (start, end, proven)
            };
            target = CheckedExpression {
                proof: 0,
                ty,
                value: Value::ArrayView {
                    target: Box::new(target),
                    start,
                    end,
                    proven,
                    index: *index,
                    location: step.location,
                    handler: None,
                },
            };
            position += 1;
            if !fallible && position < steps.len() {
                target = constants::evaluate(&target)?.unwrap_or(target);
            }
        }
    }
    Ok((target, fallible, proof))
}

fn address(expr: &Expression, scope: &Scope) -> Result<CheckedExpression, Diagnostic> {
    let (value, _, _) = access(expr, scope)?;
    if let Value::ArrayRead {
        address,
        handler: None,
    } = value.value
    {
        if let Value::ArrayElement { target, .. } = &address.value
            && target.ty.is_readonly_array()
        {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "array.readonly",
                    "readonly array elements cannot be assigned"
                ),
            ));
        }
        Ok(*address)
    } else {
        Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.write",
                "assign to an element, not a partial array or slice"
            ),
        ))
    }
}

pub(super) fn read_or_text(
    expr: &Expression,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let ExpressionKind::Slice {
        target,
        fallback,
        fallback_location,
        ..
    } = &expr.kind
    else {
        unreachable!()
    };
    // 型推論のキャッシュはASTの住所をキーにするため、一時的な複製を検査しない。
    // 末尾のorだけを探索時に無視し、元のASTを最後まで参照する。
    let root = chain(expr, &mut Vec::new(), true);
    if !expression::operand_type(root, scope).is_some_and(|t| t.array_id().is_some())
        && !expression::operand_type(target, scope).is_some_and(|t| t.array_id().is_some())
    {
        return expression::slices::check(expr, scope);
    }
    let (mut result, fallible, proof) = access(expr, scope)?;
    if !fallible {
        if let Some(fb) = fallback {
            // 保証済みのアクセスに付いたorでも代替式の型と形式は通常どおり検査し、警告を報告する。
            // 到達しない代替値で条件集合を汚さないよう事前状態を復元する。
            bounds::with_fallback(scope, true, || match fb {
                FailureHandler::Value(v) => {
                    let _ = expression::coerced(v, Some(result.ty), scope)?;
                    Ok(())
                }
                FailureHandler::Return { value, .. } => {
                    let _ = super::functions::return_value(value, scope)?;
                    Ok(())
                }
                _ => Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.access-handler", "invalid array failure handler"),
                )),
            })?;
            let warn_loc = fallback_location.unwrap_or(expr.location);
            scope
                .outputs
                .redundant_array_handlers
                .borrow_mut()
                .entry((warn_loc.line, warn_loc.column))
                .or_insert_with(|| proof.related_diagnostics());
        }
        return Ok(constants::evaluate(&result)?.unwrap_or(result));
    }
    let exits_on_oob = match fallback {
        Some(FailureHandler::Return { .. }) => true,
        Some(FailureHandler::Value(v)) => matches!(v.kind, ExpressionKind::Panic(_)),
        _ => false,
    };
    let handler = match fallback {
        Some(FailureHandler::Value(v)) if bounds::is_facts_pure(v) => {
            CheckedHandler::Value(Box::new(expression::coerced(v, Some(result.ty), scope)?))
        }
        _ => bounds::with_fallback(scope, exits_on_oob, || match fallback {
            Some(FailureHandler::Value(v)) => Ok(CheckedHandler::Value(Box::new(
                expression::coerced(v, Some(result.ty), scope)?,
            ))),
            Some(FailureHandler::Return { value, location }) => Ok(CheckedHandler::Return {
                value: Box::new(super::functions::return_value(value, scope)?),
                location: *location,
            }),
            None => Err(super::diagnostic_help::array(
                expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.access-handler", "array access requires or"),
                ),
                &result,
                scope,
            )),
            _ => Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("array.access-handler", "invalid array failure handler"),
            )),
        })?,
    };
    if exits_on_oob {
        bounds::record_checked_access(&result, scope);
    }
    match &mut result.value {
        Value::ArrayRead { handler: h, .. } | Value::ArrayView { handler: h, .. } => {
            *h = Some(handler)
        }
        _ => unreachable!(),
    }
    Ok(result)
}

pub(super) fn write_target(
    expr: &Expression,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    write_target_at(expr, scope, None)
}

/// 代入先の式。`assignment` は代入文の代入先の先頭で、`sealed struct` のフィールドへの代入の
/// 違反の主位置にする（[sealed.hidden]）。
pub(super) fn write_target_at(
    expr: &Expression,
    scope: &Scope,
    assignment: Option<crate::ast::Location>,
) -> Result<CheckedExpression, Diagnostic> {
    write_target_checked(expr, scope, assignment, true)
}

/// [`write_target_at`] から [sealed.hidden] の判定を除いたもの。同じ位置の、より優先する
/// 違反（書き込めない参照など。[diagnostic.priority]）を調べるのに使う。
pub(super) fn write_target_unsealed(
    expr: &Expression,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    write_target_checked(expr, scope, None, false)
}

fn write_target_checked(
    expr: &Expression,
    scope: &Scope,
    assignment: Option<crate::ast::Location>,
    sealed: bool,
) -> Result<CheckedExpression, Diagnostic> {
    match &expr.kind {
        ExpressionKind::Group(v) => write_target_checked(v, scope, assignment, sealed),
        ExpressionKind::Slice { .. } => {
            let address = address(expr, scope)?;
            Ok(CheckedExpression {
                proof: 0,
                ty: address.ty.pointee().unwrap(),
                value: Value::Deref(Box::new(address)),
            })
        }
        ExpressionKind::Field { target, name } => {
            let value = match write_target_checked(target, scope, assignment, sealed) {
                Ok(value) => value,
                // 読み取り専用の配列の要素を通した代入でも、代入先の先頭の [sealed.hidden] は、
                // 後ろの `.` の位置の [array.readonly] より主位置が先になる（[diagnostic.selection]）。
                Err(error) if sealed && error.rule() == "array.readonly" => {
                    if let Some(at) = assignment
                        && let Some(Type::Struct(id)) = target_type(target, scope)
                    {
                        super::sealed::access(id, at, super::sealed::Operation::Field, scope)?;
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            };
            let value = if value.ty.pointee().is_some() {
                super::arena::deref(value, expr.location)?
            } else {
                value
            };
            let Type::Struct(id) = value.ty else {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("struct.field", "field target must be a struct"),
                ));
            };
            if sealed {
                super::sealed::access(
                    id,
                    assignment.unwrap_or(expr.location),
                    super::sealed::Operation::Field,
                    scope,
                )?;
            }
            let declaration = scope.structs.get(id);
            let (index, field) = declaration
                .fields
                .iter()
                .enumerate()
                .find(|(_, f)| &f.name == name)
                .ok_or_else(|| {
                    expr.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("struct.field", "unknown field"),
                    )
                })?;
            Ok(CheckedExpression {
                proof: 0,
                ty: field.ty,
                value: Value::Field {
                    target: Box::new(value),
                    index,
                },
            })
        }
        _ => expression::expression(expr, None, scope),
    }
}

/// 代入先の途中の式の型。読み取り専用の配列の要素も、書き込みの検査をせずにたどる。
fn target_type(expr: &Expression, scope: &Scope) -> Option<Type> {
    let ty = match &expr.kind {
        ExpressionKind::Group(v) => target_type(v, scope)?,
        ExpressionKind::Slice { .. } => access(expr, scope).ok()?.0.ty,
        ExpressionKind::Field { target, name } => {
            let ty = target_type(target, scope)?;
            let Type::Struct(id) = ty.pointee().unwrap_or(ty) else {
                return None;
            };
            scope
                .structs
                .get(id)
                .fields
                .iter()
                .find(|f| &f.name == name)?
                .ty
        }
        _ => expression::expression(expr, None, scope).ok()?.ty,
    };
    Some(ty.pointee().unwrap_or(ty))
}

/// Cのパディングやポインタ幅によらず必要な最小バイト数。環境依存の配置は生成Cで追加検査する。
pub(super) fn minimum_size(ty: Type, scope: &Scope) -> u64 {
    scope.structs.minimum_size(ty)
}

/// 定数配列の要素と寸法はコンパイル時に確定させる。newの初期値はこの制限を受けない。
pub(super) fn constant_initializer(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let mut value = initializer(expr, expected, scope)?;
    let Type::Array(id) = value.ty else {
        unreachable!()
    };
    if !constant_element_type(
        scope.structs.arrays.borrow().get(id).element,
        scope,
        &mut std::collections::BTreeSet::new(),
    ) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.constant",
                "constant arrays cannot contain non-nil pointers or non-nil writable arrays"
            ),
        ));
    }
    value.ty = Type::ArrayRef {
        id,
        mutable: false,
        nilable: false,
    };
    // 定数化で演算の節が消える前に、要素と寸法の算術診断を保存する。
    super::diagnostics::collect(&value, &mut scope.outputs.folded_arithmetic.borrow_mut());
    constants::evaluate(&value)?.ok_or_else(|| {
        expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.constant",
                "array elements and dimensions must be constant expressions"
            ),
        )
    })
}

fn constant_element_type(
    ty: Type,
    scope: &Scope,
    seen: &mut std::collections::BTreeSet<Type>,
) -> bool {
    if !seen.insert(ty) {
        return true;
    }
    match ty {
        Type::Pointer { .. } if ty.is_nilable() => true,
        Type::Pointer { .. } | Type::CPointer | Type::Function(_) => false,
        Type::Struct(id) => scope
            .structs
            .get(id)
            .fields
            .iter()
            .all(|f| constant_element_type(f.ty, scope, seen)),
        Type::ArrayRef { nilable: true, .. } => true,
        Type::ArrayRef {
            id, mutable: false, ..
        } => constant_element_type(scope.structs.arrays.borrow().get(id).element, scope, seen),
        Type::ArrayRef { .. } => false,
        _ => true,
    }
}

/// 配列への参照を含む値にも比較を認めない。フィールドを通した比較も同じ規則で診断する。
pub(super) fn contains_reference(ty: Type, scope: &Scope) -> bool {
    scope.structs.contains_array_reference(ty)
}
