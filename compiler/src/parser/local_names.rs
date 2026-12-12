//! 式の型や値に依存しない局所宣言の重複・隠蔽を検査する。

use super::ParseFailures;
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        self, Expression, ExpressionKind, Function, Location, Program, Statement,
        visit::{self, Visitor},
    },
};
use std::collections::{BTreeSet, HashMap};

struct Declaration {
    depth: usize,
    parameter: bool,
    location: Location,
}

struct Names<'a, 'ast> {
    failures: &'a ParseFailures,
    /// トップレベルの名前。モジュールごとに、修飾を除いた綴りで持つ（[module.qualified]）。
    globals: HashMap<(Vec<String>, &'ast str), Location>,
    /// `extern` の関数と構造体の名前。書いたファイルの中だけの名前なので、ファイルごとに持つ
    /// （[module.dir-file-local]）。
    externs: HashMap<(usize, &'ast str), Location>,
    /// 検査中の宣言のモジュール。
    module: Vec<String>,
    /// ファイルごとの `use` の参照名と、その位置（[module.use-unique]）。
    uses: HashMap<(usize, &'ast str), Location>,
    /// 検査中の宣言のファイル。
    file: usize,
    locals: HashMap<&'ast str, Declaration>,
    introduced: Vec<&'ast str>,
    depth: usize,
}

pub(super) fn check(program: &Program, failures: &ParseFailures, layout: &crate::modules::Layout) {
    let module_of = |location: Location| {
        layout
            .at(location.line)
            .map(|file| file.module.clone())
            .unwrap_or_default()
    };
    let globals = program
        .functions
        .iter()
        .filter(|f| f.method.is_none())
        .map(|f| (&f.name, f.location))
        .chain(program.bindings.iter().map(|d| (&d.name, d.location)))
        .chain(
            program
                .structs
                .iter()
                .filter(|d| d.external.is_none())
                .map(|d| (&d.name, d.location)),
        )
        .chain(program.enums.iter().map(|d| (&d.name, d.location)))
        .chain(program.ranges.iter().map(|d| (&d.name, d.location)))
        .chain(program.fnshapes.iter().map(|d| (&d.name, d.location)))
        .chain(program.need_groups.iter().map(|d| (&d.name, d.location)))
        .fold(
            HashMap::<(Vec<String>, &str), Location>::new(),
            |mut names, (name, location)| {
                names
                    .entry((module_of(location), crate::modules::local_name(name)))
                    .and_modify(|first| *first = (*first).min(location))
                    .or_insert(location);
                names
            },
        );
    let externs = program
        .externs
        .iter()
        .map(|d| (&d.name, d.location))
        .chain(
            program
                .structs
                .iter()
                .filter(|d| d.external.is_some())
                .map(|d| (&d.name, d.location)),
        )
        .fold(
            HashMap::<(usize, &str), Location>::new(),
            |mut names, (name, location)| {
                names
                    .entry((
                        layout.index(location.line).unwrap_or(0),
                        crate::modules::local_name(name),
                    ))
                    .and_modify(|first| *first = (*first).min(location))
                    .or_insert(location);
                names
            },
        );
    let mut names = Names {
        failures,
        globals,
        externs,
        module: Vec::new(),
        uses: program
            .uses
            .iter()
            .map(|d| {
                (
                    (layout.index(d.location.line).unwrap_or(0), d.name()),
                    d.name_location,
                )
            })
            .collect(),
        file: 0,
        locals: HashMap::new(),
        introduced: Vec::new(),
        depth: 0,
    };
    for function in &program.functions {
        names.module = module_of(function.location);
        names.file = layout.index(function.location.line).unwrap_or(0);
        names
            .function(function, &[])
            .expect("name diagnostics are accumulated");
    }
    for binding in &program.bindings {
        names.module = module_of(binding.location);
        names.file = layout.index(binding.location.line).unwrap_or(0);
        names
            .expression(&binding.initializer)
            .expect("name diagnostics are accumulated");
    }
}

impl<'ast> Names<'_, 'ast> {
    fn axes(&mut self, names: impl IntoIterator<Item = (&'ast str, Location)>) {
        let mut seen = BTreeSet::new();
        for (name, location) in names {
            let duplicate = !seen.insert(name);
            self.declare(
                name,
                location,
                false,
                Some(if duplicate {
                    "decl.duplicate"
                } else {
                    "decl.shadowing"
                }),
            );
        }
    }
    fn declare(
        &mut self,
        name: &'ast str,
        location: Location,
        parameter: bool,
        fixed_rule: Option<&'static str>,
    ) {
        let conflict = if let Some(previous) = self.locals.get(name) {
            let rule = fixed_rule.unwrap_or(if previous.depth != self.depth {
                "decl.shadowing"
            } else if previous.parameter {
                "fn.parameter-scope"
            } else {
                "decl.duplicate"
            });
            Some((rule, previous.location))
        } else {
            self.globals
                .get(&(self.module.clone(), name))
                .or_else(|| self.externs.get(&(self.file, name)))
                .map(|&previous| (fixed_rule.unwrap_or("decl.shadowing"), previous))
        };
        // 局所の名前が、同じファイルの `use` の参照名と同じであってはならない。仮引数は
        // `use` の検査で報告する（[module.use-unique]）。
        if conflict.is_none()
            && !parameter
            && let Some(&at) = self
                .uses
                .get(&(self.file, crate::modules::local_name(name)))
        {
            let mut error = at.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "module.use-unique",
                    "module name '{name}' conflicts with a declaration of the same name; give it an alias with as"
                ),
            );
            error.related.push(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("module.use-unique", "declared here"),
            ));
            self.failures
                .record_ranked(error, super::DeclarationPriority::Duplicate);
        }
        if let Some((rule, previous)) = conflict {
            let mut error = location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(rule, "declaration '{name}' conflicts with an existing name"),
            );
            error.related.push(previous.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(rule, "first declared here"),
            ));
            self.failures
                .record_ranked(error, super::DeclarationPriority::Duplicate);
        } else {
            self.locals.insert(
                name,
                Declaration {
                    depth: self.depth,
                    parameter,
                    location,
                },
            );
            self.introduced.push(name);
        }
    }

    fn body(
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

    fn scoped(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let mark = self.introduced.len();
        self.depth += 1;
        let result = work(self);
        while self.introduced.len() > mark {
            self.locals.remove(&self.introduced.pop().unwrap());
        }
        self.depth -= 1;
        result
    }

    fn function(
        &mut self,
        function: &'ast Function,
        captures: &'ast [ast::Capture],
    ) -> Result<(), Diagnostic> {
        let previous = (
            std::mem::take(&mut self.locals),
            std::mem::take(&mut self.introduced),
            self.depth,
        );
        self.depth = 0;
        for parameter in &function.parameters {
            self.declare(&parameter.name, parameter.location, true, None);
        }
        for capture in captures {
            self.declare(
                &capture.name,
                capture.location,
                !capture.by_reference,
                Some("closure.capture-list"),
            );
            if capture.by_reference
                && let Some(declaration) = self.locals.get_mut(capture.name.as_str())
                && declaration.location == capture.location
            {
                // 参照捕捉は外側の束縛そのもの。本文での再宣言は仮引数重複ではなく隠蔽。
                declaration.depth = usize::MAX;
            }
        }
        let mut dimensions = BTreeSet::new();
        for parameter in &function.parameters {
            for dimension in &parameter.dimensions {
                if dimensions.insert(&dimension.name) {
                    self.declare(
                        &dimension.name,
                        dimension.location,
                        false,
                        Some("decl.duplicate"),
                    );
                }
            }
        }
        let result = self.body(&function.statements, None);
        (self.locals, self.introduced, self.depth) = previous;
        result
    }
}

impl<'ast> Visitor<'ast> for Names<'_, 'ast> {
    fn scope(
        &mut self,
        statements: &'ast [Statement],
        value: Option<&'ast Expression>,
    ) -> Result<(), Diagnostic> {
        self.scoped(|this| this.body(statements, value))
    }

    fn expression(&mut self, expr: &'ast Expression) -> Result<(), Diagnostic> {
        match &expr.kind {
            ExpressionKind::Closure(closure) => self.function(&closure.function, &closure.captures),
            ExpressionKind::ArrayBulkInit { axes, value, .. } => {
                for axis in axes {
                    if let Some(length) = &axis.length {
                        self.expression(length)?;
                    }
                }
                self.scoped(|this| {
                    this.axes(axes.iter().map(|axis| (axis.name.as_str(), axis.location)));
                    this.expression(value)
                })
            }
            ExpressionKind::ArrayReduction(red) => {
                for axis in &red.axes {
                    if let Some(length) = &axis.length {
                        self.expression(length)?;
                    }
                }
                self.scoped(|this| {
                    this.axes(
                        red.axes
                            .iter()
                            .map(|axis| (axis.name.as_str(), axis.location)),
                    );
                    this.expression(&red.value)
                })?;
                visit::walk_handler(self, &red.fallback)
            }
            _ => visit::walk_expression(self, expr),
        }
    }

    fn statement(&mut self, statement: &'ast Statement) -> Result<(), Diagnostic> {
        match statement {
            Statement::ArrayBulkWrite(bulk)
                if matches!(bulk.selector, ast::BulkSelector::Axes(_)) =>
            {
                self.expression(&bulk.target)?;
                let ast::BulkSelector::Axes(axes) = &bulk.selector else {
                    unreachable!()
                };
                self.scoped(|this| {
                    this.axes(
                        axes.iter()
                            .map(|(name, location)| (name.as_str(), *location)),
                    );
                    this.expression(&bulk.value)
                })
            }
            Statement::Binding {
                name,
                location,
                initializer,
                dimensions,
                ..
            } => {
                self.expression(initializer)?;
                self.declare(name, *location, false, None);
                for dimension in dimensions {
                    self.declare(
                        &dimension.name,
                        dimension.location,
                        false,
                        Some("decl.duplicate"),
                    );
                }
                Ok(())
            }
            Statement::Let {
                name,
                location,
                value,
                body,
                otherwise,
            } => {
                self.expression(value)?;
                self.scoped(|this| {
                    this.declare(name, *location, false, Some("decl.shadowing"));
                    this.body(body, None)
                })?;
                self.scope(otherwise, None)
            }
            Statement::BinaryLet(binary) => {
                self.expression(&binary.value)?;
                self.scoped(|this| {
                    // 長さ式と定数は、それより前の束縛だけを見る。
                    for element in &binary.elements {
                        match element {
                            ast::BinaryElement::Field {
                                target,
                                format,
                                location,
                            } => {
                                if let Some(length) =
                                    format.as_ref().and_then(|format| format.length.as_ref())
                                {
                                    this.expression(length)?;
                                }
                                match target {
                                    ast::BinaryTarget::Bind(name) => {
                                        this.declare(name, *location, false, Some("decl.shadowing"))
                                    }
                                    ast::BinaryTarget::Value(value) => this.expression(value)?,
                                    ast::BinaryTarget::Skip => {}
                                }
                            }
                            ast::BinaryElement::Rest {
                                name: Some(name),
                                location,
                            } => this.declare(name, *location, false, Some("decl.shadowing")),
                            ast::BinaryElement::Rest { name: None, .. } => {}
                        }
                    }
                    this.body(&binary.body, None)
                })?;
                self.scope(&binary.otherwise, None)
            }
            Statement::For(for_statement)
            | Statement::ParallelFor {
                body: for_statement,
                ..
            } => {
                match &for_statement.target {
                    ast::ForTarget::Range { start, end, .. } => {
                        self.expression(start)?;
                        self.expression(end)?;
                    }
                    ast::ForTarget::Expression(expr) => self.expression(expr)?,
                    ast::ForTarget::Type { .. } => {}
                }
                self.scoped(|this| {
                    // `_`は名前を束縛しないため、宣言として数えない。
                    if let Some((name, location)) = &for_statement.index
                        && name != "_"
                    {
                        this.declare(name, *location, false, Some("decl.shadowing"));
                    }
                    let duplicate = for_statement
                        .index
                        .as_ref()
                        .is_some_and(|(name, _)| *name == for_statement.name);
                    if for_statement.name != "_" {
                        this.declare(
                            &for_statement.name,
                            for_statement.location,
                            false,
                            Some(if duplicate {
                                "decl.duplicate"
                            } else {
                                "decl.shadowing"
                            }),
                        );
                    }
                    this.body(&for_statement.body, None)
                })
            }
            _ => visit::walk_statement(self, statement),
        }
    }
}
