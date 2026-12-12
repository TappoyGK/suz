//! 検査済みの中間表現の式と文を、子を含めて先行順にたどる。
//! 利用元: [`crate::check::interrupt`]。

use super::ir::{CheckedExpression, CheckedHandler, CheckedStatement, Value};

/// 訪問した式・文ごとに呼ばれる。false を返すと、その子をたどらない。
pub(super) trait Visit {
    fn expression(&mut self, _expr: &CheckedExpression) -> bool {
        true
    }
    fn statement(&mut self, _statement: &CheckedStatement) -> bool {
        true
    }
}

pub(super) fn walk_expression(expr: &CheckedExpression, v: &mut dyn Visit) {
    if !v.expression(expr) {
        return;
    }
    match &expr.value {
        Value::HandledCall { call, handler } => {
            walk_expression(call, v);
            walk_handler(handler, v);
        }
        Value::Closure(closure) => walk_statements(&closure.function.statements, v),
        Value::FunctionBorrow(inner) => walk_expression(inner, v),
        Value::Exact(e) => {
            e.leaves(&mut |x| walk_expression(x, v));
        }
        Value::TextAppend { left, right, .. } => {
            walk_expression(left, v);
            walk_expression(right, v);
        }
        Value::TextBuffer {
            capacity, value, ..
        } => {
            if let Some(capacity) = capacity {
                walk_expression(capacity, v);
            }
            walk_expression(value, v);
        }
        Value::TextView(inner) | Value::Intern { operand: inner, .. } => walk_expression(inner, v),
        Value::Slice {
            target,
            start,
            end,
            handler,
            ..
        }
        | Value::ArrayView {
            target,
            start,
            end,
            handler,
            ..
        } => {
            walk_expression(target, v);
            for bound in [start, end].into_iter().flatten() {
                walk_expression(bound, v);
            }
            if let Some(CheckedHandler::Value(value) | CheckedHandler::Return { value, .. }) =
                handler
            {
                walk_expression(value, v);
            }
        }
        Value::ArrayRead { address, handler } => {
            walk_expression(address, v);
            if let Some(CheckedHandler::Value(value) | CheckedHandler::Return { value, .. }) =
                handler
            {
                walk_expression(value, v);
            }
        }
        Value::ArrayElement { target, indices } => {
            walk_expression(target, v);
            for (index, _, _) in indices {
                walk_expression(index, v);
            }
        }
        Value::Template { parts, .. } | Value::Panic { parts, .. } => {
            for part in parts {
                if let crate::ast::TemplatePart::Value(value) = part {
                    walk_expression(value, v);
                }
            }
        }
        Value::With { target, fields } => {
            walk_expression(target, v);
            for (_, field) in fields {
                walk_expression(field, v);
            }
        }
        Value::Struct { fields } => {
            for (_, field) in fields {
                walk_expression(field, v);
            }
        }
        Value::Field { target, .. } | Value::SoaColumn { target, .. } => walk_expression(target, v),
        Value::Invoke {
            target, arguments, ..
        } => {
            walk_expression(target, v);
            for argument in arguments {
                walk_expression(argument, v);
            }
        }
        Value::Call { arguments, .. } => {
            for argument in arguments {
                walk_expression(argument, v);
            }
        }
        Value::Block {
            statements, value, ..
        } => {
            walk_statements(statements, v);
            walk_expression(value, v);
        }
        Value::Match {
            target,
            arms,
            pattern_warnings: _,
        } => {
            walk_expression(target, v);
            for (_, value) in arms {
                walk_expression(value, v);
            }
        }
        Value::IntegerArithmetic {
            operation,
            location: _,
            handler,
            ..
        } => {
            if let Some(handler) = handler {
                match handler {
                    CheckedHandler::Value(value) => walk_expression(value, v),
                    CheckedHandler::Return { .. } => {
                        unreachable!("failure returns must be lowered to statements")
                    }
                }
            }
            if let super::ir::IntegerOperation::Exact(e) = operation {
                e.leaves(&mut |x| walk_expression(x, v));
            }
            for operand in operation.operands() {
                walk_expression(operand, v);
            }
        }
        Value::If {
            branches,
            otherwise,
        } => {
            for (condition, value) in branches {
                walk_expression(condition, v);
                walk_expression(value, v);
            }
            walk_expression(otherwise, v);
        }
        Value::CheckedCast {
            operand, fallback, ..
        } => {
            walk_expression(operand, v);
            walk_expression(fallback, v);
        }
        Value::Cast(inner)
        | Value::Truncate(inner)
        | Value::SaturatingCast(inner)
        | Value::Not(inner)
        | Value::BitNot(inner)
        | Value::WrapNegate(inner)
        | Value::SaturatingNegate(inner)
        | Value::Negate(inner) => walk_expression(inner, v),
        Value::Logical { left, right, .. }
        | Value::Binary { left, right, .. }
        | Value::CArray {
            pointer: left,
            length: right,
        } => {
            walk_expression(left, v);
            walk_expression(right, v);
        }
        Value::Comparison { operands, .. } => {
            for operand in operands {
                walk_expression(operand, v);
            }
        }
        Value::New { value, .. } => walk_expression(value, v),
        Value::Array {
            values, lengths, ..
        } => {
            for value in values.iter().chain(lengths) {
                walk_expression(value, v);
            }
        }
        Value::Receiver { target, .. }
        | Value::ArrayLength { target, .. }
        | Value::Deref(target)
        | Value::NonNil(target)
        | Value::CBytes(target)
        | Value::ArrayData(target)
        | Value::CByteLen {
            operand: target, ..
        }
        | Value::BinaryView(target)
        | Value::Len(target) => walk_expression(target, v),
        Value::ArrayDimensionGuard { left, right, .. } | Value::Disjoint { left, right } => {
            walk_expression(left, v);
            walk_expression(right, v);
        }
        Value::Atomic { target, value, .. } => {
            walk_expression(target, v);
            if let Some(value) = value {
                walk_expression(value, v);
            }
        }
        Value::CastReturn {
            operand,
            return_value,
            ..
        } => {
            walk_expression(operand, v);
            walk_expression(return_value, v);
        }
        Value::Nil
        | Value::CIntegerLiteral { .. }
        | Value::Function { .. }
        | Value::GenericNumericLiteral { .. }
        | Value::Text { .. }
        | Value::Embed { .. }
        | Value::Void
        | Value::BinaryMatch(_)
        | Value::Float(_)
        | Value::Integer { .. }
        | Value::Bool(_)
        | Value::Local(_) => {}
        Value::ArrayBulkInit(bulk) => {
            walk_bulk_init_kind(&bulk.kind, v);
            walk_expression(&bulk.element_value, v);
        }
        Value::ArrayReduction(red) => {
            walk_bulk_init_kind(&red.init_kind, v);
            if let Value::Exact(e) = &red.element_value.value {
                e.leaves(&mut |x| walk_expression(x, v));
            } else {
                walk_expression(&red.element_value, v);
            }
            if let Some(handler) = &red.fallback {
                match handler {
                    CheckedHandler::Value(value) | CheckedHandler::Return { value, .. } => {
                        walk_expression(value, v);
                    }
                }
            }
        }
    }
}

fn walk_bulk_init_kind(kind: &super::ir::CheckedBulkInitKind, v: &mut dyn Visit) {
    match kind {
        super::ir::CheckedBulkInitKind::Unindexed { inputs } => {
            for input in inputs {
                match input {
                    super::ir::BulkInput::Array { expr, .. }
                    | super::ir::BulkInput::Scalar { expr, .. } => walk_expression(expr, v),
                }
            }
        }
        super::ir::CheckedBulkInitKind::Axes { axes, inputs } => {
            for axis in axes {
                if let Some((_, expr, _)) = &axis.explicit_length {
                    walk_expression(expr, v);
                }
            }
            for input in inputs {
                walk_expression(&input.expr, v);
                for slot in &input.slots {
                    if let super::ir::AxisIndexSlot::Fixed { expr, .. } = slot {
                        walk_expression(expr, v);
                    }
                }
            }
        }
    }
}
pub(super) fn walk_statements(statements: &[CheckedStatement], v: &mut dyn Visit) {
    for statement in statements {
        if !v.statement(statement) {
            continue;
        }
        match statement {
            CheckedStatement::Ignore(_) => {}
            CheckedStatement::HandleCall { call, handler, .. } => {
                walk_expression(call, v);
                walk_handler(handler, v);
            }
            CheckedStatement::Fail(value) | CheckedStatement::Recover(value) => {
                walk_expression(value, v)
            }
            CheckedStatement::SliceReturn {
                operation,
                return_value,
                ..
            } => {
                walk_expression(operation, v);
                walk_expression(return_value, v);
            }
            CheckedStatement::Log { parts, .. } => {
                for part in parts {
                    if let crate::ast::TemplatePart::Value(value) = part {
                        walk_expression(value, v);
                    }
                }
            }
            CheckedStatement::Expression(value) => walk_expression(value, v),
            CheckedStatement::Match { target, arms, .. } => {
                walk_expression(target, v);
                for (_, body) in arms {
                    walk_statements(body, v);
                }
            }
            CheckedStatement::For(for_stmt)
            | CheckedStatement::ParallelFor { body: for_stmt, .. } => {
                let crate::check::ir::CheckedFor { target, body, .. } = for_stmt.as_ref();
                match target {
                    super::ir::CheckedForTarget::Range { start, end, .. } => {
                        walk_expression(start, v);
                        walk_expression(end, v);
                    }
                    super::ir::CheckedForTarget::Array(expr)
                    | super::ir::CheckedForTarget::Text(expr) => {
                        walk_expression(expr, v);
                    }
                    super::ir::CheckedForTarget::TypeRange { .. } => {}
                }
                walk_statements(body, v);
            }
            CheckedStatement::ArithmeticReturn {
                operation,
                return_value,
                ..
            } => {
                let Value::IntegerArithmetic { operation, .. } = &operation.value else {
                    unreachable!()
                };
                if let super::ir::IntegerOperation::Exact(e) = operation {
                    e.leaves(&mut |x| walk_expression(x, v));
                }
                for operand in operation.operands() {
                    walk_expression(operand, v);
                }
                walk_expression(return_value, v);
            }
            CheckedStatement::CastReturn {
                operand,
                return_value,
                ..
            } => {
                walk_expression(operand, v);
                walk_expression(return_value, v);
            }
            CheckedStatement::If {
                branches,
                otherwise,
            } => {
                for (condition, body) in branches {
                    walk_expression(condition, v);
                    walk_statements(body, v);
                }
                if let Some(body) = otherwise {
                    walk_statements(body, v);
                }
            }
            CheckedStatement::Loop {
                condition, body, ..
            } => {
                if let Some(condition) = condition {
                    walk_expression(condition, v);
                }
                walk_statements(body, v);
            }
            CheckedStatement::Break | CheckedStatement::Continue => {}
            CheckedStatement::Arena { body: inner, .. }
            | CheckedStatement::Block(inner)
            | CheckedStatement::Objection(inner)
            | CheckedStatement::Defer { body: inner, .. } => walk_statements(inner, v),
            CheckedStatement::Parallel { spawns, .. } => {
                for spawn in spawns {
                    walk_statements(&spawn.statements, v);
                }
            }
            CheckedStatement::Store {
                target,
                value,
                body,
                ..
            } => {
                walk_expression(target, v);
                walk_statements(body, v);
                walk_expression(value, v);
            }
            CheckedStatement::ArrayBulkWrite(bulk) => {
                walk_expression(&bulk.target, v);
                if let Some(start) = &bulk.start {
                    walk_expression(start, v);
                }
                if let Some(end) = &bulk.end {
                    walk_expression(end, v);
                }
                for input in &bulk.inputs {
                    match input {
                        super::ir::BulkInput::Array { expr, .. }
                        | super::ir::BulkInput::Scalar { expr, .. } => walk_expression(expr, v),
                    }
                }
                if let Some(mask) = &bulk.mask {
                    walk_mask(mask, v);
                }
                walk_expression(&bulk.element_value, v);
            }
            CheckedStatement::ArrayAxisBulkWrite(bulk) => {
                walk_expression(&bulk.target, v);
                for input in &bulk.inputs {
                    walk_expression(&input.expr, v);
                    for slot in &input.slots {
                        if let super::ir::AxisIndexSlot::Fixed { expr, .. } = slot {
                            walk_expression(expr, v);
                        }
                    }
                }
                walk_expression(&bulk.element_value, v);
            }
            CheckedStatement::Binding { initializer, .. } => walk_expression(initializer, v),
            CheckedStatement::Assign { value, .. } => walk_expression(value, v),
            CheckedStatement::Return { value, .. } => walk_expression(value, v),
        }
    }
}

fn walk_mask(mask: &super::ir::CheckedMask, v: &mut dyn Visit) {
    match mask {
        super::ir::CheckedMask::Leaf(expr) => walk_expression(expr, v),
        super::ir::CheckedMask::And(l, r)
        | super::ir::CheckedMask::Or(l, r)
        | super::ir::CheckedMask::Xor(l, r) => {
            walk_mask(l, v);
            walk_mask(r, v);
        }
        super::ir::CheckedMask::Not(inner) => walk_mask(inner, v),
    }
}

fn walk_handler(handler: &super::ir::CallHandler, v: &mut dyn Visit) {
    match handler {
        super::ir::CallHandler::Branches(arms) => {
            for (_, body) in arms {
                walk_statements(body, v);
            }
        }
        super::ir::CallHandler::Value(value)
        | super::ir::CallHandler::Return { value, .. }
        | super::ir::CallHandler::Fail(Some(value)) => walk_expression(value, v),
        _ => {}
    }
}
