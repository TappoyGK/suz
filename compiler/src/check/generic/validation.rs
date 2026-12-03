//! 汎用数値型の名前を記述できる場所を検査する。通常の名前解決や型変換の判定は関数・式の検査に任せる。
//!
//! 利用元: [`crate::check::functions`]。
//! 主な対象規則: `[num.fn-undeclared]`、`[num.places]`。

use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Expression, ExpressionKind, Location, Program, Statement, Type,
        visit::{self, Visitor},
    },
};

// ここでは汎用型名を記述できる場所だけを検査する。
// 名前・スコープ・制御・変換の意味は通常の検査が担当する。
pub(crate) fn validate(program: &Program) -> Result<(), Diagnostic> {
    let mut failures = crate::check::failures::Failures::default();
    for declaration in &program.bindings {
        if declaration.annotation.is_some_and(Type::generic) {
            failures.record(place_error(
                declaration.location,
                "top-level annotations cannot use int or float; use a concrete type or omit the annotation",
            ));
        }
        Places {
            int: false,
            float: false,
            constant: true,
            failures: &mut failures,
        }
        .expression(&declaration.initializer)?;
    }
    for declaration in &program.structs {
        for field in &declaration.fields {
            if field.ty.leaf().generic() {
                failures.record(place_error(
                    field.location,
                    "struct fields cannot use int or float; use a concrete type",
                ));
            }
        }
    }
    for function in &program.functions {
        let mut places = Places {
            int: function.declares_numeric(Type::GenericInt),
            float: function.declares_numeric(Type::GenericFloat),
            constant: false,
            failures: &mut failures,
        };
        places.scope(&function.statements, None)?;
    }
    failures.finish()
}
fn place_error(location: Location, message: &str) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::diagnostic!("num.places", "{message}"),
    )
}
struct Places<'a> {
    constant: bool,
    int: bool,
    float: bool,
    failures: &'a mut crate::check::failures::Failures,
}
impl Places<'_> {
    fn ty(&self, ty: Type, location: Location, annotation: bool) -> Result<(), Diagnostic> {
        let ty = ty.leaf();
        let declared = match ty {
            Type::GenericInt => self.int,
            Type::GenericFloat => self.float,
            _ => return Ok(()),
        };
        if declared {
            return Ok(());
        }
        if self.int || self.float {
            Err(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "num.fn-undeclared",
                    "{} is not declared in this function's signature",
                    ty.name()
                ),
            ))
        } else {
            Err(place_error(
                location,
                if self.constant {
                    "constant cast targets cannot use int or float; use a concrete type"
                } else if annotation {
                    "local annotations cannot use int or float without declaring them in the function signature; use a concrete type or omit the annotation"
                } else {
                    "cast targets cannot use int or float without declaring them in the function signature; use a concrete type"
                },
            ))
        }
    }
}
impl<'ast> Visitor<'ast> for Places<'_> {
    fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
        if let ExpressionKind::Cast { target, .. } = &expr.kind {
            let result = self.ty(*target, expr.location, false);
            self.failures.accept(result);
        }
        visit::walk_expression(self, expr)
    }
    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
        if let Statement::Binding {
            annotation: Some(ty),
            location,
            ..
        } = statement
        {
            let result = self.ty(*ty, *location, true);
            self.failures.accept(result);
        }
        visit::walk_statement(self, statement)
    }
}
