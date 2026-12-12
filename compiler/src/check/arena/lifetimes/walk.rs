//! 寿命解析グラフを構築するための式・文走査を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[arena.lifetime]`、`[array.lifetime]`。
use super::*;

impl Analysis {
    fn place(&mut self, value: &CheckedExpression, region: usize, arena: Option<usize>) -> Place {
        match &value.value {
            Value::Local(id) => Place::Direct(self.locals[id]),
            Value::Field { target, index } => {
                let p = self.place(target, region, arena);
                self.at(p, &[*index])
            }
            Value::Deref(pointer) => {
                let p = self.expr(pointer, region, arena);
                Place::Indirect(p[&vec![]], vec![])
            }
            _ => unreachable!("checked writable place"),
        }
    }
    pub(super) fn expr(
        &mut self,
        value: &CheckedExpression,
        region: usize,
        arena: Option<usize>,
    ) -> Shape {
        match &value.value {
            Value::Array {
                values, lengths, ..
            } => {
                for length in lengths {
                    self.expr(length, region, arena);
                }
                if let Type::ArrayRef {
                    id, mutable: false, ..
                } = value.ty
                {
                    let cell = self.permanent_cell(Type::Array(id));
                    for initial in values {
                        let shape = self.expr(initial, region, arena);
                        self.write(Place::Direct(cell), shape, self.regions[0].end);
                    }
                    let node = self.node();
                    self.targets[node].insert(Reference::object(cell));
                    return BTreeMap::from([(vec![], node)]);
                }
                let result = self.shape(value.ty);
                for initial in values {
                    let shape = self.expr(initial, region, arena);
                    self.join(&result, shape);
                }
                result
            }
            Value::ArrayBulkInit(bulk) => self.array_bulk_init(value.ty, bulk, region, arena),
            Value::ArrayReduction(red) => self.array_reduction(value.ty, red, region, arena),
            Value::ArrayElement { target, indices } => {
                let result = self.expr(target, region, arena);
                for (index, _, _) in indices {
                    self.expr(index, region, arena);
                }
                result
            }
            Value::ArrayView {
                target,
                start,
                end,
                handler,
                ..
            } => {
                let result = self.expr(target, region, arena);
                for v in [start, end].into_iter().flatten() {
                    self.expr(v, region, arena);
                }
                let mut alternatives = vec![result];
                if let Some(handler) = handler {
                    match handler {
                        CheckedHandler::Value(v) => alternatives.push(self.expr(v, region, arena)),
                        CheckedHandler::Return { value, .. } => {
                            self.expr(value, region, arena);
                        }
                    }
                }
                self.alternatives(value.ty, alternatives)
            }
            Value::SoaColumn { target, .. } => {
                let result = self.expr(target, region, arena);
                self.alternatives(value.ty, vec![result])
            }
            Value::ArrayRead { address, handler } => {
                let p = self.expr(address, region, arena);
                let read = self.read(value.ty, Place::Indirect(p[&vec![]], vec![]));
                let mut alternatives = vec![read];
                if let Some(handler) = handler {
                    match handler {
                        CheckedHandler::Value(v) => alternatives.push(self.expr(v, region, arena)),
                        CheckedHandler::Return { value, .. } => {
                            self.expr(value, region, arena);
                        }
                    }
                }
                self.alternatives(value.ty, alternatives)
            }
            Value::Nil => self.shape(value.ty),
            // 最外側の暗黙変換は実体と、保存直前の非nilの証明を変えない。
            Value::Cast(inner) if super::reference_target(value.ty).is_some() => {
                self.expr(inner, region, arena)
            }
            // 照合で束縛する切り出しは、対象と同じ配列を指す。
            Value::BinaryView(inner) => self.expr(inner, region, arena),
            Value::TextAppend {
                left,
                right,
                location,
            } => {
                let source = self.expr(left, region, arena);
                self.local_append_requirements
                    .insert(*location, (source[&vec![]], arena.expect("current arena")));
                self.append_requirements.push((
                    source[&vec![]],
                    arena.expect("current arena"),
                    *location,
                ));
                self.expr(right, region, arena);
                let allocated = self.text_allocations(Type::Text, arena, *location);
                self.alternatives(Type::Text, vec![source, allocated])
            }
            Value::TextBuffer {
                capacity,
                value,
                location,
            } => {
                if let Some(capacity) = capacity {
                    self.expr(capacity, region, arena);
                }
                self.expr(value, region, arena);
                self.text_allocations(Type::Text, arena, *location)
            }
            Value::New {
                value: initial,
                location,
            } => {
                let ty = initial.ty;
                let initial = self.expr(initial, region, arena);
                let cell = self.allocation(arena, *location, ty);
                self.write(Place::Direct(cell), initial, *location);
                let n = self.node();
                self.targets[n].insert(Reference::object(cell));
                self.nonnil_values.insert(n);
                BTreeMap::from([(vec![], n)])
            }
            Value::Local(id) => {
                if contains_references(value.ty, &self.structs) {
                    let cell = self.locals[id];
                    self.read(value.ty, Place::Direct(cell))
                } else {
                    Shape::new()
                }
            }
            Value::Deref(pointer) => {
                let p = self.expr(pointer, region, arena);
                self.read(value.ty, Place::Indirect(p[&vec![]], vec![]))
            }
            Value::Field { target, index } => self
                .expr(target, region, arena)
                .into_iter()
                .filter_map(|(path, n)| {
                    (path.first() == Some(index)).then(|| (path[1..].to_vec(), n))
                })
                .collect(),
            Value::Struct { fields } => {
                let mut result = Shape::new();
                for (index, field) in fields {
                    for (mut path, n) in self.expr(field, region, arena) {
                        path.insert(0, *index);
                        result.insert(path, n);
                    }
                }
                let typed = self.shape(value.ty);
                self.join(&typed, result);
                typed
            }
            Value::With { target, fields } => {
                let mut result = self.expr(target, region, arena);
                for (index, field) in fields {
                    result.retain(|p, _| p.first() != Some(index));
                    for (mut path, n) in self.expr(field, region, arena) {
                        path.insert(0, *index);
                        result.insert(path, n);
                    }
                }
                let typed = self.shape(value.ty);
                self.join(&typed, result);
                typed
            }
            Value::Block {
                statements, value, ..
            } => {
                let locals = self.locals.enter();
                let inner = self.region(region, self.regions[region].end);
                self.statements(statements, inner, arena);
                let value = self.expr(value, inner, arena);
                self.locals.leave(locals);
                value
            }
            Value::If {
                branches,
                otherwise,
            } => {
                let mut alternatives = Vec::new();
                for (condition, branch) in branches {
                    self.expr(condition, region, arena);
                    alternatives.push(self.expr(branch, region, arena));
                }
                alternatives.push(self.expr(otherwise, region, arena));
                self.alternatives(value.ty, alternatives)
            }
            Value::Match { target, arms, .. } => {
                self.expr(target, region, arena);
                let mut alternatives = Vec::new();
                for (pattern, arm) in arms {
                    match pattern {
                        crate::check::ir::CheckedMatchPattern::Wildcard => {}
                        crate::check::ir::CheckedMatchPattern::Value(p) => {
                            self.expr(p, region, arena);
                        }
                        crate::check::ir::CheckedMatchPattern::Range { start, end, .. } => {
                            self.expr(start, region, arena);
                            self.expr(end, region, arena);
                        }
                    }
                    alternatives.push(self.expr(arm, region, arena));
                }
                self.alternatives(value.ty, alternatives)
            }
            Value::Call {
                arguments,
                location,
                id,
            } => {
                let shapes: Vec<_> = arguments
                    .iter()
                    .map(|argument| (argument.ty, self.expr(argument, region, arena)))
                    .collect();
                let receiver = if let Some(CheckedExpression {
                    value:
                        Value::Receiver {
                            target,
                            mutable: true,
                        },
                    ..
                }) = arguments.first()
                {
                    Some(self.place(target, region, arena))
                } else {
                    None
                };
                let result = self.shape(value.ty);
                let captures = arguments
                    .iter()
                    .enumerate()
                    .filter_map(|(i, arg)| match &arg.value {
                        Value::Receiver {
                            target,
                            mutable: true,
                        } => Some((i, self.place(target, region, arena))),
                        _ => None,
                    })
                    .collect();
                self.direct_calls.push(summaries::Call {
                    id: *id,
                    arguments: shapes
                        .into_iter()
                        .map(|(ty, shape)| (ty, shape.into_iter().collect()))
                        .collect(),
                    result: result
                        .iter()
                        .map(|(path, &node)| (path.clone(), node))
                        .collect(),
                    receiver,
                    captures,
                    region: arena.expect("checked arena call"),
                    location: *location,
                    loop_region: self.active_loop,
                    indirect: self.candidate_notes.contains_key(&(*id, *location)),
                    notes: self
                        .candidate_notes
                        .get(&(*id, *location))
                        .cloned()
                        .unwrap_or_default(),
                });
                result
            }
            Value::Invoke {
                target, arguments, ..
            } => {
                self.expr(target, region, arena);
                for argument in arguments {
                    self.expr(argument, region, arena);
                }
                Shape::new() // 関数値は通常関数の借用契約だけを持つ。
            }
            Value::HandledCall { call, handler } => {
                let result = self.expr(call, region, arena);
                let alternative = self.handler(handler, call.ty, region, arena);
                self.join(&result, alternative);
                result
            }
            Value::Panic { parts, .. } => {
                for p in parts {
                    if let crate::ast::TemplatePart::Value(v) = p {
                        self.expr(v, region, arena);
                    }
                }
                Shape::new()
            }
            Value::CastReturn {
                location: cast_location,
                return_location: location,
                operand,
                return_value,
                ..
            } => {
                self.expr(operand, region, arena);
                let returned = self.expr(return_value, region, arena);
                self.return_value(return_value.ty, returned, *location);
                if c_data_operand(operand) {
                    self.c_borrow(value.ty, region, *cast_location, single_c_data(operand))
                } else {
                    self.text_allocations(value.ty, arena, *cast_location)
                }
            }
            Value::Closure(closure) => {
                // 本体は呼び出し文脈ごとに別の要約へ移した。ここでは捕捉値の評価だけを行う。
                for capture in &closure.captures {
                    self.expr(&capture.value, region, arena);
                }
                Shape::new()
            }
            Value::Receiver { target, .. } => self.expr(target, region, arena),
            // 範囲やC向けの表現が変わっても、本文の由来と利用期間は同じ。
            // 配列の先頭ポインタは、配列の実体の由来と利用期間を引き継ぐ。
            Value::ArrayData(v) => {
                let source = self.expr(v, region, arena);
                self.alternatives(value.ty, vec![source])
            }
            Value::CBytes(v) | Value::TextView(v) => {
                let source = self.expr(v, region, arena);
                if v.ty == Type::Symbol {
                    self.permanent_text(value.ty)
                } else {
                    self.alternatives(value.ty, vec![source])
                }
            }
            Value::BinaryMatch(binary) => {
                for element in &binary.elements {
                    if let crate::check::ir::BinaryRead::Slice(length) = &element.read {
                        self.expr(length, region, arena);
                    }
                }
                Shape::new()
            }
            Value::CArray { pointer, length } => {
                self.expr(pointer, region, arena);
                self.expr(length, region, arena);
                Shape::new()
            }
            Value::Cast(v)
            | Value::NonNil(v)
            | Value::CByteLen { operand: v, .. }
            | Value::FunctionBorrow(v)
            | Value::ArrayLength { target: v, .. }
            | Value::Len(v)
            | Value::Negate(v)
            | Value::Truncate(v)
            | Value::SaturatingCast(v)
            | Value::BitNot(v)
            | Value::WrapNegate(v)
            | Value::SaturatingNegate(v)
            | Value::Not(v)
            | Value::Intern { operand: v, .. } => {
                self.expr(v, region, arena);
                Shape::new()
            }
            Value::CheckedCast {
                operand,
                fallback,
                constant_struct,
                location,
                ..
            } => {
                self.expr(operand, region, arena);
                let fallback = self.expr(fallback, region, arena);
                // 解析成功時の文字列は生成元とは独立する。代替値は元の由来を保つ。
                let success = if c_data_operand(operand) {
                    self.c_borrow(value.ty, region, *location, single_c_data(operand))
                } else if let Some(constant) = constant_struct {
                    self.expr(constant, region, arena)
                } else {
                    self.text_allocations(value.ty, arena, *location)
                };
                self.alternatives(value.ty, vec![success, fallback])
            }
            // 原子セルの値は参照を含まないスカラなので、由来を運ばない。
            Value::Atomic { target, value, .. } => {
                self.expr(target, region, arena);
                if let Some(value) = value {
                    self.expr(value, region, arena);
                }
                Shape::new()
            }
            Value::ArrayDimensionGuard { left, right, .. }
            | Value::Binary { left, right, .. }
            | Value::Disjoint { left, right }
            | Value::Logical { left, right, .. } => {
                self.expr(left, region, arena);
                self.expr(right, region, arena);
                Shape::new()
            }
            Value::Comparison {
                operands,
                methods,
                locations,
                ..
            } => {
                let values: Vec<_> = operands
                    .iter()
                    .map(|operand| {
                        (
                            operand.ty,
                            self.expr(operand, region, arena).into_iter().collect(),
                        )
                    })
                    .collect();
                for (index, method) in methods.iter().enumerate() {
                    if let Some(id) = method {
                        self.direct_calls.push(summaries::Call {
                            id: *id,
                            arguments: vec![values[index].clone(), values[index + 1].clone()],
                            result: Vec::new(),
                            receiver: None,
                            captures: BTreeMap::new(),
                            region: arena.expect("functions have a current arena"),
                            location: locations[index],
                            notes: BTreeSet::new(),
                            indirect: false,
                            loop_region: self.active_loop,
                        });
                    }
                }
                Shape::new()
            }
            Value::Template { parts, .. } => {
                for part in parts {
                    if let crate::ast::TemplatePart::Value(v) = part {
                        self.expr(v, region, arena);
                    }
                }
                self.permanent_text(value.ty)
            }
            Value::Slice {
                target,
                start,
                end,
                handler,
                index,
            } => {
                let source = self.expr(target, region, arena);
                for v in [start, end].into_iter().flatten() {
                    self.expr(v, region, arena);
                }
                let mut alternatives = if *index { vec![] } else { vec![source] };
                match handler {
                    Some(CheckedHandler::Value(v)) => {
                        alternatives.push(self.expr(v, region, arena))
                    }
                    Some(CheckedHandler::Return { value, location }) => {
                        let returned = self.expr(value, region, arena);
                        self.return_value(value.ty, returned, *location);
                    }
                    None => {}
                }
                self.alternatives(value.ty, alternatives)
            }
            Value::IntegerArithmetic { handler, .. } => {
                value.value.visit_constant_children(&mut |child| {
                    self.expr(child, region, arena);
                });
                self.checked_handler(handler.as_ref(), region, arena);
                Shape::new()
            }
            Value::Exact(_) => {
                value.value.visit_constant_children(&mut |child| {
                    self.expr(child, region, arena);
                });
                Shape::new()
            }
            Value::Text { .. } | Value::Embed { text: true, .. } => self.permanent_text(value.ty),
            // 埋め込んだバイト列は、プログラム終了まで存在する静的な領域を指す。
            Value::Embed { .. } => {
                let Type::ArrayRef { id, .. } = value.ty else {
                    unreachable!("embedded bytes are an array reference")
                };
                let cell = self.permanent_cell(Type::Array(id));
                let node = self.node();
                self.targets[node].insert(Reference::object(cell));
                BTreeMap::from([(vec![], node)])
            }
            Value::CIntegerLiteral { .. }
            | Value::GenericNumericLiteral { .. }
            | Value::Integer { .. }
            | Value::Float(_)
            | Value::Function { .. }
            | Value::Bool(_)
            | Value::Void => Shape::new(),
        }
    }
    fn checked_handler(
        &mut self,
        handler: Option<&CheckedHandler>,
        region: usize,
        arena: Option<usize>,
    ) {
        match handler {
            None => {}
            Some(CheckedHandler::Value(v)) => {
                self.expr(v, region, arena);
            }
            Some(CheckedHandler::Return { value, location }) => {
                let returned = self.expr(value, region, arena);
                self.return_value(value.ty, returned, *location);
            }
        }
    }
    fn call_location(call: &CheckedExpression) -> Location {
        match &call.value {
            Value::Call { location, .. } | Value::Invoke { location, .. } => *location,
            Value::If { otherwise, .. } => Self::call_location(otherwise),
            _ => unreachable!("checked call handler"),
        }
    }
    fn handler(
        &mut self,
        handler: &crate::check::ir::CallHandler,
        ty: Type,
        region: usize,
        arena: Option<usize>,
    ) -> Shape {
        use crate::check::ir::CallHandler;
        match handler {
            CallHandler::Branches(arms) => {
                let result = self.shape(ty);
                let saved = self.recovery.replace(result.clone());
                for (_, body) in arms {
                    self.block(body, region, arena);
                }
                self.recovery = saved;
                result
            }
            CallHandler::Value(v) => self.expr(v, region, arena),
            CallHandler::Return { value: v, location } => {
                let value = self.expr(v, region, arena);
                self.return_value(v.ty, value, *location);
                Shape::new()
            }
            CallHandler::Fail(Some(v)) => {
                self.expr(v, region, arena);
                Shape::new()
            }
            CallHandler::Fail(None) | CallHandler::Ignore(_) => Shape::new(),
        }
    }
    fn block(&mut self, body: &[CheckedStatement], region: usize, arena: Option<usize>) {
        let locals = self.locals.enter();
        let inner = self.region(region, self.regions[region].end);
        self.statements(body, inner, arena);
        self.locals.leave(locals);
    }
    pub(super) fn statements(
        &mut self,
        statements: &[CheckedStatement],
        region: usize,
        arena: Option<usize>,
    ) {
        for statement in statements {
            match statement {
                CheckedStatement::Arena {
                    body,
                    end,
                    location,
                } => {
                    let locals = self.locals.enter();
                    let inner = self.region(region, *end);
                    self.regions[inner].start = Some(*location);
                    self.regions[inner].arena = true;
                    let active_loop = self.active_loop.take();
                    self.statements(body, inner, Some(inner));
                    self.active_loop = active_loop;
                    self.locals.leave(locals);
                }
                CheckedStatement::Binding {
                    id,
                    initializer,
                    location,
                    ty,
                    ..
                } => {
                    let value = self.expr(initializer, region, arena);
                    let cell = self.cell(region, *location, *ty);
                    self.locals.insert(*id, cell);
                    self.write(Place::Direct(cell), value, *location);
                }
                CheckedStatement::Assign {
                    id,
                    fields,
                    value,
                    location,
                    ..
                } => {
                    let value = self.expr(value, region, arena);
                    if !value.is_empty() {
                        let target = self.project(self.locals[id], fields);
                        self.write(Place::Direct(target), value, *location);
                    }
                }
                CheckedStatement::Store {
                    target,
                    id,
                    value,
                    body,
                    location,
                } => {
                    let destination = self.place(target, region, arena);
                    let address = self.node();
                    self.constraints
                        .push(Constraint::Address(address, destination.clone()));
                    let saved = self.cell(region, *location, target.ty.pointer());
                    self.constraints.push(Constraint::Copy(saved, address));
                    let previous = self.locals.insert(*id, saved);
                    self.statements(body, region, arena);
                    let value = self.expr(value, region, arena);
                    self.write(destination, value, *location);
                    if let Some(previous) = previous {
                        self.locals.insert(*id, previous);
                    } else {
                        self.locals.remove(id);
                    }
                }
                CheckedStatement::ArrayBulkWrite(bulk) => {
                    let target_vals = self.expr(&bulk.target, region, arena);
                    if let Some(start) = &bulk.start {
                        let _ = self.expr(start, region, arena);
                    }
                    if let Some(end) = &bulk.end {
                        let _ = self.expr(end, region, arena);
                    }
                    let mut saved_locals = Vec::new();
                    for input in &bulk.inputs {
                        match input {
                            crate::check::ir::BulkInput::Array {
                                elem_id,
                                expr,
                                location,
                                ..
                            } => {
                                let arr_vals = self.expr(expr, region, arena);
                                let elem_ty = self
                                    .structs
                                    .arrays
                                    .borrow()
                                    .get(expr.ty.array_id().unwrap())
                                    .element;
                                let elem_cell = self.cell(region, *location, elem_ty);
                                if let Some(&ptr) = arr_vals.get(&vec![]) {
                                    let read = self.read(elem_ty, Place::Indirect(ptr, vec![]));
                                    self.write(Place::Direct(elem_cell), read, *location);
                                }
                                saved_locals
                                    .push((*elem_id, self.locals.insert(*elem_id, elem_cell)));
                            }
                            crate::check::ir::BulkInput::Scalar { local_id, expr } => {
                                let val = self.expr(expr, region, arena);
                                let cell = self.cell(region, bulk.location, expr.ty);
                                self.write(Place::Direct(cell), val, bulk.location);
                                saved_locals.push((*local_id, self.locals.insert(*local_id, cell)));
                            }
                        }
                    }
                    if let Some(out_id) = bulk.out_elem_id {
                        let elem_ty = self
                            .structs
                            .arrays
                            .borrow()
                            .get(bulk.target.ty.array_id().unwrap())
                            .element;
                        let out_cell = self.cell(region, bulk.location, elem_ty);
                        if let Some(&ptr) = target_vals.get(&vec![]) {
                            let read = self.read(elem_ty, Place::Indirect(ptr, vec![]));
                            self.write(Place::Direct(out_cell), read, bulk.location);
                        }
                        saved_locals.push((out_id, self.locals.insert(out_id, out_cell)));
                    }
                    let elem_val = self.expr(&bulk.element_value, region, arena);
                    if let Some(&ptr) = target_vals.get(&vec![]) {
                        self.write(Place::Indirect(ptr, vec![]), elem_val, bulk.location);
                    }
                    for (id, prev) in saved_locals.into_iter().rev() {
                        if let Some(prev) = prev {
                            self.locals.insert(id, prev);
                        } else {
                            self.locals.remove(&id);
                        }
                    }
                }
                CheckedStatement::ArrayAxisBulkWrite(bulk) => {
                    let target_vals = self.expr(&bulk.target, region, arena);
                    let mut saved_locals = Vec::new();
                    for input in &bulk.inputs {
                        let arr_vals = self.expr(&input.expr, region, arena);
                        for slot in &input.slots {
                            if let crate::check::ir::AxisIndexSlot::Fixed { expr, .. } = slot {
                                let _ = self.expr(expr, region, arena);
                            }
                        }
                        let elem_ty = self
                            .structs
                            .arrays
                            .borrow()
                            .get(input.expr.ty.array_id().unwrap())
                            .element;
                        let elem_cell = self.cell(region, input.location, elem_ty);
                        if let Some(&ptr) = arr_vals.get(&vec![]) {
                            let read = self.read(elem_ty, Place::Indirect(ptr, vec![]));
                            self.write(Place::Direct(elem_cell), read, input.location);
                        }
                        saved_locals
                            .push((input.elem_id, self.locals.insert(input.elem_id, elem_cell)));
                    }
                    let iteration = self.region(region, self.regions[region].end);
                    self.regions[iteration].start = Some(bulk.iteration_location);
                    self.regions[iteration].expression_iteration = true;
                    let previous_loop = self.active_loop;
                    self.active_loop = previous_loop.or(Some(iteration));
                    for axis in &bulk.axes {
                        let axis_cell = self.cell(iteration, bulk.location, axis.ty);
                        saved_locals
                            .push((axis.local_id, self.locals.insert(axis.local_id, axis_cell)));
                    }
                    if let Some(out_id) = bulk.out_elem_id {
                        let elem_ty = self
                            .structs
                            .arrays
                            .borrow()
                            .get(bulk.target.ty.array_id().unwrap())
                            .element;
                        let out_cell = self.cell(iteration, bulk.location, elem_ty);
                        if let Some(&ptr) = target_vals.get(&vec![]) {
                            let read = self.read(elem_ty, Place::Indirect(ptr, vec![]));
                            self.write(Place::Direct(out_cell), read, bulk.location);
                        }
                        saved_locals.push((out_id, self.locals.insert(out_id, out_cell)));
                    }
                    let elem_val = self.expr(&bulk.element_value, iteration, arena);
                    if let Some(&ptr) = target_vals.get(&vec![]) {
                        self.write(Place::Indirect(ptr, vec![]), elem_val, bulk.location);
                    }
                    self.active_loop = previous_loop;
                    for (id, prev) in saved_locals.into_iter().rev() {
                        if let Some(prev) = prev {
                            self.locals.insert(id, prev);
                        } else {
                            self.locals.remove(&id);
                        }
                    }
                }
                CheckedStatement::Objection(body) => {
                    let saved = self.objection;
                    self.objection = true;
                    self.block(body, region, arena);
                    self.objection = saved;
                }
                // 本体は宣言したブロックの出口で、同じ作業領域の回収より前に実行する。
                CheckedStatement::Block(body) | CheckedStatement::Defer { body, .. } => {
                    self.block(body, region, arena)
                }
                // 子の確保は親の作業領域の寿命を持つ（[parallel.arena]）。
                CheckedStatement::Parallel { spawns, .. } => {
                    for spawn in spawns {
                        self.block(&spawn.statements, region, arena);
                    }
                }
                CheckedStatement::If {
                    branches,
                    otherwise,
                } => {
                    for (c, b) in branches {
                        self.expr(c, region, arena);
                        self.block(b, region, arena);
                    }
                    if let Some(b) = otherwise {
                        self.block(b, region, arena);
                    }
                }
                CheckedStatement::Loop {
                    location,
                    condition,
                    body,
                } => {
                    self.loop_body(body, condition.as_ref(), region, arena, *location);
                }
                CheckedStatement::For(for_stmt)
                | CheckedStatement::ParallelFor { body: for_stmt, .. } => {
                    let crate::check::ir::CheckedFor {
                        index,
                        id,
                        variable_type,
                        target,
                        body,
                        ..
                    } = for_stmt.as_ref();
                    let source = match target {
                        crate::check::ir::CheckedForTarget::Range { start, end, .. } => {
                            self.expr(start, region, arena);
                            self.expr(end, region, arena);
                            None
                        }
                        crate::check::ir::CheckedForTarget::Array(start) => {
                            Some((start.ty, self.expr(start, region, arena)))
                        }
                        crate::check::ir::CheckedForTarget::Text(start) => {
                            self.expr(start, region, arena);
                            None
                        }
                        crate::check::ir::CheckedForTarget::TypeRange { .. } => None,
                    };
                    let locals = self.locals.enter();
                    let location = self.regions[region].end;
                    if let Some((index_id, index_type)) = index {
                        let index_cell = self.cell(region, location, *index_type);
                        self.locals.insert(*index_id, index_cell);
                    }
                    let cell = self.cell(region, location, *variable_type);
                    self.locals.insert(*id, cell);
                    if let Some((start_ty, source)) = source
                        && let Some(array) = start_ty.array_id()
                    {
                        let rank = self.structs.arrays.borrow().get(array).rank();
                        let value = if rank == 1 {
                            self.read(*variable_type, Place::Indirect(source[&vec![]], vec![]))
                        } else {
                            source
                        };
                        self.write(Place::Direct(cell), value, location);
                    }
                    self.loop_body(body, None, region, arena, for_stmt.location);
                    self.locals.leave(locals);
                }
                CheckedStatement::Match {
                    id, target, arms, ..
                } => {
                    let value = self.expr(target, region, arena);
                    let location = self.regions[region].end;
                    let cell = self.cell(region, location, target.ty);
                    self.locals.insert(*id, cell);
                    self.write(Place::Direct(cell), value, location);
                    for (p, b) in arms {
                        match p {
                            crate::check::ir::CheckedMatchPattern::Wildcard => {}
                            crate::check::ir::CheckedMatchPattern::Value(p) => {
                                self.expr(p, region, arena);
                            }
                            crate::check::ir::CheckedMatchPattern::Range { start, end, .. } => {
                                self.expr(start, region, arena);
                                self.expr(end, region, arena);
                            }
                        }
                        self.block(b, region, arena);
                    }
                }
                CheckedStatement::Log { parts, .. } => {
                    for p in parts {
                        if let crate::ast::TemplatePart::Value(v) = p {
                            self.expr(v, region, arena);
                        }
                    }
                }
                CheckedStatement::Return { value, location } => {
                    let shape = self.expr(value, region, arena);
                    self.return_value(value.ty, shape, *location);
                }
                CheckedStatement::Recover(v) => {
                    let shape = self.expr(v, region, arena);
                    let result = self.recovery.clone().expect("recover has a handler");
                    self.join(&result, shape);
                }
                CheckedStatement::Fail(v) | CheckedStatement::Expression(v) => {
                    self.expr(v, region, arena);
                }
                CheckedStatement::HandleCall { id, call, handler } => {
                    let value = self.expr(call, region, arena);
                    let alternative = self.handler(handler, call.ty, region, arena);
                    self.join(&value, alternative);
                    let cell = self.cell(region, Self::call_location(call), call.ty);
                    self.locals.insert(*id, cell);
                    self.write(Place::Direct(cell), value, Self::call_location(call));
                }
                CheckedStatement::SliceReturn {
                    location,
                    id,
                    operation,
                    return_value,
                }
                | CheckedStatement::ArithmeticReturn {
                    location,
                    id,
                    operation,
                    return_value,
                } => {
                    let value = self.expr(operation, region, arena);
                    let returned = self.expr(return_value, region, arena);
                    self.return_value(return_value.ty, returned, *location);
                    let cell = self.cell(region, self.regions[region].end, operation.ty);
                    self.locals.insert(*id, cell);
                    self.write(Place::Direct(cell), value, *location);
                }
                CheckedStatement::CastReturn {
                    location: cast_location,
                    return_location: location,
                    id,
                    ty,
                    operand,
                    return_value,
                    ..
                } => {
                    self.expr(operand, region, arena);
                    let returned = self.expr(return_value, region, arena);
                    self.return_value(return_value.ty, returned, *location);
                    let cell = self.cell(region, self.regions[region].end, *ty);
                    self.locals.insert(*id, cell);
                    let parsed = if c_data_operand(operand) {
                        self.c_borrow(*ty, region, *cast_location, single_c_data(operand))
                    } else {
                        self.text_allocations(*ty, arena, *cast_location)
                    };
                    self.write(Place::Direct(cell), parsed, *cast_location);
                }
                CheckedStatement::Break
                | CheckedStatement::Continue
                | CheckedStatement::Ignore(_) => {}
            }
        }
    }
}

/// Cのデータポインタからの変換か（`p as mut T`・`c_array(p, n) as #[T]`）。
/// `c_array` を通さない、単一の実体への変換の被演算子。
fn single_c_data(operand: &CheckedExpression) -> bool {
    matches!(operand.ty, Type::CData(_))
}

fn c_data_operand(operand: &CheckedExpression) -> bool {
    matches!(operand.ty, Type::CData(_)) || matches!(operand.value, Value::CArray { .. })
}
