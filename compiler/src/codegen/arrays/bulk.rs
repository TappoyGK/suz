//! 1次元配列への一括書き込み（`out#[] = 式`・`out#[s:e] = 式`・マスク付き書き込み）の C23 コード生成。
use super::super::{
    ExpressionContext,
    expressions::{c_string, expression},
};
use crate::{
    ast::{Location, Type},
    check::{CheckedExpression, Value},
};
use std::fmt::Write;

/// 1次元配列への一括書き込み（`out#[] = 式`、`out#[s:e] = 式`、複合代入）をC23へ出力する。
/// オペランドを左から右へ1回評価し、ループ前に範囲・長さを1回検査してから、
/// 非重複・完全一致・ずれた重なりに応じてC23 §6.7.3.1に準拠するループを切り替える。
pub(in crate::codegen) fn emit_bulk_write(
    c: &mut String,
    bulk: &crate::check::ir::CheckedBulkWrite,
    depth: usize,
    next_assignment: &mut usize,
    context: &mut ExpressionContext,
) {
    use crate::check::ir::BulkInput;
    let bid = *next_assignment;
    *next_assignment += 1;
    let indent = "    ".repeat(depth);
    let inner = "    ".repeat(depth + 1);
    let out_array = context
        .arrays
        .get(bulk.target.ty.array_id().unwrap())
        .clone();
    let out_elem_ty = out_array.element;
    let dst_c_ty = out_elem_ty.c_name();

    writeln!(c, "{indent}{{").unwrap();
    let target_expr = expression(&bulk.target, context);
    writeln!(
        c,
        "{inner}const {} suz_bulk_out_{bid} = {target_expr};",
        bulk.target.ty.c_name()
    )
    .unwrap();

    // 左辺の切り出し境界を左から右に評価する。
    let (start_var, start_neg) = if let Some(start) = &bulk.start {
        let s_expr = expression(start, context);
        writeln!(
            c,
            "{inner}const {} suz_bulk_s_{bid} = {s_expr};",
            start.ty.c_name()
        )
        .unwrap();
        let neg = start
            .ty
            .integer_bounds()
            .is_some_and(|(min, _)| min < 0)
            .then(|| format!("suz_bulk_s_{bid} < 0"));
        (format!("suz_bulk_s_{bid}"), neg)
    } else {
        ("0".into(), None)
    };
    let (end_var, end_neg) = if let Some(end) = &bulk.end {
        let e_expr = expression(end, context);
        writeln!(
            c,
            "{inner}const {} suz_bulk_e_{bid} = {e_expr};",
            end.ty.c_name()
        )
        .unwrap();
        let neg = end
            .ty
            .integer_bounds()
            .is_some_and(|(min, _)| min < 0)
            .then(|| format!("suz_bulk_e_{bid} < 0"));
        (format!("suz_bulk_e_{bid}"), neg)
    } else {
        (
            super::dim_length_expr(&out_array, &format!("suz_bulk_out_{bid}"), None, 0),
            None,
        )
    };

    // 右辺の配列参照とブロードキャストスカラーを左から右へ1回ずつ評価する。
    // 不変ローカルの書き込み先と同じローカルを参照する入力は、書き込み先ポインタ経由の読み取りへまとめる。
    // 同じ不変ローカルを参照する入力が複数ある場合は、最初の入力ポインタを共有する。
    let immutable_target_local = if !bulk.slice
        && let Value::Local(id) = bulk.target.value
        && context.immutable_locals.contains(&id)
    {
        Some(id)
    } else {
        None
    };
    let target_soa_leaf = if !bulk.slice {
        immutable_soa_leaf(&bulk.target, context)
    } else {
        None
    };
    enum BulkArraySource {
        SameAsDst,
        Shared(usize),
        Own {
            array_id: usize,
            in_array_ty_id: usize,
            elem_ty: Type,
            soa: bool,
            lengths_proven: Vec<bool>,
            location: Location,
            disjoint_from_dst: bool,
        },
    }
    let mut seen_immutable_inputs: std::collections::BTreeMap<(usize, Type, bool), usize> =
        std::collections::BTreeMap::new();
    let mut array_inputs: Vec<(usize, BulkArraySource)> = Vec::new();
    for input in &bulk.inputs {
        match input {
            BulkInput::Array {
                array_id,
                elem_id,
                expr,
                lengths_proven,
                location,
            } => {
                let in_array_ty_id = expr.ty.array_id().unwrap();
                let in_array = context.arrays.get(in_array_ty_id);
                let elem_ty = in_array.element;
                let in_soa = in_array.soa;
                let disjoint_from_dst = target_soa_leaf.is_some_and(|(dst_root, dst_leaf)| {
                    immutable_soa_leaf(expr, context).is_some_and(|(in_root, in_leaf)| {
                        in_root == dst_root && in_leaf != dst_leaf
                    })
                });
                let source = if immutable_target_local.is_some_and(|target_id| {
                    matches!(expr.value, Value::Local(in_id) if in_id == target_id)
                        && elem_ty == out_elem_ty
                        && in_soa == out_array.soa
                }) {
                    BulkArraySource::SameAsDst
                } else if let Value::Local(in_id) = expr.value
                    && context.immutable_locals.contains(&in_id)
                {
                    if let Some(&first_idx) = seen_immutable_inputs.get(&(in_id, elem_ty, in_soa)) {
                        BulkArraySource::Shared(first_idx)
                    } else {
                        let expr_c = expression(expr, context);
                        writeln!(
                            c,
                            "{inner}const {} suz_bulk_arr_{array_id} = {expr_c};",
                            expr.ty.c_name()
                        )
                        .unwrap();
                        seen_immutable_inputs.insert((in_id, elem_ty, in_soa), array_inputs.len());
                        BulkArraySource::Own {
                            array_id: *array_id,
                            in_array_ty_id,
                            elem_ty,
                            soa: in_soa,
                            lengths_proven: lengths_proven.clone(),
                            location: *location,
                            disjoint_from_dst,
                        }
                    }
                } else {
                    let expr_c = expression(expr, context);
                    writeln!(
                        c,
                        "{inner}const {} suz_bulk_arr_{array_id} = {expr_c};",
                        expr.ty.c_name()
                    )
                    .unwrap();
                    BulkArraySource::Own {
                        array_id: *array_id,
                        in_array_ty_id,
                        elem_ty,
                        soa: in_soa,
                        lengths_proven: lengths_proven.clone(),
                        location: *location,
                        disjoint_from_dst,
                    }
                };
                array_inputs.push((*elem_id, source));
            }
            BulkInput::Scalar { local_id, expr } => {
                let expr_c = expression(expr, context);
                writeln!(
                    c,
                    "{inner}const {} suz_local_{local_id} = {expr_c};\n{inner}(void)suz_local_{local_id};",
                    expr.ty.c_name()
                )
                .unwrap();
            }
        }
    }

    // ループ前の1回の範囲・長さ検査（失敗時は書き込み前にパニック）。
    if bulk.slice && !bulk.slice_proven {
        context.uses_arena = true;
        let s_neg = start_neg.as_deref().unwrap_or("false");
        let e_neg = end_neg.as_deref().unwrap_or("false");
        let mut cond = format!(
            "(uint64_t){start_var} <= (uint64_t){end_var} && (uint64_t){end_var} <= (uint64_t)suz_bulk_out_{bid}.lengths[0]"
        );
        if let Some(neg) = &start_neg {
            cond = format!("!({neg}) && {cond}");
        }
        if let Some(neg) = &end_neg {
            cond = format!("!({neg}) && {cond}");
        }
        writeln!(
            c,
            "{inner}if (!({cond})) suz_array_slice_bounds({}, {}, {}, (uint64_t){start_var}, {s_neg}, (uint64_t){end_var}, {e_neg}, suz_bulk_out_{bid}.lengths[0]);",
            c_string(context.file_name(bulk.slice_location.line)),
            context.file_line(bulk.slice_location.line),
            bulk.slice_location.column,
        )
        .unwrap();
    }

    let out_rank = out_array.rank();
    if bulk.slice {
        writeln!(
            c,
            "{inner}const size_t suz_bulk_n_{bid}_0 = (size_t)((uint64_t){end_var} - (uint64_t){start_var});"
        )
        .unwrap();
    } else {
        let len_expr = super::dim_length_expr(&out_array, &format!("suz_bulk_out_{bid}"), None, 0);
        writeln!(
            c,
            "{inner}const size_t suz_bulk_n_{bid}_0 = (size_t){len_expr};"
        )
        .unwrap();
    }
    for d in 1..out_rank {
        let len_expr = super::dim_length_expr(&out_array, &format!("suz_bulk_out_{bid}"), None, d);
        writeln!(
            c,
            "{inner}const size_t suz_bulk_n_{bid}_{d} = (size_t){len_expr};"
        )
        .unwrap();
    }

    for (_, source) in &array_inputs {
        if let BulkArraySource::Own {
            array_id,
            in_array_ty_id,
            lengths_proven,
            location,
            ..
        } = source
        {
            let in_array = context.arrays.get(*in_array_ty_id).clone();
            for (d, &proven) in lengths_proven.iter().enumerate() {
                if !proven {
                    let in_len = super::dim_length_expr(
                        &in_array,
                        &format!("suz_bulk_arr_{array_id}"),
                        None,
                        d,
                    );
                    let fail = super::panic(
                        *location,
                        "array bulk length mismatch [rt.array-bounds]",
                        context,
                    );
                    writeln!(
                        c,
                        "{inner}if ((size_t){in_len} != suz_bulk_n_{bid}_{d}) {fail};"
                    )
                    .unwrap();
                }
            }
        }
    }

    let start_elem_expr = if out_rank == 1 {
        writeln!(
            c,
            "{inner}const size_t suz_bulk_n_{bid} = suz_bulk_n_{bid}_0;"
        )
        .unwrap();
        format!("(size_t){start_var}")
    } else {
        let stride_expr = (1..out_rank)
            .map(|d| format!("suz_bulk_n_{bid}_{d}"))
            .collect::<Vec<_>>()
            .join(" * ");
        writeln!(
            c,
            "{inner}const size_t suz_bulk_stride_{bid} = {stride_expr};"
        )
        .unwrap();
        writeln!(
            c,
            "{inner}const size_t suz_bulk_n_{bid} = suz_bulk_n_{bid}_0 * suz_bulk_stride_{bid};"
        )
        .unwrap();
        format!("((size_t){start_var} * suz_bulk_stride_{bid})")
    };

    let any_soa = out_array.soa
        || array_inputs
            .iter()
            .any(|(_, s)| matches!(s, BulkArraySource::Own { soa: true, .. }));
    if any_soa {
        let idx_var = format!("suz_bulk_i_{bid}");
        let dst_idx = if bulk.slice {
            format!("({start_elem_expr} + {idx_var})")
        } else {
            idx_var.clone()
        };
        let dst_elem_expr = |context: &ExpressionContext| {
            if out_array.soa {
                let Type::Struct(sid) = out_elem_ty else {
                    unreachable!()
                };
                super::super::soa::gather_expr(
                    sid,
                    &format!("suz_bulk_out_{bid}.cols"),
                    &dst_idx,
                    0,
                    context,
                )
                .0
            } else {
                format!("(({dst_c_ty} *)suz_bulk_out_{bid}.data)[{dst_idx}]")
            }
        };
        let mut saved = Vec::new();
        if let Some(out_id) = bulk.out_elem_id {
            let expr_str = dst_elem_expr(context);
            saved.push((out_id, context.bulk_bindings.insert(out_id, expr_str)));
        }
        for &(elem_id, ref source) in &array_inputs {
            let in_expr = match source {
                BulkArraySource::SameAsDst => dst_elem_expr(context),
                BulkArraySource::Shared(first) => match &array_inputs[*first].1 {
                    BulkArraySource::Own {
                        array_id,
                        elem_ty,
                        soa,
                        ..
                    } => {
                        if *soa {
                            let Type::Struct(sid) = *elem_ty else {
                                unreachable!()
                            };
                            super::super::soa::gather_expr(
                                sid,
                                &format!("suz_bulk_arr_{array_id}.cols"),
                                &idx_var,
                                0,
                                context,
                            )
                            .0
                        } else {
                            format!(
                                "((const {} *)suz_bulk_arr_{array_id}.data)[{idx_var}]",
                                elem_ty.c_name()
                            )
                        }
                    }
                    _ => unreachable!(),
                },
                BulkArraySource::Own {
                    array_id,
                    elem_ty,
                    soa,
                    ..
                } => {
                    if *soa {
                        let Type::Struct(sid) = *elem_ty else {
                            unreachable!()
                        };
                        super::super::soa::gather_expr(
                            sid,
                            &format!("suz_bulk_arr_{array_id}.cols"),
                            &idx_var,
                            0,
                            context,
                        )
                        .0
                    } else {
                        format!(
                            "((const {} *)suz_bulk_arr_{array_id}.data)[{idx_var}]",
                            elem_ty.c_name()
                        )
                    }
                }
            };
            saved.push((elem_id, context.bulk_bindings.insert(elem_id, in_expr)));
        }
        let mask_c = bulk.mask.as_ref().map(|mask| emit_bulk_mask(mask, context));
        let rhs_c = expression(&bulk.element_value, context);
        for (id, prev) in saved.into_iter().rev() {
            if let Some(prev) = prev {
                context.bulk_bindings.insert(id, prev);
            } else {
                context.bulk_bindings.remove(&id);
            }
        }
        writeln!(
            c,
            "{inner}for (size_t {idx_var} = 0; {idx_var} < suz_bulk_n_{bid}; ++{idx_var}) {{"
        )
        .unwrap();
        let body_indent = if mask_c.is_some() {
            format!("{inner}        ")
        } else {
            format!("{inner}    ")
        };
        if let Some(mask_c) = mask_c {
            writeln!(c, "{inner}    if ({mask_c}) {{").unwrap();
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
                &dst_idx,
                &val_var,
                0,
                context,
            );
            writeln!(c, "{body_indent}{scatter}").unwrap();
        } else {
            writeln!(
                c,
                "{body_indent}(({dst_c_ty} *)suz_bulk_out_{bid}.data)[{dst_idx}] = {rhs_c};"
            )
            .unwrap();
        }
        if bulk.mask.is_some() {
            writeln!(c, "{inner}    }}").unwrap();
        }
        writeln!(c, "{inner}}}").unwrap();
        writeln!(c, "{indent}}}").unwrap();
        return;
    }

    // ポインタ準備（空形状では NULL への加算やループを行わない）
    writeln!(c, "{inner}if (suz_bulk_n_{bid} > 0) {{").unwrap();
    if bulk.slice {
        writeln!(
            c,
            "{inner}    {dst_c_ty} *const suz_bulk_dst_raw_{bid} = ({dst_c_ty} *)suz_bulk_out_{bid}.data + {start_elem_expr};"
        )
        .unwrap();
    } else {
        writeln!(
            c,
            "{inner}    {dst_c_ty} *const suz_bulk_dst_raw_{bid} = ({dst_c_ty} *)suz_bulk_out_{bid}.data;"
        )
        .unwrap();
    }
    for (idx, (_, source)) in array_inputs.iter().enumerate() {
        if let BulkArraySource::Own {
            array_id, elem_ty, ..
        } = source
        {
            let in_c_ty = elem_ty.c_name();
            writeln!(
                c,
                "{inner}const {in_c_ty} *const suz_bulk_in_raw_{bid}_{idx} = (const {in_c_ty} *)suz_bulk_arr_{array_id}.data;"
            )
            .unwrap();
        }
    }

    let branchless_mask = bulk.mask.is_some()
        && is_branchless_scalar_elem(out_elem_ty)
        && bulk_is_pure_infallible(&bulk.element_value)
        && bulk.mask.as_ref().is_some_and(mask_is_pure_infallible);
    let uses_old_binding = bulk.out_elem_id.is_some()
        || array_inputs
            .iter()
            .any(|(_, source)| matches!(source, BulkArraySource::SameAsDst));

    let emit_loop = |c: &mut String,
                     loop_indent: &str,
                     dst_name: &str,
                     in_names: &[String],
                     context: &mut ExpressionContext| {
        let idx_var = format!("suz_bulk_i_{bid}");
        let old_var = format!("suz_bulk_old_{bid}");
        let new_var = format!("suz_bulk_new_{bid}");
        let emit_parts = |use_old_var: bool, context: &mut ExpressionContext| {
            let mut saved = Vec::new();
            if let Some(out_id) = bulk.out_elem_id {
                let binding = if use_old_var {
                    old_var.clone()
                } else {
                    format!("{dst_name}[{idx_var}]")
                };
                saved.push((out_id, context.bulk_bindings.insert(out_id, binding)));
            }
            for (j, &(elem_id, ref source)) in array_inputs.iter().enumerate() {
                let binding = if use_old_var && matches!(source, BulkArraySource::SameAsDst) {
                    old_var.clone()
                } else {
                    format!("{}[{idx_var}]", in_names[j])
                };
                saved.push((elem_id, context.bulk_bindings.insert(elem_id, binding)));
            }
            let mask_c = bulk.mask.as_ref().map(|mask| emit_bulk_mask(mask, context));
            let rhs_c = expression(&bulk.element_value, context);
            for (id, prev) in saved.into_iter().rev() {
                if let Some(prev) = prev {
                    context.bulk_bindings.insert(id, prev);
                } else {
                    context.bulk_bindings.remove(&id);
                }
            }
            (mask_c, rhs_c)
        };
        let temp_start = context.temporaries.len();
        let (mask_c, rhs_c) = emit_parts(false, context);
        writeln!(
            c,
            "{loop_indent}for (size_t {idx_var} = 0; {idx_var} < suz_bulk_n_{bid}; ++{idx_var}) {{"
        )
        .unwrap();
        if let Some(mask_c) = mask_c {
            if branchless_mask {
                let opt_owned;
                let (mask_opt, rhs_opt) = if uses_old_binding {
                    // #if と #else は排他にコンパイルされるため、同じ一時変数番号を再利用して未使用警告を防ぐ。
                    context.temporaries.truncate(temp_start);
                    let (m, r) = emit_parts(true, context);
                    opt_owned = (m.unwrap(), r);
                    (opt_owned.0.as_str(), opt_owned.1.as_str())
                } else {
                    (mask_c.as_str(), rhs_c.as_str())
                };
                // 最適化ビルドでは条件選択で自動ベクトル化を可能にし、-O0では偽の位置の計算と書き戻しを避ける（[runtime.array-bulk-mask]）。
                writeln!(c, "#if defined(__OPTIMIZE__)").unwrap();
                writeln!(
                    c,
                    "{loop_indent}    const {dst_c_ty} {old_var} = {dst_name}[{idx_var}];"
                )
                .unwrap();
                writeln!(
                    c,
                    "{loop_indent}    const {dst_c_ty} {new_var} = {rhs_opt};"
                )
                .unwrap();
                writeln!(
                    c,
                    "{loop_indent}    {dst_name}[{idx_var}] = ({mask_opt}) ? {new_var} : {old_var};"
                )
                .unwrap();
                writeln!(c, "#else").unwrap();
                writeln!(c, "{loop_indent}    if ({mask_c}) {{").unwrap();
                writeln!(c, "{loop_indent}        {dst_name}[{idx_var}] = {rhs_c};").unwrap();
                writeln!(c, "{loop_indent}    }}").unwrap();
                writeln!(c, "#endif").unwrap();
            } else {
                writeln!(c, "{loop_indent}    if ({mask_c}) {{").unwrap();
                writeln!(c, "{loop_indent}        {dst_name}[{idx_var}] = {rhs_c};").unwrap();
                writeln!(c, "{loop_indent}    }}").unwrap();
            }
        } else {
            writeln!(c, "{loop_indent}    {dst_name}[{idx_var}] = {rhs_c};").unwrap();
        }
        writeln!(c, "{loop_indent}}}").unwrap();
    };

    let has_side_effect_call =
        bulk_has_call(&bulk.element_value) || bulk.mask.as_ref().is_some_and(mask_has_call);
    let distinct_inputs: Vec<(usize, Type, bool)> = array_inputs
        .iter()
        .enumerate()
        .filter_map(|(j, (_, source))| match source {
            BulkArraySource::Own {
                elem_ty,
                disjoint_from_dst,
                ..
            } => Some((j, *elem_ty, *disjoint_from_dst)),
            BulkArraySource::SameAsDst | BulkArraySource::Shared(_) => None,
        })
        .collect();
    let unchecked_inputs: Vec<(usize, Type)> = distinct_inputs
        .iter()
        .filter_map(|&(j, elem_ty, disjoint)| (!disjoint).then_some((j, elem_ty)))
        .collect();

    let resolve_names = |dst_name: &str, prefix: &str| -> Vec<String> {
        array_inputs
            .iter()
            .enumerate()
            .map(|(j, (_, source))| match source {
                BulkArraySource::SameAsDst => dst_name.to_owned(),
                BulkArraySource::Shared(first) => format!("{prefix}_{bid}_{first}"),
                BulkArraySource::Own { .. } => format!("{prefix}_{bid}_{j}"),
            })
            .collect()
    };

    // 演算子メソッド等の呼び出しを含む場合は、書き込み先にも restrict を付けない（C23 §6.7.3.1）。
    if has_side_effect_call {
        let dst_name = format!("suz_bulk_dst_raw_{bid}");
        let in_names = resolve_names(&dst_name, "suz_bulk_in_raw");
        emit_loop(c, &inner, &dst_name, &in_names, context);
    } else if unchecked_inputs.is_empty() {
        let dst_name = format!("suz_bulk_dst_{bid}");
        writeln!(
            c,
            "{inner}{dst_c_ty} *restrict {dst_name} = suz_bulk_dst_raw_{bid};"
        )
        .unwrap();
        for &(j, elem_ty, _) in &distinct_inputs {
            let in_c_ty = elem_ty.c_name();
            writeln!(
                c,
                "{inner}const {in_c_ty} *restrict suz_bulk_in_{bid}_{j} = suz_bulk_in_raw_{bid}_{j};"
            )
            .unwrap();
        }
        let restrict_ins = resolve_names(&dst_name, "suz_bulk_in");
        emit_loop(c, &inner, &dst_name, &restrict_ins, context);
    } else {
        writeln!(
            c,
            "{inner}const uintptr_t suz_bulk_dst_lo_{bid} = (uintptr_t)suz_bulk_dst_raw_{bid};"
        )
        .unwrap();
        writeln!(
            c,
            "{inner}const uintptr_t suz_bulk_dst_hi_{bid} = suz_bulk_dst_lo_{bid} + suz_bulk_n_{bid} * sizeof({dst_c_ty});"
        )
        .unwrap();
        let disjoint_cond = unchecked_inputs
            .iter()
            .map(|&(j, elem_ty)| {
                let in_c_ty = elem_ty.c_name();
                format!(
                    "((uintptr_t)suz_bulk_in_raw_{bid}_{j} + suz_bulk_n_{bid} * sizeof({in_c_ty}) <= suz_bulk_dst_lo_{bid} || suz_bulk_dst_hi_{bid} <= (uintptr_t)suz_bulk_in_raw_{bid}_{j})"
                )
            })
            .collect::<Vec<_>>()
            .join(" && ");

        let branch_indent = "    ".repeat(depth + 2);
        // 分岐1: 書き込み先と一致する入力は書き込み先ポインタへ統合し、残りの入力がすべて非重複なら restrict を付ける。
        writeln!(c, "{inner}if ({disjoint_cond}) {{").unwrap();
        let dst_name = format!("suz_bulk_dst_{bid}");
        writeln!(
            c,
            "{branch_indent}{dst_c_ty} *restrict {dst_name} = suz_bulk_dst_raw_{bid};"
        )
        .unwrap();
        for &(j, elem_ty, _) in &distinct_inputs {
            let in_c_ty = elem_ty.c_name();
            writeln!(
                c,
                "{branch_indent}const {in_c_ty} *restrict suz_bulk_in_{bid}_{j} = suz_bulk_in_raw_{bid}_{j};"
            )
            .unwrap();
        }
        let restrict_ins = resolve_names(&dst_name, "suz_bulk_in");
        emit_loop(c, &branch_indent, &dst_name, &restrict_ins, context);
        writeln!(c, "{inner}}}").unwrap();

        // 分岐2: 重なり得る場合 -> restrict なしの添字順ループ。
        writeln!(c, "{inner}else {{").unwrap();
        let dst_name = format!("suz_bulk_dst_raw_{bid}");
        let raw_ins = resolve_names(&dst_name, "suz_bulk_in_raw");
        emit_loop(c, &branch_indent, &dst_name, &raw_ins, context);
        writeln!(c, "{inner}}}").unwrap();
    }
    writeln!(c, "{inner}}}").unwrap();
    writeln!(c, "{indent}}}").unwrap();
}

/// 不変ローカルの SoA 参照から直接取り出した葉の列であれば `(root_local_id, leaf_offset)` を返す。
fn immutable_soa_leaf(
    expr: &CheckedExpression,
    context: &ExpressionContext,
) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    let mut current = expr;
    let mut saw_column = false;
    while let Value::SoaColumn {
        target,
        leaf_offset,
        leaf_count,
        ..
    } = &current.value
    {
        if !saw_column && *leaf_count != 1 {
            return None;
        }
        saw_column = true;
        offset += *leaf_offset;
        current = target;
    }
    if !saw_column {
        return None;
    }
    if let Value::Local(id) = current.value
        && context.immutable_locals.contains(&id)
    {
        Some((id, offset))
    } else {
        None
    }
}

fn emit_bulk_mask(mask: &crate::check::ir::CheckedMask, context: &mut ExpressionContext) -> String {
    use crate::check::ir::CheckedMask;
    match mask {
        CheckedMask::Leaf(expr) => expression(expr, context),
        CheckedMask::And(l, r) => format!(
            "((int)(_Bool)({}) & (int)(_Bool)({}))",
            emit_bulk_mask(l, context),
            emit_bulk_mask(r, context)
        ),
        CheckedMask::Or(l, r) => format!(
            "((int)(_Bool)({}) | (int)(_Bool)({}))",
            emit_bulk_mask(l, context),
            emit_bulk_mask(r, context)
        ),
        CheckedMask::Xor(l, r) => format!(
            "((int)(_Bool)({}) ^ (int)(_Bool)({}))",
            emit_bulk_mask(l, context),
            emit_bulk_mask(r, context)
        ),
        CheckedMask::Not(inner) => format!("(!(_Bool)({}))", emit_bulk_mask(inner, context)),
    }
}

/// 条件選択による自動ベクトル化の対象とするスカラー要素型か判定する。
/// 構造体などの非スカラー要素はベクトル化の利益がなく、偽の位置での書き戻しコストが増えるため除外する。
fn is_branchless_scalar_elem(ty: Type) -> bool {
    matches!(
        ty,
        Type::Integer(_)
            | Type::Range(_)
            | Type::Float(_)
            | Type::Bool
            | Type::Char
            | Type::Enum(_)
            | Type::CInteger(_)
    )
}

fn mask_is_pure_infallible(mask: &crate::check::ir::CheckedMask) -> bool {
    use crate::check::ir::CheckedMask;
    match mask {
        CheckedMask::Leaf(expr) => bulk_is_pure_infallible(expr),
        CheckedMask::And(l, r) | CheckedMask::Or(l, r) | CheckedMask::Xor(l, r) => {
            mask_is_pure_infallible(l) && mask_is_pure_infallible(r)
        }
        CheckedMask::Not(inner) => mask_is_pure_infallible(inner),
    }
}

/// 要素式に失敗も副作用もないか判定する。
/// ここに列挙した安全と分かっている式だけを許可し、それ以外は条件付き書き込みへ残す。
fn bulk_is_pure_infallible(expr: &CheckedExpression) -> bool {
    use crate::check::IntegerOperation;
    match &expr.value {
        Value::Local(_)
        | Value::Integer { .. }
        | Value::Float(_)
        | Value::Bool(_)
        | Value::Nil
        | Value::CIntegerLiteral { .. }
        | Value::IntegerArithmetic {
            operation: IntegerOperation::NegatedLiteral(_),
            ..
        } => true,
        Value::Exact(e) => !super::super::exact::can_fail(e) && exact_leaves_pure_infallible(e),
        Value::Binary { left, right, .. } | Value::Logical { left, right, .. } => {
            bulk_is_pure_infallible(left) && bulk_is_pure_infallible(right)
        }
        Value::Negate(inner)
        | Value::BitNot(inner)
        | Value::WrapNegate(inner)
        | Value::SaturatingNegate(inner)
        | Value::Not(inner)
        | Value::NonNil(inner)
        | Value::Cast(inner)
        | Value::Truncate(inner)
        | Value::SaturatingCast(inner)
        | Value::Field { target: inner, .. }
        | Value::Len(inner)
        | Value::ArrayLength { target: inner, .. } => bulk_is_pure_infallible(inner),
        Value::Comparison {
            methods, operands, ..
        } => !methods.iter().any(Option::is_some) && operands.iter().all(bulk_is_pure_infallible),
        Value::Struct { fields } => fields.iter().all(|(_, v)| bulk_is_pure_infallible(v)),
        Value::With { target, fields } => {
            bulk_is_pure_infallible(target)
                && fields.iter().all(|(_, v)| bulk_is_pure_infallible(v))
        }
        Value::If {
            branches,
            otherwise,
        } => {
            branches.iter().all(|(cond, value)| {
                bulk_is_pure_infallible(cond) && bulk_is_pure_infallible(value)
            }) && bulk_is_pure_infallible(otherwise)
        }
        Value::Match { target, arms, .. } => {
            use crate::check::ir::CheckedMatchPattern;
            bulk_is_pure_infallible(target)
                && arms.iter().all(|(pat, value)| {
                    let pat_pure = match pat {
                        CheckedMatchPattern::Wildcard => true,
                        CheckedMatchPattern::Value(p) => bulk_is_pure_infallible(p),
                        CheckedMatchPattern::Range {
                            start,
                            end,
                            omit_start,
                            omit_end,
                            ..
                        } => {
                            (*omit_start || bulk_is_pure_infallible(start))
                                && (*omit_end || bulk_is_pure_infallible(end))
                        }
                    };
                    pat_pure && bulk_is_pure_infallible(value)
                })
        }
        _ => false,
    }
}

fn exact_leaves_pure_infallible(e: &crate::check::exact::Exact) -> bool {
    use crate::check::exact::ExactKind;
    match &e.kind {
        ExactKind::Literal(_) => true,
        ExactKind::Leaf(expr) => bulk_is_pure_infallible(expr),
        ExactKind::Negate(inner) => exact_leaves_pure_infallible(inner),
        ExactKind::Binary(_, left, right) => {
            exact_leaves_pure_infallible(left) && exact_leaves_pure_infallible(right)
        }
    }
}

fn mask_has_call(mask: &crate::check::ir::CheckedMask) -> bool {
    use crate::check::ir::CheckedMask;
    match mask {
        CheckedMask::Leaf(expr) => bulk_has_call(expr),
        CheckedMask::And(l, r) | CheckedMask::Or(l, r) | CheckedMask::Xor(l, r) => {
            mask_has_call(l) || mask_has_call(r)
        }
        CheckedMask::Not(inner) => mask_has_call(inner),
    }
}

fn bulk_has_call(expr: &CheckedExpression) -> bool {
    match &expr.value {
        Value::Call { .. }
        | Value::Invoke { .. }
        | Value::HandledCall { .. }
        | Value::Block { .. } => true,
        _ => {
            let mut found = false;
            expr.value.visit_constant_parts(
                &mut |child| {
                    if bulk_has_call(child) {
                        found = true;
                    }
                },
                &mut |_| {},
            );
            found
        }
    }
}
