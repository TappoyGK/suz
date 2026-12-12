//! 関数値の候補を集め、寿命検査だけに使う呼び出し文脈を作る。
//! Cへ渡すIRは変更しない。fn仮引数は実引数で区別し、static fnは仕様の保存単位で合流する。
#[cfg(test)]
mod tests;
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

/// 共有した集合どうしの合流と、型による絞り込みの結果。同じ集合の組を多くの箇所で
/// 合わせるとき、箇所ごとに集合を写して要素を入れ直さない。
///
/// 集合は弱い参照で覚え、アドレスと大きさで引く。弱い参照がある間はアドレスが別の集合に
/// 使われず、集合は要素を足すことでしか変わらないので、アドレスと大きさが同じなら中身も同じ。
/// 強い参照を持たないので、保存単位の集合へ候補を足すときに、この表のために集合を写さない。
#[derive(Default)]
struct Shared {
    merges: std::collections::HashMap<(Identity, Identity), Remembered>,
    filters: std::collections::HashMap<(Identity, usize), Remembered>,
}
/// 覚えた検査用の関数。集合が残っている間だけ使う。`None` は使えない集合。
type Dispatcher = (std::rc::Weak<Set>, Option<usize>);
/// 集合のアドレスと大きさ。
type Identity = (usize, usize);
fn identity(set: &Rc<Set>) -> Identity {
    (Rc::as_ptr(set) as usize, set.len())
}
/// 表に覚えた入力と結果。結果が入力のどちらかと同じなら弱い参照だけを持ち、
/// 新しく作った集合なら、ほかの箇所でも使えるように強い参照で持つ。
struct Remembered {
    inputs: Vec<std::rc::Weak<Set>>,
    result: std::rc::Weak<Set>,
    /// 新しく作った結果を残しておくための参照。読み出しには `result` を使う。
    _created: Option<Rc<Set>>,
}
impl Remembered {
    fn new(inputs: &[&Rc<Set>], result: &Rc<Set>) -> Self {
        let created =
            (!inputs.iter().any(|input| Rc::ptr_eq(input, result))).then(|| result.clone());
        Self {
            inputs: inputs.iter().map(|input| Rc::downgrade(input)).collect(),
            result: Rc::downgrade(result),
            _created: created,
        }
    }
    /// 入力がまだ残っていて、結果も取り出せるときだけ使う。
    fn get(&self) -> Option<Rc<Set>> {
        if self.inputs.iter().any(|input| input.strong_count() == 0) {
            return None;
        }
        self.result.upgrade()
    }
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
    /// 候補の集合ごとの呼び出し（[`Program::dispatcher`]）を作った回数。
    pub dispatchers: usize,
    /// 診断の由来の関数を展開して検査し直した回数。
    pub reruns: usize,
    /// すべての呼び出しを展開する元の形で検査し直した回数。
    pub fallbacks: usize,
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
                // 元の合流と同じく、同じ候補は入れる側の値（関数値を作った位置）で上書きする。
                // 入れる候補がすでに同じ値ですべてあれば、共有中の集合を写さない。
                if values.len() <= SMALL_SET && contains(set, &values) {
                    continue;
                }
                if values.len() <= SMALL_SET {
                    if Rc::strong_count(set) > 1 {
                        count(|c| c.copied += set.len());
                    }
                    let target = Rc::make_mut(set);
                    for (key, value) in values.iter() {
                        target.insert(key.clone(), value.clone());
                        count(|c| c.copied += 1);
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

/// `values` の候補が、どれも同じ値で `set` にあるかどうか。捕捉を持つ候補は値を比べず、ないものとする。
fn contains(set: &Set, values: &Set) -> bool {
    values.iter().all(|(key, value)| {
        set.get(key).is_some_and(|known| {
            known.site == value.site && known.captures.is_empty() && value.captures.is_empty()
        })
    })
}

/// 共有した2つの集合の和を、同じ組について1回だけ作る。
fn shared_union(left: &Rc<Set>, right: &Rc<Set>) -> Rc<Set> {
    let key = (identity(left), identity(right));
    if let Some(result) =
        SHARED.with(|shared| shared.borrow().merges.get(&key).and_then(Remembered::get))
    {
        return result;
    }
    // 同じ候補は右（入れる側）の値を使う。
    let result = if contains(left, right) {
        left.clone()
    } else if left.keys().all(|key| right.contains_key(key)) {
        right.clone()
    } else if left.len() >= right.len() {
        let mut result = (**left).clone();
        count(|c| c.copied += left.len());
        for (key, value) in right.iter() {
            result.insert(key.clone(), value.clone());
            count(|c| c.copied += 1);
        }
        Rc::new(result)
    } else {
        let mut result = (**right).clone();
        count(|c| c.copied += right.len());
        for (key, value) in left.iter() {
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
            .insert(key, Remembered::new(&[left, right], &result))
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
    let key = (identity(set), shape);
    if let Some(result) =
        SHARED.with(|shared| shared.borrow().filters.get(&key).and_then(Remembered::get))
    {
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
            .insert(key, Remembered::new(&[set], &result))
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
    /// 呼び出しの箇所では、候補の集合ごとの呼び出しを1つ置き、候補への展開はその中で1回だけ行う。
    /// 偽のときは、箇所ごとに候補の数だけ展開する（違反と警告の表示に使う、元の形）。
    aggregate: bool,
    /// 候補の集合と関数の型から、その集合を呼ぶ検査用の関数へ。集合はアドレスで引くので保持しておく。
    /// 使えない集合（捕捉を持つ候補がある）は `None` を覚える。集合は [`Shared`] と同じく
    /// 弱い参照で覚え、アドレスと大きさで引く。
    dispatchers: BTreeMap<(Identity, Type, Type), Dispatcher>,
    /// 検査用の関数が呼ぶ候補。本体の中では [`DISPATCH_LOCAL`] の局所変数として読む。
    dispatch_sets: BTreeMap<usize, Values>,
    /// 候補の集合ごとの呼び出しを使わず、箇所ごとに候補へ展開する関数。
    /// 診断がその関数の呼び出しの候補に由来したとき、元の形の注記を作るために加える。
    expanded: BTreeSet<usize>,
}
/// 候補の集合を呼ぶ検査用の関数の中で、呼ぶ候補を置く局所変数の番号。
/// 捕捉の番号（`usize::MAX` から下へ数える）と、ソースの局所変数の番号のどちらとも重ならない。
const DISPATCH_LOCAL: usize = usize::MAX / 2;
/// 候補の集合ごとの呼び出しの注記に付ける印。後ろに呼び出し元の関数の番号を続ける。
/// 原文の名前や文に現れない文字で始める。
const DISPATCH_MARK: &str = "\u{0}dispatch:";
/// 検査用の関数の中で候補を呼ぶ箇所の注記に付ける印。
const DISPATCH_INNER: &str = "\u{0}dispatch-inner";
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
    /// 同じ候補の集合を、同じ関数の型で呼ぶ箇所が共有する検査用の関数を返す。
    /// 本体は、仮引数をそのまま渡して候補をすべて呼ぶ1つの呼び出しで、候補への展開と
    /// 候補の要約の適用はこの関数の中で1回だけ行う。呼び出しの箇所では、この関数の要約を
    /// 適用する。生成Cは変えない（寿命の検査だけに使う）。
    fn dispatcher(
        &mut self,
        set: &Rc<Set>,
        target: Type,
        shape: usize,
        result: Type,
        location: Location,
        template: &Input,
    ) -> Option<usize> {
        let key = (identity(set), target, result);
        if let Some((remembered, id)) = self.dispatchers.get(&key)
            && remembered.strong_count() > 0
        {
            return *id;
        }
        if set.values().any(|bound| !bound.captures.is_empty()) {
            self.dispatchers.insert(key, (Rc::downgrade(set), None));
            return None;
        }
        count(|c| c.dispatchers += 1);
        let types = template.function_types.borrow();
        let required = &types[shape];
        let parameters = required.parameters.clone();
        let errors = required.errors.clone();
        drop(types);
        let arguments = parameters
            .iter()
            .enumerate()
            .map(|(index, &ty)| CheckedExpression {
                proof: 0,
                ty,
                value: Value::Local(index),
            })
            .collect();
        let call = CheckedExpression {
            proof: 0,
            ty: result,
            value: Value::Invoke {
                location,
                target: Box::new(CheckedExpression {
                    proof: 0,
                    ty: target,
                    value: Value::Local(DISPATCH_LOCAL),
                }),
                arguments,
            },
        };
        let statements = vec![if result == Type::Void {
            CheckedStatement::Expression(call)
        } else {
            CheckedStatement::Return {
                value: call,
                location,
            }
        }];
        let id = self.next;
        self.next += 1;
        let input = Input {
            base: None,
            structs: template.structs.clone(),
            function_id: id,
            callables: true,
            parameter_metadata: parameters.iter().map(|&ty| (ty, location, false)).collect(),
            end: location,
            region: 0,
            arena: None,
            parameters,
            name: String::new(),
            location,
            result,
            errors,
            function_types: template.function_types.clone(),
            statements: Vec::new(),
        };
        self.templates
            .insert(id, input.with_body(&statements, self.warn_allocations));
        self.dispatch_sets
            .insert(id, BTreeMap::from([(vec![], set.clone())]));
        self.dispatchers.insert(key, (Rc::downgrade(set), Some(id)));
        Some(id)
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

// 試験で、候補の集合ごとの呼び出しを使うかどうかを固定する（元の形へ戻して比べない）。
#[cfg(test)]
thread_local! {
    pub(super) static FORCE_AGGREGATE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// 寿命の検査。候補の集合ごとの呼び出しで検査し、違反と警告の由来は必要なときだけ元の形で作る。
///
/// 候補の集合ごとの呼び出しを通った効果は、注記に印を持つ。選んだ違反と警告のどれにも印が
/// なければ、その診断は候補の集合ごとの呼び出しに由来せず、元の形の検査と同じになる。
/// 印があれば、印の示す関数の呼び出しだけを箇所ごとの展開に戻して検査し直す。
/// 診断を作るたびに、その由来の箇所だけを展開するので、違反を含むプログラムでも
/// 展開は診断に関わる関数に限られる。
pub(in crate::check) fn check_program(
    functions: &mut [CheckedFunction],
    external: std::ops::Range<usize>,
    externs: &[crate::ast::ExternFunction],
    warn_allocations: bool,
) -> Result<Vec<crate::check::ir::ArenaWarning>, Diagnostic> {
    #[cfg(test)]
    if let Some(aggregate) = FORCE_AGGREGATE.with(|force| force.get()) {
        let expanded = BTreeSet::new();
        return run(
            functions,
            external,
            externs,
            warn_allocations,
            aggregate,
            &expanded,
        );
    }
    let saved: Vec<_> = functions
        .iter()
        .map(|function| function.lifetime.clone())
        .collect();
    let restore = |functions: &mut [CheckedFunction]| {
        for (function, lifetime) in functions.iter_mut().zip(&saved) {
            function.lifetime = lifetime.clone();
        }
    };
    let mut expanded = BTreeSet::new();
    loop {
        let result = run(
            functions,
            external.clone(),
            externs,
            warn_allocations,
            true,
            &expanded,
        );
        let mut marks = Marks::default();
        match &result {
            Ok(warnings) => {
                for warning in warnings {
                    marks.find(&warning.message);
                    for related in &warning.related {
                        marks.diagnostic(related);
                    }
                }
            }
            Err(error) => marks.diagnostic(error),
        }
        if !marks.found {
            return result;
        }
        restore(functions);
        let before = expanded.len();
        expanded.extend(marks.functions);
        if expanded.len() == before {
            // 印が検査用の関数の中の呼び出しだけを示す（呼び出し元を通らずにその関数の中で
            // 作った診断）か、展開しても印が残るときは、元の形で検査する。
            count(|c| c.fallbacks += 1);
            return run(
                functions,
                external,
                externs,
                warn_allocations,
                false,
                &BTreeSet::new(),
            );
        }
        count(|c| c.reruns += 1);
    }
}

/// 診断に残った由来の印。
#[derive(Default)]
struct Marks {
    found: bool,
    functions: BTreeSet<usize>,
}
impl Marks {
    fn diagnostic(&mut self, diagnostic: &Diagnostic) {
        self.find(diagnostic.message());
        for related in &diagnostic.related {
            self.diagnostic(related);
        }
    }
    fn find(&mut self, text: &str) {
        self.found |= text.contains(DISPATCH_INNER);
        for (at, _) in text.match_indices(DISPATCH_MARK) {
            self.found = true;
            let digits: String = text[at + DISPATCH_MARK.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(function) = digits.parse() {
                self.functions.insert(function);
            }
        }
    }
}

fn run(
    functions: &mut [CheckedFunction],
    external: std::ops::Range<usize>,
    externs: &[crate::ast::ExternFunction],
    warn_allocations: bool,
    aggregate: bool,
    expanded: &BTreeSet<usize>,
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
        aggregate,
        expanded: expanded.clone(),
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
            builtin: None,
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
                        builtin: None,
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
                    builtin: None,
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
        if let Some(values) = walk.program.dispatch_sets.get(&context.function) {
            walk.locals.insert(DISPATCH_LOCAL, values.clone());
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
            builtin: None,
        });
    }
    warnings.extend(summaries::check_program(&mut checked)?);
    warnings.sort_by_key(|warning| warning.location);
    warnings.dedup_by_key(|warning| warning.location);
    Ok(warnings)
}
