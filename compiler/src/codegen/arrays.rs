//! 配列参照は実体の先頭と各次元の長さを持つ。確保前の評価と添字の短絡順序をここで保つ。
mod bulk;
mod bulk_axes;
mod bulk_init;
mod constant;
mod reduction;
use super::{
    ExpressionContext,
    expressions::{c_string, expression},
};
use crate::{
    ast::{Location, Type},
    check::{CheckedExpression, Value},
};
pub(super) use bulk::emit_bulk_write;
pub(super) use bulk_axes::emit_axis_bulk_write;
pub(super) use bulk_init::allocate_bulk_init;
pub(super) use constant::{constant, constant_element};
pub(super) use reduction::{emit_reduction, emit_reduction_parts};
use std::fmt::Write;

pub(super) fn dim_length_expr(
    array: &crate::ast::arrays::ArrayType,
    source: &str,
    cached: Option<usize>,
    axis: usize,
) -> String {
    if let Some(dim_ty) = array.dims[axis] {
        return dim_ty.count_i128().to_string();
    }
    let ridx = array.runtime_dim_index(axis).unwrap();
    cached.map_or_else(
        || format!("{source}.lengths[{ridx}]"),
        |id| format!("suz_array_length_{id}_{axis}"),
    )
}

/// 添字値 `idx_expr` から 0 始まりの `size_t` オフセット式を作る。
/// 値域制限型次元では `idx - L` を符号なし 64 ビット演算で正確に計算する（符号付き基底の `INT64_MIN` や
/// 符号なし基底の `UINT64_MAX` でも UB や丸めを起こさない）。
pub(super) fn dim_offset_expr(
    dim: Option<crate::ast::arrays::ArrayIndexType>,
    idx_expr: &str,
) -> String {
    match dim {
        Some(crate::ast::arrays::ArrayIndexType::Range(r)) => {
            let lo = r.bounds().0;
            if lo == 0 {
                format!("(size_t)({idx_expr})")
            } else if r.base.bounds().0 < 0 {
                let lo_bits = (lo as i64) as u64;
                format!("(size_t)((uint64_t)(int64_t)({idx_expr}) - UINT64_C({lo_bits}))")
            } else {
                let lo_bits = lo as u64;
                format!("(size_t)((uint64_t)({idx_expr}) - UINT64_C({lo_bits}))")
            }
        }
        _ => format!("(size_t)({idx_expr})"),
    }
}

/// 0 始まりの位置 `pos_expr` から添字型 `ty` の値（値域制限型なら `L + pos`）を作る。
pub(super) fn dim_value_from_pos_expr(ty: Type, pos_expr: &str) -> String {
    let c_ty = ty.c_name();
    match ty {
        Type::Range(r) => {
            let lo = r.bounds().0;
            if lo == 0 {
                format!("({c_ty})({pos_expr})")
            } else if r.base.bounds().0 < 0 {
                let lo_bits = (lo as i64) as u64;
                format!("({c_ty})(int64_t)(UINT64_C({lo_bits}) + (uint64_t)({pos_expr}))")
            } else {
                let lo_bits = lo as u64;
                format!("({c_ty})(UINT64_C({lo_bits}) + (uint64_t)({pos_expr}))")
            }
        }
        _ => format!("({c_ty})({pos_expr})"),
    }
}

pub(super) fn lengths_field_init(lengths: &[String]) -> String {
    if lengths.is_empty() {
        String::new()
    } else {
        format!(", .lengths = {{ {} }}", lengths.join(", "))
    }
}

pub(super) fn declarations(c: &mut String, context: &ExpressionContext) {
    if !context.arrays.entries.is_empty() {
        c.push_str("#include <string.h>\n");
    }
    for (id, array) in context.arrays.entries.iter().enumerate() {
        let rt_dims = array.runtime_dim_count();
        let lengths_field = if rt_dims == 0 {
            String::new()
        } else {
            format!(" int32_t lengths[{rt_dims}];")
        };
        if array.soa {
            let Type::Struct(struct_id) = array.element else {
                continue;
            };
            let leaf_count = super::soa::leaves(struct_id, context).len();
            writeln!(
                c,
                "typedef struct {{ void *cols[{leaf_count}];{lengths_field} }} suz_array_{id};"
            )
            .unwrap();
            writeln!(c, "typedef suz_array_{id} suz_readonly_array_{id};").unwrap();
            continue;
        }
        writeln!(
            c,
            "typedef struct {{ const void *data;{lengths_field} }} suz_readonly_array_{id};"
        )
        .unwrap();
        writeln!(
            c,
            "typedef struct {{ void *data;{lengths_field} }} suz_array_{id};"
        )
        .unwrap();
    }
}

/// 不変の配列参照のデータと長さは束縛時に取り出し、アクセスごとの構造体の読み取りを省く。
pub(super) fn cache(
    c: &mut String,
    id: usize,
    ty: Type,
    indent: &str,
    context: &ExpressionContext,
) {
    let array = context.arrays.get(ty.array_id().unwrap());
    let source = context.local(id);
    if !array.soa {
        writeln!(
            c,
            "{indent}{} *const suz_array_data_{id} = ({source}).data;\n{indent}(void)suz_array_data_{id};",
            element_type(array.element, ty)
        )
        .unwrap();
    }
    for dimension in 0..array.rank() {
        if let Some(ridx) = array.runtime_dim_index(dimension) {
            writeln!(c, "{indent}const int32_t suz_array_length_{id}_{dimension} = ({source}).lengths[{ridx}];\n{indent}(void)suz_array_length_{id}_{dimension};").unwrap();
        }
    }
}

pub(super) fn temporary(ty: Type, context: &mut ExpressionContext) -> String {
    let id = context.temporaries.len();
    context.temporaries.push(ty);
    format!("suz_cmp_{id}")
}

/// 呼び出しや添字の検査を含まない参照は、先頭位置と寸法を直接読み出せる。
pub(super) fn direct_reference(value: &CheckedExpression) -> bool {
    match &value.value {
        Value::Local(_) => true,
        Value::Field { target, .. } | Value::Deref(target) => direct_reference(target),
        _ => false,
    }
}

/// 先頭位置と寸法だけを移す。副作用を持ち得る変換元は一時変数で評価を1回に保つ。
pub(super) fn readonly(value: &CheckedExpression, context: &mut ExpressionContext) -> String {
    let id = value.ty.array_id().unwrap();
    let array = context.arrays.get(id);
    if array.soa {
        return expression(value, context);
    }
    let rt_dims = array.runtime_dim_count();
    let (setup, source) = if direct_reference(value) {
        (String::new(), format!("({})", expression(value, context)))
    } else {
        let source = temporary(value.ty, context);
        let value = expression(value, context);
        (format!("{source} = {value}, "), source)
    };
    let lengths: Vec<String> = (0..rt_dims)
        .map(|ridx| format!("{source}.lengths[{ridx}]"))
        .collect();
    format!(
        "({setup}(suz_readonly_array_{id}){{ .data = {source}.data{} }})",
        lengths_field_init(&lengths)
    )
}

/// 保証済みの不変の添字は、評価順を保存する一時変数を必要としない。
/// 加減算は非負かつlen_t内と証明された形だけをsize_tで計算する。
pub(super) fn proven_index(
    index: &CheckedExpression,
    context: &mut ExpressionContext,
) -> Option<String> {
    use crate::ast::BinaryOperator;
    use crate::check::{IntegerOperation, exact::ExactKind};
    match &index.value {
        Value::Local(id) if context.immutable_locals.contains(id) => {
            Some(expression(index, context))
        }
        Value::Integer { value, .. } if *value >= 0 => Some(expression(index, context)),
        Value::IntegerArithmetic {
            operation: IntegerOperation::Exact(e),
            handler: None,
            ..
        } => {
            let ExactKind::Binary(op @ (BinaryOperator::Add | BinaryOperator::Subtract), a, b) =
                &e.kind
            else {
                return None;
            };
            let ExactKind::Leaf(base) = &a.kind else {
                return None;
            };
            let Value::Local(id) = base.value else {
                return None;
            };
            let ExactKind::Literal(n) = b.kind else {
                return None;
            };
            let n = n.to_i128()?;
            if !context.immutable_locals.contains(&id)
                || !(0..=i32::MAX as i128).contains(&n)
                || !e.range?.contained(0, i32::MAX as i128)
                || !a.range?.contained(0, i32::MAX as i128)
            {
                return None;
            }
            Some(format!(
                "((size_t){} {} (size_t){n})",
                context.local(id),
                op.c_symbol()
            ))
        }
        _ => None,
    }
}

pub(super) fn panic_call(location: Location, reason: &str, context: &ExpressionContext) -> String {
    panic(location, reason, context)
}

fn panic(location: Location, reason: &str, context: &ExpressionContext) -> String {
    format!(
        "suz_panic({}, {}, {}, {})",
        c_string(context.file_name(location.line)),
        context.file_line(location.line),
        location.column,
        c_string(reason)
    )
}

/// 値と寸法をすべて評価した後に配置を検証する。ゼロ長でも初期値の評価は省略しない。
pub(super) fn allocate(
    value: &CheckedExpression,
    ty: Type,
    location: Location,
    context: &mut ExpressionContext,
) -> String {
    if context.arrays.get(ty.array_id().unwrap()).soa {
        return super::soa::allocate(value, ty, location, context);
    }
    let Value::Array {
        values,
        lengths,
        repeated,
        metadata,
    } = &value.value
    else {
        unreachable!()
    };
    context.uses_arena = true;
    let array = context.arrays.get(ty.array_id().unwrap()).clone();
    let element = array.element.c_name();
    let mut c = String::from("({ ");
    for count in &metadata.constant_counts {
        write!(c, r#"_Static_assert(UINT64_C({count}) <= SIZE_MAX / sizeof({element}), "array byte size overflows size_t [array.layout]"); "#).unwrap();
    }
    for (i, value) in values.iter().enumerate() {
        write!(
            c,
            "{element} suz_initial_{i} = {}; ",
            expression(value, context)
        )
        .unwrap();
    }
    // 寸法の検証より先に、長さの次元の式を一度ずつ左から評価する。列挙型次元は実行時に評価しない。
    for (i, length) in lengths.iter().enumerate() {
        if array.dims[i].is_none() {
            write!(
                c,
                "{} suz_length_{i} = {}; ",
                length.ty.c_name(),
                expression(length, context)
            )
            .unwrap();
        }
    }
    write!(c, "{} suz_array_value; ", ty.c_name()).unwrap();

    for (i, length) in lengths.iter().enumerate() {
        let Some(ridx) = array.runtime_dim_index(i) else {
            continue;
        };
        let invalid = panic(
            location,
            &format!("array dimension {} is outside len_t [rt.array-size]", i + 1),
            context,
        );
        let negative = if length.ty.integer_bounds().unwrap().0 < 0 {
            format!("suz_length_{i} < 0 || ")
        } else {
            String::new()
        };
        write!(c, "if ({negative}(uint64_t)suz_length_{i} > INT32_MAX) {invalid}; suz_array_value.lengths[{ridx}] = (int32_t)suz_length_{i}; ").unwrap();
    }
    c.push_str("size_t suz_count = 1; ");
    let overflow = panic(
        location,
        "array layout overflows size_t [rt.array-size]",
        context,
    );
    // 外側がゼロでも、内側の部分配列の配置が表現可能であることを保証する。
    for i in (0..lengths.len()).rev() {
        let dim_expr = match array.dims[i] {
            Some(dim_ty) => dim_ty.count_i128().to_string(),
            None => format!("suz_length_{i}"),
        };
        write!(c, "if ({dim_expr} != 0 && suz_count > SIZE_MAX / (size_t){dim_expr}) {overflow}; suz_count *= (size_t){dim_expr}; if (suz_count > SIZE_MAX / sizeof({element})) {overflow}; ").unwrap();
    }
    write!(c, "size_t suz_bytes = suz_count * sizeof({element}); void *suz_data = suz_arena_alloc(suz_bytes ? suz_bytes : 1, alignof({element}), {}, {}, {}); ", c_string(context.file_name(location.line)), context.file_line(location.line), location.column).unwrap();
    if *repeated && zero_bits(&values[0]) {
        c.push_str("(void)suz_initial_0; memset(suz_data, 0, suz_bytes); ");
    } else if *repeated {
        write!(c, "for (size_t suz_i = 0; suz_i < suz_count; ++suz_i) (({element} *)suz_data)[suz_i] = suz_initial_0; ").unwrap();
    } else {
        for i in 0..values.len() {
            let slot = metadata.slots.get(i).copied().unwrap_or(i);
            write!(c, "(({element} *)suz_data)[{slot}] = suz_initial_{i}; ").unwrap();
        }
    }
    c.push_str("suz_array_value.data = suz_data; suz_array_value; })");
    c
}

/// 失敗した添字より後の式を実行せず、全検査に成功したときだけ要素のオフセットと対象参照を作る。
pub(super) fn element_offset_parts(
    expr: &CheckedExpression,
    write: bool,
    context: &mut ExpressionContext,
) -> (String, String, String, String) {
    let Value::ArrayElement { target, indices } = &expr.value else {
        unreachable!()
    };
    let cached = match target.value {
        Value::Local(id) if context.immutable_locals.contains(&id) => Some(id),
        _ => None,
    };
    let immutable = cached.is_some();
    let source = if immutable {
        format!("({})", expression(target, context))
    } else {
        temporary(target.ty, context)
    };
    let mut tests = Vec::new();
    let setup = if immutable {
        "(void)0".into()
    } else if unhandled(target) {
        let (setup, valid, value) = access_parts(target, write, context);
        tests.push(sequence(
            &valid,
            &format!("({source} = {value}, true)"),
            write,
        ));
        setup
    } else {
        format!("{source} = {}", expression(target, context))
    };
    let array = context.arrays.get(target.ty.array_id().unwrap()).clone();
    let mut offset = String::new();
    for (dimension, (index, location, proven)) in indices.iter().enumerate() {
        let direct = proven.then(|| proven_index(index, context)).flatten();
        let (local, evaluate) = if let Some(direct) = direct {
            (direct, String::new())
        } else if matches!(index.value, Value::Local(id) if context.immutable_locals.contains(&id))
        {
            (expression(index, context), String::new())
        } else {
            let local = temporary(index.ty, context);
            let evaluate = format!("{local} = {}, ", expression(index, context));
            (local, evaluate)
        };
        let length = dim_length_expr(&array, &source, cached, dimension);
        let check = if *proven {
            format!("({evaluate}true)")
        } else {
            format!("({evaluate}(uint64_t){local} < (uint64_t){length})")
        };
        tests.push(if write && !proven {
            context.uses_arena = true;
            let negative = if index.ty.integer_bounds().unwrap().0 < 0 {
                format!("{local} < 0")
            } else {
                "false".into()
            };
            let fail = format!(
                "suz_array_bounds({}, {}, {}, {}, (uint64_t){local}, {negative}, {length})",
                c_string(context.file_name(location.line)),
                context.file_line(location.line),
                location.column,
                dimension + 1
            );
            format!("({check} || ({fail}, false))")
        } else {
            check
        });
        let dim_off = dim_offset_expr(array.dims[dimension], &local);
        offset = if dimension == 0 {
            dim_off
        } else {
            format!("({offset} * (size_t){length} + {dim_off})")
        };
    }
    let condition = if write {
        format!(
            "({}, true)",
            tests
                .iter()
                .map(|t| format!("(void)({t})"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        tests.join(" && ")
    };
    (setup, condition, source, offset)
}

/// 失敗した添字より後の式を実行せず、全検査に成功したときだけ要素のアドレスを作る。
fn parts(
    expr: &CheckedExpression,
    write: bool,
    context: &mut ExpressionContext,
) -> (String, String, String) {
    let Value::ArrayElement { target, .. } = &expr.value else {
        unreachable!()
    };
    let cached = match target.value {
        Value::Local(id) if context.immutable_locals.contains(&id) => Some(id),
        _ => None,
    };
    let (setup, condition, source, offset) = element_offset_parts(expr, write, context);
    let data = cached.map_or_else(
        || {
            format!(
                "({} *){source}.data",
                element_type(expr.ty.pointee().unwrap(), target.ty)
            )
        },
        |id| format!("suz_array_data_{id}"),
    );
    let pointer = format!("({data} + {offset})");
    (setup, condition, pointer)
}

pub(super) fn address(expr: &CheckedExpression, context: &mut ExpressionContext) -> String {
    let (setup, condition, pointer) = parts(expr, true, context);
    format!("({setup}, (void)({condition}), {pointer})")
}

pub(super) fn read_parts(
    expr: &CheckedExpression,
    context: &mut ExpressionContext,
) -> (String, String, String) {
    access_parts(expr, false, context)
}

/// 書き込みは失敗時に脱出するため、後続の検査へ常に進むことをCにも明示する。
fn sequence(first: &str, next: &str, write: bool) -> String {
    if write {
        format!("((void)({first}), {next})")
    } else {
        format!("({first} && {next})")
    }
}

fn unhandled(expr: &CheckedExpression) -> bool {
    matches!(
        expr.value,
        Value::ArrayRead { handler: None, .. } | Value::ArrayView { handler: None, .. }
    )
}

fn access_parts(
    expr: &CheckedExpression,
    write: bool,
    context: &mut ExpressionContext,
) -> (String, String, String) {
    if let Value::ArrayRead { address, .. } = &expr.value {
        if let Value::ArrayElement { target, .. } = &address.value
            && let Some(aid) = target.ty.array_id()
            && context.arrays.get(aid).soa
        {
            let Type::Struct(struct_id) = context.arrays.get(aid).element else {
                unreachable!("soa array element must be a struct");
            };
            let (setup, condition, source, offset) = element_offset_parts(address, write, context);
            let (gathered, _) =
                super::soa::gather_expr(struct_id, &format!("{source}.cols"), &offset, 0, context);
            return (setup, condition, gathered);
        }
        let (setup, condition, pointer) = parts(address, write, context);
        return (setup, condition, format!("(*{pointer})"));
    }
    let Value::ArrayView {
        target,
        start,
        end,
        index,
        proven,
        location,
        ..
    } = &expr.value
    else {
        unreachable!()
    };
    let array = context.arrays.get(target.ty.array_id().unwrap()).clone();
    let source = temporary(target.ty, context);
    let (setup, previous) = if unhandled(target) {
        let (setup, valid, value) = access_parts(target, write, context);
        (
            setup,
            sequence(&valid, &format!("({source} = {value}, true)"), write),
        )
    } else {
        (
            format!("{source} = {}", expression(target, context)),
            "true".into(),
        )
    };
    let mut evaluations = Vec::new();
    let mut bound = |value: &Option<Box<CheckedExpression>>, default: String| {
        value.as_ref().map_or(default, |value| {
            let local = temporary(value.ty, context);
            evaluations.push(format!("{local} = {}", expression(value, context)));
            local
        })
    };
    let first_len = dim_length_expr(&array, &source, None, 0);
    let first = bound(start, "0".into());
    let last = bound(end, first_len.clone());
    let test = if *proven {
        "true".into()
    } else if *index {
        format!("(uint64_t){first} < (uint64_t){first_len}")
    } else {
        format!(
            "((uint64_t){first} <= (uint64_t){last} && (uint64_t){last} <= (uint64_t){first_len})"
        )
    };
    // 同じ角括弧の境界は両方評価してから検査する。前の角括弧が失敗したら評価しない。
    evaluations.push(if write && !proven {
        context.uses_arena = true;
        let negative = |v: &Option<Box<CheckedExpression>>, name: &str| {
            if v.as_ref().is_some_and(|v| v.ty.integer_bounds().unwrap().0 < 0) {
                format!("{name} < 0")
            } else { "false".into() }
        };
        let fail = if *index {
            format!("suz_array_bounds({}, {}, {}, 1, (uint64_t){first}, {}, {first_len})",
                c_string(context.file_name(location.line)), context.file_line(location.line), location.column, negative(start, &first))
        } else {
            format!("suz_array_slice_bounds({}, {}, {}, (uint64_t){first}, {}, (uint64_t){last}, {}, {first_len})",
                c_string(context.file_name(location.line)), context.file_line(location.line), location.column, negative(start, &first), negative(end, &last))
        };
        format!("({test} || ({fail}, false))")
    } else {
        test
    });
    let condition = sequence(&previous, &format!("({})", evaluations.join(", ")), write);
    let stride = (1..array.rank())
        .map(|i| format!("(size_t){}", dim_length_expr(&array, &source, None, i)))
        .collect::<Vec<_>>();
    let stride = if stride.is_empty() {
        "1".into()
    } else {
        stride.join(" * ")
    };
    let rt_lengths: Vec<String> = if *index {
        (1..array.rank())
            .filter_map(|i| {
                array
                    .runtime_dim_index(i)
                    .map(|r| format!("{source}.lengths[{r}]"))
            })
            .collect()
    } else {
        std::iter::once(format!("(int32_t)((uint64_t){last} - (uint64_t){first})"))
            .chain((1..array.rank()).filter_map(|i| {
                array
                    .runtime_dim_index(i)
                    .map(|r| format!("{source}.lengths[{r}]"))
            }))
            .collect()
    };
    let lengths_init = lengths_field_init(&rt_lengths);
    let first_off = if *index {
        dim_offset_expr(array.dims[0], &first)
    } else {
        format!("(size_t){first}")
    };
    let value = if array.soa {
        let Type::Struct(struct_id) = array.element else {
            unreachable!("soa array element must be a struct");
        };
        let all_leaves = super::soa::leaves(struct_id, context);
        let cols = all_leaves
            .iter()
            .enumerate()
            .map(|(c, leaf)| {
                format!(
                    "({} *){source}.cols[{c}] + {first_off} * ({stride})",
                    leaf.ty.c_name()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "({}){{ .cols = {{ {cols} }}{lengths_init} }}",
            expr.ty.c_name()
        )
    } else {
        format!(
            "({}){{ .data = ({} *){source}.data + {first_off} * ({stride}){lengths_init} }}",
            expr.ty.c_name(),
            element_type(array.element, target.ty)
        )
    };
    (setup, condition, value)
}

/// 表現が全ビット0と分かるスカラーだけを一括初期化する。
/// NULLポインタ・構造体のパディング・負の浮動小数点ゼロには適用しない。
fn zero_bits(value: &CheckedExpression) -> bool {
    match &value.value {
        Value::Integer { value: 0, .. } | Value::Bool(false) | Value::Float(0) => true,
        Value::Cast(inner) if value.ty.is_integer() || value.ty.is_float() => zero_bits(inner),
        _ => false,
    }
}

/// 入口で参照を保存する。各要素は反復の直前に読み、前の反復による書き込みを反映する。
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_loop(
    c: &mut String,
    index: Option<(usize, Type)>,
    discard_value: bool,
    id: usize,
    item: Type,
    source: &CheckedExpression,
    reverse: bool,
    body: &[crate::check::CheckedStatement],
    depth: usize,
    next_assignment: &mut usize,
    context: &mut ExpressionContext,
) {
    let indent = "    ".repeat(depth);
    let array = context.arrays.get(source.ty.array_id().unwrap()).clone();
    let ty = source.ty.c_name();
    let source_ty = source.ty;
    let source = expression(source, context);
    writeln!(
        c,
        "{indent}{{\n{indent}    const {ty} suz_iter_{id} = {source};"
    )
    .unwrap();
    iteration_prologue(c, &format!("{indent}    "), id, &array, source_ty);
    let iter_len = |dimension: usize| iteration_length(&array, id, dimension);
    let (initial, condition, position) = if reverse {
        (
            iter_len(0),
            format!("suz_cursor_{id} > 0"),
            format!("--suz_cursor_{id}"),
        )
    } else {
        (
            "0".into(),
            format!("suz_cursor_{id} < {}", iter_len(0)),
            format!("suz_cursor_{id}++"),
        )
    };
    writeln!(c, "{indent}    int32_t suz_cursor_{id} = {initial};\n{indent}    while ({condition}) {{\n{indent}        const size_t suz_pos_{id} = {position};").unwrap();
    iteration_locals(
        c,
        &format!("{indent}        "),
        index,
        discard_value,
        id,
        item,
        &array,
        context,
    );
    super::statements::emit_block(c, body, depth + 2, next_assignment, context);
    writeln!(c, "{indent}    }}\n{indent}}}").unwrap();
}

/// 反復の入口で、データの先頭と各寸法を `suz_iter_{id}` から読み出す。
pub(super) fn iteration_prologue(
    c: &mut String,
    indent: &str,
    id: usize,
    array: &crate::ast::arrays::ArrayType,
    source: Type,
) {
    // データと各寸法は反復中に変わらない。構造体からの読み取りを入口で済ませる。
    if !array.soa {
        writeln!(
            c,
            "{indent}{} *const suz_iter_data_{id} = suz_iter_{id}.data;",
            element_type(array.element, source)
        )
        .unwrap();
    }
    for dimension in 0..array.rank() {
        if let Some(ridx) = array.runtime_dim_index(dimension) {
            writeln!(
                c,
                "{indent}const int32_t suz_iter_length_{id}_{dimension} = suz_iter_{id}.lengths[{ridx}];"
            )
            .unwrap();
        }
    }
}

/// 反復する次元の長さ（C の式）。
pub(super) fn iteration_length(
    array: &crate::ast::arrays::ArrayType,
    id: usize,
    dimension: usize,
) -> String {
    if let Some(dim_ty) = array.dims[dimension] {
        dim_ty.count_i128().to_string()
    } else {
        format!("suz_iter_length_{id}_{dimension}")
    }
}

/// 位置 `suz_pos_{id}` の反復の添字と要素の局所変数を宣言する。
#[allow(clippy::too_many_arguments)]
pub(super) fn iteration_locals(
    c: &mut String,
    indent: &str,
    index: Option<(usize, Type)>,
    discard_value: bool,
    id: usize,
    item: Type,
    array: &crate::ast::arrays::ArrayType,
    context: &mut ExpressionContext,
) {
    let iter_len = |dimension: usize| iteration_length(array, id, dimension);
    if let Some((index_id, index_ty)) = index {
        let index_c_ty = index_ty.c_name();
        let index_val = dim_value_from_pos_expr(index_ty, &format!("suz_pos_{id}"));
        writeln!(
            c,
            "{indent}const {index_c_ty} suz_local_{index_id} = {index_val};\n{indent}(void)suz_local_{index_id};"
        )
        .unwrap();
        context.immutable_locals.insert(index_id);
    }
    if discard_value {
        // 要素を読まないので、入口で取り出したデータ・寸法・位置を使わない場合がある。
        let mut unused = vec![format!("suz_pos_{id}")];
        if !array.soa {
            unused.push(format!("suz_iter_data_{id}"));
        }
        unused.extend(
            (0..array.rank())
                .filter(|&dimension| array.runtime_dim_index(dimension).is_some())
                .map(|dimension| format!("suz_iter_length_{id}_{dimension}")),
        );
        for name in unused {
            writeln!(c, "{indent}(void){name};").unwrap();
        }
        return;
    }
    let value = if array.soa {
        let Type::Struct(struct_id) = array.element else {
            unreachable!("soa array element must be a struct");
        };
        if array.rank() == 1 {
            super::soa::gather_expr(
                struct_id,
                &format!("suz_iter_{id}.cols"),
                &format!("suz_pos_{id}"),
                0,
                context,
            )
            .0
        } else {
            let stride = (1..array.rank())
                .map(|i| format!("(size_t){}", iter_len(i)))
                .collect::<Vec<_>>()
                .join(" * ");
            let rt_lengths: Vec<String> = (1..array.rank())
                .filter(|&i| array.dims[i].is_none())
                .map(iter_len)
                .collect();
            let all_leaves = super::soa::leaves(struct_id, context);
            let cols = all_leaves
                .iter()
                .enumerate()
                .map(|(c, leaf)| {
                    format!(
                        "({} *)suz_iter_{id}.cols[{c}] + suz_pos_{id} * ({stride})",
                        leaf.ty.c_name()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "({}){{ .cols = {{ {cols} }}{} }}",
                item.c_name(),
                lengths_field_init(&rt_lengths)
            )
        }
    } else if array.rank() == 1 {
        format!("suz_iter_data_{id}[suz_pos_{id}]")
    } else {
        let stride = (1..array.rank())
            .map(|i| format!("(size_t){}", iter_len(i)))
            .collect::<Vec<_>>()
            .join(" * ");
        let rt_lengths: Vec<String> = (1..array.rank())
            .filter(|&i| array.dims[i].is_none())
            .map(iter_len)
            .collect();
        format!(
            "({}){{ .data = suz_iter_data_{id} + suz_pos_{id} * ({stride}){} }}",
            item.c_name(),
            lengths_field_init(&rt_lengths)
        )
    };
    writeln!(
        c,
        "{indent}typeof({}) const suz_local_{id} = {value};\n{indent}(void)suz_local_{id};",
        item.c_name()
    )
    .unwrap();
    context.immutable_locals.insert(id);
    if item.array_id().is_some() {
        cache(c, id, item, indent, context);
    }
}

fn element_type(element: Type, reference: Type) -> String {
    if reference.is_readonly_array() {
        format!("{} const", element.c_name())
    } else {
        element.c_name()
    }
}

/// `disjoint(a, b)`（[array.disjoint]）。オペランドを左から右へ1回ずつ評価し、
/// 通常配列は全次元の連続した格納範囲、SoA は葉列ごとの格納範囲を比べる。
pub(super) fn disjoint(
    left: &CheckedExpression,
    right: &CheckedExpression,
    context: &mut ExpressionContext,
) -> String {
    let left_value = expression(left, context);
    let left_temp = temporary(left.ty, context);
    let right_value = expression(right, context);
    let right_temp = temporary(right.ty, context);
    let left_ranges = storage_ranges(&left_temp, left.ty, context);
    let right_ranges = storage_ranges(&right_temp, right.ty, context);
    let mut pairs = Vec::new();
    for (lb, ln) in &left_ranges {
        for (rb, rn) in &right_ranges {
            pairs.push(format!("suz_disjoint_range({lb}, {ln}, {rb}, {rn})"));
        }
    }
    let test = if pairs.is_empty() {
        "true".to_string()
    } else {
        pairs.join(" && ")
    };
    format!("({left_temp} = {left_value}, {right_temp} = {right_value}, ({test}))")
}

/// 配列のビューが表す格納範囲（先頭とバイト数）の一覧。
fn storage_ranges(value: &str, ty: Type, context: &ExpressionContext) -> Vec<(String, String)> {
    let id = ty.array_id().expect("disjoint のオペランドは配列");
    let array = context.arrays.get(id);
    let count = (0..array.dims.len())
        .map(|axis| match array.dims[axis] {
            Some(dim) => format!("(size_t){}", dim.count_i128()),
            None => format!(
                "(size_t)({value}).lengths[{}]",
                array.runtime_dim_index(axis).expect("実行時の寸法")
            ),
        })
        .collect::<Vec<_>>()
        .join(" * ");
    if array.soa {
        let Type::Struct(struct_id) = array.element else {
            unreachable!("SoA の要素は構造体")
        };
        super::soa::leaves(struct_id, context)
            .iter()
            .enumerate()
            .map(|(column, leaf)| {
                (
                    format!("(const void *)({value}).cols[{column}]"),
                    format!("({count}) * sizeof({})", leaf.ty.c_name()),
                )
            })
            .collect()
    } else {
        vec![(
            format!("(const void *)({value}).data"),
            format!("({count}) * sizeof({})", array.element.c_name()),
        )]
    }
}
