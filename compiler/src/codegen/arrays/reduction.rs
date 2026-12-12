//! 配列のリダクション（`sum`・`min`・`max`・`all`・`any`）のC23コード生成。
//!
//! 利用元: [`crate::codegen::expressions`]、[`crate::codegen::slices`]。
//! 主な対象規則: `[array.reduction]`、`[array.bulk-eval]`、`[array.bulk-bounds]`、`[runtime.array-bulk]`。

use super::{c_string, expression};
use crate::{
    ast::{ArrayReductionKind, FloatType, Type},
    check::{
        CheckedHandler, Value,
        ir::{AxisIndexSlot, BulkInput, CheckedArrayReduction, CheckedBulkInitKind},
    },
    codegen::{ExpressionContext, exact as codegen_exact},
};
use std::fmt::Write;

pub(in crate::codegen) fn emit_reduction(
    red: &CheckedArrayReduction,
    result_ty: Type,
    context: &mut ExpressionContext,
) -> String {
    let bid = context.next_bulk_init_id;
    context.next_bulk_init_id += 1;

    let mut c = String::from("({ ");
    emit_body(&mut c, bid, red, result_ty, false, context);
    write!(c, "suz_red_res_{bid}; }})").unwrap();
    c
}

pub(in crate::codegen) fn emit_reduction_parts(
    red: &CheckedArrayReduction,
    result_ty: Type,
    context: &mut ExpressionContext,
) -> (String, String, String) {
    let bid = context.next_bulk_init_id;
    context.next_bulk_init_id += 1;

    let mut setup = String::new();
    emit_body(&mut setup, bid, red, result_ty, true, context);
    (
        setup,
        format!("suz_red_has_{bid}"),
        format!("suz_red_res_{bid}"),
    )
}

fn emit_body(
    c: &mut String,
    bid: usize,
    red: &CheckedArrayReduction,
    result_ty: Type,
    for_return_parts: bool,
    context: &mut ExpressionContext,
) {
    let rank = red.dims.len();

    // 1. 準備評価・軸長確定・境界検査
    match &red.init_kind {
        CheckedBulkInitKind::Unindexed { inputs } => {
            emit_prepare_unindexed(c, bid, red, inputs, context);
        }
        CheckedBulkInitKind::Axes { axes, inputs } => {
            emit_prepare_axes(c, bid, red, axes, inputs, context);
        }
    }

    // 2. 累積変数の宣言と走査本体
    let res_c_ty = result_ty.c_name();
    let float_sum_ty = match (red.kind, result_ty) {
        (ArrayReductionKind::Sum, Type::Float(ft)) => {
            context.float_sum_vec.insert(ft);
            Some(ft)
        }
        _ => None,
    };
    if red.kind.is_extremum()
        && let Type::Float(ft) = result_ty
    {
        context
            .float_minmax
            .insert((ft, red.kind == ArrayReductionKind::Min));
    }

    let elem_can_fail =
        matches!(&red.element_value.value, Value::Exact(e) if codegen_exact::can_fail(e));

    let acc_c_ty = match red.kind {
        ArrayReductionKind::All | ArrayReductionKind::Any => "bool".to_string(),
        ArrayReductionKind::Sum => {
            if let Some(acc_ty) = red.integer_acc_ty {
                if elem_can_fail {
                    "suz_exact".to_string()
                } else if acc_ty == Type::Exact {
                    "signed _BitInt(128)".to_string()
                } else {
                    acc_ty.c_name()
                }
            } else {
                res_c_ty.clone()
            }
        }
        ArrayReductionKind::Min | ArrayReductionKind::Max => {
            if let Some(acc_ty) = red.integer_acc_ty {
                if elem_can_fail {
                    "suz_exact".to_string()
                } else {
                    acc_ty.c_name()
                }
            } else {
                res_c_ty.clone()
            }
        }
    };

    if let Some(ft) = float_sum_ty {
        match ft {
            FloatType::F32 => {
                write!(
                    c,
                    "suz_f32x4 suz_red_v0_{bid} = {{0.0f, 0.0f, 0.0f, 0.0f}}; \
                     suz_f32x4 suz_red_v1_{bid} = {{0.0f, 0.0f, 0.0f, 0.0f}}; "
                )
                .unwrap();
            }
            FloatType::F64 => {
                write!(
                    c,
                    "suz_f64x2 suz_red_v0_{bid} = {{0.0, 0.0}}; \
                     suz_f64x2 suz_red_v1_{bid} = {{0.0, 0.0}}; \
                     suz_f64x2 suz_red_v2_{bid} = {{0.0, 0.0}}; \
                     suz_f64x2 suz_red_v3_{bid} = {{0.0, 0.0}}; "
                )
                .unwrap();
            }
        }
        if rank >= 2 {
            write!(c, "int suz_red_lane_{bid} = 0; ").unwrap();
        }
    } else if red.kind == ArrayReductionKind::All {
        write!(c, "bool suz_red_acc_{bid} = true; ").unwrap();
    } else if red.kind == ArrayReductionKind::Any {
        write!(c, "bool suz_red_acc_{bid} = false; ").unwrap();
    } else if red.kind == ArrayReductionKind::Sum {
        if acc_c_ty == "suz_exact" {
            write!(
                c,
                "suz_exact suz_red_acc_{bid} = suz_exact_make(false, 0); "
            )
            .unwrap();
        } else {
            write!(c, "{acc_c_ty} suz_red_acc_{bid} = 0; ").unwrap();
        }
    } else {
        // Min / Max
        write!(c, "bool suz_red_has_{bid} = false; ").unwrap();
        if acc_c_ty == "suz_exact" {
            write!(
                c,
                "suz_exact suz_red_acc_{bid} = suz_exact_make(false, 0); "
            )
            .unwrap();
        } else {
            write!(c, "{acc_c_ty} suz_red_acc_{bid} = 0; ").unwrap();
        }
    }

    // 空形状の早期スキップ判定（いずれかの軸長が 0 ならループに入らない）
    if !red.all_axes_nonempty {
        write!(c, "if (").unwrap();
        for d in 0..rank {
            if d > 0 {
                c.push_str(" && ");
            }
            write!(c, "suz_red_len_{bid}_{d} > 0").unwrap();
        }
        c.push_str(") { ");
    }

    // ループの生成
    let elem_c = emit_element_expr(red, &acc_c_ty, elem_can_fail, context);
    if let Some(ft) = float_sum_ty {
        emit_float_sum_loops(c, bid, red, ft, &elem_c, context);
    } else {
        emit_generic_loops(
            c,
            bid,
            red,
            result_ty,
            &acc_c_ty,
            elem_can_fail,
            &elem_c,
            context,
        );
    }

    if !red.all_axes_nonempty {
        c.push_str("} ");
    }

    let needs_done_label = red.kind.is_boolean() || elem_can_fail;
    if needs_done_label {
        write!(c, "suz_red_done_{bid}:; ").unwrap();
    }

    // 3. 最終結果の組み立て
    if let Some(ft) = float_sum_ty {
        match ft {
            FloatType::F32 => {
                write!(
                    c,
                    "const suz_f32x4 suz_red_t_{bid} = suz_red_v0_{bid} + suz_red_v1_{bid}; \
                     const float suz_red_u0_{bid} = suz_red_t_{bid}[0] + suz_red_t_{bid}[2]; \
                     const float suz_red_u1_{bid} = suz_red_t_{bid}[1] + suz_red_t_{bid}[3]; \
                     const float suz_red_res_{bid} = suz_red_u0_{bid} + suz_red_u1_{bid}; "
                )
                .unwrap();
            }
            FloatType::F64 => {
                write!(
                    c,
                    "const suz_f64x2 suz_red_t01_{bid} = suz_red_v0_{bid} + suz_red_v2_{bid}; \
                     const suz_f64x2 suz_red_t23_{bid} = suz_red_v1_{bid} + suz_red_v3_{bid}; \
                     const suz_f64x2 suz_red_u01_{bid} = suz_red_t01_{bid} + suz_red_t23_{bid}; \
                     const double suz_red_res_{bid} = suz_red_u01_{bid}[0] + suz_red_u01_{bid}[1]; "
                )
                .unwrap();
            }
        }
    } else if red.kind.is_boolean() {
        write!(c, "const bool suz_red_res_{bid} = suz_red_acc_{bid}; ").unwrap();
    } else if red.kind == ArrayReductionKind::Sum {
        let lifted = lift_acc(&acc_c_ty, &format!("suz_red_acc_{bid}"), result_ty);
        write!(c, "const {res_c_ty} suz_red_res_{bid} = {lifted}; ").unwrap();
    } else {
        // Min / Max
        let lifted = lift_acc(&acc_c_ty, &format!("suz_red_acc_{bid}"), result_ty);
        if for_return_parts {
            write!(
                c,
                "{res_c_ty} suz_red_res_{bid}; \
                 if (suz_red_has_{bid}) {{ suz_red_res_{bid} = {lifted}; }} "
            )
            .unwrap();
        } else if let Some(CheckedHandler::Value(fb)) = &red.fallback {
            let fb_c = expression(fb, context);
            if matches!(fb.value, Value::Panic { .. }) {
                write!(
                    c,
                    "{res_c_ty} suz_red_res_{bid}; \
                     if (suz_red_has_{bid}) {{ suz_red_res_{bid} = {lifted}; }} \
                     else {{ {fb_c}; }} "
                )
                .unwrap();
            } else {
                write!(
                    c,
                    "{res_c_ty} suz_red_res_{bid}; \
                     if (suz_red_has_{bid}) {{ suz_red_res_{bid} = {lifted}; }} \
                     else {{ suz_red_res_{bid} = {fb_c}; }} "
                )
                .unwrap();
            }
        } else {
            write!(c, "const {res_c_ty} suz_red_res_{bid} = {lifted}; ").unwrap();
        }
    }
}

fn lift_acc(acc_c_ty: &str, name: &str, result_ty: Type) -> String {
    if result_ty == Type::Exact {
        match acc_c_ty {
            "suz_exact" => name.to_string(),
            "int64_t" => format!("suz_exact_i64({name})"),
            "uint64_t" => format!("suz_exact_make(false, {name})"),
            "signed _BitInt(128)" => format!(
                "({{ const signed _BitInt(128) suz_a = {name}; suz_a < 0 ? suz_exact_make(true, (unsigned _BitInt(128))0 - (unsigned _BitInt(128))suz_a) : suz_exact_make(false, (unsigned _BitInt(128))suz_a); }})"
            ),
            _ => unreachable!("unexpected integer acc type {acc_c_ty}"),
        }
    } else {
        name.to_string()
    }
}

fn emit_element_expr(
    red: &CheckedArrayReduction,
    acc_c_ty: &str,
    elem_can_fail: bool,
    context: &mut ExpressionContext,
) -> String {
    if red.element_value.ty == Type::Exact && !elem_can_fail && acc_c_ty != "suz_exact" {
        if let Some((native_ty, native_c)) =
            codegen_exact::native_value(&red.element_value, context)
        {
            if native_ty.c_name() == acc_c_ty {
                return native_c;
            }
            return format!("(({acc_c_ty})({native_c}))");
        }
        let ex_c = expression(&red.element_value, context);
        if acc_c_ty == "uint64_t" {
            return format!("((uint64_t)({ex_c}).magnitude)");
        }
        if acc_c_ty == "signed _BitInt(128)" {
            return format!(
                "({{ const suz_exact suz_ev = {ex_c}; suz_ev.negative ? (signed _BitInt(128))((unsigned _BitInt(128))0 - suz_ev.magnitude) : (signed _BitInt(128))suz_ev.magnitude; }})"
            );
        }
        return format!(
            "({{ const suz_exact suz_ev = {ex_c}; suz_ev.negative ? (int64_t)(UINT64_C(0) - (uint64_t)suz_ev.magnitude) : (int64_t)(uint64_t)suz_ev.magnitude; }})"
        );
    }
    let expr_c = expression(&red.element_value, context);
    if red.element_value.ty != Type::Exact && acc_c_ty == "suz_exact" {
        return codegen_exact::lift(red.element_value.ty, &expr_c);
    }
    if red.element_value.ty.is_integer()
        && acc_c_ty != "suz_exact"
        && red.element_value.ty.c_name() != acc_c_ty
    {
        return format!("(({acc_c_ty})({expr_c}))");
    }
    expr_c
}

fn emit_prepare_unindexed(
    c: &mut String,
    bid: usize,
    red: &CheckedArrayReduction,
    inputs: &[BulkInput],
    context: &mut ExpressionContext,
) {
    let rank = red.dims.len();
    let mut first_arr_id: Option<usize> = None;

    for input in inputs {
        match input {
            BulkInput::Array {
                array_id,
                expr,
                location,
                lengths_proven,
                ..
            } => {
                let in_arr_id = expr.ty.array_id().expect("bulk input is array");
                let in_arr = context.arrays.get(in_arr_id).clone();
                let expr_c = expression(expr, context);
                write!(
                    c,
                    "const {} suz_red_arr_{bid}_{array_id} = {expr_c}; (void)suz_red_arr_{bid}_{array_id}; ",
                    expr.ty.c_name()
                )
                .unwrap();

                if first_arr_id.is_none() {
                    first_arr_id = Some(*array_id);
                    for d in 0..rank {
                        let dim_expr =
                            dim_len_c(&in_arr, &format!("suz_red_arr_{bid}_{array_id}"), d);
                        write!(c, "const int64_t suz_red_len_{bid}_{d} = {dim_expr}; ").unwrap();
                    }
                } else {
                    for d in 0..rank {
                        if !lengths_proven.get(d).copied().unwrap_or(false)
                            && in_arr.dims[d].is_none()
                        {
                            let dim_expr =
                                dim_len_c(&in_arr, &format!("suz_red_arr_{bid}_{array_id}"), d);
                            write!(
                                c,
                                "if ({dim_expr} != suz_red_len_{bid}_{d}) {{ \
                                 suz_panic({}, {}, {}, \"array bulk length mismatch [rt.array-bounds]\"); }} ",
                                c_string(context.file_name(location.line)),
                                context.file_line(location.line),
                                location.column
                            )
                            .unwrap();
                        }
                    }
                }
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
}

fn emit_prepare_axes(
    c: &mut String,
    bid: usize,
    red: &CheckedArrayReduction,
    axes: &[crate::check::ir::CheckedBulkInitAxis],
    inputs: &[crate::check::ir::AxisBulkInput],
    context: &mut ExpressionContext,
) {
    let rank = axes.len();

    // 1. 明示長式を左から右へ評価
    for (d, axis) in axes.iter().enumerate() {
        if let Some((_, len_expr, _)) = &axis.explicit_length {
            let len_c = expression(len_expr, context);
            write!(
                c,
                "const {} suz_red_elen_{bid}_{d} = {len_c}; ",
                len_expr.ty.c_name()
            )
            .unwrap();
        }
    }

    // 2. 準備評価対象の軸付きアクセス（配列参照 → 固定添字）をソース順に評価
    let mut input_arrays = Vec::with_capacity(inputs.len());
    for input in inputs {
        let in_arr_id = input.expr.ty.array_id().expect("bulk input is array");
        let in_arr = context.arrays.get(in_arr_id).clone();
        let expr_c = expression(&input.expr, context);
        write!(
            c,
            "const {} suz_red_arr_{bid}_{} = {expr_c}; (void)suz_red_arr_{bid}_{}; ",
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
                    "const {} suz_red_fix_{bid}_{local_id} = {fix_c}; ",
                    expr.ty.c_name()
                )
                .unwrap();
            }
        }
        input_arrays.push(in_arr);
    }

    // 3. 各軸の長さを確定
    for (d, axis) in axes.iter().enumerate() {
        if let Some(dim_ty) = red.dims[d] {
            write!(
                c,
                "const int64_t suz_red_len_{bid}_{d} = {}; ",
                dim_ty.count_i128()
            )
            .unwrap();
        } else if let Some((_, len_expr, _)) = &axis.explicit_length {
            let signed = len_expr.ty.integer_bounds().is_some_and(|(lo, _)| lo < 0);
            let var = format!("suz_red_elen_{bid}_{d}");
            let neg_cond = if signed {
                format!("{var} < 0 || ")
            } else {
                String::new()
            };
            write!(
                c,
                "if ({neg_cond}(uint64_t){var} > INT32_MAX) {{ \
                 suz_panic({}, {}, {}, \"array dimension {} is outside len_t [rt.array-size]\"); }} \
                 const int64_t suz_red_len_{bid}_{d} = (int64_t){var}; ",
                c_string(context.file_name(red.location.line)),
                context.file_line(red.location.line),
                red.location.column,
                d + 1
            )
            .unwrap();
        } else if let Some((input_idx, dim_idx)) = axis.inferred_from {
            let input = &inputs[input_idx];
            let dim_expr = dim_len_c(
                &input_arrays[input_idx],
                &format!("suz_red_arr_{bid}_{}", input.array_id),
                dim_idx,
            );
            write!(c, "const int64_t suz_red_len_{bid}_{d} = {dim_expr}; ").unwrap();
        }
    }

    // 4. 準備評価対象アクセスの長さ一致・固定添字範囲検査
    for (input_idx, input) in inputs.iter().enumerate() {
        let in_arr = &input_arrays[input_idx];
        let arr_var = format!("suz_red_arr_{bid}_{}", input.array_id);
        for (dim_idx, slot) in input.slots.iter().enumerate() {
            let dim_expr = dim_len_c(in_arr, &arr_var, dim_idx);
            match slot {
                AxisIndexSlot::Axis {
                    axis_index,
                    length_proven,
                } => {
                    if !*length_proven && in_arr.dims[dim_idx].is_none() {
                        write!(
                            c,
                            "if ({dim_expr} != suz_red_len_{bid}_{axis_index}) {{ \
                             suz_panic({}, {}, {}, \"array bulk length mismatch [rt.array-bounds]\"); }} ",
                            c_string(context.file_name(input.location.line)),
                            context.file_line(input.location.line),
                            input.location.column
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
                    if !*bounds_proven && in_arr.dims[dim_idx].is_none() {
                        context.uses_arena = true;
                        let signed = expr.ty.integer_bounds().is_some_and(|(lo, _)| lo < 0);
                        let fvar = format!("suz_red_fix_{bid}_{local_id}");
                        let neg_expr = if signed {
                            format!("{fvar} < 0")
                        } else {
                            "false".to_owned()
                        };
                        let check_cond = if signed {
                            format!("{fvar} < 0 || (uint64_t){fvar} >= (uint64_t){dim_expr}")
                        } else {
                            format!("(uint64_t){fvar} >= (uint64_t){dim_expr}")
                        };
                        write!(
                            c,
                            "if ({check_cond}) {{ \
                             suz_array_bounds({}, {}, {}, {}, (uint64_t){fvar}, {neg_expr}, (size_t){dim_expr}); }} ",
                            c_string(context.file_name(location.line)),
                            context.file_line(location.line),
                            location.column,
                            dim_idx + 1
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    let _ = rank;
}

/// 浮動小数点 `sum` の 8 レーン固定加算木 + 8 要素ベクトルブロック化ループを生成する。
/// 要素式の複製を抑えるため、ブロック内は `for (k = 0..8)` で 1 回、端数と行引継ぎもループ + `switch` で各 1 回だけ出力する。
fn emit_float_sum_loops(
    c: &mut String,
    bid: usize,
    red: &CheckedArrayReduction,
    ft: FloatType,
    elem_c: &str,
    context: &ExpressionContext,
) {
    let rank = red.dims.len();
    let last = rank - 1;
    let f_c_ty = match ft {
        FloatType::F32 => "float",
        FloatType::F64 => "double",
    };

    // 外側ループ (0 .. rank-1)
    for d in 0..last {
        write!(
            c,
            "for (int64_t suz_red_i_{bid}_{d} = 0; suz_red_i_{bid}_{d} < suz_red_len_{bid}_{d}; suz_red_i_{bid}_{d}++) {{ "
        )
        .unwrap();
        emit_axis_binding_if_needed(c, bid, red, d);
    }

    // 最内軸: 8 要素ブロック化
    write!(c, "int64_t suz_red_i_{bid}_{last} = 0; ").unwrap();
    let inner_len = format!("suz_red_len_{bid}_{last}");
    let inner_var = format!("suz_red_i_{bid}_{last}");

    // 多次元では先行行の端数レーン (1..=7) を合わせてから 8 要素ブロックに入る
    if rank >= 2 {
        write!(
            c,
            "while (suz_red_lane_{bid} != 0 && {inner_var} < {inner_len}) {{ "
        )
        .unwrap();
        emit_axis_binding_with_expr(c, bid, red, last, &inner_var);
        emit_input_loads(c, bid, red, last, &inner_var, context);
        write!(
            c,
            "const {f_c_ty} suz_red_ev_{bid} = ({elem_c}); \
             switch (suz_red_lane_{bid}) {{ "
        )
        .unwrap();
        for lane in 1..8 {
            let next_lane = if lane == 7 { 0 } else { lane + 1 };
            let target = vec_lane_expr(ft, bid, lane);
            write!(
                c,
                "case {lane}: {target} += suz_red_ev_{bid}; suz_red_lane_{bid} = {next_lane}; break; "
            )
            .unwrap();
        }
        write!(c, "default: break; }} {inner_var}++; }} ").unwrap();
    }

    // 8 要素ブロックループ（128bit ベクトル累積）
    write!(
        c,
        "for (; {inner_var} + 8 <= {inner_len}; {inner_var} += 8) {{ \
         {f_c_ty} suz_red_blk_{bid}[8]; \
         for (int64_t suz_red_k_{bid} = 0; suz_red_k_{bid} < 8; suz_red_k_{bid}++) {{ "
    )
    .unwrap();
    let blk_idx = format!("({inner_var} + suz_red_k_{bid})");
    emit_axis_binding_with_expr(c, bid, red, last, &blk_idx);
    emit_input_loads(c, bid, red, last, &blk_idx, context);
    write!(c, "suz_red_blk_{bid}[suz_red_k_{bid}] = ({elem_c}); }} ").unwrap();
    match ft {
        FloatType::F32 => {
            write!(
                c,
                "suz_red_v0_{bid} += (suz_f32x4){{ suz_red_blk_{bid}[0], suz_red_blk_{bid}[1], suz_red_blk_{bid}[2], suz_red_blk_{bid}[3] }}; \
                 suz_red_v1_{bid} += (suz_f32x4){{ suz_red_blk_{bid}[4], suz_red_blk_{bid}[5], suz_red_blk_{bid}[6], suz_red_blk_{bid}[7] }}; }} "
            )
            .unwrap();
        }
        FloatType::F64 => {
            write!(
                c,
                "suz_red_v0_{bid} += (suz_f64x2){{ suz_red_blk_{bid}[0], suz_red_blk_{bid}[1] }}; \
                 suz_red_v1_{bid} += (suz_f64x2){{ suz_red_blk_{bid}[2], suz_red_blk_{bid}[3] }}; \
                 suz_red_v2_{bid} += (suz_f64x2){{ suz_red_blk_{bid}[4], suz_red_blk_{bid}[5] }}; \
                 suz_red_v3_{bid} += (suz_f64x2){{ suz_red_blk_{bid}[6], suz_red_blk_{bid}[7] }}; }} "
            )
            .unwrap();
        }
    }

    // 末尾端数（0..=6 要素、先頭レーンから順に足す）
    write!(
        c,
        "for (int suz_red_tail_{bid} = 0; {inner_var} < {inner_len}; {inner_var}++, suz_red_tail_{bid}++) {{ "
    )
    .unwrap();
    emit_axis_binding_with_expr(c, bid, red, last, &inner_var);
    emit_input_loads(c, bid, red, last, &inner_var, context);
    write!(
        c,
        "const {f_c_ty} suz_red_ev_{bid} = ({elem_c}); \
         switch (suz_red_tail_{bid}) {{ "
    )
    .unwrap();
    for lane in 0..7 {
        let target = vec_lane_expr(ft, bid, lane);
        write!(c, "case {lane}: {target} += suz_red_ev_{bid}; break; ").unwrap();
    }
    if rank >= 2 {
        write!(
            c,
            "default: break; }} suz_red_lane_{bid} = suz_red_tail_{bid} + 1; }} "
        )
        .unwrap();
    } else {
        c.push_str("default: break; } } ");
    }

    // 外側ループの閉じ括弧
    for _ in 0..last {
        c.push_str("} ");
    }
}

fn vec_lane_expr(ft: FloatType, bid: usize, lane: usize) -> String {
    match ft {
        FloatType::F32 => format!("suz_red_v{}_{bid}[{}]", lane / 4, lane % 4),
        FloatType::F64 => format!("suz_red_v{}_{bid}[{}]", lane / 2, lane % 2),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_generic_loops(
    c: &mut String,
    bid: usize,
    red: &CheckedArrayReduction,
    result_ty: Type,
    acc_c_ty: &str,
    elem_can_fail: bool,
    elem_c: &str,
    context: &ExpressionContext,
) {
    let rank = red.dims.len();
    for d in 0..rank {
        write!(
            c,
            "for (int64_t suz_red_i_{bid}_{d} = 0; suz_red_i_{bid}_{d} < suz_red_len_{bid}_{d}; suz_red_i_{bid}_{d}++) {{ "
        )
        .unwrap();
        emit_axis_binding_if_needed(c, bid, red, d);
    }

    let last = rank - 1;
    let last_var = format!("suz_red_i_{bid}_{last}");
    emit_input_loads(c, bid, red, last, &last_var, context);

    match red.kind {
        ArrayReductionKind::All => {
            write!(
                c,
                "if (!({elem_c})) {{ suz_red_acc_{bid} = false; goto suz_red_done_{bid}; }} "
            )
            .unwrap();
        }
        ArrayReductionKind::Any => {
            write!(
                c,
                "if ({elem_c}) {{ suz_red_acc_{bid} = true; goto suz_red_done_{bid}; }} "
            )
            .unwrap();
        }
        ArrayReductionKind::Sum => {
            if elem_can_fail {
                write!(
                    c,
                    "const suz_exact suz_red_ev_{bid} = {elem_c}; \
                     if (suz_red_ev_{bid}.failed) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; goto suz_red_done_{bid}; }} \
                     suz_red_acc_{bid} = suz_exact_add(suz_red_acc_{bid}, suz_red_ev_{bid}); "
                )
                .unwrap();
            } else if acc_c_ty == "suz_exact" {
                write!(
                    c,
                    "suz_red_acc_{bid} = suz_exact_add(suz_red_acc_{bid}, ({elem_c})); "
                )
                .unwrap();
            } else {
                write!(c, "suz_red_acc_{bid} += ({elem_c}); ").unwrap();
            }
        }
        ArrayReductionKind::Min | ArrayReductionKind::Max => {
            let is_min = red.kind == ArrayReductionKind::Min;
            write!(c, "const {acc_c_ty} suz_red_ev_{bid} = {elem_c}; ").unwrap();
            if elem_can_fail {
                write!(
                    c,
                    "if (suz_red_ev_{bid}.failed) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; suz_red_has_{bid} = true; goto suz_red_done_{bid}; }} "
                )
                .unwrap();
            }
            if result_ty.is_float() {
                let helper = match (result_ty, is_min) {
                    (Type::Float(FloatType::F32), true) => "suz_f32_min",
                    (Type::Float(FloatType::F32), false) => "suz_f32_max",
                    (Type::Float(FloatType::F64), true) => "suz_f64_min",
                    (Type::Float(FloatType::F64), false) => "suz_f64_max",
                    _ => unreachable!(),
                };
                write!(
                    c,
                    "if (!suz_red_has_{bid}) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; suz_red_has_{bid} = true; }} \
                     else {{ suz_red_acc_{bid} = {helper}(suz_red_acc_{bid}, suz_red_ev_{bid}); }} "
                )
                .unwrap();
            } else if acc_c_ty == "suz_exact" {
                let cmp = if is_min { "< 0" } else { "> 0" };
                write!(
                    c,
                    "if (!suz_red_has_{bid}) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; suz_red_has_{bid} = true; }} \
                     else if (suz_exact_compare(suz_red_ev_{bid}, suz_red_acc_{bid}) {cmp}) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; }} "
                )
                .unwrap();
            } else {
                let cmp = if is_min { "<" } else { ">" };
                write!(
                    c,
                    "if (!suz_red_has_{bid}) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; suz_red_has_{bid} = true; }} \
                     else if (suz_red_ev_{bid} {cmp} suz_red_acc_{bid}) {{ suz_red_acc_{bid} = suz_red_ev_{bid}; }} "
                )
                .unwrap();
            }
        }
    }

    for _ in 0..rank {
        c.push_str("} ");
    }
}

fn emit_axis_binding_if_needed(c: &mut String, bid: usize, red: &CheckedArrayReduction, d: usize) {
    let idx_expr = format!("suz_red_i_{bid}_{d}");
    emit_axis_binding_with_expr(c, bid, red, d, &idx_expr);
}

fn emit_axis_binding_with_expr(
    c: &mut String,
    _bid: usize,
    red: &CheckedArrayReduction,
    d: usize,
    idx_expr: &str,
) {
    if let CheckedBulkInitKind::Axes { axes, .. } = &red.init_kind {
        let axis = &axes[d];
        let c_ty = axis.ty.c_name();
        let axis_val = super::dim_value_from_pos_expr(axis.ty, idx_expr);
        write!(
            c,
            "const {c_ty} suz_local_{} = {axis_val}; (void)suz_local_{}; ",
            axis.local_id, axis.local_id
        )
        .unwrap();
    }
}

fn emit_input_loads(
    c: &mut String,
    bid: usize,
    red: &CheckedArrayReduction,
    last_dim: usize,
    last_idx_expr: &str,
    context: &ExpressionContext,
) {
    match &red.init_kind {
        CheckedBulkInitKind::Unindexed { inputs } => {
            let rank = red.dims.len();
            for input in inputs {
                if let BulkInput::Array {
                    array_id,
                    elem_id,
                    expr,
                    ..
                } = input
                {
                    let arr_id = expr.ty.array_id().expect("bulk input is array");
                    let arr = context.arrays.get(arr_id);
                    let arr_var = format!("suz_red_arr_{bid}_{array_id}");
                    let flat =
                        flat_index_unindexed(arr, &arr_var, bid, rank, last_dim, last_idx_expr);
                    let elem_ty = arr.element;
                    let elem_c_ty = elem_ty.c_name();
                    if arr.soa {
                        let Type::Struct(sid) = elem_ty else {
                            unreachable!()
                        };
                        let read_c = super::super::soa::gather_expr(
                            sid,
                            &format!("{arr_var}.cols"),
                            &flat,
                            0,
                            context,
                        )
                        .0;
                        write!(
                            c,
                            "const {elem_c_ty} suz_local_{elem_id} = {read_c}; (void)suz_local_{elem_id}; "
                        )
                        .unwrap();
                    } else {
                        write!(
                            c,
                            "const {elem_c_ty} suz_local_{elem_id} = ((const {elem_c_ty} *){arr_var}.data)[{flat}]; (void)suz_local_{elem_id}; "
                        )
                        .unwrap();
                    }
                }
            }
        }
        CheckedBulkInitKind::Axes { inputs, .. } => {
            for input in inputs {
                let arr_id = input.expr.ty.array_id().expect("bulk input is array");
                let arr = context.arrays.get(arr_id);
                let arr_var = format!("suz_red_arr_{bid}_{}", input.array_id);
                let flat =
                    flat_index_axes(arr, &arr_var, bid, &input.slots, last_dim, last_idx_expr);
                let elem_ty = arr.element;
                let elem_c_ty = elem_ty.c_name();
                if arr.soa {
                    let Type::Struct(sid) = elem_ty else {
                        unreachable!()
                    };
                    let read_c = super::super::soa::gather_expr(
                        sid,
                        &format!("{arr_var}.cols"),
                        &flat,
                        0,
                        context,
                    )
                    .0;
                    write!(
                        c,
                        "const {elem_c_ty} suz_local_{} = {read_c}; (void)suz_local_{}; ",
                        input.elem_id, input.elem_id
                    )
                    .unwrap();
                } else {
                    write!(
                        c,
                        "const {elem_c_ty} suz_local_{} = ((const {elem_c_ty} *){arr_var}.data)[{flat}]; (void)suz_local_{}; ",
                        input.elem_id, input.elem_id
                    )
                    .unwrap();
                }
            }
        }
    }
}

fn dim_len_c(arr: &crate::ast::arrays::ArrayType, arr_var: &str, dim: usize) -> String {
    format!(
        "(int64_t)({})",
        super::dim_length_expr(arr, arr_var, None, dim)
    )
}

fn flat_index_unindexed(
    arr: &crate::ast::arrays::ArrayType,
    arr_var: &str,
    bid: usize,
    rank: usize,
    last_dim: usize,
    last_idx_expr: &str,
) -> String {
    if rank == 1 {
        return format!("(size_t)({last_idx_expr})");
    }
    let mut flat = format!("(size_t)suz_red_i_{bid}_0");
    for d in 1..rank {
        let dim_len = dim_len_c(arr, arr_var, d);
        let idx = if d == last_dim {
            format!("(size_t)({last_idx_expr})")
        } else {
            format!("(size_t)suz_red_i_{bid}_{d}")
        };
        flat = format!("(({flat}) * (size_t)({dim_len}) + {idx})");
    }
    flat
}

fn flat_index_axes(
    arr: &crate::ast::arrays::ArrayType,
    arr_var: &str,
    bid: usize,
    slots: &[AxisIndexSlot],
    last_dim: usize,
    last_idx_expr: &str,
) -> String {
    let slot_idx = |d: usize, slot: &AxisIndexSlot| -> String {
        match slot {
            AxisIndexSlot::Axis { axis_index, .. } => {
                if *axis_index == last_dim {
                    format!("(size_t)({last_idx_expr})")
                } else {
                    format!("(size_t)suz_red_i_{bid}_{axis_index}")
                }
            }
            AxisIndexSlot::Fixed { local_id, .. } => {
                super::dim_offset_expr(arr.dims[d], &format!("suz_red_fix_{bid}_{local_id}"))
            }
        }
    };
    if slots.len() == 1 {
        return slot_idx(0, &slots[0]);
    }
    let mut flat = slot_idx(0, &slots[0]);
    for (d, slot) in slots.iter().enumerate().skip(1) {
        let dim_len = dim_len_c(arr, arr_var, d);
        let idx = slot_idx(d, slot);
        flat = format!("(({flat}) * (size_t)({dim_len}) + {idx})");
    }
    flat
}
