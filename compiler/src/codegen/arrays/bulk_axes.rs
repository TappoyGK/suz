//! 軸束縛による多次元配列の一括書き込みのC23コード生成。
//!
//! 利用元: [`crate::codegen::statements`]。
//! 主な対象規則: `[array.bulk]`、`[array.bulk-eval]`、`[array.bulk-bounds]`、`[runtime.array-bulk]`。

use super::{c_string, expression};
use crate::{
    ast::Type,
    check::{
        CheckedExpression, Value,
        ir::{AxisIndexSlot, CheckedAxisBulkWrite},
    },
    codegen::ExpressionContext,
};
use std::fmt::Write;

pub(in crate::codegen) fn emit_axis_bulk_write(
    c: &mut String,
    bulk: &CheckedAxisBulkWrite,
    depth: usize,
    next_assignment: &mut usize,
    context: &mut ExpressionContext,
) {
    let indent = "    ".repeat(depth);
    let inner = "    ".repeat(depth + 1);
    let bid = *next_assignment;
    *next_assignment += 1;

    let out_array_id = bulk.target.ty.array_id().expect("bulk target is array");
    let out_array = context.arrays.get(out_array_id).clone();
    let out_elem_ty = out_array.element;
    let dst_c_ty = out_elem_ty.c_name();
    let rank = bulk.axes.len();

    writeln!(c, "{indent}{{").unwrap();

    // 1. 左辺の評価（1回だけ）。
    let target_c = expression(&bulk.target, context);
    writeln!(
        c,
        "{inner}const {} suz_bulk_out_{bid} = {target_c};",
        bulk.target.ty.c_name()
    )
    .unwrap();

    let out_local_id = match &bulk.target.value {
        Value::Local(id) => Some(*id),
        _ => None,
    };

    // 2. 準備評価の対象となる軸付きアクセスをソース左から右の順に1回ずつ評価する。
    //    各アクセスでは、対象の配列参照 → 固定添字を外側から内側の順に評価する。
    let mut input_arrays = Vec::with_capacity(bulk.inputs.len());
    for input in &bulk.inputs {
        let in_array_id = input.expr.ty.array_id().expect("bulk input is array");
        let in_array = context.arrays.get(in_array_id).clone();
        let expr_c = expression(&input.expr, context);
        writeln!(
            c,
            "{inner}const {} suz_bulk_arr_{} = {expr_c};",
            input.expr.ty.c_name(),
            input.array_id
        )
        .unwrap();
        writeln!(c, "{inner}(void)suz_bulk_arr_{};", input.array_id).unwrap();
        for slot in &input.slots {
            if let AxisIndexSlot::Fixed { local_id, expr, .. } = slot {
                let fix_c = expression(expr, context);
                writeln!(
                    c,
                    "{inner}const {} suz_bulk_fix_{local_id} = {fix_c};",
                    expr.ty.c_name()
                )
                .unwrap();
            }
        }
        let is_identity_same_as_dst = out_local_id.is_some()
            && matches!(&input.expr.value, Value::Local(id) if Some(*id) == out_local_id)
            && input.slots.len() == rank
            && input.slots.iter().enumerate().all(|(d, slot)| {
                matches!(slot, AxisIndexSlot::Axis { axis_index, .. } if *axis_index == d)
            });
        input_arrays.push((in_array, is_identity_same_as_dst));
    }

    // 3. 出力の各次元の長さを取得。
    for d in 0..rank {
        let len_expr = super::dim_length_expr(&out_array, &format!("suz_bulk_out_{bid}"), None, d);
        writeln!(
            c,
            "{inner}const size_t suz_bulk_n_{bid}_{d} = (size_t){len_expr};"
        )
        .unwrap();
    }

    // 4. 書き込み前に全入力の軸長さ一致・固定添字範囲検査を1回ずつ行う（空形状でも実行）。
    for (idx, input) in bulk.inputs.iter().enumerate() {
        let (in_array, _) = &input_arrays[idx];
        let arr_name = format!("suz_bulk_arr_{}", input.array_id);
        for (dim, slot) in input.slots.iter().enumerate() {
            match slot {
                AxisIndexSlot::Axis {
                    axis_index,
                    length_proven,
                } => {
                    if !length_proven {
                        context.uses_arena = true;
                        let in_len = super::dim_length_expr(in_array, &arr_name, None, dim);
                        writeln!(
                            c,
                            "{inner}if ((size_t){in_len} != suz_bulk_n_{bid}_{axis_index}) suz_panic({}, {}, {}, \"array bulk length mismatch [rt.array-bounds]\");",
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
                    location,
                } => {
                    if !bounds_proven {
                        context.uses_arena = true;
                        let in_len = super::dim_length_expr(in_array, &arr_name, None, dim);
                        let can_be_neg = expr.ty.integer_bounds().is_some_and(|(lo, _)| lo < 0);
                        let neg_expr = if can_be_neg {
                            format!("suz_bulk_fix_{local_id} < 0")
                        } else {
                            "false".to_owned()
                        };
                        let check_cond = if can_be_neg {
                            format!(
                                "suz_bulk_fix_{local_id} < 0 || (uint64_t)suz_bulk_fix_{local_id} >= (uint64_t){in_len}"
                            )
                        } else {
                            format!("(uint64_t)suz_bulk_fix_{local_id} >= (uint64_t){in_len}")
                        };
                        writeln!(
                            c,
                            "{inner}if ({check_cond}) suz_array_bounds({}, {}, {}, {}, (uint64_t)suz_bulk_fix_{local_id}, {neg_expr}, {in_len});",
                            c_string(context.file_name(location.line)),
                            context.file_line(location.line),
                            location.column,
                            dim + 1,
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    // 5. いずれかの出力次元が 0 なら展開本体を終了し、空の内側ループを回さない（O(N + 1)）。
    let non_empty_cond = (0..rank)
        .map(|d| format!("suz_bulk_n_{bid}_{d} > 0"))
        .collect::<Vec<_>>()
        .join(" && ");
    writeln!(c, "{inner}if ({non_empty_cond}) {{").unwrap();
    let guard_indent = "    ".repeat(depth + 2);

    // 6. 各入力のストライド・固定オフセット・総要素数を計算。
    let mut input_index_exprs = Vec::with_capacity(bulk.inputs.len());
    let mut input_totals = Vec::with_capacity(bulk.inputs.len());
    for (idx, input) in bulk.inputs.iter().enumerate() {
        let (in_array, is_identity_same) = &input_arrays[idx];
        if *is_identity_same {
            input_totals.push(String::new());
            input_index_exprs.push(format!("suz_bulk_out_i_{bid}"));
            continue;
        }
        let arr_name = format!("suz_bulk_arr_{}", input.array_id);
        let k = input.slots.len();
        let mut dim_lens = Vec::with_capacity(k);
        for d in 0..k {
            dim_lens.push(format!(
                "(size_t){}",
                super::dim_length_expr(in_array, &arr_name, None, d)
            ));
        }
        // 内側から外側へストライドを計算
        let mut stride_vars = vec![String::new(); k];
        stride_vars[k - 1] = "1".to_owned();
        for d in (0..k - 1).rev() {
            let var = format!("suz_bulk_st_{bid}_{idx}_{d}");
            if d == k - 2 {
                writeln!(c, "{guard_indent}const size_t {var} = {};", dim_lens[k - 1]).unwrap();
            } else {
                writeln!(
                    c,
                    "{guard_indent}const size_t {var} = {} * {};",
                    dim_lens[d + 1],
                    stride_vars[d + 1]
                )
                .unwrap();
            }
            stride_vars[d] = var;
        }
        let total_var = format!("suz_bulk_tot_{bid}_{idx}");
        if k == 1 {
            writeln!(
                c,
                "{guard_indent}const size_t {total_var} = {};",
                dim_lens[0]
            )
            .unwrap();
        } else {
            writeln!(
                c,
                "{guard_indent}const size_t {total_var} = {} * {};",
                dim_lens[0], stride_vars[0]
            )
            .unwrap();
        }
        writeln!(c, "{guard_indent}(void){total_var};").unwrap();
        input_totals.push(total_var);

        let (in_array, _) = &input_arrays[idx];
        let mut fixed_terms = Vec::new();
        let mut axis_terms = Vec::new();
        for (d, slot) in input.slots.iter().enumerate() {
            match slot {
                AxisIndexSlot::Fixed { local_id, .. } => {
                    let fix_off = super::dim_offset_expr(
                        in_array.dims[d],
                        &format!("suz_bulk_fix_{local_id}"),
                    );
                    if d == k - 1 {
                        fixed_terms.push(fix_off);
                    } else {
                        fixed_terms.push(format!("({fix_off} * {})", stride_vars[d]));
                    }
                }
                AxisIndexSlot::Axis { axis_index, .. } => {
                    if d == k - 1 {
                        axis_terms.push(format!("suz_bulk_i_{bid}_{axis_index}"));
                    } else {
                        axis_terms.push(format!(
                            "(suz_bulk_i_{bid}_{axis_index} * {})",
                            stride_vars[d]
                        ));
                    }
                }
            }
        }
        let mut all_terms = Vec::new();
        if !fixed_terms.is_empty() {
            let base_var = format!("suz_bulk_base_{bid}_{idx}");
            writeln!(
                c,
                "{guard_indent}const size_t {base_var} = {};",
                fixed_terms.join(" + ")
            )
            .unwrap();
            all_terms.push(base_var);
        }
        all_terms.extend(axis_terms);
        input_index_exprs.push(all_terms.join(" + "));
    }

    let any_soa = out_array.soa || input_arrays.iter().any(|(a, _)| a.soa);

    // 7. ネストループ生成ヘルパ（外側から内側の昇順）。
    let emit_nested_loops = |c: &mut String,
                             base_depth: usize,
                             dst_ptr_name: Option<&str>,
                             in_ptr_names: &[Option<String>],
                             context: &mut ExpressionContext| {
        let base_indent = "    ".repeat(base_depth);
        let out_idx_var = format!("suz_bulk_out_i_{bid}");
        writeln!(c, "{base_indent}size_t {out_idx_var} = 0;").unwrap();
        for (d, axis) in bulk.axes.iter().enumerate() {
            let loop_indent = "    ".repeat(base_depth + d);
            let var_indent = "    ".repeat(base_depth + d + 1);
            let axis_c_ty = axis.ty.c_name();
            writeln!(
                c,
                "{loop_indent}for (size_t suz_bulk_i_{bid}_{d} = 0; suz_bulk_i_{bid}_{d} < suz_bulk_n_{bid}_{d}; ++suz_bulk_i_{bid}_{d}) {{"
            )
            .unwrap();
            let axis_val =
                super::dim_value_from_pos_expr(axis.ty, &format!("suz_bulk_i_{bid}_{d}"));
            writeln!(
                c,
                "{var_indent}const {axis_c_ty} suz_local_{} = {axis_val};",
                axis.local_id
            )
            .unwrap();
            writeln!(c, "{var_indent}(void)suz_local_{};", axis.local_id).unwrap();
        }

        let body_indent = "    ".repeat(base_depth + rank);
        let mut saved = Vec::new();
        if let Some(out_id) = bulk.out_elem_id {
            let out_read = if out_array.soa {
                let Type::Struct(sid) = out_elem_ty else {
                    unreachable!()
                };
                super::super::soa::gather_expr(
                    sid,
                    &format!("suz_bulk_out_{bid}.cols"),
                    &out_idx_var,
                    0,
                    context,
                )
                .0
            } else if let Some(dst) = dst_ptr_name {
                format!("{dst}[{out_idx_var}]")
            } else {
                format!("(({dst_c_ty} *)suz_bulk_out_{bid}.data)[{out_idx_var}]")
            };
            saved.push((out_id, context.bulk_bindings.insert(out_id, out_read)));
        }
        for (idx, input) in bulk.inputs.iter().enumerate() {
            let (in_array, _) = &input_arrays[idx];
            let in_idx = &input_index_exprs[idx];
            let in_read = if in_array.soa {
                let Type::Struct(sid) = in_array.element else {
                    unreachable!()
                };
                super::super::soa::gather_expr(
                    sid,
                    &format!("suz_bulk_arr_{}.cols", input.array_id),
                    in_idx,
                    0,
                    context,
                )
                .0
            } else if let Some(ptr) = &in_ptr_names[idx] {
                format!("{ptr}[{in_idx}]")
            } else {
                format!(
                    "((const {} *)suz_bulk_arr_{}.data)[{in_idx}]",
                    in_array.element.c_name(),
                    input.array_id
                )
            };
            saved.push((
                input.elem_id,
                context.bulk_bindings.insert(input.elem_id, in_read),
            ));
        }

        let rhs_c = expression(&bulk.element_value, context);
        for (id, prev) in saved.into_iter().rev() {
            if let Some(prev) = prev {
                context.bulk_bindings.insert(id, prev);
            } else {
                context.bulk_bindings.remove(&id);
            }
        }

        if out_array.soa {
            let Type::Struct(sid) = out_elem_ty else {
                unreachable!()
            };
            let val_var = format!("suz_bulk_val_{bid}");
            writeln!(c, "{body_indent}const {dst_c_ty} {val_var} = {rhs_c};").unwrap();
            let scatter = super::super::soa::scatter_stmts(
                sid,
                &format!("suz_bulk_out_{bid}.cols"),
                &out_idx_var,
                &val_var,
                0,
                context,
            );
            writeln!(c, "{body_indent}{scatter}").unwrap();
        } else if let Some(dst) = dst_ptr_name {
            writeln!(c, "{body_indent}{dst}[{out_idx_var}] = {rhs_c};").unwrap();
        } else {
            writeln!(
                c,
                "{body_indent}(({dst_c_ty} *)suz_bulk_out_{bid}.data)[{out_idx_var}] = {rhs_c};"
            )
            .unwrap();
        }
        writeln!(c, "{body_indent}++{out_idx_var};").unwrap();

        for d in (0..rank).rev() {
            let loop_indent = "    ".repeat(base_depth + d);
            writeln!(c, "{loop_indent}}}").unwrap();
        }
    };

    if any_soa {
        let none_ptrs = vec![None; bulk.inputs.len()];
        emit_nested_loops(c, depth + 2, None, &none_ptrs, context);
    } else {
        // 通常配列：ポインタ準備と [runtime.array-bulk] の別名・restrict 判定。
        writeln!(
            c,
            "{guard_indent}{dst_c_ty} *const suz_bulk_dst_raw_{bid} = ({dst_c_ty} *)suz_bulk_out_{bid}.data;"
        )
        .unwrap();
        let mut raw_ptrs = Vec::with_capacity(bulk.inputs.len());
        let mut need_alias_check = Vec::new();
        for (idx, input) in bulk.inputs.iter().enumerate() {
            let (in_array, is_identity_same) = &input_arrays[idx];
            if *is_identity_same {
                raw_ptrs.push(Some(format!("suz_bulk_dst_raw_{bid}")));
            } else {
                let in_c_ty = in_array.element.c_name();
                let raw_name = format!("suz_bulk_in_raw_{bid}_{idx}");
                writeln!(
                    c,
                    "{guard_indent}const {in_c_ty} *const {raw_name} = (const {in_c_ty} *)suz_bulk_arr_{}.data;",
                    input.array_id
                )
                .unwrap();
                raw_ptrs.push(Some(raw_name));
                need_alias_check.push((idx, in_array.element));
            }
        }

        let has_alias_or_call = axis_bulk_has_alias_or_call(&bulk.element_value);
        if has_alias_or_call {
            emit_nested_loops(
                c,
                depth + 2,
                Some(&format!("suz_bulk_dst_raw_{bid}")),
                &raw_ptrs,
                context,
            );
        } else if need_alias_check.is_empty() {
            let dst_name = format!("suz_bulk_dst_{bid}");
            writeln!(
                c,
                "{guard_indent}{dst_c_ty} *restrict {dst_name} = suz_bulk_dst_raw_{bid};"
            )
            .unwrap();
            let restrict_ptrs: Vec<Option<String>> =
                bulk.inputs.iter().map(|_| Some(dst_name.clone())).collect();
            emit_nested_loops(c, depth + 2, Some(&dst_name), &restrict_ptrs, context);
        } else {
            let out_total_expr = (0..rank)
                .map(|d| format!("suz_bulk_n_{bid}_{d}"))
                .collect::<Vec<_>>()
                .join(" * ");
            writeln!(
                c,
                "{guard_indent}const uintptr_t suz_bulk_dst_lo_{bid} = (uintptr_t)suz_bulk_dst_raw_{bid};"
            )
            .unwrap();
            writeln!(
                c,
                "{guard_indent}const uintptr_t suz_bulk_dst_hi_{bid} = suz_bulk_dst_lo_{bid} + ({out_total_expr}) * sizeof({dst_c_ty});"
            )
            .unwrap();
            let disjoint_cond = need_alias_check
                .iter()
                .map(|(idx, elem_ty)| {
                    format!(
                        "((uintptr_t)suz_bulk_in_raw_{bid}_{idx} + {} * sizeof({}) <= suz_bulk_dst_lo_{bid} || suz_bulk_dst_hi_{bid} <= (uintptr_t)suz_bulk_in_raw_{bid}_{idx})",
                        input_totals[*idx],
                        elem_ty.c_name()
                    )
                })
                .collect::<Vec<_>>()
                .join(" && ");
            writeln!(c, "{guard_indent}if ({disjoint_cond}) {{").unwrap();
            let branch_indent = "    ".repeat(depth + 3);
            let dst_name = format!("suz_bulk_dst_{bid}");
            writeln!(
                c,
                "{branch_indent}{dst_c_ty} *restrict {dst_name} = suz_bulk_dst_raw_{bid};"
            )
            .unwrap();
            let mut restrict_ptrs = Vec::with_capacity(bulk.inputs.len());
            for (idx, (_, is_identity_same)) in input_arrays.iter().enumerate() {
                if *is_identity_same {
                    restrict_ptrs.push(Some(dst_name.clone()));
                } else {
                    let in_c_ty = input_arrays[idx].0.element.c_name();
                    let r_name = format!("suz_bulk_in_{bid}_{idx}");
                    writeln!(
                        c,
                        "{branch_indent}const {in_c_ty} *restrict {r_name} = suz_bulk_in_raw_{bid}_{idx};"
                    )
                    .unwrap();
                    restrict_ptrs.push(Some(r_name));
                }
            }
            emit_nested_loops(c, depth + 3, Some(&dst_name), &restrict_ptrs, context);
            writeln!(c, "{guard_indent}}} else {{").unwrap();
            emit_nested_loops(
                c,
                depth + 3,
                Some(&format!("suz_bulk_dst_raw_{bid}")),
                &raw_ptrs,
                context,
            );
            writeln!(c, "{guard_indent}}}").unwrap();
        }
    }

    writeln!(c, "{inner}}}").unwrap();
    writeln!(c, "{indent}}}").unwrap();
}

fn axis_bulk_has_alias_or_call(expr: &CheckedExpression) -> bool {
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
                    if axis_bulk_has_alias_or_call(child) {
                        found = true;
                    }
                },
                &mut |_| {},
            );
            found
        }
    }
}
