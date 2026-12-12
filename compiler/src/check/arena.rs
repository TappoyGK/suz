//! arena内の確保・参照解除・更新を型検査する。寿命の候補伝播はlifetimesが担当する。
mod lifetimes;
use super::{
    expression,
    ir::{CheckedExpression, CheckedStatement, Value},
    scope::Scope,
    statements::{self, Binding, StatementContext},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, Location, Statement, Type},
};
pub(crate) use lifetimes::Body as LifetimeBody;
pub(super) use lifetimes::check_program;

pub(super) fn contains(ty: Type, scope: &Scope) -> bool {
    contains_in(ty, &scope.structs)
}

fn contains_in(ty: Type, structs: &super::type_parameters::structs::Structs) -> bool {
    structs.contains_arena_mutable_or_pointer(ty)
}

// textとCのバイト列は、Suzから読み書きできる参照先の型を持たない。
// 寿命グラフでは葉の実体として扱い、言語上のpointeeやポインタ禁止規則は変えない。
fn reference_target(ty: Type) -> Option<Type> {
    match ty {
        Type::ArrayRef { id, .. } => Some(Type::Array(id)),
        Type::Text | Type::CPointer | Type::CData(_) => Some(Type::Void),
        _ => ty.pointee(),
    }
}

fn contains_references(ty: Type, structs: &super::type_parameters::structs::Structs) -> bool {
    structs.contains_arena_references(ty)
}

// ポインタの寿命と、関数候補の流れに必要な解析を別々に記録する。
pub(super) fn callable_type(ty: Type, structs: &super::type_parameters::structs::Structs) -> bool {
    let mut pending = vec![ty];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(ty) = pending.pop() {
        match ty {
            Type::Function(_) | Type::StaticFunction(_) => return true,
            Type::Array(id) | Type::ArrayRef { id, .. } => {
                pending.push(structs.arrays.borrow().get(id).element)
            }
            Type::Pointer { .. } => pending.push(ty.pointee().unwrap()),
            Type::Struct(id) if seen.insert(id) => {
                pending.extend(structs.get(id).fields.iter().map(|f| f.ty))
            }
            _ => {}
        }
    }
    false
}
pub(super) fn observe_type(ty: Type, scope: &Scope) {
    if !matches!(
        ty,
        Type::Pointer { .. }
            | Type::ArrayRef { .. }
            | Type::Text
            | Type::CPointer
            | Type::CData(_)
            | Type::Struct(_)
            | Type::Function(_)
            | Type::StaticFunction(_)
    ) {
        return;
    }
    if !scope.program_references_used.get() && contains_references(ty, &scope.structs) {
        scope.program_references_used.set(true);
    }
    if !scope.callables_used.get() && callable_type(ty, &scope.structs) {
        scope.callables_used.set(true);
        scope.lifetime_used.set(true);
    }
    if !scope.lifetime_used.get() && contains_references(ty, &scope.structs) {
        scope.lifetime_used.set(true);
    }
}

pub(super) fn deref(
    value: CheckedExpression,
    location: Location,
) -> Result<CheckedExpression, Diagnostic> {
    if value.ty.array_id().is_some() {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "array.value",
                "array storage cannot be dereferenced as a value"
            ),
        ));
    }
    let Some(ty) = value.ty.pointee() else {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("arena.ptr-operations", "dereference requires a pointer"),
        ));
    };
    if !value.ty.is_nonnil() {
        return Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "arena.nil-deref",
                "use let before dereferencing a possibly nil pointer"
            ),
        ));
    }
    Ok(CheckedExpression {
        proof: 0,
        ty,
        value: Value::Deref(Box::new(value)),
    })
}

pub(super) fn expression(
    expr: &Expression,
    expected: Option<Type>,
    scope: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    match &expr.kind {
        ExpressionKind::Nil => {
            // Cへ渡す関数ポインタのnil許容型は、参照ではないが nil を渡せる（[interrupt.pass]）。
            // Cのデータポインタの `?` 付きの型も同じ（[interrupt.pointer]）。
            if let Some(ty) = expected.filter(|ty| {
                matches!(ty, Type::Interrupt(_, true))
                    || matches!(ty, Type::CData(leaf) if leaf.nilable)
            }) {
                return Ok(CheckedExpression {
                    proof: 0,
                    ty,
                    value: Value::Nil,
                });
            }
            let Some(ty) = expected.filter(|ty| ty.is_reference()) else {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "arena.nil",
                        "nil requires an expected nilable reference type"
                    ),
                ));
            };
            if !ty.is_nilable() {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.nil", "nil requires a nilable reference type"),
                ));
            }
            Ok(CheckedExpression {
                proof: 0,
                ty,
                value: Value::Nil,
            })
        }
        ExpressionKind::New(inner) => {
            new_placement(expr, scope)?;
            if let ExpressionKind::ArrayInit { readonly, .. } = &inner.kind {
                let array_type = expected.and_then(|ty| ty.array_id().map(Type::Array));
                let value = super::arrays::initializer(inner, array_type, scope)?;
                return Ok(CheckedExpression {
                    proof: 0,
                    ty: value.ty.array_reference(*readonly),
                    value: Value::New {
                        value: Box::new(value),
                        location: expr.location,
                    },
                });
            }
            if let ExpressionKind::ArrayBulkInit { readonly, .. } = &inner.kind {
                let value = super::arrays::bulk_init::check(inner, expected, scope)?;
                return Ok(CheckedExpression {
                    proof: 0,
                    ty: value.ty.array_reference(*readonly),
                    value: Value::New {
                        value: Box::new(value),
                        location: expr.location,
                    },
                });
            }
            // `new` の被演算子は、原子セルを直接初期化できる最終的な保存場所である（[atomic.init]）。
            scope
                .cells
                .slot
                .set(crate::check::atomic::initializer(inner));
            let value = expression::coerced(inner, expected.and_then(Type::pointee), scope)?;
            if value.ty == Type::Void || matches!(value.ty, Type::Function(_)) {
                return Err(expr.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.new-value", "new requires a stored value"),
                ));
            }
            Ok(CheckedExpression {
                proof: 0,
                ty: value.ty.pointer(),
                value: Value::New {
                    value: Box::new(value),
                    location: expr.location,
                },
            })
        }
        ExpressionKind::Deref(inner) => {
            deref(expression::expression(inner, None, scope)?, expr.location)
        }
        _ => unreachable!(),
    }
}

pub(super) fn statement(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    match statement {
        Statement::Arena {
            location,
            body,
            end,
        } => {
            context.bindings.arena_depth += 1;
            let result =
                statements::block(body, context.bindings, context.next_id, context.loop_depth);
            context.bindings.arena_depth -= 1;
            context.output.push(CheckedStatement::Arena {
                location: *location,
                body: result?,
                end: *end,
            });
        }
        Statement::Let {
            name,
            location,
            value,
            body,
            otherwise,
        } => {
            if context.bindings.contains_key(name)
                || context.bindings.functions.contains_key(name)
                || context.bindings.is_type_name(name)
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("decl.shadowing", "let binding shadows an existing name"),
                ));
            }
            let value = expression::expression(value, None, context.bindings)?;
            if !value.ty.is_reference() {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.let", "let requires a pointer or array reference"),
                ));
            }
            let id = *context.next_id;
            *context.next_id += 1;
            let nonnil = value.ty.is_nonnil();
            let ty = value.ty.with_nilable(false);
            context.bindings.insert_local(
                name.clone(),
                Binding::local(id, ty, false, false, *location),
            );
            let dimensions = super::arrays::bounds::shape(&value, context.bindings);
            super::arrays::bounds::register(id, ty, false, dimensions, context.bindings);
            let after_value = context.bindings.array_bounds.facts.borrow().clone();
            let body = statements::block_with_bindings(
                body,
                context.bindings,
                context.next_id,
                context.loop_depth,
                vec![name.clone()],
            )?;
            let mut exits = Vec::new();
            if !super::arrays::bounds::block_exits(&body) {
                exits.push(context.bindings.array_bounds.facts.borrow().clone());
            }
            *context.bindings.array_bounds.facts.borrow_mut() = after_value;
            let otherwise = statements::block(
                otherwise,
                context.bindings,
                context.next_id,
                context.loop_depth,
            )?;
            if !nonnil && !super::arrays::bounds::block_exits(&otherwise) {
                exits.push(context.bindings.array_bounds.facts.borrow().clone());
            }
            *context.bindings.array_bounds.facts.borrow_mut() =
                super::arrays::facts::Facts::join_all(&exits);
            context.output.push(CheckedStatement::Block(vec![
                CheckedStatement::Binding {
                    location: *location,
                    mutable: false,
                    id,
                    ty,
                    initializer: Box::new(value),
                },
                if nonnil {
                    CheckedStatement::Block(body)
                } else {
                    CheckedStatement::If {
                        branches: vec![(
                            CheckedExpression {
                                proof: 0,
                                ty: Type::Bool,
                                value: Value::NonNil(Box::new(CheckedExpression {
                                    proof: 0,
                                    ty,
                                    value: Value::Local(id),
                                })),
                            },
                            body,
                        )],
                        otherwise: Some(otherwise),
                    }
                },
            ]));
        }
        Statement::Store {
            target,
            value,
            operator,
            location,
        } => store(target, value, *operator, *location, context)?,
        _ => unreachable!(),
    }
    Ok(())
}

pub(super) fn indirect_path(mut ty: Type, fields: &[String], scope: &Scope) -> bool {
    for name in fields {
        if ty.pointee().is_some() {
            return true;
        }
        let Type::Struct(id) = ty else { return false };
        let declaration = scope.structs.get(id);
        let Some(field) = declaration.fields.iter().find(|f| &f.name == name) else {
            return false;
        };
        ty = field.ty;
    }
    false
}

pub(super) fn named_store(
    statement: &Statement,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    let Statement::Assign {
        compound,
        name,
        fields,
        value,
        location,
    } = statement
    else {
        unreachable!()
    };
    let mut target = Expression {
        kind: ExpressionKind::Name(name.clone()),
        location: *location,
        height: 1,
    };
    for field in fields {
        target = Expression {
            height: target.height + 1,
            kind: ExpressionKind::Field {
                target: Box::new(target),
                name: field.clone(),
            },
            location: *location,
        };
    }
    let operation_location = if matches!(value.kind, ExpressionKind::TextAppend { .. }) {
        value.location
    } else {
        *location
    };
    let (operator, value) = if *compound {
        match &value.kind {
            ExpressionKind::Binary {
                operator, right, ..
            } => (
                Some(crate::ast::AssignmentOperator::Binary(*operator)),
                right.as_ref(),
            ),
            ExpressionKind::TextAppend { right, .. } => {
                (Some(crate::ast::AssignmentOperator::Append), right.as_ref())
            }
            _ => unreachable!(),
        }
    } else {
        (None, value)
    };
    store(&target, value, operator, operation_location, context)
}

fn store(
    target: &Expression,
    value: &Expression,
    operator: Option<crate::ast::AssignmentOperator>,
    location: Location,
    context: &mut StatementContext<'_>,
) -> Result<(), Diagnostic> {
    if let ExpressionKind::Slice {
        start: Some(selector),
        end: None,
        index: true,
        ..
    } = &target.kind
        && super::arrays::bulk::is_mask_expr(selector, context.bindings)
    {
        return super::arrays::bulk::check_mask(
            target, selector, value, operator, location, context,
        );
    }
    super::writes::array(value, target)?;
    fn deref_pointer(value: &Value) -> Option<Type> {
        match value {
            Value::Deref(pointer) => Some(pointer.ty),
            Value::Field { target, .. } => deref_pointer(&target.value),
            _ => None,
        }
    }
    let pointer_error = |target: &CheckedExpression| match deref_pointer(&target.value) {
        None => Some(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "arena.ptr-operations",
                "pointer assignment requires a dereferenced destination"
            ),
        )),
        Some(ty) if ty.is_readonly_pointer() => Some(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "arena.ptr-operations",
                "cannot write through a readonly pointer"
            ),
        )),
        Some(_) => None,
    };
    let target = match super::arrays::write_target_at(
        target,
        context.bindings,
        Some(target.start_location()),
    ) {
        Ok(checked) => checked,
        // 書き込めない参照を通した代入は、同じ位置の [sealed.hidden] より先に報告する
        // （[diagnostic.priority]）。
        Err(error) if error.rule() == "sealed.hidden" => {
            if let Ok(unsealed) = super::arrays::write_target_unsealed(target, context.bindings)
                && let Some(pointer) = pointer_error(&unsealed)
            {
                return Err(pointer);
            }
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    if let Some(error) = pointer_error(&target) {
        return Err(error);
    }
    let id = *context.next_id;
    *context.next_id += 1;
    // 複合代入と追記は、保存済みの代入先から一度だけ読んで演算する。
    let name = format!("$arena{id}");
    context.bindings.insert_local(
        name.clone(),
        Binding::local(id, target.ty.pointer(), false, false, location),
    );
    let compound = operator.map(|operator| Expression {
        height: value.height + 2,
        location,
        kind: operator.expression(
            Expression {
                location,
                height: 2,
                kind: ExpressionKind::Deref(Box::new(Expression {
                    location,
                    height: 1,
                    kind: ExpressionKind::Name(name.clone()),
                })),
            },
            value.clone(),
        ),
    });
    // 参照の先のフィールドへの代入の右辺も、Cへ渡す関数ポインタの置き場に当たる
    // （[interrupt.pass]）。
    let destination = if matches!(target.value, Value::Field { .. }) {
        expression::interrupt_destination(value, target.ty)
    } else {
        Ok(())
    };
    let result = if let Err(error) = destination {
        Err(error)
    } else if let Some(compound) = &compound {
        super::operator_methods::compound(compound, target.ty, context.bindings)
    } else {
        expression::coerced(value, Some(target.ty), context.bindings)
    };
    context.bindings.remove_local(&name);
    let mut value = result?;
    // 共有先経路への書き込みは、共有先の条件をすべて忘れてから、書き込んだ経路と
    // 忘れる前に取得した右辺の値を結ぶ（[facts.model]・[facts.values]）。
    let path = super::value_facts::fields::store_path(&target, &value, context.bindings);
    let stored = super::value_facts::fields::StoredValue::capture(
        &value,
        if path.is_some() {
            target.ty
        } else {
            Type::Void
        },
        context.bindings,
    );
    let mut body = Vec::new();
    super::control::lower_return_handler(&mut value, &mut body, context.next_id, location);
    context
        .bindings
        .array_bounds
        .facts
        .borrow_mut()
        .change_at(location, |facts| {
            stored.before(facts);
            facts.forget_shared();
            if let Some((root, steps)) = path {
                stored.after(root, steps, location, facts);
            }
        });
    context.output.push(CheckedStatement::Store {
        target: Box::new(target),
        id,
        value: Box::new(value),
        body,
        location,
    });
    Ok(())
}

pub(super) fn check_lifetimes(
    scope: &Scope,
    function: &crate::ast::Function,
    references: &std::collections::BTreeMap<String, Binding>,
    id: usize,
) -> Result<Option<LifetimeBody>, Diagnostic> {
    // 記号的な型の本体は型検査を行い、寿命効果は具体化した本体から求める。
    if scope.generic_check()
        || (!function.type_parameters.is_empty() && scope.named.type_arguments.is_none())
    {
        return Ok(None);
    }
    if !scope.lifetime_used.get() && !scope.calls_used.get() && !function.name.is_empty() {
        return Ok(None);
    }
    lifetimes::check(scope, function, references, id).map(Some)
}

/// `new` を書ける位置か（[arena.new]）。要求される型によらない。
pub(super) fn new_placement(expr: &Expression, scope: &Scope) -> Result<(), Diagnostic> {
    if scope.arena_depth == 0 {
        return Err(expr.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!("arena.new", "new requires a lexical arena in this function"),
        ));
    }
    Ok(())
}
