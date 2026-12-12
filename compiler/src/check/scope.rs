//! 名前から束縛・定数・関数宣言を引くスコープを保持する。汎用検査の状態と診断の出力先も共有する。
//!
//! 利用元: [`crate::check::functions`]、[`crate::check::statements`]、[`crate::check::expression`]。

use super::statements::Binding;
use crate::ast::{IntegerType, Type};
use std::{collections::BTreeMap, rc::Rc};

mod ranges;

#[derive(Clone)]
pub(super) struct Signature {
    pub type_parameters: usize,
    // 診断用の名前は汎用宣言だけに保持し、署名を複製するときも共有する。
    pub type_parameter_names: Option<Rc<Vec<String>>>,
    pub needs: Vec<crate::ast::generics::Need>,
    pub parameter_names: Option<Rc<Vec<String>>>,
    /// 契約を持つ関数の仮引数寸法名（最初の出現のみ）: `(寸法名, 仮引数位置, 次元位置)`。
    pub dimension_names: Option<Rc<Vec<(String, usize, usize)>>>,
    pub contracts: Vec<crate::ast::Contract>,
    pub method: Option<crate::ast::Method>,
    pub external: bool,
    /// `interrupt fn` で宣言した関数。Cへ渡す関数ポインタにできる（[interrupt.pass]）。
    pub interrupt: bool,
    pub id: usize,
    pub parameters: Vec<Type>,
    pub result: Type,
    pub errors: Vec<crate::ast::ErrorVariant>,
    /// `.sif` に宣言していないメソッドを呼べる範囲（[`crate::ast::Function::visible_lines`]）。
    pub visible_lines: Option<Rc<[(usize, usize, bool)]>>,
}

impl Signature {
    pub fn declares(&self, family: super::generic::Family) -> bool {
        self.parameters
            .iter()
            .chain([&self.result])
            .any(|ty| super::generic::Family::of(ty.leaf()) == Some(family))
    }
    pub fn is_generic(&self) -> bool {
        self.result.leaf().generic() || self.parameters.iter().any(|t| t.leaf().generic())
    }
}

type RedundantHandlers = BTreeMap<(usize, usize), Vec<crate::Diagnostic>>;

/// 原子セルとつまみの検査の状態（[atomic.copy]・[runtime.knob]）。
#[derive(Default)]
pub(super) struct Cells {
    /// 次に検査する式が、原子セル・つまみの値を置ける位置（`new` の被演算子・構造体リテラルの
    /// フィールド・セルの操作の受け手）か（[atomic.copy]）。式の検査の入口で取り出して戻す。
    pub slot: std::cell::Cell<bool>,
    /// 作成・操作したつまみの値の型。生成Cでセルの型と操作を出力する（[runtime.knob]）。
    pub knobs: std::cell::RefCell<std::collections::BTreeSet<crate::ast::KnobLeaf>>,
}

// 診断とランタイム定数の出力先を、字句スコープ間で共有する。
#[derive(Clone, Default)]
pub(super) struct Outputs {
    pub folded_arithmetic: Rc<std::cell::RefCell<Vec<crate::ast::Location>>>,
    pub divisions: Rc<std::cell::RefCell<std::collections::BTreeSet<(usize, usize)>>>,
    pub float_sat_nans: Rc<std::cell::RefCell<std::collections::BTreeSet<(usize, usize)>>>,
    pub comparisons: Rc<std::cell::RefCell<BTreeMap<(usize, usize), bool>>>,
    pub constant_texts: Rc<std::cell::RefCell<std::collections::BTreeSet<super::ir::SharedText>>>,
    pub redundant_array_handlers: Rc<std::cell::RefCell<RedundantHandlers>>,
    /// C固有整数型のトップレベルfixの初期値。未使用でも生成Cで範囲を検査する。
    pub c_integer_constants: Rc<std::cell::RefCell<Vec<super::ir::CheckedExpression>>>,
    /// 検査の前に読んだ埋め込みのファイル。
    pub embeds: Rc<crate::embed::Embeds>,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Mode {
    #[default]
    Ordinary,
    GenericCheck,
    Instance(super::generic::GenericTypes),
}

/// 要求は宣言順に保持し、操作を検索するときだけ対象の型引数と名前で候補を絞る。
#[derive(Default)]
pub(super) struct Requirements {
    items: Vec<crate::ast::generics::Need>,
    operations: BTreeMap<(usize, bool), BTreeMap<String, Vec<usize>>>,
}
impl From<Vec<crate::ast::generics::Need>> for Requirements {
    fn from(items: Vec<crate::ast::generics::Need>) -> Self {
        // 少数の要求はそのまま照合できる。小さな汎用関数に索引の確保を課さない。
        if items.len() <= crate::ast::generics::SMALL_NEEDS {
            return Self {
                items,
                ..Self::default()
            };
        }
        let mut operations: BTreeMap<_, BTreeMap<_, Vec<_>>> = BTreeMap::new();
        for (id, need) in items.iter().enumerate() {
            let (method, name, _) = need.operation_key();
            operations
                .entry((need.parameter, method))
                .or_default()
                .entry(name.to_owned())
                .or_default()
                .push(id);
        }
        Self { items, operations }
    }
}
impl std::ops::Deref for Requirements {
    type Target = [crate::ast::generics::Need];
    fn deref(&self) -> &Self::Target {
        &self.items
    }
}
impl Requirements {
    pub fn candidates(
        &self,
        parameter: usize,
        method: bool,
        name: &str,
    ) -> impl Iterator<Item = &crate::ast::generics::Need> {
        let small = self
            .items
            .iter()
            .take(if self.operations.is_empty() {
                self.items.len()
            } else {
                0
            })
            .filter(move |need| {
                let (kind, operation, _) = need.operation_key();
                need.parameter == parameter && kind == method && operation == name
            });
        self.operations
            .get(&(parameter, method))
            .and_then(|names| names.get(name))
            .into_iter()
            .flatten()
            .map(|&id| &self.items[id])
            .chain(small)
    }
}

/// 名前付き型引数の検査状態。通常のスコープ複製では一つの参照だけを引き継ぐ。
#[derive(Clone, Default)]
pub(super) struct NamedTypes {
    /// 名前付き型引数の具体化。汎用定義の検査ではNoneとし、type_parametersとneedsを使う。
    pub type_arguments: Option<Rc<Vec<Type>>>,
    pub type_parameters: Rc<Vec<crate::ast::generics::TypeParameter>>,
    pub needs: Rc<Requirements>,
    pub instantiation_path: Rc<Vec<(usize, Vec<Type>)>>,
    /// `match type` の分岐の中で、型引数を置き換える型。型引数の具体化より先に適用する。
    pub substitution: Option<Rc<Vec<Type>>>,
}

#[derive(Clone)]
pub(super) struct Scope {
    pub array_bounds: super::arrays::bounds::State,
    pub ref_captured: Rc<std::cell::RefCell<std::collections::BTreeSet<usize>>>,
    pub named: Rc<NamedTypes>,

    // 定義のないプログラムでは、演算子用の型ヒント取得を省く。
    pub has_operator_methods: bool,
    // 定数初期値では、演算子構文による関数呼び出しも拒否する。
    pub constant_initializer: bool,
    pub arena_depth: usize,
    pub lifetime_used: Rc<std::cell::Cell<bool>>,
    // 本体にポインタがなくても、呼び出し先の一時確保を蓄積警告へ伝える。
    pub calls_used: Rc<std::cell::Cell<bool>>,
    // ループがないプログラムでは、寿命検査だけを行い蓄積警告の情報を作らない。
    pub program_loops_used: Rc<std::cell::Cell<bool>>,
    pub program_references_used: Rc<std::cell::Cell<bool>>,
    pub callables_used: Rc<std::cell::Cell<bool>>,
    pub trusted_block: bool,
    /// セルの値（`atomic 式`・`knob 式` の式）を検査している間の、生成式の判定の文脈
    /// （[atomic.init]・[knob.init]）。値の末尾の `matchexpr type` は、選んだ腕で判定する。
    pub cell_value: std::cell::RefCell<Option<Rc<super::atomic::CellContext>>>,
    // 最も内側のerror腕の成功型。関数の戻り値型とは独立し、クロージャ境界で解除する。
    pub recovery: Option<Type>,
    // 式のerror腕からbreak・continueできるかを調べるため、文のループ深さを渡す。
    pub loop_depth: usize,
    // 検査中の関数で、現在の位置から出口までに実行しうる後始末の本体と、errdeferかどうか。
    pub cleanups: Vec<(Rc<Vec<crate::ast::Statement>>, bool)>,
    // 後始末の本体の検査中。本体の外へ抜ける制御移動とerrdeferを拒否する。
    pub in_cleanup: bool,
    // spawnの本体の検査中。本体の外へ抜ける制御移動を [parallel.escape] として拒否する。
    pub in_spawn: bool,
    /// `parallel for` の本体の直下のループの深さ（[parallel.for-escape]）。
    pub parallel_for_depth: Option<usize>,
    /// 次に検査する `for` が `parallel for` なら、その `for` の位置。対象が配列でなければ、
    /// [for.pair-target] などより先に [parallel.for] をこの位置で報告する。
    pub parallel_for_location: Option<crate::ast::Location>,
    /// `fix` の配列の束縛の由来（[array.disjoint-proof]）。
    pub origins: Rc<std::cell::RefCell<BTreeMap<usize, super::disjoint::Origin>>>,
    pub function_types: Rc<std::cell::RefCell<Vec<crate::ast::FunctionType>>>,
    pub mode: Mode,
    pub deferred: Option<Rc<std::cell::RefCell<Vec<super::generic::Deferred>>>>,
    // 起点の呼び出しから、この具体化までの共有可能な経路。
    pub generic_calls: Option<Rc<super::generic::CallTrace>>,
    pub instances: Rc<std::cell::RefCell<super::generic::Instances>>,
    // 式のポインターを鍵とするキャッシュは、一回のヒント取得と一つの型代入の間だけ保持する。
    pub type_hints: Rc<std::cell::RefCell<BTreeMap<usize, Option<Type>>>>,
    /// 原子セルとつまみの検査の状態。値ブロックの入れ子でScopeを大きくしないよう1つにまとめる。
    pub cells: Rc<Cells>,
    pub float_hints: Rc<std::cell::RefCell<BTreeMap<usize, bool>>>,
    pub hint_depth: Rc<std::cell::Cell<usize>>,
    pub outputs: Outputs,
    pub locals: BTreeMap<String, Binding>,
    // 未確定の宣言を含む本体だけ、回復時の削除と別名更新に使う索引を保持する。
    pub recovery_locals: BTreeMap<usize, String>,
    pub recovery_references: std::collections::BTreeSet<usize>,
    // 入れ子の失敗で無効化した実束縛。外側の回復へ渡す差分を失敗時だけ記録する。
    pub recovery_removed: Vec<(String, Binding)>,
    /// 一括配列生成の検査中だけ一時的に束縛する軸変数・仮ローカルと ID カウンタ（`Scope::clone` を避ける）。
    pub bulk_scope: Rc<std::cell::RefCell<BulkScope>>,
    pub value_captures: std::collections::BTreeSet<String>,
    pub uncaptured: std::collections::BTreeSet<String>,
    // 不変の宣言は共有し、ローカル束縛の状態だけを複製する。
    pub constants: Rc<BTreeMap<String, Binding>>,
    /// 値を確定できなかった束縛。利用箇所で値を仮定せず、元の違反を返す。
    pub invalid_constants: Rc<BTreeMap<String, crate::Diagnostic>>,
    /// 値が未確定でも、明示注釈や既存の束縛から独立に分かる型。
    pub unavailable_types: Rc<BTreeMap<String, Type>>,
    /// 上下限を確定できなかった値域。仮の上下限を意味検査へ渡さない。
    pub invalid_ranges: Rc<BTreeMap<usize, crate::Diagnostic>>,
    pub enums: Rc<Vec<crate::ast::EnumDeclaration>>,
    pub enum_names: Rc<BTreeMap<String, usize>>,
    pub ranges: Rc<Vec<crate::ast::RangeDeclaration>>,
    pub range_names: Rc<BTreeMap<String, usize>>,
    pub structs: Rc<super::type_parameters::structs::Structs>,
    pub functions: Rc<BTreeMap<String, Rc<Signature>>>,
    pub functions_by_id: Rc<Vec<Option<Rc<Signature>>>>,
    /// 構造体宣言IDごとの二項演算子メソッド署名一覧（`validate_instantiation` の全関数走査を避ける）。
    pub operator_methods_by_owner: Rc<BTreeMap<usize, Vec<Rc<Signature>>>>,
    pub result: Type,
    pub errors: Rc<Vec<crate::ast::ErrorVariant>>,
    pub current_ensures: Rc<Vec<crate::ast::Contract>>,
}
impl Scope {
    /// 独立したクロージャー本体へ宣言と出力先だけを引き継ぐ。外側の全ローカルは複製しない。
    pub fn for_closure(&self) -> Self {
        Self {
            array_bounds: Default::default(),
            ref_captured: Default::default(),
            named: self.named.clone(),
            has_operator_methods: self.has_operator_methods,
            constant_initializer: self.constant_initializer,
            arena_depth: self.arena_depth,
            lifetime_used: self.lifetime_used.clone(),
            calls_used: self.calls_used.clone(),
            program_loops_used: self.program_loops_used.clone(),
            program_references_used: self.program_references_used.clone(),
            callables_used: self.callables_used.clone(),
            trusted_block: self.trusted_block,
            cell_value: Default::default(),
            recovery: self.recovery,
            loop_depth: self.loop_depth,
            cleanups: Vec::new(),
            in_cleanup: false,
            in_spawn: false,
            parallel_for_depth: None,
            parallel_for_location: None,
            origins: self.origins.clone(),
            function_types: self.function_types.clone(),
            mode: self.mode,
            deferred: self.deferred.clone(),
            generic_calls: self.generic_calls.clone(),
            instances: self.instances.clone(),
            type_hints: Default::default(),
            cells: Default::default(),
            float_hints: Default::default(),
            hint_depth: Default::default(),
            outputs: self.outputs.clone(),
            locals: Default::default(),
            recovery_locals: Default::default(),
            recovery_references: Default::default(),
            recovery_removed: Default::default(),
            bulk_scope: self.bulk_scope.clone(),
            value_captures: Default::default(),
            uncaptured: Default::default(),
            constants: self.constants.clone(),
            invalid_constants: self.invalid_constants.clone(),
            unavailable_types: self.unavailable_types.clone(),
            invalid_ranges: self.invalid_ranges.clone(),
            enums: self.enums.clone(),
            enum_names: self.enum_names.clone(),
            ranges: self.ranges.clone(),
            range_names: self.range_names.clone(),
            structs: self.structs.clone(),
            functions: self.functions.clone(),
            functions_by_id: self.functions_by_id.clone(),
            operator_methods_by_owner: self.operator_methods_by_owner.clone(),
            result: self.result,
            errors: self.errors.clone(),
            current_ensures: self.current_ensures.clone(),
        }
    }

    pub fn insert_local(&mut self, name: String, binding: Binding) -> Option<Binding> {
        self.array_bounds
            .mutable_names
            .set(binding.id, binding.mutable);
        if !self.invalid_constants.is_empty() || !self.invalid_ranges.is_empty() {
            if let Some(previous) = self.locals.get(&name) {
                self.recovery_locals.remove(&previous.id);
                self.recovery_references.remove(&previous.id);
            }
            self.recovery_locals.insert(binding.id, name.clone());
            if self.structs.contains_arena_references(binding.ty) {
                self.recovery_references.insert(binding.id);
            }
        }
        self.locals.insert(name, binding)
    }

    pub fn remove_local(&mut self, name: &str) -> Option<Binding> {
        let binding = self.locals.remove(name)?;
        self.recovery_locals.remove(&binding.id);
        self.recovery_references.remove(&binding.id);
        Some(binding)
    }

    /// 失敗した文が導入した束縛だけを除く。forの一時変数も同じID空間に属する。
    pub fn rollback_locals(&mut self, first_id: usize) {
        for (_, name) in self.recovery_locals.split_off(&first_id) {
            self.locals.remove(&name);
        }
        self.recovery_references.split_off(&first_id);
    }

    pub fn aliased_locals(&self, calls: bool) -> Vec<&String> {
        let captured = self.ref_captured.borrow();
        self.recovery_references
            .iter()
            .chain(
                captured
                    .iter()
                    .filter(|id| calls && !self.recovery_references.contains(id)),
            )
            .filter_map(|id| self.recovery_locals.get(id))
            .collect()
    }

    pub fn contains_function(&self, ty: Type) -> bool {
        self.structs.contains_function(ty)
    }
    pub fn intern_function(&self, signature: crate::ast::FunctionType) -> Type {
        Type::StaticFunction(self.structs.shapes.intern(signature))
    }

    pub fn function_by_id(&self, id: usize) -> Option<&Rc<Signature>> {
        self.functions_by_id
            .get(id)
            .and_then(Option::as_ref)
            .or_else(|| {
                let declared = self.instances.borrow().declared_function(id)?;
                self.functions_by_id.get(declared).and_then(Option::as_ref)
            })
    }

    #[inline(never)]
    pub fn get_type(&self, name: &str) -> Option<Type> {
        {
            let bulk = self.bulk_scope.borrow();
            if !bulk.locals.is_empty()
                && let Some(binding) = bulk.locals.get(name)
            {
                return Some(binding.ty);
            }
        }
        self.locals
            .get(name)
            .or_else(|| self.constants.get(name))
            .map(|b| b.ty)
            .or_else(|| self.unavailable_types.get(name).copied())
    }
    #[inline(never)]
    pub fn get(&self, name: &str) -> Option<Binding> {
        {
            let bulk = self.bulk_scope.borrow();
            if !bulk.locals.is_empty()
                && let Some(binding) = bulk.locals.get(name)
            {
                return Some(binding.clone());
            }
        }
        self.locals
            .get(name)
            .or_else(|| self.constants.get(name))
            .cloned()
    }
    pub fn contains_key(&self, name: &str) -> bool {
        {
            let bulk = self.bulk_scope.borrow();
            if !bulk.locals.is_empty() && bulk.locals.contains_key(name) {
                return true;
            }
        }
        self.locals.contains_key(name) || self.constants.contains_key(name)
    }
    pub fn alloc_bulk_id(&self) -> usize {
        let next_id = &self.bulk_scope.borrow().next_id;
        let id = next_id.get();
        next_id.set(id + 1);
        id
    }
    pub fn substitute(
        &self,
        ty: Type,
        arguments: &[Type],
        location: crate::ast::Location,
    ) -> Result<Type, crate::Diagnostic> {
        self.structs
            .resolve_with_parameters(ty, arguments, location, &self.named.type_parameters)
    }
    /// `typeof(式)` を、式を評価せずに検査して得た静的な型に置き換える。要求型は流し込まず、
    /// 決まらない数値リテラルには [type.literal-default] の既定型を使う。
    fn type_of(
        &self,
        id: usize,
        location: crate::ast::Location,
    ) -> Result<Type, crate::Diagnostic> {
        let expression = self.structs.typeof_expression(id).clone();
        if self.structs.typeof_active.borrow().contains(&id) {
            return Err(expression.start_location().error(
                crate::ErrorKind::InvalidSource,
                crate::diagnostic!("type.typeof", "typeof depends on its own type"),
            ));
        }
        // 検査に失敗した束縛でも、型注釈で型が決まっていれば、その型とする（[diagnostic.dependent]）。
        if let crate::ast::ExpressionKind::Name(name) = &expression.kind
            && !self.contains_key(name)
            && self.invalid_constants.contains_key(name)
            && let Some(&ty) = self.unavailable_types.get(name)
        {
            return Ok(ty);
        }
        self.structs.typeof_active.borrow_mut().push(id);
        // 式は評価しないため、式の中の汎用呼び出しの具体化を生成するコードへ残さない。
        let instances = self.instances.borrow().clone();
        let checked = super::expression::expression(&expression, None, self);
        *self.instances.borrow_mut() = instances;
        self.structs.typeof_active.borrow_mut().pop();
        let ty = match checked?.ty {
            Type::GenericInt | Type::GenericFloat | Type::Numeric(_) => {
                super::expression::default_type(&expression, self)
            }
            ty => ty,
        };
        if matches!(ty, Type::Void | Type::Function(_)) {
            return Err(location.error(
                crate::ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "type.typeof",
                    "typeof requires an expression with a storable value type"
                ),
            ));
        }
        Ok(ty)
    }
    pub fn method_arguments(&self, ty: Type) -> Vec<Type> {
        if let Type::Struct(id) = ty.pointee().unwrap_or(ty)
            && let Some(app) = &self.structs.get(id).application
        {
            return app.arguments.clone();
        }
        Vec::new()
    }
    pub fn method_owner_name(&self, ty: Type) -> String {
        if let Type::Struct(id) = ty.pointee().unwrap_or(ty)
            && let Some(app) = &self.structs.get(id).application
        {
            return self.structs.get(app.declaration).name.clone();
        }
        self.type_name(ty.pointee().unwrap_or(ty))
    }
    #[inline]
    pub fn resolve_type_at(
        &self,
        ty: Type,
        location: crate::ast::Location,
    ) -> Result<Type, crate::Diagnostic> {
        if let Type::StaticOf(id) = ty {
            return self.type_of(id, location);
        }
        if let Type::Range(r) = ty {
            self.require_range(r.id)?;
            return Ok(Type::Range(self.ranges[r.id].ty));
        }
        if !matches!(
            ty,
            Type::Parameter(_)
                | Type::Application(_)
                | Type::Struct(_)
                | Type::Pointer { .. }
                | Type::Array(_)
                | Type::ArrayRef { .. }
                | Type::StaticShape(_)
                | Type::Shape(_)
                | Type::InterruptShape(..)
                | Type::StaticFunction(_)
                | Type::Function(_)
        ) {
            return Ok(match self.mode {
                Mode::Instance(types) => types.resolve(ty),
                Mode::Ordinary | Mode::GenericCheck => ty,
            });
        }
        if let Some(ty) = self.structs.plain_shape(ty) {
            self.require_type_ranges(ty)?;
            return Ok(ty);
        }
        if self.structs.shapes.has_generics {
            super::type_parameters::shape_requirements(ty, self, location)?;
        }
        let ty = match &self.named.substitution {
            Some(substitution) => self.substitute(ty, substitution, location)?,
            None => ty,
        };
        let ty = self.substitute(
            ty,
            self.named
                .type_arguments
                .as_deref()
                .map_or(&[], Vec::as_slice),
            location,
        )?;
        let ty = match self.mode {
            Mode::Instance(types) => types.resolve(ty),
            Mode::Ordinary | Mode::GenericCheck => ty,
        };
        self.require_type_ranges(ty)?;
        super::type_parameters::struct_requirements(ty, self, location)?;
        Ok(ty)
    }
    pub fn generic_check(&self) -> bool {
        matches!(self.mode, Mode::GenericCheck)
    }
    pub fn instance(&self) -> bool {
        matches!(self.mode, Mode::Instance(_))
    }

    pub fn type_name(&self, ty: Type) -> String {
        match ty {
            Type::Atomic(leaf) => format!("atomic {}", self.type_name(leaf.ty())),
            Type::Knob(leaf) => format!("knob {}", self.type_name(leaf.ty())),
            Type::Array(id) => {
                let (element_ty, soa, dims) = {
                    let arrays = self.structs.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.element,
                        array.soa,
                        array.format_dims(&self.enums, &self.ranges, &|id| {
                            self.type_name(Type::Parameter(id))
                        }),
                    )
                };
                let element = self.type_name(element_ty);
                let soa = if soa { "soa " } else { "" };
                if let Some(dims) = dims {
                    format!("{soa}[{element}; {dims}]")
                } else {
                    format!("{soa}[{element}]")
                }
            }
            Type::ArrayRef {
                id,
                mutable,
                nilable,
            } => {
                let (element_ty, soa, dims) = {
                    let arrays = self.structs.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.element,
                        array.soa,
                        array.format_dims(&self.enums, &self.ranges, &|id| {
                            self.type_name(Type::Parameter(id))
                        }),
                    )
                };
                let element = self.type_name(element_ty);
                let soa = if soa { "soa " } else { "" };
                let prefix = if mutable { "#" } else { "." };
                let suffix = if nilable { "?" } else { "" };
                if let Some(dims) = dims {
                    format!("{soa}{prefix}[{element}; {dims}]{suffix}")
                } else {
                    format!("{soa}{prefix}[{element}]{suffix}")
                }
            }
            Type::Parameter(id) => self
                .named
                .type_parameters
                .get(id)
                .map_or_else(|| "type parameter".into(), |p| p.name.clone()),
            Type::Pointer { .. } => format!(
                "{}{} {}",
                if ty.is_readonly_pointer() {
                    "ref"
                } else {
                    "mut"
                },
                if ty.is_nilable() { "?" } else { "" },
                self.type_name(ty.pointee().unwrap())
            ),
            Type::Enum(ty) => self.enums[ty.id].name.clone(),
            Type::Range(ty) => self.ranges[ty.id].name.clone(),
            Type::Struct(id) => {
                let declaration = self.structs.get(id);
                if declaration.symbolic {
                    self.structs
                        .name_with_parameters(ty, &self.named.type_parameters)
                } else {
                    declaration.name.clone()
                }
            }
            Type::StaticFunction(id) | Type::Function(id) => {
                let prefix = if matches!(ty, Type::StaticFunction(_)) {
                    "static fn"
                } else {
                    "fn"
                };
                if let Some(app) = self.structs.shapes.origin(id) {
                    let declaration = &self.structs.shapes.declarations[app.declaration];
                    let arguments = if app.arguments.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "[{}]",
                            app.arguments
                                .iter()
                                .map(|ty| self.type_name(*ty))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    };
                    return format!("{prefix} {}{arguments}", declaration.name);
                }
                // 名前のない推論型では、違いが分かるよう仮引数と戻り値を表示する。
                let types = self.function_types.borrow();
                let signature = &types[id];
                let parameters = signature
                    .parameters
                    .iter()
                    .map(|&ty| self.type_name(ty))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{prefix}({parameters}) -> {}",
                    self.type_name(signature.result)
                )
            }
            _ => ty.name().into(),
        }
    }
    pub fn is_type_name(&self, name: &str) -> bool {
        self.structs.shapes.contains_name(name)
            || self.enum_names.contains_key(name)
            || self.range_names.contains_key(name)
            || self.structs.contains_name(name)
    }
}
impl Default for Scope {
    fn default() -> Self {
        let structs = Rc::new(super::type_parameters::structs::Structs::default());
        Self {
            named: Rc::default(),
            has_operator_methods: false,
            constant_initializer: false,
            arena_depth: 0,
            lifetime_used: Default::default(),
            calls_used: Default::default(),
            program_loops_used: Default::default(),
            program_references_used: Default::default(),
            callables_used: Default::default(),
            trusted_block: false,
            cell_value: Default::default(),
            recovery: None,
            loop_depth: 0,
            cleanups: Vec::new(),
            in_cleanup: false,
            in_spawn: false,
            parallel_for_depth: None,
            parallel_for_location: None,
            origins: Default::default(),
            function_types: structs.shapes.types.clone(),
            mode: Default::default(),
            deferred: None,
            generic_calls: None,
            instances: Rc::default(),
            array_bounds: Default::default(),
            ref_captured: Default::default(),
            type_hints: Rc::default(),
            cells: Rc::default(),
            hint_depth: Rc::default(),
            float_hints: Rc::default(),
            outputs: Default::default(),
            locals: BTreeMap::new(),
            recovery_locals: Default::default(),
            recovery_references: Default::default(),
            recovery_removed: Default::default(),
            bulk_scope: Rc::new(std::cell::RefCell::new(BulkScope::default())),
            value_captures: Default::default(),
            uncaptured: Default::default(),
            constants: Rc::default(),
            invalid_constants: Rc::default(),
            unavailable_types: Rc::default(),
            invalid_ranges: Rc::default(),
            enums: Rc::default(),
            enum_names: Rc::default(),
            ranges: Rc::default(),
            range_names: Rc::default(),
            structs,
            functions: Rc::default(),
            functions_by_id: Rc::default(),
            operator_methods_by_owner: Rc::default(),
            result: Type::Integer(IntegerType::U8),
            errors: Rc::default(),
            current_ensures: Rc::default(),
        }
    }
}
pub(super) struct BulkScope {
    pub locals: BTreeMap<String, Binding>,
    pub next_id: Rc<std::cell::Cell<usize>>,
}
impl Default for BulkScope {
    fn default() -> Self {
        Self {
            locals: BTreeMap::new(),
            next_id: Rc::new(std::cell::Cell::new(1 << 30)),
        }
    }
}

impl std::ops::Index<&str> for Scope {
    type Output = Binding;
    fn index(&self, name: &str) -> &Binding {
        self.locals
            .get(name)
            .or_else(|| self.constants.get(name))
            .expect("checked binding name")
    }
}
