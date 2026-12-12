//! 定数評価で確定した値域制限型の上下限をAST内のすべての型表現へ反映する。
//!
//! 利用元: [`crate::ast`]。
use super::*;

impl Program {
    /// 定数評価で確定した値域制限型の上下限を、AST内のすべての型表現へ反映する。
    pub fn patch_ranges(&mut self, ranges: &[RangeDeclaration]) {
        self.ranges = ranges.to_vec();
        self.arrays.patch_ranges(ranges);
        for app in &mut self.applications {
            for arg in &mut app.arguments {
                arg.patch_ranges(ranges);
            }
        }
        for ft in &mut self.function_types {
            for p in &mut ft.parameters {
                p.patch_ranges(ranges);
            }
            ft.result.patch_ranges(ranges);
        }
        for s in &mut self.structs {
            for f in &mut s.fields {
                f.ty.patch_ranges(ranges);
            }
        }
        for b in &mut self.bindings {
            if let Some(ty) = &mut b.annotation {
                ty.patch_ranges(ranges);
            }
            patch_expr(&mut b.initializer, ranges);
        }
        for f in &mut self.functions {
            if let Some(m) = &mut f.method {
                m.owner.patch_ranges(ranges);
            }
            for p in &mut f.parameters {
                p.ty.patch_ranges(ranges);
            }
            f.result.patch_ranges(ranges);
            for c in &mut f.contracts {
                patch_expr(&mut c.condition, ranges);
            }
            patch_statements(&mut f.statements, ranges);
        }
        for e in &mut self.typeofs {
            patch_expr(e, ranges);
        }
        for e in &mut self.externs {
            for p in &mut e.parameters {
                p.ty.patch_ranges(ranges);
            }
            e.result.patch_ranges(ranges);
        }
    }
}

fn patch_statements(statements: &mut [Statement], ranges: &[RangeDeclaration]) {
    for stmt in statements {
        match stmt {
            Statement::Arena { body, .. }
            | Statement::Block(body)
            | Statement::Trusted(body)
            | Statement::Objection(body)
            | Statement::Defer { body, .. } => {
                patch_statements(body, ranges);
            }
            Statement::Parallel { spawns, .. } => {
                for spawn in spawns {
                    patch_statements(&mut spawn.body, ranges);
                }
            }
            Statement::Let {
                value,
                body,
                otherwise,
                ..
            } => {
                patch_expr(value, ranges);
                patch_statements(body, ranges);
                patch_statements(otherwise, ranges);
            }
            Statement::BinaryLet(binary) => {
                patch_expr(&mut binary.value, ranges);
                for element in &mut binary.elements {
                    if let crate::ast::BinaryElement::Field { target, format, .. } = element {
                        if let crate::ast::BinaryTarget::Value(value) = target {
                            patch_expr(value, ranges);
                        }
                        if let Some(length) = format.as_mut().and_then(|f| f.length.as_mut()) {
                            patch_expr(length, ranges);
                        }
                    }
                }
                patch_statements(&mut binary.body, ranges);
                patch_statements(&mut binary.otherwise, ranges);
            }
            Statement::Store { target, value, .. } => {
                patch_expr(target, ranges);
                patch_expr(value, ranges);
            }
            Statement::ArrayBulkWrite(write) => {
                patch_expr(&mut write.target, ranges);
                if let BulkSelector::Slice { start, end } = &mut write.selector {
                    if let Some(s) = start {
                        patch_expr(s, ranges);
                    }
                    if let Some(e) = end {
                        patch_expr(e, ranges);
                    }
                }
                patch_expr(&mut write.value, ranges);
            }
            Statement::Log { body, .. } => {
                patch_expr(body, ranges);
            }
            Statement::Expression(expr)
            | Statement::Return(expr, _)
            | Statement::Fail(expr, _)
            | Statement::Recover(expr, _) => patch_expr(expr, ranges),
            Statement::Match { target, arms, .. } => {
                patch_expr(target, ranges);
                for arm in arms {
                    patch_pattern(&mut arm.pattern, ranges);
                    patch_statements(&mut arm.body, ranges);
                }
            }
            Statement::MatchType { subject, arms, .. } => {
                subject.patch_ranges(ranges);
                for arm in arms {
                    if let Some(pattern) = &mut arm.pattern {
                        pattern.patch_ranges(ranges);
                    }
                    patch_statements(&mut arm.body, ranges);
                }
            }
            Statement::For(for_stmt) | Statement::ParallelFor { body: for_stmt, .. } => {
                match &mut for_stmt.target {
                    ForTarget::Range { start, end, .. } => {
                        patch_expr(start, ranges);
                        patch_expr(end, ranges);
                    }
                    ForTarget::Expression(expr) => patch_expr(expr, ranges),
                    ForTarget::Type { .. } => {}
                }
                patch_statements(&mut for_stmt.body, ranges);
            }
            Statement::Loop {
                condition, body, ..
            } => {
                if let Some(c) = condition {
                    patch_expr(c, ranges);
                }
                patch_statements(body, ranges);
            }
            Statement::If {
                branches,
                otherwise,
            } => {
                for (cond, body) in branches {
                    patch_expr(cond, ranges);
                    patch_statements(body, ranges);
                }
                if let Some(body) = otherwise {
                    patch_statements(body, ranges);
                }
            }
            Statement::Binding {
                annotation,
                initializer,
                ..
            } => {
                if let Some(ty) = annotation {
                    ty.patch_ranges(ranges);
                }
                patch_expr(initializer, ranges);
            }
            Statement::Assign { value, .. } => patch_expr(value, ranges),
            Statement::Break(_) | Statement::Continue(_) | Statement::Ignore(_) => {}
        }
    }
}

fn patch_pattern(pattern: &mut MatchPattern, ranges: &[RangeDeclaration]) {
    match pattern {
        MatchPattern::Wildcard => {}
        MatchPattern::Value(p) => patch_expr(p, ranges),
        MatchPattern::Range { start, end, .. } => {
            patch_expr(start, ranges);
            patch_expr(end, ranges);
        }
    }
}

fn patch_handler(handler: &mut Option<FailureHandler>, ranges: &[RangeDeclaration]) {
    let Some(handler) = handler else {
        return;
    };
    match handler {
        FailureHandler::Value(expr) => patch_expr(expr, ranges),
        FailureHandler::Return { value, .. } => patch_expr(value, ranges),
        FailureHandler::Fail { value, .. } => {
            if let Some(v) = value {
                patch_expr(v, ranges);
            }
        }
        FailureHandler::Errors(err) => {
            for arm in &mut err.arms {
                match &mut arm.body {
                    ErrorArmBody::Value(v) => patch_expr(v, ranges),
                    ErrorArmBody::Statements { body, .. } => patch_statements(body, ranges),
                }
            }
        }
        FailureHandler::Ignore(_) => {}
    }
}

fn patch_expr(expr: &mut Expression, ranges: &[RangeDeclaration]) {
    match &mut expr.kind {
        ExpressionKind::ArrayInit {
            values,
            lengths,
            key_groups,
            ..
        } => {
            for v in values.iter_mut().chain(lengths.iter_mut()) {
                patch_expr(v, ranges);
            }
            for group in key_groups.iter_mut().flatten() {
                for keys in group {
                    for k in keys {
                        patch_expr(k, ranges);
                    }
                }
            }
        }
        ExpressionKind::ArrayBulkInit { axes, value, .. } => {
            for axis in axes {
                if let Some(len) = &mut axis.length {
                    patch_expr(len, ranges);
                }
            }
            patch_expr(value, ranges);
        }
        ExpressionKind::ArrayReduction(red) => {
            for axis in &mut red.axes {
                if let Some(len) = &mut axis.length {
                    patch_expr(len, ranges);
                }
            }
            patch_expr(&mut red.value, ranges);
            patch_handler(&mut red.fallback, ranges);
        }
        ExpressionKind::TextBuffer { capacity, value } => {
            if let Some(c) = capacity {
                patch_expr(c, ranges);
            }
            patch_expr(value, ranges);
        }
        ExpressionKind::New(inner)
        | ExpressionKind::AtomicInit(inner)
        | ExpressionKind::KnobInit(inner)
        | ExpressionKind::Deref(inner)
        | ExpressionKind::Field { target: inner, .. }
        | ExpressionKind::Receiver { target: inner, .. }
        | ExpressionKind::CBytes(inner)
        | ExpressionKind::CByteLen(inner)
        | ExpressionKind::Len(inner)
        | ExpressionKind::Negate(inner)
        | ExpressionKind::BitNot(inner)
        | ExpressionKind::WrapNegate(inner)
        | ExpressionKind::SaturatingNegate(inner)
        | ExpressionKind::Not(inner)
        | ExpressionKind::Group(inner) => patch_expr(inner, ranges),
        ExpressionKind::Closure(closure) => {
            for p in &mut closure.function.parameters {
                p.ty.patch_ranges(ranges);
            }
            closure.function.result.patch_ranges(ranges);
            patch_statements(&mut closure.function.statements, ranges);
        }
        ExpressionKind::FunctionValue { type_arguments, .. } => {
            for t in type_arguments {
                t.patch_ranges(ranges);
            }
        }
        ExpressionKind::Invoke { target, arguments }
        | ExpressionKind::MethodCall {
            target, arguments, ..
        } => {
            patch_expr(target, ranges);
            for a in arguments {
                patch_expr(a, ranges);
            }
        }
        ExpressionKind::Slice {
            target,
            start,
            end,
            fallback,
            ..
        } => {
            patch_expr(target, ranges);
            if let Some(s) = start {
                patch_expr(s, ranges);
            }
            if let Some(e) = end {
                patch_expr(e, ranges);
            }
            patch_handler(fallback, ranges);
        }
        ExpressionKind::MultiIndex {
            target,
            indices,
            fallback,
            ..
        } => {
            patch_expr(target, ranges);
            for index in indices {
                patch_expr(index, ranges);
            }
            patch_handler(fallback, ranges);
        }
        ExpressionKind::Panic(body) => {
            patch_expr(body, ranges);
        }
        ExpressionKind::Template(parts) => {
            for part in parts {
                if let TemplatePart::Value(v) = part {
                    patch_expr(v, ranges);
                }
            }
        }
        ExpressionKind::Struct { ty, fields } => {
            ty.patch_ranges(ranges);
            for f in fields {
                patch_expr(&mut f.value, ranges);
            }
        }
        ExpressionKind::With { target, fields } => {
            patch_expr(target, ranges);
            for f in fields {
                patch_expr(&mut f.value, ranges);
            }
        }
        ExpressionKind::Call {
            type_arguments,
            arguments,
            ..
        } => {
            for t in type_arguments {
                t.patch_ranges(ranges);
            }
            for a in arguments {
                patch_expr(a, ranges);
            }
        }
        ExpressionKind::Block { statements, value } => {
            patch_statements(statements, ranges);
            patch_expr(value, ranges);
        }
        ExpressionKind::Match { target, arms } => {
            patch_expr(target, ranges);
            for arm in arms {
                patch_pattern(&mut arm.pattern, ranges);
                patch_expr(&mut arm.body, ranges);
            }
        }
        ExpressionKind::MatchType { subject, arms } => {
            subject.patch_ranges(ranges);
            for arm in arms {
                if let Some(pattern) = &mut arm.pattern {
                    pattern.patch_ranges(ranges);
                }
                patch_expr(&mut arm.body, ranges);
            }
        }
        ExpressionKind::ArithmeticHandler { operand, fallback } => {
            patch_expr(operand, ranges);
            patch_handler(fallback, ranges);
        }
        ExpressionKind::Cast {
            operand,
            target,
            fallback,
            ..
        } => {
            patch_expr(operand, ranges);
            target.patch_ranges(ranges);
            patch_handler(fallback, ranges);
        }
        ExpressionKind::If {
            branches,
            otherwise,
        } => {
            for (c, v) in branches {
                patch_expr(c, ranges);
                patch_expr(v, ranges);
            }
            patch_expr(otherwise, ranges);
        }
        ExpressionKind::Binary { left, right, .. }
        | ExpressionKind::Logical { left, right, .. }
        | ExpressionKind::Disjoint(left, right)
        | ExpressionKind::TextAppend { left, right } => {
            patch_expr(left, ranges);
            patch_expr(right, ranges);
        }
        ExpressionKind::Comparison { operands, .. } => {
            for o in operands {
                patch_expr(o, ranges);
            }
        }
        ExpressionKind::Nil
        | ExpressionKind::Char(_)
        | ExpressionKind::Variant { .. }
        | ExpressionKind::Void
        | ExpressionKind::Float(_)
        | ExpressionKind::Integer { .. }
        | ExpressionKind::Bool(_)
        | ExpressionKind::Embed { .. }
        | ExpressionKind::Name(_) => {}
    }
}
