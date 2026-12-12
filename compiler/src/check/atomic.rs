//! 待たずに値を受け渡す原子セル `atomic T` の初期化・コピーの禁止・操作を検査する。
//!
//! 利用元: [`crate::check::expression`]、[`crate::check::methods`]。
//! 主な対象規則: `[atomic.type]`、`[atomic.init]`、`[atomic.copy]`、`[atomic.ops]`。

use super::{
    expression,
    ir::{CellOp, CheckedExpression, Value},
    scope::Scope,
    type_parameters::structs::Structs,
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{AtomicLeaf, Expression, ExpressionKind, KnobLeaf, Location, Type},
};

/// 型が値として原子セルを含むか。参照の先は含めない。構造体はフィールドを再帰的に調べる。
pub(crate) fn holds(ty: Type, scope: &Scope) -> bool {
    scope.structs.contains_atomic(ty)
}

/// 参照・配列の要素・構造体のフィールドをたどって、原子セルに届くか。
pub(crate) fn reaches(ty: Type, scope: &Scope) -> bool {
    scope.structs.reaches_atomic(ty)
}

/// 原子セルを直接初期化する式（構造体リテラルか `atomic 式`。括弧を含む）か。
pub(crate) fn initializer(expr: &Expression) -> bool {
    match &expr.kind {
        ExpressionKind::Group(inner) => initializer(inner),
        ExpressionKind::Struct { .. }
        | ExpressionKind::AtomicInit(_)
        | ExpressionKind::KnobInit(_) => true,
        _ => false,
    }
}

/// 値がセル（またはセルの参照）になる生成式の位置を、構文だけで集める。`atomic 式`・`knob 式` と、
/// それを括弧・`new`・値ブロックの最後の式・`ifexpr`・`matchexpr` の腕に書いた形。
/// `matchexpr type` は、`matches` があればその位置を集めて腕へ下り、なければ下りない。
fn cell_initializers(
    expr: &Expression,
    found: &mut Vec<Location>,
    mut matches: Option<&mut Vec<Location>>,
) {
    match &expr.kind {
        ExpressionKind::Group(inner) | ExpressionKind::New(inner) => {
            cell_initializers(inner, found, matches)
        }
        ExpressionKind::AtomicInit(_) | ExpressionKind::KnobInit(_) => found.push(expr.location),
        ExpressionKind::Block { value, .. } => cell_initializers(value, found, matches),
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            for (_, value) in branches {
                cell_initializers(value, found, matches.as_deref_mut());
            }
            cell_initializers(otherwise, found, matches);
        }
        ExpressionKind::Match { arms, .. } => {
            for arm in arms {
                cell_initializers(&arm.body, found, matches.as_deref_mut());
            }
        }
        ExpressionKind::MatchType { arms, .. } => {
            if let Some(matches) = matches {
                matches.push(expr.location);
                for arm in arms {
                    cell_initializers(&arm.body, found, Some(matches));
                }
            }
        }
        _ => {}
    }
}

/// セルの値を検査している間の文脈。値の末尾の位置にある `matchexpr type` の位置と、
/// 生成式を見つけたときに報告する違反（外側の値の式の位置の [atomic.type]・[knob.type]）。
pub(super) struct CellContext {
    matches: Vec<Location>,
    at: Location,
    error: fn(Location) -> Diagnostic,
}

/// セルの値の検査中に、値ブロックの末尾の `matchexpr type` の腕を、式の検査で選ぶか。
/// その値ブロックでは、文の本体の段階の違反を記録して続け、選んだ腕の判定と位置の順で比べる。
pub(super) fn defers_statements(value: &Expression, scope: &Scope) -> bool {
    let context = scope.cell_value.borrow();
    let Some(context) = context.as_ref() else {
        return false;
    };
    let mut found = Vec::new();
    let mut matches = Vec::new();
    cell_initializers(value, &mut found, Some(&mut matches));
    !found.is_empty() && matches.iter().any(|at| context.matches.contains(at))
}

/// `matchexpr type` の検査で選んだ腕（汎用の本体では検査するすべての腕）の本体を検査する
/// 前に、その腕がセルの値の生成式かを判定する（[atomic.init]・[knob.init]）。腕の中の
/// `matchexpr type` は、その検査で同じく判定する。
pub(super) fn type_arm(
    scope: &Scope,
    location: Location,
    body: &Expression,
) -> Result<(), Diagnostic> {
    let context = scope.cell_value.borrow().clone();
    let Some(context) = context else {
        return Ok(());
    };
    if !context.matches.contains(&location) {
        return Ok(());
    }
    let mut found = Vec::new();
    cell_initializers(body, &mut found, None);
    if found.is_empty() {
        Ok(())
    } else {
        Err((context.error)(context.at))
    }
}

/// 値がセルになる生成式か（[atomic.init]・[knob.init]）。`matchexpr type` は、検査する腕
/// （対象の型が型引数を含まなければ選ばれる腕だけ。[match.type]）だけを見る。値ブロックの
/// 中の束縛を対象にした `matchexpr type` など、ここで腕を選べない形は `None` とし、式の検査に
/// 任せる。
fn cell_initializer(expr: &Expression, scope: &Scope) -> Option<bool> {
    fn any<'a>(values: impl IntoIterator<Item = &'a Expression>, scope: &Scope) -> Option<bool> {
        let mut unknown = false;
        for value in values {
            match cell_initializer(value, scope) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => unknown = true,
            }
        }
        (!unknown).then_some(false)
    }
    match &expr.kind {
        ExpressionKind::Group(inner) | ExpressionKind::New(inner) => cell_initializer(inner, scope),
        ExpressionKind::AtomicInit(_) | ExpressionKind::KnobInit(_) => Some(true),
        ExpressionKind::Block { value, .. } => cell_initializer(value, scope),
        ExpressionKind::If {
            branches,
            otherwise,
        } => any(
            branches
                .iter()
                .map(|(_, value)| value)
                .chain([otherwise.as_ref()]),
            scope,
        ),
        ExpressionKind::Match { arms, .. } => any(arms.iter().map(|arm| &arm.body), scope),
        ExpressionKind::MatchType { subject, arms } => {
            let plan = super::type_match::plan(*subject, arms, expr.location, scope).ok()?;
            any(plan.arms.iter().map(|arm| &arms[arm.index].body), scope)
        }
        _ => Some(false),
    }
}

/// セルの値の式を検査する。値がセルになる生成式なら、値の型の違反を、セルの置き場所の違反
/// （[atomic.copy]）より先に報告する（[diagnostic.priority]）。ここで腕を選べない
/// `matchexpr type`（値ブロックの中の束縛を対象にする形など）は、式の検査で選んだ腕を
/// 本体の検査の前に判定する（[`type_arm`]）。生成式がなければ、腕の選択
/// （`type_match::plan`）をここで計算しない。
fn cell_value(
    value: &Expression,
    expected: Option<Type>,
    scope: &Scope,
    error: fn(Location) -> Diagnostic,
) -> Result<CheckedExpression, Diagnostic> {
    let mut cells = Vec::new();
    let mut matches = Vec::new();
    cell_initializers(value, &mut cells, Some(&mut matches));
    if cells.is_empty() {
        return expression::coerced(value, expected, scope);
    }
    if cell_initializer(value, scope) == Some(true) {
        return Err(error(value.location));
    }
    let context = (!matches.is_empty()).then(|| {
        std::rc::Rc::new(CellContext {
            matches,
            at: value.location,
            error,
        })
    });
    let outer = scope.cell_value.replace(context);
    let checked = expression::coerced(value, expected, scope);
    *scope.cell_value.borrow_mut() = outer;
    checked
}

fn atomic_type_error(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "atomic.type",
            "atomic requires a fixed-width integer, f32, f64, bool, char, enum or range type of at most 64 bits"
        ),
    )
}

fn knob_type_error(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "knob.type",
            "knob values may contain only scalars, symbol and static fn, also through struct fields"
        ),
    )
}

pub(super) fn copy_error(location: Location) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!(
            "atomic.copy",
            "atomic cells and knobs cannot be copied; initialize them in place with new and share them through mut references"
        ),
    )
}

/// `atomic 式`。値の型は期待する型、なければ式の型から決める。
// 式の検査の再帰の途中で、この操作の一時領域をスタックへ積まない。
#[inline(never)]
pub(super) fn init(
    expr: &Expression,
    value: &Expression,
    required: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let expected = match required {
        Some(Type::Atomic(leaf)) => Some(leaf.ty()),
        _ => expression::operand_type(value, scope)
            .filter(|ty| !ty.generic())
            .or_else(|| Some(expression::default_type(value, scope))),
    };
    let checked = cell_value(value, expected, scope, atomic_type_error)?;
    let Some(leaf) = AtomicLeaf::from_type(checked.ty) else {
        return Err(atomic_type_error(value.location));
    };
    let _ = expr;
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Atomic(leaf),
        value: Value::Cast(Box::new(checked)),
    })
}

/// 受け手の型が原子セルなら、`load`・`#store` を検査する。原子セルでなければNone。
pub(super) fn operation(
    expr: &Expression,
    target: &Expression,
    member: &str,
    mutable: bool,
    arguments: &[Expression],
    scope: &Scope,
) -> Option<Result<CheckedExpression, Diagnostic>> {
    let ty = expression::operand_type(target, scope)?;
    match ty.pointee().unwrap_or(ty) {
        Type::Atomic(leaf) => Some(checked_operation(
            expr, target, leaf, member, mutable, arguments, scope,
        )),
        Type::Knob(leaf) => Some(knob_operation(
            expr, target, leaf, member, mutable, arguments, scope,
        )),
        _ => None,
    }
}

/// つまみの値に使える型か（[knob.type]）。構造体はフィールドを再帰的にたどる。
pub(super) fn knob_value(ty: Type, location: Location, scope: &Scope) -> Result<(), Diagnostic> {
    knob_value_in(ty, location, &scope.structs)
}

/// [`knob_value`] の本体。型の解決の中からも呼ぶ。型引数を含む構造体（汎用の構造体の定義と、
/// 汎用の関数の本体の検査に現れる）は、型引数のフィールドを具体化のときに確かめ、セルの
/// 大きさも具体化のときに求める。
pub(in crate::check) fn knob_value_in(
    ty: Type,
    location: Location,
    structs: &Structs,
) -> Result<(), Diagnostic> {
    // 判定済みの構造体は、たどり直さない（1回の検査の中で1回だけ判定する）。
    let cache = &structs.knob_value_cache;
    let mut stack = vec![ty];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(ty) = stack.pop() {
        match ty {
            Type::Symbol | Type::StaticFunction(_) | Type::Parameter(_) => {}
            Type::Struct(id) if cache.borrow().get(&id) == Some(&true) => {}
            Type::Struct(id) => {
                if seen.insert(id) {
                    stack.extend(structs.get(id).fields.iter().map(|f| f.ty));
                }
            }
            ty if AtomicLeaf::from_type(ty).is_some() => {}
            _ => return Err(knob_type_error(location)),
        }
    }
    cache
        .borrow_mut()
        .extend(seen.into_iter().map(|id| (id, true)));
    if structs.symbolic(ty) {
        return Ok(());
    }
    // バッファ3つと管理情報を合わせたセルの大きさが、Cのオブジェクトの大きさで表せることを
    // 確かめる（[knob.type]、[runtime.knob]）。
    if knob_cell_size(ty, structs).is_none_or(|size| size > i64::MAX as u64) {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "knob.type",
                "the knob cell for this value type exceeds PTRDIFF_MAX bytes"
            ),
        ));
    }
    Ok(())
}

/// 生成Cでのつまみのセルの大きさ（[runtime.knob]）。計算があふれれば `None`。
fn knob_cell_size(ty: Type, structs: &Structs) -> Option<u64> {
    let (size, align) = c_layout(ty, structs)?;
    let align = align.max(4);
    // `T buffer[3]; uint32_t state; uint8_t writer; uint8_t reader;`
    let state = align_up(size.checked_mul(3)?, 4)?;
    align_up(state.checked_add(4 + 1 + 1)?, align)
}

fn align_up(value: u64, align: u64) -> Option<u64> {
    Some(value.checked_add(align - 1)? / align * align)
}

/// [`knob_value`] が認めた値の型の、生成Cでの大きさと整列。入れ子の構造体は、深さに
/// よらずスタックを使わないよう、明示した作業列で葉から順に求める。
fn c_layout(ty: Type, structs: &Structs) -> Option<(u64, u64)> {
    fn leaf(ty: Type) -> (u64, u64) {
        let size = match ty {
            Type::Integer(ty) => u64::from(ty.bits() / 8),
            Type::Enum(ty) => u64::from(ty.base.bits() / 8),
            Type::Range(ty) => u64::from(ty.base.bits() / 8),
            Type::Float(ty) if ty.c_name() == "float" => 4,
            Type::Bool => 1,
            Type::Char => 4,
            // 浮動小数点数の残り、`symbol`（ポインタ）、`static fn`（関数ポインタ）。
            _ => 8,
        };
        (size, size)
    }
    let Type::Struct(root) = ty else {
        return Some(leaf(ty));
    };
    // 求めた大きさは、1回の検査の中で共有する。
    let mut done = structs.knob_layout_cache.borrow_mut();
    let mut stack = vec![root];
    while let Some(&id) = stack.last() {
        if done.contains_key(&id) {
            stack.pop();
            continue;
        }
        let fields = &structs.get(id).fields;
        let pending: Vec<usize> = fields
            .iter()
            .filter_map(|f| match f.ty {
                Type::Struct(child) if !done.contains_key(&child) => Some(child),
                _ => None,
            })
            .collect();
        if !pending.is_empty() {
            stack.extend(pending);
            continue;
        }
        let (mut offset, mut align) = (0u64, 1u64);
        for field in fields {
            let (size, field_align) = match field.ty {
                Type::Struct(child) => done[&child],
                ty => leaf(ty),
            };
            offset = align_up(offset, field_align)?.checked_add(size)?;
            align = align.max(field_align);
        }
        done.insert(id, (align_up(offset.max(1), align)?, align));
        stack.pop();
    }
    done.get(&root).copied()
}

/// `knob 式`。値の型は期待する型、なければ式の型から決める。
// 式の検査の再帰の途中で、この操作の一時領域をスタックへ積まない。
#[inline(never)]
pub(super) fn knob_init(
    value: &Expression,
    required: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let expected = match required {
        Some(Type::Knob(leaf)) => Some(leaf.ty()),
        _ => expression::operand_type(value, scope)
            .filter(|ty| !ty.generic())
            .or_else(|| Some(expression::default_type(value, scope))),
    };
    let checked = cell_value(value, expected, scope, knob_type_error)?;
    knob_value(checked.ty, value.location, scope)?;
    let leaf = KnobLeaf::from_type(checked.ty).expect("checked knob value type");
    scope.cells.knobs.borrow_mut().insert(leaf);
    Ok(CheckedExpression {
        proof: 0,
        ty: Type::Knob(leaf),
        value: Value::Atomic {
            op: CellOp::KnobInit,
            target: Box::new(checked),
            value: None,
        },
    })
}

// 式の検査の再帰の途中で、この操作の一時領域をスタックへ積まない。
#[inline(never)]
fn knob_operation(
    expr: &Expression,
    target: &Expression,
    leaf: KnobLeaf,
    member: &str,
    mutable: bool,
    arguments: &[Expression],
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let set = match (member, mutable) {
        ("latest", true) => false,
        ("set", true) => true,
        _ => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("knob.ops", "knobs support only #set(value) and #latest()"),
            ));
        }
    };
    if arguments.len() != usize::from(set) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "knob.ops",
                "{} takes {} argument{}",
                if set { "#set" } else { "#latest" },
                usize::from(set),
                if set { "" } else { "s" }
            ),
        ));
    }
    // 受け手を先に評価してセルを確定し、その後に値を評価する。
    scope.cells.slot.set(true);
    let receiver = super::methods::receiver(target, true, scope);
    scope.cells.slot.set(false);
    let receiver = receiver?;
    let value = if set {
        Some(Box::new(expression::coerced(
            &arguments[0],
            Some(leaf.ty()),
            scope,
        )?))
    } else {
        None
    };
    scope.cells.knobs.borrow_mut().insert(leaf);
    Ok(CheckedExpression {
        proof: 0,
        ty: if set { Type::Void } else { leaf.ty() },
        value: Value::Atomic {
            op: if set {
                CellOp::KnobSet
            } else {
                CellOp::KnobLatest
            },
            target: Box::new(receiver),
            value,
        },
    })
}

// 式の検査の再帰の途中で、この操作の一時領域をスタックへ積まない。
#[inline(never)]
fn checked_operation(
    expr: &Expression,
    target: &Expression,
    leaf: AtomicLeaf,
    member: &str,
    mutable: bool,
    arguments: &[Expression],
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let store = match (member, mutable) {
        ("load", false) => false,
        ("store", true) => true,
        _ => {
            return Err(expr.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "atomic.ops",
                    "atomic cells support only .load() and #store(value)"
                ),
            ));
        }
    };
    if arguments.len() != usize::from(store) {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "atomic.ops",
                "{} takes {} argument{}",
                if store { "#store" } else { ".load" },
                usize::from(store),
                if store { "" } else { "s" }
            ),
        ));
    }
    // 受け手を先に評価してセルを確定し、その後に値を評価する。
    scope.cells.slot.set(true);
    let receiver = super::methods::receiver(target, store, scope);
    scope.cells.slot.set(false);
    let receiver = receiver?;
    let value = if store {
        Some(Box::new(expression::coerced(
            &arguments[0],
            Some(leaf.ty()),
            scope,
        )?))
    } else {
        None
    };
    Ok(CheckedExpression {
        proof: 0,
        ty: if store { Type::Void } else { leaf.ty() },
        value: Value::Atomic {
            op: if store { CellOp::Store } else { CellOp::Load },
            target: Box::new(receiver),
            value,
        },
    })
}
