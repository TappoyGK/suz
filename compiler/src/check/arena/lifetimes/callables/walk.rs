//! 呼び出し可能値・クロージャの捕捉とフロー解析の式・文走査を担う。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[closure.capture-value]`、`[closure.capture-reference]`、`[fn.environment-storage]`。
use super::*;

pub(super) struct Walk<'a> {
    pub(super) program: &'a mut Program,
    pub(super) analysis: Analysis,
    pub(super) function: usize,
    pub(super) locals: BTreeMap<usize, Values>,
    pub(super) returned: Values,
    pub(super) recoveries: Vec<Values>,
    pub(super) next_capture: usize,
    pub(super) function_types: Rc<std::cell::RefCell<Vec<crate::ast::FunctionType>>>,
}
impl Walk<'_> {
    // 環境の値も通常の仮引数として寿命要約へ渡す。参照捕捉はSlotとして保存場所を保つ。
    // これは検査用の番号であり、生成関数の引数や実行時の呼出し規約を増やすものではない。
    pub(super) fn bind(&mut self, values: &Values) -> Values {
        let mut result = Values::new();
        for (path, set) in values {
            for bound in set.values() {
                let mut bound = bound.clone();
                for capture in &mut bound.captures {
                    let index = self.next_capture;
                    self.next_capture += 1;
                    let local = usize::MAX - index;
                    let ty = capture.value.ty;
                    let location = self.analysis.regions[0].end;
                    let storage = if capture.reference { 0 } else { 1 };
                    let cell = self.analysis.cell(storage, location, ty);
                    self.analysis.locals.insert(local, cell);
                    if capture.reference {
                        self.analysis
                            .objects
                            .insert(cell, summaries::Object::Slot(index));
                    }
                    let mut objects = Vec::new();
                    let mut roots = BTreeMap::new();
                    for path in self.analysis.paths(ty) {
                        let target = reference_target(self.analysis.field_type(ty, &path)).unwrap();
                        let object = self.analysis.parameter_root(
                            index,
                            target,
                            0,
                            location,
                            &mut roots,
                            &mut objects,
                        );
                        let field = self.analysis.project(cell, &path);
                        self.analysis.targets[field].insert(Reference::object(object));
                    }
                    for (ty, object) in objects {
                        self.analysis
                            .objects
                            .insert(object, summaries::Object::ReachableParameter(index, ty));
                    }
                    capture.value = CheckedExpression {
                        proof: 0,
                        ty,
                        value: Value::Local(local),
                    };
                    capture.functions = self.bind(&capture.functions);
                    self.locals.insert(local, capture.functions.clone());
                }
                Rc::make_mut(result.entry(path.clone()).or_default()).insert(bound.key(), bound);
            }
        }
        result
    }
    fn append_captures(arguments: &mut Vec<CheckedExpression>, values: &Values) {
        for set in values.values() {
            for bound in set.values() {
                for capture in &bound.captures {
                    arguments.push(if capture.reference {
                        CheckedExpression {
                            proof: 0,
                            ty: capture.value.ty,
                            value: Value::Receiver {
                                target: Box::new(capture.value.clone()),
                                mutable: true,
                            },
                        }
                    } else {
                        capture.value.clone()
                    });
                    Self::append_captures(arguments, &capture.functions);
                }
            }
        }
    }
    fn field_key(&self, owner: usize, index: usize) -> Flow {
        let decl = self.analysis.structs.get(owner);
        Flow::Field(
            decl.application.as_ref().map_or(owner, |a| a.declaration),
            index,
            // 関数葉は宣言単位で合流し、呼び出しで具体型を照合する。
            // 複合型の経路は具体型で区別し、Box[T]のTへ別のTの経路を注入しない。
            match decl.fields[index].ty {
                Type::StaticFunction(_) => Type::Void,
                ty => ty,
            },
        )
    }
    fn save_fields(&mut self, ty: Type, values: &Values) {
        let Type::Struct(id) = ty else { return };
        for index in 0..self.analysis.structs.get(id).fields.len() {
            let selected = values
                .iter()
                .filter(|(path, _)| path.first() == Some(&index))
                .map(|(path, set)| (path[1..].to_vec(), set.clone()))
                .collect();
            let key = self.field_key(id, index);
            self.program.write(key, selected);
        }
    }
    /// 関数値の呼び出しで、候補の集合を呼ぶ検査用の関数を使えるならその番号を返す。
    /// 候補が2つ以上あり、どの候補も捕捉を持たず、実引数に受け手の借用がない場合に限る。
    /// 検査用の関数の中の呼び出しは、元の形で候補へ展開する。
    fn dispatcher(
        &mut self,
        candidates: &Values,
        target: Type,
        result: Type,
        arguments: &[CheckedExpression],
        location: Location,
    ) -> Option<usize> {
        if !self.program.aggregate
            || self.program.dispatch_sets.contains_key(&self.function)
            || self.program.expanded.contains(&self.function)
        {
            return None;
        }
        let (Type::StaticFunction(shape) | Type::Function(shape)) = target else {
            return None;
        };
        let [(path, set)] = candidates.iter().collect::<Vec<_>>()[..] else {
            return None;
        };
        if !path.is_empty()
            || set.len() < 2
            || arguments
                .iter()
                .any(|argument| matches!(argument.value, Value::Receiver { .. }))
        {
            return None;
        }
        let template = self.program.templates.get(&self.function)?.clone();
        self.program
            .dispatcher(set, target, shape, result, location, &template)
    }
    fn call(
        &mut self,
        function: usize,
        arguments: &mut Vec<CheckedExpression>,
        values: &[Values],
    ) -> usize {
        let id = self.program.request(function, values);
        if let Some(template) = self.program.templates.get(&function) {
            for (&ty, values) in template.parameters.iter().zip(values) {
                if matches!(ty, Type::Function(_)) {
                    Self::append_captures(arguments, values);
                }
            }
        }
        id
    }
    #[inline(never)]
    fn visit_bulk_init_kind(&mut self, kind: &mut crate::check::ir::CheckedBulkInitKind) {
        match kind {
            crate::check::ir::CheckedBulkInitKind::Unindexed { inputs } => {
                for input in inputs {
                    match input {
                        crate::check::ir::BulkInput::Array { expr, .. } => {
                            self.expr(expr);
                        }
                        crate::check::ir::BulkInput::Scalar { local_id, expr } => {
                            let vals = self.expr(expr);
                            merge(self.locals.entry(*local_id).or_default(), vals);
                        }
                    }
                }
            }
            crate::check::ir::CheckedBulkInitKind::Axes { axes, inputs } => {
                for axis in axes {
                    if let Some((_, expr, _)) = &mut axis.explicit_length {
                        self.expr(expr);
                    }
                }
                for input in inputs {
                    self.expr(&mut input.expr);
                    for slot in &mut input.slots {
                        if let crate::check::ir::AxisIndexSlot::Fixed { expr, .. } = slot {
                            self.expr(expr);
                        }
                    }
                }
            }
        }
    }

    #[inline(never)]
    fn array_bulk_init(&mut self, bulk: &mut crate::check::ir::CheckedArrayBulkInit) -> Values {
        self.visit_bulk_init_kind(&mut bulk.kind);
        self.expr(&mut bulk.element_value)
    }

    #[inline(never)]
    fn array_reduction(&mut self, red: &mut crate::check::ir::CheckedArrayReduction) -> Values {
        self.visit_bulk_init_kind(&mut red.init_kind);
        self.expr(&mut red.element_value);
        if let Some(handler) = &mut red.fallback {
            match handler {
                crate::check::ir::CheckedHandler::Value(expr)
                | crate::check::ir::CheckedHandler::Return { value: expr, .. } => {
                    self.expr(expr);
                }
            }
        }
        Values::new()
    }

    fn expr(&mut self, expr: &mut CheckedExpression) -> Values {
        let ty = expr.ty;
        let mut values = match &mut expr.value {
            Value::Function { id, location } => single(Bound {
                function: *id,
                site: *location,
                captures: Vec::new(),
            }),
            Value::Array {
                values, lengths, ..
            } => {
                let mut result = Values::new();
                for v in values.iter_mut().chain(lengths) {
                    merge(&mut result, self.expr(v));
                }
                result
            }
            Value::ArrayBulkInit(bulk) => self.array_bulk_init(bulk),
            Value::ArrayReduction(red) => self.array_reduction(red),
            Value::ArrayElement { target, indices } => {
                let result = self.expr(target);
                for (index, _, _) in indices {
                    self.expr(index);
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
                let mut result = self.expr(target);
                for v in [start, end].into_iter().flatten() {
                    self.expr(v);
                }
                if let Some(handler) = handler {
                    match handler {
                        CheckedHandler::Value(v) => {
                            merge(&mut result, self.expr(v));
                        }
                        CheckedHandler::Return { value, .. } => {
                            self.expr(value);
                        }
                    }
                }
                result
            }
            Value::SoaColumn { target, .. } => self.expr(target),
            Value::ArrayRead { address, handler } => {
                let pointers = self.expr(address);
                let mut result = Values::new();
                for pointer in pointers.values().flat_map(|s| s.values()) {
                    merge(&mut result, self.program.read(Flow::Heap(pointer.function)));
                }
                if let Some(handler) = handler {
                    match handler {
                        CheckedHandler::Value(v) => {
                            merge(&mut result, self.expr(v));
                        }
                        CheckedHandler::Return { value, .. } => {
                            self.expr(value);
                        }
                    }
                }
                result
            }
            Value::Local(id) => self.locals.get(id).cloned().unwrap_or_default(),
            Value::FunctionBorrow(value)
            | Value::Cast(value)
            | Value::Receiver { target: value, .. } => self.expr(value),
            Value::Closure(closure) => {
                let Some(Body::Input(input)) = &closure.function.lifetime else {
                    unreachable!("closure input retained until lifetime checking")
                };
                let function = self
                    .program
                    .closure(input.clone(), &closure.function.statements);
                let captures = closure
                    .captures
                    .iter_mut()
                    .map(|capture| {
                        let functions = self.expr(&mut capture.value);
                        Capture {
                            value: capture.value.clone(),
                            reference: capture.by_reference,
                            functions,
                        }
                    })
                    .collect();
                single(Bound {
                    function,
                    site: input.location,
                    captures,
                })
            }
            Value::Field { target, index } => {
                let values = self.expr(target);
                let mut values = values
                    .into_iter()
                    .filter_map(|(path, set)| {
                        (path.first() == Some(index)).then(|| (path[1..].to_vec(), set))
                    })
                    .collect();
                if let Type::Struct(owner) = target.ty {
                    merge(
                        &mut values,
                        self.program.read(self.field_key(owner, *index)),
                    );
                }
                values
            }
            Value::New { value, location } => {
                let values = self.expr(value);
                if !super::super::callable_type(value.ty, &self.analysis.structs) {
                    return Values::new();
                }
                let key = (self.function, *location);
                let id = if let Some(&id) = self.program.allocations.get(&key) {
                    id
                } else {
                    let id = self.program.next;
                    self.program.next += 1;
                    self.program.allocations.insert(key, id);
                    id
                };
                self.program.write(Flow::Heap(id), values);
                single(Bound {
                    function: id,
                    site: *location,
                    captures: Vec::new(),
                })
            }
            Value::Deref(target) => {
                let pointers = self.expr(target);
                let mut values = Values::new();
                for pointer in pointers.values().flat_map(|set| set.values()) {
                    merge(&mut values, self.program.read(Flow::Heap(pointer.function)));
                }
                values
            }
            Value::Struct { fields } => {
                let mut values = Values::new();
                for (index, value) in fields {
                    for (mut path, set) in self.expr(value) {
                        path.insert(0, *index);
                        values.insert(path, set);
                    }
                }
                values
            }
            Value::With { target, fields } => {
                let mut values = self.expr(target);
                for (index, value) in fields {
                    values.retain(|p, _| p.first() != Some(index));
                    for (mut path, set) in self.expr(value) {
                        path.insert(0, *index);
                        values.insert(path, set);
                    }
                }
                values
            }
            Value::Call { id, arguments, .. } => {
                let function = *id;
                let values: Vec<_> = arguments.iter_mut().map(|a| self.expr(a)).collect();
                *id = self.call(function, arguments, &values);
                self.program.read(Flow::Return(function))
            }
            Value::Invoke {
                target,
                arguments,
                location,
            } => {
                let candidates = self.expr(target);
                let values: Vec<_> = arguments.iter_mut().map(|a| self.expr(a)).collect();
                if let Some(dispatcher) =
                    self.dispatcher(&candidates, target.ty, ty, arguments, *location)
                {
                    // 箇所ごとには候補を展開せず、候補の集合を呼ぶ検査用の関数を1回呼ぶ。
                    // 間接呼び出しとして扱い、確保先の合流と同じ呼び出しの共有を元の形に揃える。
                    let mut args = arguments.clone();
                    let id = self.call(dispatcher, &mut args, &values);
                    // 由来の印。この呼び出しを通った効果の注記に残り、診断がこの箇所の
                    // 候補に由来するかを検査の後で調べる。印のある診断は表示しない。
                    self.analysis
                        .candidate_notes
                        .entry((id, *location))
                        .or_default()
                        .insert(summaries::CallNote {
                            location: *location,
                            message: format!("{DISPATCH_MARK}{}", self.function),
                        });
                    expr.value = Value::Call {
                        id,
                        arguments: args,
                        location: *location,
                    };
                    self.program.read(Flow::Return(dispatcher))
                } else {
                    let mut calls = Vec::new();
                    let mut returned = Values::new();
                    for bound in candidates.values().flat_map(|set| set.values()) {
                        let mut args = arguments.clone();
                        let mut vals = values.clone();
                        for capture in &bound.captures {
                            args.push(if capture.reference {
                                CheckedExpression {
                                    proof: 0,
                                    ty: capture.value.ty,
                                    value: Value::Receiver {
                                        target: Box::new(capture.value.clone()),
                                        mutable: true,
                                    },
                                }
                            } else {
                                capture.value.clone()
                            });
                            vals.push(capture.functions.clone());
                        }
                        let id = self.call(bound.function, &mut args, &vals);
                        count(|c| c.expanded += 1);
                        if self.program.dispatch_sets.contains_key(&self.function) {
                            // 検査用の関数の中の呼び出し。この関数の中で作った診断を見分ける。
                            self.analysis
                                .candidate_notes
                                .entry((id, *location))
                                .or_default()
                                .insert(summaries::CallNote {
                                    location: *location,
                                    message: DISPATCH_INNER.into(),
                                });
                        }
                        if let Some(input) = self.program.templates.get(&bound.function) {
                            self.analysis
                                .candidate_notes
                                .entry((id, *location))
                                .or_default()
                                .extend([
                                    summaries::CallNote {
                                        location: input.location,
                                        message: format!("possible call target: {}", input.name),
                                    },
                                    summaries::CallNote {
                                        location: bound.site,
                                        message: "this function value supplies the call target"
                                            .into(),
                                    },
                                ]);
                        }
                        calls.push(CheckedExpression {
                            proof: 0,
                            ty,
                            value: Value::Call {
                                id,
                                arguments: args,
                                location: *location,
                            },
                        });
                        merge(
                            &mut returned,
                            self.program.read(Flow::Return(bound.function)),
                        );
                    }
                    // 候補は全て検査する。分岐は寿命検査専用で、生成Cの間接呼び出しはそのまま。
                    expr.value = if let Some(last) = calls.pop() {
                        if calls.is_empty() {
                            last.value
                        } else {
                            Value::If {
                                branches: calls
                                    .into_iter()
                                    .map(|call| {
                                        (
                                            CheckedExpression {
                                                proof: 0,
                                                ty: Type::Bool,
                                                value: Value::Bool(true),
                                            },
                                            call,
                                        )
                                    })
                                    .collect(),
                                otherwise: Box::new(last),
                            }
                        }
                    } else {
                        Value::Call {
                            id: self.program.empty,
                            arguments: Vec::new(),
                            location: *location,
                        }
                    };
                    returned
                }
            }
            Value::Block {
                statements, value, ..
            } => {
                self.statements(statements);
                self.expr(value)
            }
            Value::If {
                branches,
                otherwise,
            } => {
                let mut values = self.expr(otherwise);
                for (condition, value) in branches {
                    self.expr(condition);
                    merge(&mut values, self.expr(value));
                }
                values
            }
            Value::Match { target, arms, .. } => {
                self.expr(target);
                let mut values = Values::new();
                for (pattern, value) in arms {
                    match pattern {
                        crate::check::ir::CheckedMatchPattern::Wildcard => {}
                        crate::check::ir::CheckedMatchPattern::Value(p) => {
                            self.expr(p);
                        }
                        crate::check::ir::CheckedMatchPattern::Range { start, end, .. } => {
                            self.expr(start);
                            self.expr(end);
                        }
                    }
                    merge(&mut values, self.expr(value));
                }
                values
            }
            Value::Comparison {
                operands, methods, ..
            } => {
                let values: Vec<_> = operands.iter_mut().map(|v| self.expr(v)).collect();
                for (index, method) in methods.iter_mut().enumerate() {
                    if let Some(id) = method {
                        *id = self.program.request(*id, &values[index..index + 2]);
                    }
                }
                Values::new()
            }
            Value::HandledCall { call, handler } => {
                let mut values = self.expr(call);
                merge(&mut values, self.handler(handler));
                values
            }
            Value::CastReturn {
                operand,
                return_value,
                ..
            } => {
                self.expr(operand);
                let values = self.expr(return_value);
                merge(&mut self.returned, values);
                Values::new()
            }
            Value::Panic { parts, .. } => {
                for p in parts {
                    if let crate::ast::TemplatePart::Value(v) = p {
                        self.expr(v);
                    }
                }
                Values::new()
            }
            Value::Atomic { op, target, value } => {
                let op = *op;
                self.cell(op, ty, target, value.as_deref_mut())
            }
            _ => {
                expr.value.visit_constant_parts_mut(
                    &mut |child| {
                        self.expr(child);
                    },
                    &mut |_| {},
                );
                // return付き算術・切り出しハンドラーは定数式の走査には含まれない。
                match &mut expr.value {
                    Value::IntegerArithmetic {
                        handler: Some(CheckedHandler::Return { value, .. }),
                        ..
                    }
                    | Value::Slice {
                        handler: Some(CheckedHandler::Return { value, .. }),
                        ..
                    } => {
                        let values = self.expr(value);
                        merge(&mut self.returned, values);
                    }
                    _ => {}
                }
                Values::new()
            }
        };
        if let Type::StaticFunction(shape) = ty {
            let types = self.function_types.borrow();
            let required = &types[shape];
            let templates = &self.program.templates;
            for set in values.values_mut() {
                *set = shared_filter(set, shape, |bound| {
                    templates.get(&bound.function).is_none_or(|input| {
                        input.parameters == required.parameters
                            && input.result == required.result
                            && input.errors == required.errors
                    })
                });
            }
        }
        self.save_fields(ty, &values);
        values
    }
    /// つまみが格納しうる関数の候補を、`#latest` の結果へ伝える（[knob.ops]）。
    // 式の走査の再帰の途中で、この操作の一時領域をスタックへ積まない。
    #[inline(never)]
    fn cell(
        &mut self,
        op: crate::check::ir::CellOp,
        ty: Type,
        target: &mut CheckedExpression,
        value: Option<&mut CheckedExpression>,
    ) -> Values {
        use crate::check::ir::CellOp;
        let target_values = self.expr(target);
        let stored = value.map(|value| self.expr(value));
        match op {
            CellOp::KnobInit => {
                if let Type::Knob(leaf) = ty {
                    self.program.write(Flow::Knob(leaf.ty()), target_values);
                }
                Values::new()
            }
            CellOp::KnobSet => {
                if let Type::Knob(leaf) = target.ty
                    && let Some(stored) = stored
                {
                    self.program.write(Flow::Knob(leaf.ty()), stored);
                }
                Values::new()
            }
            CellOp::KnobLatest => self.program.read(Flow::Knob(ty)),
            CellOp::Load | CellOp::Store => Values::new(),
        }
    }
    /// 保存先の式をたどる。保存先そのもののフィールドの候補は使わないので読まない。
    /// 読むと、候補を足すたびにその書き込みの文脈が読み手として再計算され、
    /// 足した候補を含む集合を、書き込みの箇所ごとに調べ直すことになる。
    /// 構造体のフィールドは、読んだ値を内側のフィールドの保存単位へ伝えるので、元どおり読む。
    fn place(&mut self, target: &mut CheckedExpression) {
        if !matches!(target.ty, Type::Struct(_))
            && let Value::Field { target: owner, .. } = &mut target.value
        {
            self.expr(owner);
        } else {
            self.expr(target);
        }
    }
    fn handler(&mut self, handler: &mut CallHandler) -> Values {
        match handler {
            CallHandler::Value(value) => self.expr(value),
            CallHandler::Return { value, .. } => {
                let values = self.expr(value);
                merge(&mut self.returned, values);
                Values::new()
            }
            CallHandler::Branches(branches) => {
                self.recoveries.push(Values::new());
                for (_, body) in branches {
                    self.statements(body);
                }
                self.recoveries.pop().unwrap()
            }
            CallHandler::Fail(value) => {
                if let Some(value) = value {
                    self.expr(value);
                }
                Values::new()
            }
            CallHandler::Ignore(_) => Values::new(),
        }
    }
    pub(super) fn statements(&mut self, statements: &mut [CheckedStatement]) {
        for statement in statements {
            match statement {
                CheckedStatement::Binding {
                    id, initializer, ..
                } => {
                    let values = self.expr(initializer);
                    merge(self.locals.entry(*id).or_default(), values);
                }
                CheckedStatement::Assign {
                    id,
                    root_type,
                    fields,
                    value,
                    ..
                } => {
                    let values = self.expr(value);
                    let values = values
                        .into_iter()
                        .map(|(path, set)| {
                            let mut full = fields.clone();
                            full.extend(path);
                            (full, set)
                        })
                        .collect();
                    self.save_fields(*root_type, &values);
                    merge(self.locals.entry(*id).or_default(), values);
                }
                CheckedStatement::Store {
                    target,
                    value,
                    body,
                    ..
                } => {
                    let indirect = if let Value::Deref(pointer) = &mut target.value {
                        self.expr(pointer)
                    } else {
                        self.place(target);
                        Values::new()
                    };
                    self.statements(body);
                    let values = self.expr(value);
                    for pointer in indirect.values().flat_map(|set| set.values()) {
                        self.program
                            .write(Flow::Heap(pointer.function), values.clone());
                    }
                    self.save_fields(target.ty, &values);
                    // フィールドへのポインタ経由の保存も、所有する構造体宣言の集合へ加える。
                    if let Value::Field { target, index } = &target.value
                        && let Type::Struct(owner) = target.ty
                    {
                        let key = self.field_key(owner, *index);
                        self.program.write(key, values);
                    }
                }
                CheckedStatement::ArrayBulkWrite(bulk) => {
                    let target_ptrs = self.expr(&mut bulk.target);
                    if let Some(start) = &mut bulk.start {
                        self.expr(start);
                    }
                    if let Some(end) = &mut bulk.end {
                        self.expr(end);
                    }
                    for input in &mut bulk.inputs {
                        match input {
                            crate::check::ir::BulkInput::Array { expr, .. } => {
                                self.expr(expr);
                            }
                            crate::check::ir::BulkInput::Scalar { local_id, expr } => {
                                let vals = self.expr(expr);
                                merge(self.locals.entry(*local_id).or_default(), vals);
                            }
                        }
                    }
                    let values = self.expr(&mut bulk.element_value);
                    for pointer in target_ptrs.values().flat_map(|set| set.values()) {
                        self.program
                            .write(Flow::Heap(pointer.function), values.clone());
                    }
                    self.save_fields(bulk.element_value.ty, &values);
                }
                CheckedStatement::ArrayAxisBulkWrite(bulk) => {
                    let target_ptrs = self.expr(&mut bulk.target);
                    for input in &mut bulk.inputs {
                        self.expr(&mut input.expr);
                        for slot in &mut input.slots {
                            if let crate::check::ir::AxisIndexSlot::Fixed { expr, .. } = slot {
                                self.expr(expr);
                            }
                        }
                    }
                    let values = self.expr(&mut bulk.element_value);
                    for pointer in target_ptrs.values().flat_map(|set| set.values()) {
                        self.program
                            .write(Flow::Heap(pointer.function), values.clone());
                    }
                    self.save_fields(bulk.element_value.ty, &values);
                }
                CheckedStatement::Return { value, .. } => {
                    let values = self.expr(value);
                    merge(&mut self.returned, values);
                }
                CheckedStatement::Expression(v) | CheckedStatement::Fail(v) => {
                    self.expr(v);
                }
                CheckedStatement::Recover(v) => {
                    let values = self.expr(v);
                    if let Some(recovery) = self.recoveries.last_mut() {
                        merge(recovery, values);
                    }
                }
                CheckedStatement::Arena { body, .. }
                | CheckedStatement::Block(body)
                | CheckedStatement::Objection(body)
                | CheckedStatement::Defer { body, .. } => self.statements(body),
                CheckedStatement::Parallel { spawns, .. } => {
                    for spawn in spawns {
                        self.statements(&mut spawn.statements);
                    }
                }
                CheckedStatement::If {
                    branches,
                    otherwise,
                } => {
                    for (condition, body) in branches {
                        self.expr(condition);
                        self.statements(body);
                    }
                    if let Some(body) = otherwise {
                        self.statements(body);
                    }
                }
                CheckedStatement::Loop {
                    condition, body, ..
                } => {
                    if let Some(c) = condition {
                        self.expr(c);
                    }
                    self.statements(body);
                }
                CheckedStatement::For(for_stmt)
                | CheckedStatement::ParallelFor { body: for_stmt, .. } => {
                    let crate::check::ir::CheckedFor {
                        id, target, body, ..
                    } = for_stmt.as_mut();
                    match target {
                        crate::check::ir::CheckedForTarget::Range { start, end, .. } => {
                            self.expr(start);
                            self.expr(end);
                        }
                        crate::check::ir::CheckedForTarget::Array(start) => {
                            let mut values = self.expr(start);
                            if let Some(array) = start.ty.array_id() {
                                if self.analysis.structs.arrays.borrow().get(array).rank() == 1 {
                                    let pointers = values;
                                    values = Values::new();
                                    for pointer in pointers.values().flat_map(|s| s.values()) {
                                        merge(
                                            &mut values,
                                            self.program.read(Flow::Heap(pointer.function)),
                                        );
                                    }
                                }
                                merge(self.locals.entry(*id).or_default(), values);
                            }
                        }
                        crate::check::ir::CheckedForTarget::Text(start) => {
                            self.expr(start);
                        }
                        crate::check::ir::CheckedForTarget::TypeRange { .. } => {}
                    }
                    self.statements(body);
                }
                CheckedStatement::Match { target, arms, .. } => {
                    self.expr(target);
                    for (pattern, body) in arms {
                        match pattern {
                            crate::check::ir::CheckedMatchPattern::Wildcard => {}
                            crate::check::ir::CheckedMatchPattern::Value(p) => {
                                self.expr(p);
                            }
                            crate::check::ir::CheckedMatchPattern::Range { start, end, .. } => {
                                self.expr(start);
                                self.expr(end);
                            }
                        }
                        self.statements(body);
                    }
                }
                CheckedStatement::HandleCall { id, call, handler } => {
                    let mut values = self.expr(call);
                    merge(&mut values, self.handler(handler));
                    merge(self.locals.entry(*id).or_default(), values);
                }
                CheckedStatement::SliceReturn {
                    id,
                    operation,
                    return_value,
                    ..
                }
                | CheckedStatement::ArithmeticReturn {
                    id,
                    operation,
                    return_value,
                    ..
                } => {
                    let values = self.expr(operation);
                    merge(self.locals.entry(*id).or_default(), values);
                    let values = self.expr(return_value);
                    merge(&mut self.returned, values);
                }
                CheckedStatement::CastReturn {
                    operand,
                    return_value,
                    ..
                } => {
                    self.expr(operand);
                    let values = self.expr(return_value);
                    merge(&mut self.returned, values);
                }
                CheckedStatement::Log { parts, .. } => {
                    for p in parts {
                        if let crate::ast::TemplatePart::Value(v) = p {
                            self.expr(v);
                        }
                    }
                }
                CheckedStatement::Break
                | CheckedStatement::Continue
                | CheckedStatement::Ignore(_) => {}
            }
        }
    }
}
