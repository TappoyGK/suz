//! 原子セルの `load`・`#store` を、取得・解放の順序の原子操作として出力する（[runtime.atomic]）。

use super::{ExpressionContext, expressions::expression};
use crate::ast::{KnobLeaf, Type};
use crate::check::ir::{CellOp, CheckedExpression, Value};

pub(super) fn operation(
    op: CellOp,
    target: &CheckedExpression,
    value: Option<&CheckedExpression>,
    result: Type,
    context: &mut ExpressionContext,
) -> String {
    if let Type::Knob(leaf) = result
        && op == CellOp::KnobInit
    {
        return format!("{}_init({})", leaf.c_name(), expression(target, context));
    }
    if let Type::Knob(leaf) = target.ty {
        let name = leaf.c_name();
        let place = expression(target, context);
        return match value {
            None => format!("{name}_latest(&({place}))"),
            // すでにある値を指す形とリテラルは、評価の途中で書き手のバッファが入れ替わらないので、
            // 書き手のバッファへ直接書く。値のコピーは1回になる（[runtime.knob]・[knob.cost]）。
            Some(value) if in_place(value) => {
                let value = expression(value, context);
                format!(
                    "({{ {name} *const suz_knob_cell = &({place}); *{name}_slot(suz_knob_cell) = ({value}); {name}_publish(suz_knob_cell); }})"
                )
            }
            // ほかの形は、受け手を先に評価し、値を一時変数へ評価し終えてから書き手のバッファを
            // 決める。値の式の中の同じつまみの `#set` が、書き手のバッファを入れ替えるため
            // （[knob.ops]）。
            Some(value) => {
                let ty = leaf.ty().c_name();
                let value = expression(value, context);
                format!(
                    "({{ {name} *const suz_knob_cell = &({place}); {ty} suz_knob_value = ({value}); *{name}_slot(suz_knob_cell) = suz_knob_value; {name}_publish(suz_knob_cell); }})"
                )
            }
        };
    }
    let ty = match target.ty {
        Type::Atomic(leaf) => leaf.ty().c_name(),
        _ => unreachable!("atomic operation on a cell"),
    };
    let place = expression(target, context);
    match value {
        None => format!(
            "({{ {ty} suz_atomic_value; __atomic_load(&({place}), &suz_atomic_value, __ATOMIC_ACQUIRE); suz_atomic_value; }})"
        ),
        Some(value) => {
            let value = expression(value, context);
            format!(
                "({{ {ty} *const suz_atomic_cell = &({place}); {ty} suz_atomic_value = ({value}); __atomic_store(suz_atomic_cell, &suz_atomic_value, __ATOMIC_RELEASE); }})"
            )
        }
    }
}

/// 値の式が、すでにある値を指す形（局所の束縛の名前と、それに続く参照外し・フィールドの読み出しの
/// 連なり）か、定数（数値・真偽値・文字のリテラル、列挙子、スカラー型のトップレベルの束縛は、検査で
/// 定数の値になる）か。呼び出しもつまみの操作も含まない（[runtime.knob]）。
fn in_place(value: &CheckedExpression) -> bool {
    match &value.value {
        Value::Local(_) | Value::Integer { .. } | Value::Float(_) | Value::Bool(_) => true,
        Value::Deref(inner) | Value::Field { target: inner, .. } => in_place(inner),
        _ => false,
    }
}

/// つまみのセルの型と操作（[runtime.knob]）。公開状態の下位2ビットは公開中のバッファの番号、
/// ビット2は未読の印。書き手と読み手は、それぞれ自分のバッファだけを読み書きする。
pub(super) fn knob_definition(c: &mut String, leaf: KnobLeaf) {
    use std::fmt::Write;
    let name = leaf.c_name();
    let ty = leaf.ty().c_name();
    writeln!(
        c,
        "struct {name} {{ {ty} buffer[3]; uint32_t state; uint8_t writer; uint8_t reader; }};
__attribute__((unused)) static inline {name} {name}_init({ty} value) {{ return ({name}){{ .buffer = {{ value, value, value }}, .state = 2u, .writer = 0u, .reader = 1u }}; }}
__attribute__((unused)) static inline {ty} *{name}_slot({name} *cell) {{ return &cell->buffer[cell->writer]; }}
__attribute__((unused)) static inline void {name}_publish({name} *cell) {{
    cell->writer = (uint8_t)(__atomic_exchange_n(&cell->state, (uint32_t)cell->writer | 4u, __ATOMIC_ACQ_REL) & 3u);
}}
__attribute__((unused)) static inline {ty} {name}_latest({name} *cell) {{
    if (__atomic_load_n(&cell->state, __ATOMIC_ACQUIRE) & 4u) {{
        cell->reader = (uint8_t)(__atomic_exchange_n(&cell->state, (uint32_t)cell->reader, __ATOMIC_ACQ_REL) & 3u);
    }}
    return cell->buffer[cell->reader];
}}
"
    )
    .unwrap();
}
