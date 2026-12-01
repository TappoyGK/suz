//! 一括演算による新しい配列の確保と初期化（`new #[=> 式]`、`new #[y, x => 式]` 等）のC23コード生成。
//!
//! 利用元: [`crate::codegen::arena`]。
//! 主な対象規則: `[array.bulk]`、`[array.bulk-eval]`、`[array.bulk-bounds]`、`[array.layout]`。

use super::{c_string, expression};
use crate::{
    ast::{Location, Type},
    check::{
        CheckedExpression, Value,
        ir::{BulkInput, CheckedBulkInitKind},
    },
    codegen::ExpressionContext,
};
use std::fmt::Write;

pub(in crate::codegen) fn allocate_bulk_init(
    value: &CheckedExpression,
    ty: Type,
    location: Location,
    context: &mut ExpressionContext,
) -> String {
    let Value::ArrayBulkInit(bulk) = &value.value else {
        unreachable!("expected ArrayBulkInit")
    };
    context.uses_arena = true;
    let bid = context.temporaries.len();
    context
        .temporaries
        .push(Type::Integer(crate::ast::IntegerType::I8));

    let out_array_id = ty.array_id().expect("bulk init result is array");
    let out_array = context.arrays.get(out_array_id).clone();
    let out_elem_ty = out_array.element;
    let dst_c_ty = out_elem_ty.c_name();

    match &bulk.kind {
        CheckedBulkInitKind::Unindexed { inputs } => emit_unindexed(
            bid,
            ty,
            &out_array,
            out_elem_ty,
            &dst_c_ty,
            inputs,
            &bulk.element_value,
            location,
            context,
        ),
        CheckedBulkInitKind::Axes { .. } => {
            unreachable!("axis-bound bulk init is not yet implemented")
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_unindexed(
    bid: usize,
    ty: Type,
    out_array: &crate::ast::arrays::ArrayType,
    out_elem_ty: Type,
    dst_c_ty: &str,
    inputs: &[BulkInput],
    element_value: &CheckedExpression,
    location: Location,
    context: &mut ExpressionContext,
) -> String {
    let mut c = String::from("({ ");
    let rank = out_array.rank();

    // 1. オペランド（配列参照・ブロードキャストスカラー）を左から右へ1回ずつ評価する。
    let mut array_inputs: Vec<(
        usize,
        usize,
        crate::ast::arrays::ArrayType,
        Vec<bool>,
        Location,
    )> = Vec::new();
    for input in inputs {
        match input {
            BulkInput::Array {
                array_id,
                elem_id,
                expr,
                lengths_proven,
                location: in_loc,
            } => {
                let in_arr_id = expr.ty.array_id().expect("bulk input is array");
                let in_arr = context.arrays.get(in_arr_id).clone();
                let expr_c = expression(expr, context);
                write!(
                    c,
                    "const {} suz_bi_arr_{bid}_{array_id} = {expr_c}; ",
                    expr.ty.c_name()
                )
                .unwrap();
                array_inputs.push((*array_id, *elem_id, in_arr, lengths_proven.clone(), *in_loc));
            }
            BulkInput::Scalar { local_id, expr } => {
                let expr_c = expression(expr, context);
                write!(
                    c,
                    "const {} suz_local_{local_id} = {expr_c}; (void)suz_local_{local_id}; ",
                    expr.ty.c_name()
                )
                .unwrap();
            }
        }
    }

    // 2. 先頭配列から各次元の長さを取得し、後続配列の全次元の長さ一致を確保前に検査する。
    let (first_array_id, _, first_arr, _, _) = &array_inputs[0];
    let first_name = format!("suz_bi_arr_{bid}_{first_array_id}");
    for d in 0..rank {
        let len_expr = super::dim_length_expr(first_arr, &first_name, None, d);
        write!(c, "const size_t suz_bi_n_{bid}_{d} = (size_t){len_expr}; ").unwrap();
    }
    for (array_id, _, in_arr, lengths_proven, in_loc) in &array_inputs[1..] {
        let arr_name = format!("suz_bi_arr_{bid}_{array_id}");
        for (d, proven) in lengths_proven.iter().enumerate() {
            if !proven {
                let in_len = super::dim_length_expr(in_arr, &arr_name, None, d);
                write!(
                    c,
                    "if ((size_t){in_len} != suz_bi_n_{bid}_{d}) suz_panic({}, {}, {}, \"array bulk length mismatch [rt.array-bounds]\"); ",
                    c_string(&context.source_name),
                    in_loc.line,
                    in_loc.column,
                )
                .unwrap();
            }
        }
    }

    // 3. サイズ検査（[rt.array-size]）と作業領域からの1回確保（ゼロ初期化なし）。
    write!(c, "{} suz_bi_val_{bid}; ", ty.c_name()).unwrap();
    for d in 0..rank {
        if let Some(ridx) = out_array.runtime_dim_index(d) {
            write!(
                c,
                "suz_bi_val_{bid}.lengths[{ridx}] = (int32_t)suz_bi_n_{bid}_{d}; "
            )
            .unwrap();
        }
    }
    write!(c, "size_t suz_bi_count_{bid} = 1; ").unwrap();
    let overflow = format!(
        "suz_panic({}, {}, {}, \"array layout overflows size_t [rt.array-size]\")",
        c_string(&context.source_name),
        location.line,
        location.column
    );
    for d in (0..rank).rev() {
        write!(
            c,
            "if (suz_bi_n_{bid}_{d} != 0 && suz_bi_count_{bid} > SIZE_MAX / suz_bi_n_{bid}_{d}) {overflow}; suz_bi_count_{bid} *= suz_bi_n_{bid}_{d}; "
        )
        .unwrap();
        if !out_array.soa {
            write!(
                c,
                "if (suz_bi_count_{bid} > SIZE_MAX / sizeof({dst_c_ty})) {overflow}; "
            )
            .unwrap();
        }
    }

    if out_array.soa {
        let Type::Struct(struct_id) = out_elem_ty else {
            unreachable!()
        };
        let all_leaves = super::super::soa::leaves(struct_id, context);
        write!(
            c,
            "size_t suz_bi_bytes_{bid} = 0; size_t suz_bi_align_{bid} = 1; "
        )
        .unwrap();
        for (col_idx, leaf) in all_leaves.iter().enumerate() {
            let l_ty = leaf.ty.c_name();
            write!(
                c,
                "if (alignof({l_ty}) > suz_bi_align_{bid}) suz_bi_align_{bid} = alignof({l_ty}); \
                 if (suz_bi_bytes_{bid} > SIZE_MAX - (alignof({l_ty}) - 1)) {overflow}; \
                 size_t suz_bi_off_{bid}_{col_idx} = (suz_bi_bytes_{bid} + alignof({l_ty}) - 1) & ~(alignof({l_ty}) - 1); \
                 if (suz_bi_count_{bid} > (SIZE_MAX - suz_bi_off_{bid}_{col_idx}) / sizeof({l_ty})) {overflow}; \
                 suz_bi_bytes_{bid} = suz_bi_off_{bid}_{col_idx} + suz_bi_count_{bid} * sizeof({l_ty}); "
            )
            .unwrap();
        }
        write!(
            c,
            "unsigned char *suz_bi_block_{bid} = suz_arena_alloc(suz_bi_bytes_{bid} ? suz_bi_bytes_{bid} : 1, suz_bi_align_{bid}, {}, {}, {}); ",
            c_string(&context.source_name),
            location.line,
            location.column
        )
        .unwrap();
        for col_idx in 0..all_leaves.len() {
            write!(
                c,
                "suz_bi_val_{bid}.cols[{col_idx}] = suz_bi_block_{bid} + suz_bi_off_{bid}_{col_idx}; "
            )
            .unwrap();
        }
    } else {
        write!(
            c,
            "size_t suz_bi_bytes_{bid} = suz_bi_count_{bid} * sizeof({dst_c_ty}); \
             void *suz_bi_data_{bid} = suz_arena_alloc(suz_bi_bytes_{bid} ? suz_bi_bytes_{bid} : 1, alignof({dst_c_ty}), {}, {}, {}); \
             suz_bi_val_{bid}.data = suz_bi_data_{bid}; ",
            c_string(&context.source_name),
            location.line,
            location.column
        )
        .unwrap();
    }

    // 4. 1パスの走査で各要素を計算して直接書き込む（空形状ならスキップ）。
    let any_soa = out_array.soa || array_inputs.iter().any(|(_, _, a, _, _)| a.soa);
    let has_call = bulk_init_has_call(element_value);
    let idx_var = format!("suz_bi_i_{bid}");

    write!(c, "if (suz_bi_count_{bid} > 0) {{ ").unwrap();
    let mut saved = Vec::new();
    if any_soa || has_call {
        for (array_id, elem_id, in_arr, _, _) in &array_inputs {
            let read_expr = if in_arr.soa {
                let Type::Struct(sid) = in_arr.element else {
                    unreachable!()
                };
                super::super::soa::gather_expr(
                    sid,
                    &format!("suz_bi_arr_{bid}_{array_id}.cols"),
                    &idx_var,
                    0,
                    context,
                )
                .0
            } else {
                format!(
                    "((const {} *)suz_bi_arr_{bid}_{array_id}.data)[{idx_var}]",
                    in_arr.element.c_name()
                )
            };
            saved.push((*elem_id, context.bulk_bindings.insert(*elem_id, read_expr)));
        }
        let rhs_c = expression(element_value, context);
        for (id, prev) in saved.into_iter().rev() {
            if let Some(prev) = prev {
                context.bulk_bindings.insert(id, prev);
            } else {
                context.bulk_bindings.remove(&id);
            }
        }
        write!(
            c,
            "for (size_t {idx_var} = 0; {idx_var} < suz_bi_count_{bid}; ++{idx_var}) {{ "
        )
        .unwrap();
        if out_array.soa {
            let Type::Struct(sid) = out_elem_ty else {
                unreachable!()
            };
            let val_var = format!("suz_bi_elem_{bid}");
            let scatter = super::super::soa::scatter_stmts(
                sid,
                &format!("suz_bi_val_{bid}.cols"),
                &idx_var,
                &val_var,
                0,
                context,
            );
            write!(c, "const {dst_c_ty} {val_var} = {rhs_c}; {scatter} ").unwrap();
        } else {
            write!(
                c,
                "(({dst_c_ty} *)suz_bi_val_{bid}.data)[{idx_var}] = {rhs_c}; "
            )
            .unwrap();
        }
        write!(c, "}} ").unwrap();
    } else {
        // 新規確保領域はすべての既存入力配列と非重複であるため restrict を直接付与できる。
        write!(
            c,
            "{dst_c_ty} *restrict suz_bi_dst_{bid} = ({dst_c_ty} *)suz_bi_val_{bid}.data; "
        )
        .unwrap();
        for (idx, (array_id, elem_id, in_arr, _, _)) in array_inputs.iter().enumerate() {
            let in_c_ty = in_arr.element.c_name();
            let ptr_name = format!("suz_bi_in_{bid}_{idx}");
            write!(
                c,
                "const {in_c_ty} *restrict {ptr_name} = (const {in_c_ty} *)suz_bi_arr_{bid}_{array_id}.data; "
            )
            .unwrap();
            saved.push((
                *elem_id,
                context
                    .bulk_bindings
                    .insert(*elem_id, format!("{ptr_name}[{idx_var}]")),
            ));
        }
        let rhs_c = expression(element_value, context);
        for (id, prev) in saved.into_iter().rev() {
            if let Some(prev) = prev {
                context.bulk_bindings.insert(id, prev);
            } else {
                context.bulk_bindings.remove(&id);
            }
        }
        write!(
            c,
            "for (size_t {idx_var} = 0; {idx_var} < suz_bi_count_{bid}; ++{idx_var}) {{ suz_bi_dst_{bid}[{idx_var}] = {rhs_c}; }} "
        )
        .unwrap();
    }
    write!(c, "}} suz_bi_val_{bid}; }})").unwrap();
    c
}

fn bulk_init_has_call(expr: &CheckedExpression) -> bool {
    match &expr.value {
        Value::Call { .. }
        | Value::Invoke { .. }
        | Value::HandledCall { .. }
        | Value::Block { .. }
        | Value::ArrayRead { .. }
        | Value::ArrayElement { .. }
        | Value::ArrayView { .. }
        | Value::Deref(_) => true,
        _ => {
            let mut found = false;
            expr.value.visit_constant_parts(
                &mut |child| {
                    if bulk_init_has_call(child) {
                        found = true;
                    }
                },
                &mut |_| {},
            );
            found
        }
    }
}
