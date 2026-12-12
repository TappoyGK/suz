//! ASTの式と文の子を列挙し、構文に共通する走査を提供する。
//!
//! 利用元: [`crate::check`] の制御・汎用型検査。

use super::{Expression, ExpressionKind, FailureHandler, MatchPattern, Statement, TemplatePart};
use crate::Diagnostic;

/// 走査中に名前等を複製せず保持できるよう、参照をASTの寿命で受け取る。
pub(crate) trait Visitor<'ast> {
    fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
        walk_expression(self, expr)
    }
    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
        walk_statement(self, statement)
    }
    fn scope(
        &mut self,
        statements: &'ast [Statement],
        value: Option<&'ast Expression>,
    ) -> Result<(), Diagnostic> {
        for statement in statements {
            self.statement(statement)?;
        }
        if let Some(value) = value {
            self.expression(value)?;
        }
        Ok(())
    }
}

pub(crate) fn walk_expression<'ast, V: Visitor<'ast> + ?Sized>(
    visitor: &mut V,
    expr: &'ast Expression,
) -> Result<(), Diagnostic> {
    match &expr.kind {
        ExpressionKind::TextBuffer { capacity, value } => {
            if let Some(capacity) = capacity {
                visitor.expression(capacity)?;
            }
            visitor.expression(value)?;
        }
        ExpressionKind::ArrayInit {
            values,
            lengths,
            key_groups,
            ..
        } => {
            for group in key_groups.iter().flatten() {
                for keys in group {
                    for key in keys {
                        visitor.expression(key)?;
                    }
                }
            }
            for value in values.iter().chain(lengths) {
                visitor.expression(value)?;
            }
        }
        ExpressionKind::ArrayBulkInit { axes, value, .. } => {
            for axis in axes {
                if let Some(len) = &axis.length {
                    visitor.expression(len)?;
                }
            }
            visitor.expression(value)?;
        }
        ExpressionKind::ArrayReduction(red) => {
            for axis in &red.axes {
                if let Some(len) = &axis.length {
                    visitor.expression(len)?;
                }
            }
            visitor.expression(&red.value)?;
            walk_handler(visitor, &red.fallback)?;
        }
        ExpressionKind::Slice {
            target,
            start,
            end,
            fallback,
            ..
        } => {
            visitor.expression(target)?;
            for bound in [start, end].into_iter().flatten() {
                visitor.expression(bound)?;
            }
            walk_handler(visitor, fallback)?;
        }
        ExpressionKind::MultiIndex {
            target,
            indices,
            fallback,
            ..
        } => {
            visitor.expression(target)?;
            for index in indices {
                visitor.expression(index)?;
            }
            walk_handler(visitor, fallback)?;
        }
        ExpressionKind::Panic(body) => {
            visitor.expression(body)?;
        }
        ExpressionKind::Template(parts) => {
            for part in parts {
                if let TemplatePart::Value(value) = part {
                    visitor.expression(value)?;
                }
            }
        }
        ExpressionKind::With { target, fields } => {
            visitor.expression(target)?;
            for field in fields {
                visitor.expression(&field.value)?;
            }
        }
        ExpressionKind::Struct { fields, .. } => {
            for field in fields {
                visitor.expression(&field.value)?;
            }
        }
        ExpressionKind::Field { target, .. } | ExpressionKind::Receiver { target, .. } => {
            visitor.expression(target)?
        }
        ExpressionKind::Closure(closure) => visitor.scope(&closure.function.statements, None)?,
        ExpressionKind::FunctionValue { .. } => {}
        ExpressionKind::Invoke { target, arguments }
        | ExpressionKind::MethodCall {
            target, arguments, ..
        } => {
            visitor.expression(target)?;
            for argument in arguments {
                visitor.expression(argument)?;
            }
        }
        ExpressionKind::Call { arguments, .. } => {
            for argument in arguments {
                visitor.expression(argument)?;
            }
        }
        ExpressionKind::Nil | ExpressionKind::Void | ExpressionKind::Variant { .. } => {}
        ExpressionKind::Block { statements, value } => visitor.scope(statements, Some(value))?,
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            for (condition, value) in branches {
                visitor.expression(condition)?;
                visitor.expression(value)?;
            }
            visitor.expression(otherwise)?;
        }
        ExpressionKind::Match { target, arms } => {
            visitor.expression(target)?;
            for arm in arms {
                walk_pattern(visitor, &arm.pattern)?;
                visitor.expression(&arm.body)?;
            }
        }
        ExpressionKind::MatchType { arms, .. } => {
            for arm in arms {
                visitor.expression(&arm.body)?;
            }
        }
        ExpressionKind::ArithmeticHandler { operand, fallback }
        | ExpressionKind::Cast {
            operand, fallback, ..
        } => {
            visitor.expression(operand)?;
            walk_handler(visitor, fallback)?;
        }
        ExpressionKind::Group(inner)
        | ExpressionKind::Negate(inner)
        | ExpressionKind::New(inner)
        | ExpressionKind::AtomicInit(inner)
        | ExpressionKind::KnobInit(inner)
        | ExpressionKind::Deref(inner)
        | ExpressionKind::CBytes(inner)
        | ExpressionKind::CByteLen(inner)
        | ExpressionKind::Len(inner)
        | ExpressionKind::Not(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner) => visitor.expression(inner)?,
        ExpressionKind::TextAppend { left, right }
        | ExpressionKind::Disjoint(left, right)
        | ExpressionKind::Binary { left, right, .. }
        | ExpressionKind::Logical { left, right, .. } => {
            visitor.expression(left)?;
            visitor.expression(right)?;
        }
        ExpressionKind::Comparison { operands, .. } => {
            for operand in operands {
                visitor.expression(operand)?;
            }
        }
        ExpressionKind::Name(_)
        | ExpressionKind::Integer { .. }
        | ExpressionKind::Float(_)
        | ExpressionKind::Char(_)
        | ExpressionKind::Bool(_)
        | ExpressionKind::Embed { .. } => {}
    }
    Ok(())
}

pub(crate) fn walk_statement<'ast, V: Visitor<'ast> + ?Sized>(
    visitor: &mut V,
    statement: &'ast Statement,
) -> Result<(), Diagnostic> {
    match statement {
        Statement::Let {
            value,
            body,
            otherwise,
            ..
        } => {
            visitor.expression(value)?;
            visitor.scope(body, None)?;
            visitor.scope(otherwise, None)?;
        }
        Statement::BinaryLet(binary) => {
            visitor.expression(&binary.value)?;
            for element in &binary.elements {
                if let crate::ast::BinaryElement::Field { target, format, .. } = element {
                    if let crate::ast::BinaryTarget::Value(value) = target {
                        visitor.expression(value)?;
                    }
                    if let Some(length) = format.as_ref().and_then(|f| f.length.as_ref()) {
                        visitor.expression(length)?;
                    }
                }
            }
            visitor.scope(&binary.body, None)?;
            visitor.scope(&binary.otherwise, None)?;
        }
        Statement::Store { target, value, .. } => {
            visitor.expression(target)?;
            visitor.expression(value)?;
        }
        Statement::ArrayBulkWrite(bulk) => {
            visitor.expression(&bulk.target)?;
            if let crate::ast::BulkSelector::Slice { start, end } = &bulk.selector {
                if let Some(start) = start {
                    visitor.expression(start)?;
                }
                if let Some(end) = end {
                    visitor.expression(end)?;
                }
            }
            visitor.expression(&bulk.value)?;
        }
        Statement::Binding { initializer, .. } => visitor.expression(initializer)?,
        Statement::Assign { value, .. }
        | Statement::Return(value, _)
        | Statement::Fail(value, _)
        | Statement::Recover(value, _)
        | Statement::Expression(value) => visitor.expression(value)?,
        Statement::Log { body, .. } => {
            visitor.expression(body)?;
        }
        Statement::Arena { body, .. }
        | Statement::Block(body)
        | Statement::Trusted(body)
        | Statement::Objection(body)
        | Statement::Defer { body, .. } => visitor.scope(body, None)?,
        Statement::Parallel { spawns, .. } => {
            for spawn in spawns {
                visitor.scope(&spawn.body, None)?;
            }
        }
        Statement::Loop {
            condition, body, ..
        } => {
            if let Some(condition) = condition {
                visitor.expression(condition)?;
            }
            visitor.scope(body, None)?;
        }
        Statement::For(for_stmt) | Statement::ParallelFor { body: for_stmt, .. } => {
            match &for_stmt.target {
                crate::ast::ForTarget::Range { start, end, .. } => {
                    visitor.expression(start)?;
                    visitor.expression(end)?;
                }
                crate::ast::ForTarget::Expression(expr) => visitor.expression(expr)?,
                crate::ast::ForTarget::Type { .. } => {}
            }
            visitor.scope(&for_stmt.body, None)?;
        }
        Statement::If {
            branches,
            otherwise,
        } => {
            for (condition, body) in branches {
                visitor.expression(condition)?;
                visitor.scope(body, None)?;
            }
            if let Some(body) = otherwise {
                visitor.scope(body, None)?;
            }
        }
        Statement::Match { target, arms, .. } => {
            visitor.expression(target)?;
            for arm in arms {
                walk_pattern(visitor, &arm.pattern)?;
                visitor.scope(&arm.body, None)?;
            }
        }
        Statement::MatchType { arms, .. } => {
            for arm in arms {
                visitor.scope(&arm.body, None)?;
            }
        }
        Statement::Break(_) | Statement::Continue(_) | Statement::Ignore(_) => {}
    }
    Ok(())
}

fn walk_pattern<'ast, V: Visitor<'ast> + ?Sized>(
    visitor: &mut V,
    pattern: &'ast MatchPattern,
) -> Result<(), Diagnostic> {
    match pattern {
        MatchPattern::Wildcard => Ok(()),
        MatchPattern::Value(expr) => visitor.expression(expr),
        MatchPattern::Range { start, end, .. } => {
            visitor.expression(start)?;
            visitor.expression(end)
        }
    }
}

pub(crate) fn walk_handler<'ast, V: Visitor<'ast> + ?Sized>(
    visitor: &mut V,
    handler: &'ast Option<FailureHandler>,
) -> Result<(), Diagnostic> {
    match handler {
        Some(FailureHandler::Errors(handler)) => {
            let arms = &handler.arms;
            for arm in arms {
                walk_pattern(visitor, &arm.pattern)?;
                match &arm.body {
                    super::ErrorArmBody::Value(value) => visitor.expression(value)?,
                    super::ErrorArmBody::Statements { body, .. } => visitor.scope(body, None)?,
                }
            }
        }
        Some(
            FailureHandler::Value(value)
            | FailureHandler::Return { value, .. }
            | FailureHandler::Fail {
                value: Some(value), ..
            },
        ) => visitor.expression(value)?,
        _ => {}
    }
    Ok(())
}
