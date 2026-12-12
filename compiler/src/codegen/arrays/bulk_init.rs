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
    let bid = context.next_bulk_init_id;
    context.next_bulk_init_id += 1;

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
        CheckedBulkInitKind::Axes { axes, inputs } => emit_axes(
            bid,
            ty,
            &out_array,
            out_elem_ty,
            &dst_c_ty,
            axes,
            inputs,
            &bulk.element_value,
            location,
            context,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_axes(
    bid: usize,
    ty: Type,
    out_array: &crate::ast::arrays::ArrayType,
    out_elem_ty: Type,
    dst_c_ty: &str,
    axes: &[crate::check::ir::CheckedBulkInitAxis],
    inputs: &[crate::check::ir::AxisBulkInput],
    element_value: &CheckedExpression,
    location: Location,
    context: &mut ExpressionContext,
) -> String {
    use crate::check::ir::AxisIndexSlot;
    let mut c = String::from("({ ");
    let rank = axes.len();

    // 1. 明示長式を軸の左から右へ1回ずつ評価する。
    for (d, axis) in axes.iter().enumerate() {
        if let Some((_, len_expr, _)) = &axis.explicit_length {
            let len_c = expression(len_expr, context);
            write!(
                c,
                "const {} suz_bi_elen_{bid}_{d} = {len_c}; ",
                len_expr.ty.c_name()
            )
            .unwrap();
        }
    }

    // 2. 準備評価対象の軸付きアクセス（対象配列参照 → 固定添字）をソース順に1回ずつ評価する。
    let mut input_arrays = Vec::with_capacity(inputs.len());
    for input in inputs {
        let in_arr_id = input.expr.ty.array_id().expect("bulk input is array");
        let in_arr = context.arrays.get(in_arr_id).clone();
        let expr_c = expression(&input.expr, context);
        write!(
            c,
            "const {} suz_bi_arr_{bid}_{} = {expr_c}; (void)suz_bi_arr_{bid}_{}; ",
            input.expr.ty.c_name(),
            input.array_id,
            input.array_id
        )
        .unwrap();
        for slot in &input.slots {
            if let AxisIndexSlot::Fixed { local_id, expr, .. } = slot {
                let fix_c = expression(expr, context);
                write!(
                    c,
                    "const {} suz_bi_fix_{bid}_{local_id} = {fix_c}; ",
                    expr.ty.c_name()
                )
                .unwrap();
            }
        }
        input_arrays.push(in_arr);
    }

    // 3. 各軸の長さを確定（明示整数長は [rt.array-size] で new の位置に検査）。
    for (d, axis) in axes.iter().enumerate() {
        if let Some((_, len_expr, _)) = &axis.explicit_length {
            let can_be_neg = len_expr.ty.integer_bounds().is_some_and(|(lo, _)| lo < 0);
            let neg_cond = if can_be_neg {
                format!("suz_bi_elen_{bid}_{d} < 0 || ")
            } else {
                String::new()
            };
            write!(
                c,
                "if ({neg_cond}(uint64_t)suz_bi_elen_{bid}_{d} > INT32_MAX) suz_panic({}, {}, {}, \"array dimension {} is outside len_t [rt.array-size]\"); \
                 const size_t suz_bi_n_{bid}_{d} = (size_t)suz_bi_elen_{bid}_{d}; ",
                c_string(context.file_name(location.line)),
                context.file_line(location.line),
                location.column,
                d + 1
            )
            .unwrap();
        } else if let Some(dim_ty) = out_array.dims[d] {
            write!(
                c,
                "const size_t suz_bi_n_{bid}_{d} = {}; ",
                dim_ty.count_i128()
            )
            .unwrap();
        } else {
            let (in_idx, dim_idx) = axis.inferred_from.expect("axis length inferred from input");
            let arr_name = format!("suz_bi_arr_{bid}_{}", inputs[in_idx].array_id);
            let len_expr = super::dim_length_expr(&input_arrays[in_idx], &arr_name, None, dim_idx);
            write!(c, "const size_t suz_bi_n_{bid}_{d} = (size_t){len_expr}; ").unwrap();
        }
    }

    // 4. 確保前に全準備評価入力の軸長さ一致・固定添字範囲を検査する（[rt.array-bounds]）。
    for (idx, input) in inputs.iter().enumerate() {
        let in_arr = &input_arrays[idx];
        let arr_name = format!("suz_bi_arr_{bid}_{}", input.array_id);
        for (dim, slot) in input.slots.iter().enumerate() {
            match slot {
                AxisIndexSlot::Axis {
                    axis_index,
                    length_proven,
                } => {
                    if !length_proven {
                        let in_len = super::dim_length_expr(in_arr, &arr_name, None, dim);
                        write!(
                            c,
                            "if ((size_t){in_len} != suz_bi_n_{bid}_{axis_index}) suz_panic({}, {}, {}, \"array bulk length mismatch [rt.array-bounds]\"); ",
                            c_string(context.file_name(input.location.line)),
                            context.file_line(input.location.line),
                            input.location.column,
                        )
                        .unwrap();
                    }
                }
                AxisIndexSlot::Fixed {
                    local_id,
                    expr,
                    bounds_proven,
                    location: fix_loc,
                } => {
                    if !bounds_proven {
                        let in_len = super::dim_length_expr(in_arr, &arr_name, None, dim);
                        let can_be_neg = expr.ty.integer_bounds().is_some_and(|(lo, _)| lo < 0);
                        let neg_expr = if can_be_neg {
                            format!("suz_bi_fix_{bid}_{local_id} < 0")
                        } else {
                            "false".to_owned()
                        };
                        let check_cond = if can_be_neg {
                            format!(
                                "suz_bi_fix_{bid}_{local_id} < 0 || (uint64_t)suz_bi_fix_{bid}_{local_id} >= (uint64_t){in_len}"
                            )
                        } else {
                            format!("(uint64_t)suz_bi_fix_{bid}_{local_id} >= (uint64_t){in_len}")
                        };
                        write!(
                            c,
                            "if ({check_cond}) suz_array_bounds({}, {}, {}, {}, (uint64_t)suz_bi_fix_{bid}_{local_id}, {neg_expr}, {in_len}); ",
                            c_string(context.file_name(fix_loc.line)),
                            context.file_line(fix_loc.line),
                            fix_loc.column,
                            dim + 1,
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    // 5. サイズ検査（[rt.array-size]）と作業領域からの1回確保（ゼロ初期化なし）。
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
        c_string(context.file_name(location.line)),
        context.file_line(location.line),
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
            c_string(context.file_name(location.line)),
            context.file_line(location.line),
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
            c_string(context.file_name(location.line)),
            context.file_line(location.line),
            location.column
        )
        .unwrap();
    }

    // 6. 空形状ならループを回さず終了（O(N + 1)）。
    let non_empty_cond = (0..rank)
        .map(|d| format!("suz_bi_n_{bid}_{d} > 0"))
        .collect::<Vec<_>>()
        .join(" && ");
    write!(c, "if ({non_empty_cond}) {{ ").unwrap();

    // 各入力のストライドと固定オフセットを計算。
    let mut input_index_exprs = Vec::with_capacity(inputs.len());
    for (idx, input) in inputs.iter().enumerate() {
        let in_arr = &input_arrays[idx];
        let arr_name = format!("suz_bi_arr_{bid}_{}", input.array_id);
        let k = input.slots.len();
        let mut dim_lens = Vec::with_capacity(k);
        for d in 0..k {
            dim_lens.push(format!(
                "(size_t){}",
                super::dim_length_expr(in_arr, &arr_name, None, d)
            ));
        }
        let mut stride_vars = vec![String::new(); k];
        stride_vars[k - 1] = "1".to_owned();
        for d in (0..k - 1).rev() {
            let var = format!("suz_bi_st_{bid}_{idx}_{d}");
            if d == k - 2 {
                write!(c, "const size_t {var} = {}; ", dim_lens[k - 1]).unwrap();
            } else {
                write!(
                    c,
                    "const size_t {var} = {} * {}; ",
                    dim_lens[d + 1],
                    stride_vars[d + 1]
                )
                .unwrap();
            }
            stride_vars[d] = var;
        }
        let mut fixed_terms = Vec::new();
        let mut axis_terms = Vec::new();
        for (d, slot) in input.slots.iter().enumerate() {
            match slot {
                AxisIndexSlot::Fixed { local_id, .. } => {
                    let fix_off = super::dim_offset_expr(
                        in_arr.dims[d],
                        &format!("suz_bi_fix_{bid}_{local_id}"),
                    );
                    if d == k - 1 {
                        fixed_terms.push(fix_off);
                    } else {
                        fixed_terms.push(format!("({fix_off} * {})", stride_vars[d]));
                    }
                }
                AxisIndexSlot::Axis { axis_index, .. } => {
                    if d == k - 1 {
                        axis_terms.push(format!("suz_bi_i_{bid}_{axis_index}"));
                    } else {
                        axis_terms.push(format!(
                            "(suz_bi_i_{bid}_{axis_index} * {})",
                            stride_vars[d]
                        ));
                    }
                }
            }
        }
        let mut all_terms = Vec::new();
        if !fixed_terms.is_empty() {
            let base_var = format!("suz_bi_base_{bid}_{idx}");
            write!(c, "const size_t {base_var} = {}; ", fixed_terms.join(" + ")).unwrap();
            all_terms.push(base_var);
        }
        all_terms.extend(axis_terms);
        input_index_exprs.push(all_terms.join(" + "));
    }

    let any_soa = out_array.soa || input_arrays.iter().any(|a| a.soa);
    let has_call = bulk_init_has_call(element_value);
    let use_restrict = !any_soa && !has_call;

    let mut saved = Vec::new();
    if use_restrict {
        write!(
            c,
            "{dst_c_ty} *restrict suz_bi_dst_{bid} = ({dst_c_ty} *)suz_bi_val_{bid}.data; "
        )
        .unwrap();
        for (idx, input) in inputs.iter().enumerate() {
            let in_c_ty = input_arrays[idx].element.c_name();
            let ptr_name = format!("suz_bi_in_{bid}_{idx}");
            write!(
                c,
                "const {in_c_ty} *restrict {ptr_name} = (const {in_c_ty} *)suz_bi_arr_{bid}_{}.data; ",
                input.array_id
            )
            .unwrap();
            saved.push((
                input.elem_id,
                context.bulk_bindings.insert(
                    input.elem_id,
                    format!("{ptr_name}[{}]", input_index_exprs[idx]),
                ),
            ));
        }
    } else {
        for (idx, input) in inputs.iter().enumerate() {
            let in_arr = &input_arrays[idx];
            let in_idx = &input_index_exprs[idx];
            let read_expr = if in_arr.soa {
                let Type::Struct(sid) = in_arr.element else {
                    unreachable!()
                };
                super::super::soa::gather_expr(
                    sid,
                    &format!("suz_bi_arr_{bid}_{}.cols", input.array_id),
                    in_idx,
                    0,
                    context,
                )
                .0
            } else {
                format!(
                    "((const {} *)suz_bi_arr_{bid}_{}.data)[{in_idx}]",
                    in_arr.element.c_name(),
                    input.array_id
                )
            };
            saved.push((
                input.elem_id,
                context.bulk_bindings.insert(input.elem_id, read_expr),
            ));
        }
    }

    let rhs_c = expression(element_value, context);
    for (id, prev) in saved.into_iter().rev() {
        if let Some(prev) = prev {
            context.bulk_bindings.insert(id, prev);
        } else {
            context.bulk_bindings.remove(&id);
        }
    }

    let out_idx_var = format!("suz_bi_out_i_{bid}");
    write!(c, "size_t {out_idx_var} = 0; ").unwrap();
    for (d, axis) in axes.iter().enumerate() {
        let axis_c_ty = axis.ty.c_name();
        let axis_val = super::dim_value_from_pos_expr(axis.ty, &format!("suz_bi_i_{bid}_{d}"));
        write!(
            c,
            "for (size_t suz_bi_i_{bid}_{d} = 0; suz_bi_i_{bid}_{d} < suz_bi_n_{bid}_{d}; ++suz_bi_i_{bid}_{d}) {{ \
             const {axis_c_ty} suz_local_{} = {axis_val}; (void)suz_local_{}; ",
            axis.local_id, axis.local_id
        )
        .unwrap();
    }
    if out_array.soa {
        let Type::Struct(sid) = out_elem_ty else {
            unreachable!()
        };
        let val_var = format!("suz_bi_elem_{bid}");
        let scatter = super::super::soa::scatter_stmts(
            sid,
            &format!("suz_bi_val_{bid}.cols"),
            &out_idx_var,
            &val_var,
            0,
            context,
        );
        write!(c, "const {dst_c_ty} {val_var} = {rhs_c}; {scatter} ").unwrap();
    } else if use_restrict {
        write!(c, "suz_bi_dst_{bid}[{out_idx_var}] = {rhs_c}; ").unwrap();
    } else {
        write!(
            c,
            "(({dst_c_ty} *)suz_bi_val_{bid}.data)[{out_idx_var}] = {rhs_c}; "
        )
        .unwrap();
    }
    write!(c, "++{out_idx_var}; ").unwrap();
    for _ in 0..rank {
        c.push_str("} ");
    }
    write!(c, "}} suz_bi_val_{bid}; }})").unwrap();
    c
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
                    c_string(context.file_name(in_loc.line)),
                    context.file_line(in_loc.line),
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
        c_string(context.file_name(location.line)),
        context.file_line(location.line),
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
            c_string(context.file_name(location.line)),
            context.file_line(location.line),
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
            c_string(context.file_name(location.line)),
            context.file_line(location.line),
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
