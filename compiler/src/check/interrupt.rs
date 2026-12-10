//! `interrupt fn`（[interrupt.decl]）の宣言の制約と、入口から到達できる操作の検査
//! （[interrupt.effect]）。入口から呼び出しうる関数・クロージャをすべてたどり、確保・symbolの
//! 生成・出力・再帰・並行・作用契約のない外部関数の呼び出しを拒否する。
//!
//! 間接呼び出しの候補は、呼び出し先の値と同じ関数型（シグネチャ）を持つ、プログラム中で値として
//! 取り出したすべての関数と、作ったすべてのクロージャとする。

use super::ir::{CheckedExpression, CheckedFunction, CheckedStatement, Value};
use super::ir_walk::{self, Visit};
use crate::{
    Diagnostic, ErrorKind,
    ast::{self, Location, Type},
};
use std::collections::{BTreeMap, BTreeSet};

/// 入口から禁止する操作。
#[derive(Clone, Copy)]
enum Effect {
    Allocation,
    Arena,
    Symbol,
    Output,
    Parallel,
    Extern(usize),
}

/// 呼び出しのグラフの節点。関数は id、クロージャは作った順の番号。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Function(usize),
    Closure(usize),
}

#[derive(Default)]
struct Body {
    effects: Vec<(Effect, Location)>,
    calls: Vec<(Call, Location)>,
}

#[derive(Clone, Copy)]
enum Call {
    Direct(Node),
    /// 関数型のシグネチャ id で候補を選ぶ間接呼び出し。
    Indirect(Option<usize>),
}

struct Graph<'a> {
    bodies: BTreeMap<Node, Body>,
    /// シグネチャ id ごとの、値として取り出した関数とクロージャ。
    candidates: BTreeMap<Option<usize>, BTreeSet<Node>>,
    closures: usize,
    externs: &'a [ast::ExternFunction],
    external_base: usize,
}

fn signature(ty: Type) -> Option<usize> {
    match ty {
        Type::Function(id) | Type::StaticFunction(id) => Some(id),
        _ => None,
    }
}

struct Collector<'g, 'a> {
    graph: &'g mut Graph<'a>,
    node: Node,
}

impl Collector<'_, '_> {
    fn body(&mut self) -> &mut Body {
        self.graph.bodies.entry(self.node).or_default()
    }
    fn effect(&mut self, effect: Effect, location: Location) {
        self.body().effects.push((effect, location));
    }
}

/// 構造体の変換が text を作る型か（[text.struct-cast] などの確保）。
fn creates_text(ty: Type) -> bool {
    !matches!(
        ty,
        Type::Integer(_)
            | Type::Float(_)
            | Type::Bool
            | Type::Char
            | Type::Enum(_)
            | Type::Range(_)
            | Type::CInteger(_)
            | Type::Symbol
    )
}

impl Visit for Collector<'_, '_> {
    fn expression(&mut self, expr: &CheckedExpression) -> bool {
        match &expr.value {
            Value::New { location, .. }
            | Value::TextBuffer { location, .. }
            | Value::TextAppend { location, .. } => self.effect(Effect::Allocation, *location),
            Value::Array { metadata, .. } if !expr.ty.is_readonly_array() => {
                if let Some((location, _)) = metadata.origins.first() {
                    self.effect(Effect::Allocation, *location)
                }
            }
            Value::ArrayBulkInit(bulk) => self.effect(Effect::Allocation, bulk.location),
            Value::Intern { location, .. } => self.effect(Effect::Symbol, *location),
            Value::Template {
                location,
                constant: None,
                ..
            } => self.effect(Effect::Symbol, *location),
            Value::CheckedCast { location, .. } | Value::CastReturn { location, .. }
                if creates_text(expr.ty) =>
            {
                self.effect(Effect::Symbol, *location)
            }
            Value::Call { id, location, .. } => {
                if (self.graph.external_base..self.graph.external_base + self.graph.externs.len())
                    .contains(id)
                {
                    let index = id - self.graph.external_base;
                    if self.graph.externs[index].interrupt_safe.is_none() {
                        self.effect(Effect::Extern(index), *location);
                    }
                } else {
                    self.body()
                        .calls
                        .push((Call::Direct(Node::Function(*id)), *location));
                }
            }
            Value::Comparison {
                methods, locations, ..
            } => {
                for (method, location) in methods.iter().zip(locations) {
                    if let Some(id) = method {
                        self.body()
                            .calls
                            .push((Call::Direct(Node::Function(*id)), *location));
                    }
                }
            }
            Value::Invoke {
                target, location, ..
            } => {
                let call = match &target.value {
                    Value::Function { id, .. } => Call::Direct(Node::Function(*id)),
                    _ => Call::Indirect(signature(target.ty)),
                };
                self.body().calls.push((call, *location));
            }
            Value::Function { id, .. } => {
                self.graph
                    .candidates
                    .entry(signature(expr.ty))
                    .or_default()
                    .insert(Node::Function(*id));
            }
            Value::Closure(closure) => {
                // クロージャの本体は、作った場所ではなく呼び出した場所から到達する。
                let node = Node::Closure(self.graph.closures);
                self.graph.closures += 1;
                self.graph
                    .candidates
                    .entry(signature(expr.ty))
                    .or_default()
                    .insert(node);
                self.graph.bodies.entry(node).or_default();
                let mut inner = Collector {
                    graph: self.graph,
                    node,
                };
                ir_walk::walk_statements(&closure.function.statements, &mut inner);
                for capture in &closure.captures {
                    ir_walk::walk_expression(&capture.value, self);
                }
                return false;
            }
            _ => {}
        }
        true
    }
    fn statement(&mut self, statement: &CheckedStatement) -> bool {
        match statement {
            CheckedStatement::Arena { location, .. } => self.effect(Effect::Arena, *location),
            // panic はプロセスを終える経路なので出力を禁止しない。本文の確保は検査する。
            CheckedStatement::Log {
                level: ast::LogLevel::Panic,
                ..
            } => {}
            CheckedStatement::Log { location, .. } => self.effect(Effect::Output, *location),
            CheckedStatement::Ignore(ignore) => self.effect(Effect::Output, ignore.location),
            CheckedStatement::Parallel { location, .. }
            | CheckedStatement::ParallelFor { location, .. } => {
                self.effect(Effect::Parallel, *location)
            }
            _ => {}
        }
        true
    }
}

/// `interrupt fn` の宣言の制約（[interrupt.decl]）。
pub(super) fn declarations(functions: &[ast::Function]) -> Result<(), Diagnostic> {
    for function in functions {
        let Some(interrupt) = function.interrupt else {
            continue;
        };
        let problem = if function.method.is_some() {
            Some("an interrupt fn cannot be a method")
        } else if !function.type_parameters.is_empty() {
            Some("an interrupt fn cannot have type parameters")
        } else if function.name == "main" {
            Some("main cannot be an interrupt fn")
        } else if !function.errors.is_empty() {
            Some("an interrupt fn cannot fail; handle failures inside its body")
        } else {
            None
        };
        if let Some(message) = problem {
            return Err(interrupt.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("interrupt.decl", "{message}"),
            ));
        }
    }
    Ok(())
}

/// 入口から到達できる禁止操作の検査（[interrupt.effect]）。
pub(super) fn check(
    declarations: &[ast::Function],
    functions: &[CheckedFunction],
    externs: &[ast::ExternFunction],
    external_base: usize,
) -> Result<(), Diagnostic> {
    let entries: Vec<(usize, &ast::Function)> = declarations
        .iter()
        .enumerate()
        .filter(|(_, f)| f.interrupt.is_some())
        .collect();
    if entries.is_empty() {
        return Ok(());
    }
    let mut graph = Graph {
        bodies: BTreeMap::new(),
        candidates: BTreeMap::new(),
        closures: 0,
        externs,
        external_base,
    };
    let names: BTreeMap<usize, &str> = functions.iter().map(|f| (f.id, f.name.as_str())).collect();
    for function in functions {
        let node = Node::Function(function.id);
        graph.bodies.entry(node).or_default();
        let mut collector = Collector {
            graph: &mut graph,
            node,
        };
        ir_walk::walk_statements(&function.statements, &mut collector);
    }
    for (id, declaration) in entries {
        let mut search = Search {
            graph: &graph,
            names: &names,
            stack: Vec::new(),
            on_stack: BTreeSet::new(),
            done: BTreeSet::new(),
        };
        if let Some((what, location, path)) = search.visit(Node::Function(id)) {
            let mut error = declaration.interrupt.unwrap().error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "interrupt.effect",
                    "interrupt fn '{}' can reach {what}",
                    declaration.name
                ),
            );
            error.related.push(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("interrupt.effect", "{what} here"),
            ));
            for (name, site) in path {
                error.related.push(site.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("interrupt.effect", "{name} is called here"),
                ));
            }
            return Err(error);
        }
    }
    Ok(())
}

struct Search<'g, 'a> {
    graph: &'g Graph<'a>,
    names: &'g BTreeMap<usize, &'g str>,
    stack: Vec<(String, Location)>,
    on_stack: BTreeSet<Node>,
    done: BTreeSet<Node>,
}

type Found = (String, Location, Vec<(String, Location)>);

impl Search<'_, '_> {
    fn name(&self, node: Node) -> String {
        match node {
            Node::Function(id) => {
                format!("'{}'", self.names.get(&id).copied().unwrap_or("function"))
            }
            Node::Closure(_) => "a closure".to_owned(),
        }
    }

    fn describe(&self, effect: Effect) -> String {
        match effect {
            Effect::Allocation => "an allocation".to_owned(),
            Effect::Arena => "an arena block".to_owned(),
            Effect::Symbol => "symbol creation".to_owned(),
            Effect::Output => "log output".to_owned(),
            Effect::Parallel => "parallel execution".to_owned(),
            Effect::Extern(index) => format!(
                "extern function '{}' without @interrupt_safe",
                self.graph.externs[index].name
            ),
        }
    }

    fn visit(&mut self, node: Node) -> Option<Found> {
        if self.done.contains(&node) {
            return None;
        }
        self.on_stack.insert(node);
        let body = &self.graph.bodies[&node];
        if let Some((effect, location)) = body.effects.first() {
            return Some((self.describe(*effect), *location, self.stack.clone()));
        }
        for (call, location) in &body.calls {
            let targets: Vec<Node> = match call {
                Call::Direct(target) => vec![*target],
                Call::Indirect(signature) => self
                    .graph
                    .candidates
                    .get(signature)
                    .map(|nodes| nodes.iter().copied().collect())
                    .unwrap_or_default(),
            };
            for target in targets {
                if !self.graph.bodies.contains_key(&target) {
                    continue;
                }
                if self.on_stack.contains(&target) {
                    return Some((
                        format!("a recursive call of {}", self.name(target)),
                        *location,
                        self.stack.clone(),
                    ));
                }
                self.stack.push((self.name(target), *location));
                if let Some(found) = self.visit(target) {
                    return Some(found);
                }
                self.stack.pop();
            }
        }
        self.on_stack.remove(&node);
        self.done.insert(node);
        None
    }
}
