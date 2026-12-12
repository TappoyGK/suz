//! 関数値の候補を集め、寿命検査だけに使う呼び出し文脈を作る。
//! Cへ渡すIRは変更しない。fn仮引数は実引数で区別し、static fnは仕様の保存単位で合流する。
mod walk;
use super::*;
use crate::check::ir::{CallHandler, CheckedFunction};
use walk::Walk;

#[derive(Clone)]
pub(crate) struct Input {
    pub base: Option<Rc<Analysis>>,
    pub(super) structs: Rc<crate::check::type_parameters::structs::Structs>,
    pub function_id: usize,
    pub callables: bool,
    pub parameter_metadata: Vec<(Type, Location, bool)>,
    pub end: Location,
    pub region: usize,
    pub arena: Option<usize>,
    pub parameters: Vec<Type>,
    pub name: String,
    pub location: Location,
    pub result: Type,
    pub errors: Vec<crate::ast::ErrorVariant>,
    pub function_types: Rc<std::cell::RefCell<Vec<crate::ast::FunctionType>>>,
    pub statements: Vec<CheckedStatement>,
}

impl Input {
    // 全本体の型検査が終わってポインタの使用が分かるまで、制約やIRの複製を作らない。
    fn with_body(&self, statements: &[CheckedStatement], warn_allocations: bool) -> Rc<Self> {
        let mut input = self.clone();
        let mut analysis = Analysis::with_structs(input.structs.clone());
        analysis.function_id = input.function_id;
        analysis.warn_allocations = warn_allocations;
        (input.region, input.arena) = analysis.parameters(&input.parameter_metadata, input.end);
        analysis.regions[0].start = Some(input.location);
        input.base = Some(Rc::new(analysis));
        input.statements = statements.to_vec();
        Rc::new(input)
    }
}

// 関数値の由来と、クロージャが保持する値・保存場所を別々に持つ。
// 文脈のキーには関数の候補だけを入れ、呼び出し元のローカル番号は入れない。
#[derive(Clone)]
struct Bound {
    function: usize,
    site: Location,
    captures: Vec<Capture>,
}
#[derive(Clone)]
struct Capture {
    value: CheckedExpression,
    reference: bool,
    functions: Values,
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct BoundKey(usize, Vec<ValueKey>);
type ValueKey = Vec<(Vec<usize>, Vec<BoundKey>)>;
/// 1つの経路の候補の集合。保存単位から読むたびに複製せず、共有したまま渡す。
/// 共有中の集合は書き換えず、書き換えるときだけ `Rc::make_mut` で写す。
type Set = BTreeMap<BoundKey, Bound>;
type Values = BTreeMap<Vec<usize>, Rc<Set>>;
impl Bound {
    fn key(&self) -> BoundKey {
        BoundKey(
            self.function,
            self.captures
                .iter()
                .map(|c| value_key(&c.functions))
                .collect(),
        )
    }
}
fn value_key(values: &Values) -> ValueKey {
    values
        .iter()
        .map(|(path, set)| (path.clone(), set.keys().cloned().collect()))
        .collect()
}
fn single(bound: Bound) -> Values {
    BTreeMap::from([(vec![], Rc::new(BTreeMap::from([(bound.key(), bound)])))])
}

/// 共有した集合どうしの合流の結果。同じ2つの集合を多くの箇所で合わせるとき、
/// 箇所ごとに集合を写して要素を入れ直さない。キーの集合は、ここで保持している間は
/// 解放も書き換えもされないので、アドレスで区別できる。
#[derive(Default)]
struct Shared {
    merges: std::collections::HashMap<(usize, usize), (Rc<Set>, Rc<Set>, Rc<Set>)>,
    filters: std::collections::HashMap<(usize, usize), (Rc<Set>, Rc<Set>)>,
}
thread_local! {
    static SHARED: std::cell::RefCell<Shared> = std::cell::RefCell::default();
}
/// 小さい集合は、共有の表を引かずにその場で入れる。
const SMALL_SET: usize = 8;

/// 候補の集合の写しと走査の数。計算量の試験で使う。
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct Counts {
    /// 写した、または入れ直した候補の数。
    pub copied: usize,
    /// 呼び出しの箇所で、候補ごとに作った検査用の直接の呼び出しの数。
    pub expanded: usize,
    /// 書き込みで、読んだ文脈を再計算の待ち行列へ渡した数。
    pub requeued: usize,
}
#[cfg(test)]
thread_local! {
    pub(super) static COUNTS: std::cell::Cell<Counts> = std::cell::Cell::default();
}
#[inline(always)]
fn count(update: impl FnOnce(&mut Counts)) {
    #[cfg(test)]
    COUNTS.with(|counts| {
        let mut value = counts.get();
        update(&mut value);
        counts.set(value);
    });
    #[cfg(not(test))]
    let _ = update;
}

fn merge(into: &mut Values, from: Values) -> bool {
    let mut changed = false;
    for (path, values) in from {
        match into.entry(path) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                changed |= !values.is_empty();
                entry.insert(values);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                let set = entry.get_mut();
                if Rc::ptr_eq(set, &values) || values.is_empty() {
                    continue;
                }
                if set.is_empty() {
                    *set = values;
                    changed = true;
                    continue;
                }
                let before = set.len();
                if values.len() <= SMALL_SET || Rc::strong_count(set) == 1 {
                    if Rc::strong_count(set) > 1 {
                        count(|c| c.copied += set.len());
                    }
                    let target = Rc::make_mut(set);
                    for (key, value) in values.iter() {
                        if !target.contains_key(key) {
                            target.insert(key.clone(), value.clone());
                            count(|c| c.copied += 1);
                        }
                    }
                } else {
                    *set = shared_union(set, &values);
                }
                changed |= set.len() != before;
            }
        }
    }
    changed
}

/// 共有した2つの集合の和を、同じ組について1回だけ作る。
fn shared_union(left: &Rc<Set>, right: &Rc<Set>) -> Rc<Set> {
    let key = (Rc::as_ptr(left) as usize, Rc::as_ptr(right) as usize);
    if let Some(result) = SHARED.with(|shared| {
        shared
            .borrow()
            .merges
            .get(&key)
            .map(|(_, _, result)| result.clone())
    }) {
        return result;
    }
    let (large, small) = if left.len() >= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    let result = if small.keys().all(|key| large.contains_key(key)) {
        large.clone()
    } else {
        let mut result = (**large).clone();
        count(|c| c.copied += large.len());
        for (key, value) in small.iter() {
            if !result.contains_key(key) {
                result.insert(key.clone(), value.clone());
                count(|c| c.copied += 1);
            }
        }
        Rc::new(result)
    };
    SHARED.with(|shared| {
        shared
            .borrow_mut()
            .merges
            .insert(key, (left.clone(), right.clone(), result.clone()))
    });
    result
}

/// 関数の型に合う候補だけを残す。同じ集合と同じ型の組は1回だけ調べる。
fn shared_filter(set: &Rc<Set>, shape: usize, keep: impl Fn(&Bound) -> bool) -> Rc<Set> {
    if set.len() <= SMALL_SET {
        if set.values().all(&keep) {
            return set.clone();
        }
        return Rc::new(
            set.iter()
                .filter(|(_, bound)| keep(bound))
                .map(|(key, bound)| (key.clone(), bound.clone()))
                .collect(),
        );
    }
    let key = (Rc::as_ptr(set) as usize, shape);
    if let Some(result) = SHARED.with(|shared| {
        shared
            .borrow()
            .filters
            .get(&key)
            .map(|(_, result)| result.clone())
    }) {
        return result;
    }
    let result = if set.values().all(&keep) {
        set.clone()
    } else {
        let kept: Set = set
            .iter()
            .filter(|(_, bound)| keep(bound))
            .map(|(key, bound)| (key.clone(), bound.clone()))
            .collect();
        count(|c| c.copied += kept.len());
        Rc::new(kept)
    };
    SHARED.with(|shared| {
        shared
            .borrow_mut()
            .filters
            .insert(key, (set.clone(), result.clone()))
    });
    result
}

/// 局所変数の候補の大きさ。合流では候補が増えるだけなので、大きさが同じなら変わっていない。
fn sizes(locals: &BTreeMap<usize, Values>) -> Vec<(usize, Vec<usize>)> {
    locals
        .iter()
        .map(|(id, values)| (*id, values.values().map(|set| set.len()).collect()))
        .collect()
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Flow {
    Parameter(usize, usize),
    Return(usize),
    Heap(usize),
    Field(usize, usize, Type),
    /// つまみの値。値の型ごとに、初期値とすべての `#set` の候補を合わせる（[knob.ops]）。
    Knob(Type),
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ContextKey(usize, Vec<ValueKey>);
#[derive(Clone)]
struct Context {
    function: usize,
    arguments: Vec<Values>,
}
#[derive(Default)]
struct Program {
    warn_allocations: bool,
    templates: BTreeMap<usize, Rc<Input>>,
    closures: BTreeMap<usize, usize>,
    contexts: BTreeMap<usize, Context>,
    keys: BTreeMap<ContextKey, usize>,
    // static fnは呼び出し文脈を分けず、宣言の仮引数・戻り値・構造体フィールドごとに合流。
    values: BTreeMap<Flow, Values>,
    readers: BTreeMap<Flow, BTreeSet<usize>>,
    pending: std::collections::VecDeque<usize>,
    queued: BTreeSet<usize>,
    current: usize,
    allocations: BTreeMap<(usize, Location), usize>,
    next: usize,
    empty: usize,
    failure: Option<Diagnostic>,
    context_counts: BTreeMap<usize, usize>,
}
impl Program {
    fn enqueue(&mut self, id: usize) {
        if self.queued.insert(id) {
            self.pending.push_back(id);
        }
    }
    // 候補を読んだ文脈だけを、その候補が増えたときに再計算する。
    // 名前付き呼び出しの長い連鎖で全本体を繰り返し走査しない。
    fn read(&mut self, key: Flow) -> Values {
        self.readers
            .entry(key.clone())
            .or_default()
            .insert(self.current);
        self.values.get(&key).cloned().unwrap_or_default()
    }
    fn write(&mut self, key: Flow, values: Values) {
        if values.is_empty() {
            return;
        }
        // 読んだ文脈は再計算でもう一度読むので、ここで読み手の登録を外して渡す。
        // 候補が1つずつ増えるたびに、同じ読み手の一覧を写して数え直さない。
        if merge(self.values.entry(key.clone()).or_default(), values)
            && let Some(readers) = self.readers.remove(&key)
        {
            count(|c| c.requeued += readers.len());
            for id in readers {
                self.enqueue(id);
            }
        }
    }

    fn request(&mut self, function: usize, arguments: &[Values]) -> usize {
        let Some(input) = self.templates.get(&function).cloned() else {
            return function;
        };
        if !input.callables {
            return function;
        }
        let mut bound = vec![Values::new(); input.parameters.len()];
        for (index, (&ty, values)) in input.parameters.iter().zip(arguments).enumerate() {
            if matches!(ty, Type::Function(_)) {
                bound[index] = values.clone();
            } else {
                self.write(Flow::Parameter(function, index), values.clone());
            }
        }
        // 再帰のたびに前のクロージャを捕捉する形では、環境の木が無限に深くなる。
        // 資源上限では検査を省略せず、ソース位置を付けて停止する。
        fn depth(values: &Values, path: &mut BTreeSet<usize>) -> usize {
            let mut maximum = 0;
            for bound in values.values().flat_map(|set| set.values()) {
                if !bound.captures.is_empty() && !path.insert(bound.function) {
                    return 65;
                }
                for capture in &bound.captures {
                    maximum = maximum.max(1 + depth(&capture.functions, path));
                }
                if !bound.captures.is_empty() {
                    path.remove(&bound.function);
                }
            }
            maximum
        }
        if bound
            .iter()
            .any(|values| depth(values, &mut BTreeSet::new()) > 64)
        {
            self.failure = Some(input.location.error(ErrorKind::InvalidSource, crate::diagnostic!("arena.analysis-limit", "recursive or deeply nested closure environments exceed the lifetime analysis limit")));
            return self.empty;
        }
        let key = ContextKey(function, bound.iter().map(value_key).collect());
        if let Some(&id) = self.keys.get(&key) {
            return id;
        }
        let count = self.context_counts.entry(function).or_default();
        if *count >= 256 {
            self.failure = Some(input.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arena.analysis-limit",
                    "function exceeds the lifetime analysis limit of 256 callback contexts"
                ),
            ));
            return self.empty;
        }
        *count += 1;
        // 関数値による特殊化のない文脈は元の関数番号を保つ。
        // 関数値を扱わない呼び出し元の要約からも、そのまま参照できる。
        let id = if bound.iter().all(Values::is_empty) {
            function
        } else {
            let id = self.next;
            self.next += 1;
            id
        };
        self.keys.insert(key, id);
        self.contexts.insert(
            id,
            Context {
                function,
                arguments: bound,
            },
        );
        self.enqueue(id);
        id
    }
    fn closure(&mut self, input: Rc<Input>, statements: &[CheckedStatement]) -> usize {
        let key = Rc::as_ptr(&input) as usize;
        if let Some(&id) = self.closures.get(&key) {
            return id;
        }
        let id = self.next;
        self.next += 1;
        self.closures.insert(key, id);
        self.templates
            .insert(id, input.with_body(statements, self.warn_allocations));
        id
    }
}

pub(in crate::check) fn check_program(
    functions: &mut [CheckedFunction],
    external: std::ops::Range<usize>,
    externs: &[crate::ast::ExternFunction],
    warn_allocations: bool,
) -> Result<Vec<crate::check::ir::ArenaWarning>, Diagnostic> {
    if functions.iter().all(|function| function.lifetime.is_none()) {
        return Ok(Vec::new());
    }
    // 共有の表は1回の検査の中だけで使い、保持した集合を次の検査へ残さない。
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            SHARED.with(|shared| *shared.borrow_mut() = Shared::default());
        }
    }
    let _clear = Clear;
    SHARED.with(|shared| *shared.borrow_mut() = Shared::default());
    let mut program = Program {
        warn_allocations,
        next: functions.iter().map(|f| f.id).max().unwrap_or(0) + 1,
        ..Program::default()
    };
    program.next = program.next.max(external.end);
    program.empty = program.next;
    program.next += 1;
    let mut checked = Vec::new();
    let mut warnings = Vec::new();
    let external_start = external.start;
    for id in external.chain(std::iter::once(program.empty)) {
        checked.push(CheckedFunction {
            name: String::new(),
            location: crate::ast::Location { line: 0, column: 0 },
            id,
            lifetime: externs
                .get(id - external_start)
                .filter(|_| warn_allocations)
                .map(|function| Body::Resolved(Rc::new(summaries::Summary::external(function)))),
            mutable_receiver: false,
            parameters: vec![],
            result: Type::Void,
            fallible: false,
            statements: vec![],
        });
    }
    for function in functions.iter_mut() {
        match function.lifetime.take() {
            Some(Body::Input(input)) => {
                let input = input.with_body(&function.statements, warn_allocations);
                if !input.callables {
                    let mut analysis = input.base.as_deref().expect("input has its body").clone();
                    analysis.statements(&input.statements, input.region, input.arena);
                    let mut function = CheckedFunction {
                        name: String::new(),
                        location: crate::ast::Location { line: 0, column: 0 },
                        id: function.id,
                        lifetime: None,
                        mutable_receiver: false,
                        parameters: vec![],
                        result: Type::Void,
                        fallible: false,
                        statements: vec![],
                    };
                    function.lifetime = Some(Body::Pending(Rc::new(analysis)));
                    checked.push(function);
                }
                program.templates.insert(function.id, input);
            }
            other => {
                checked.push(CheckedFunction {
                    name: String::new(),
                    location: crate::ast::Location { line: 0, column: 0 },
                    id: function.id,
                    lifetime: other,
                    mutable_receiver: false,
                    parameters: vec![],
                    result: Type::Void,
                    fallible: false,
                    statements: vec![],
                });
            }
        }
    }
    let roots: Vec<_> = program.templates.keys().copied().collect();
    for id in roots {
        program.request(id, &[]);
    }
    let mut finished = BTreeMap::new();
    while let Some(id) = program.pending.pop_front() {
        program.queued.remove(&id);
        program.current = id;
        let context = program.contexts[&id].clone();
        let input = program.templates[&context.function].clone();
        let mut analysis = input.base.as_deref().expect("input has its body").clone();
        analysis.function_id = id;
        let mut walk = Walk {
            program: &mut program,
            analysis,
            function: context.function,
            locals: BTreeMap::new(),
            returned: Values::new(),
            recoveries: Vec::new(),
            next_capture: input.parameters.len(),
            function_types: input.function_types.clone(),
        };
        for (index, (&ty, values)) in input.parameters.iter().zip(&context.arguments).enumerate() {
            let values = if matches!(ty, Type::Function(_)) {
                walk.bind(values)
            } else {
                walk.program.read(Flow::Parameter(context.function, index))
            };
            walk.locals.insert(index, values);
        }
        let statements = loop {
            let before = sizes(&walk.locals);
            let mut statements = input.statements.clone();
            walk.statements(&mut statements);
            if before == sizes(&walk.locals) {
                break statements;
            }
        };
        walk.program
            .write(Flow::Return(context.function), walk.returned);
        if let Some(error) = walk.program.failure.take() {
            return Err(error);
        }
        // 関数候補の収束中はIRだけを更新する。寿命の制約と要約は収束後に一度作る。
        finished.insert(id, (walk.analysis, statements, input.region, input.arena));
    }
    for (id, (mut analysis, statements, region, arena)) in finished {
        analysis.statements(&statements, region, arena);
        let body = if analysis.direct_calls.is_empty() {
            let summary = if let Some(summary) = analysis.forwarded_summary(&BTreeMap::new()) {
                summary
            } else {
                analysis.solve()?;
                analysis.summary()
            };
            warnings.extend(analysis.loop_warnings());
            Body::Resolved(Rc::new(summary))
        } else {
            Body::Pending(Rc::new(analysis))
        };
        checked.push(CheckedFunction {
            name: String::new(),
            location: crate::ast::Location { line: 0, column: 0 },
            id,
            lifetime: Some(body),
            mutable_receiver: false,
            parameters: vec![],
            result: Type::Void,
            fallible: false,
            statements: vec![],
        });
    }
    warnings.extend(summaries::check_program(&mut checked)?);
    warnings.sort_by_key(|warning| warning.location);
    warnings.dedup_by_key(|warning| warning.location);
    Ok(warnings)
}
