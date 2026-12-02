//! 汎用数値型の候補解決、具体化した関数の共有、呼び出し経路と検査作業量を管理する。
//!
//! 利用元: [`crate::check::functions`]、[`crate::check::expression`]。
//! 主な対象規則: `[num.fn-resolve]`。

mod analysis;
mod deferred;
pub(super) use deferred::{Analysis, Deferred};
pub(crate) mod domain;
mod validation;

use super::{
    expression,
    scope::{Scope, Signature},
};
use crate::{
    Diagnostic, ErrorKind,
    ast::{Expression, ExpressionKind, FloatType, IntegerType, Location, Type},
};
pub(super) use analysis::analyze;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub(super) use validation::validate;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum GenericIntType {
    Integer(IntegerType),
    Range(crate::ast::RangeType),
}
impl GenericIntType {
    pub fn to_type(self) -> Type {
        match self {
            Self::Integer(t) => Type::Integer(t),
            Self::Range(r) => Type::Range(r),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct GenericTypes {
    pub int: Option<GenericIntType>,
    pub float: Option<FloatType>,
}
impl GenericTypes {
    pub fn resolve(self, ty: Type) -> Type {
        match ty {
            Type::Pointer { .. } => self
                .resolve(ty.pointee().unwrap())
                .pointer()
                .with_readonly(ty.is_readonly_pointer())
                .with_nilable(ty.is_nilable()),
            Type::GenericInt => match self.int.expect("int declared in signature") {
                GenericIntType::Integer(t) => Type::Integer(t),
                GenericIntType::Range(r) => Type::Range(r),
            },
            Type::GenericFloat => Type::Float(self.float.expect("float declared in signature")),
            _ => ty,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Family {
    Int,
    Float,
}
impl Family {
    pub(super) fn of(ty: Type) -> Option<Self> {
        match ty {
            Type::GenericInt => Some(Self::Int),
            Type::GenericFloat => Some(Self::Float),
            _ => None,
        }
    }
    fn contains(self, ty: Type) -> bool {
        match self {
            Self::Int => ty.is_integer(),
            Self::Float => ty.is_float(),
        }
    }
}

// 呼び出し経路の末尾追加と先頭部分の共有は定数時間で行う。
// 診断で表示するときだけ、経路を列へ展開する。
pub(super) struct CallTrace {
    pub parent: Option<std::rc::Rc<CallTrace>>,
    pub location: Location,
    pub function_value: bool,
}
impl CallTrace {
    pub fn locations(&self) -> Vec<(Location, bool)> {
        let mut result = Vec::new();
        let mut trace = Some(self);
        while let Some(node) = trace {
            result.push((node.location, node.function_value));
            trace = node.parent.as_deref();
        }
        result.reverse();
        result
    }
}

#[derive(Clone)]
pub(super) struct Instance {
    pub function: usize,
    pub types: GenericTypes,
    pub id: usize,
    pub calls: std::rc::Rc<CallTrace>,
}
#[derive(Default, Clone)]
pub(super) struct Instances {
    ids: BTreeMap<(usize, GenericTypes), usize>,
    pub queue: VecDeque<Instance>,
    first_id: usize,
    next_id: usize,
    /// 具体化ID（`id - first_id`）から宣言側の関数IDへのO(1)逆引き表。
    instance_functions: Vec<usize>,
    pub named: Vec<super::type_parameters::Instance>,
    pub named_ids: BTreeMap<(usize, Vec<Type>), usize>,
    pub named_requirements: BTreeSet<(usize, Vec<Type>)>,
    /// 演算子メソッドの重複検査を通過済みの具体化構造体ID。
    pub validated_operator_instantiations: BTreeSet<usize>,
    /// 構造体要求・演算子重なり・フィールド到達先の検査を通過済みの具体構造体ID。
    pub validated_struct_requirements: BTreeSet<usize>,
    pub named_cursor: usize,
    pub checked_instances: BTreeSet<usize>,
    pub analyzed_functions: BTreeMap<usize, std::rc::Rc<Analysis>>,
    /// 匿名汎用 `int` を対象とする `match` / `matchexpr` の位置（具体化時に `_` を許容する）。
    pub symbolic_match_locations: BTreeSet<Location>,
}
impl Instances {
    // [runtime.num-monomorphize] 宣言した関数の番号を先頭に置き、具体化には別の番号を付ける。
    // 同じ型の代入には同じ番号を共有する。
    pub fn new(first_id: usize) -> Self {
        Self {
            first_id,
            next_id: first_id,
            ..Self::default()
        }
    }
    /// 具体化用の関数IDを払い出し、宣言側の関数IDを逆引き表へ記録する。
    pub fn alloc_id(&mut self, function: usize) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.instance_functions.push(function);
        id
    }
    /// 具体化IDから元の宣言側の関数IDをO(1)で返す。
    pub fn declared_function(&self, id: usize) -> Option<usize> {
        id.checked_sub(self.first_id)
            .and_then(|offset| self.instance_functions.get(offset).copied())
    }
    pub fn request(
        &mut self,
        function: usize,
        types: GenericTypes,
        parent: &Option<std::rc::Rc<CallTrace>>,
        call: Location,
        function_value: bool,
    ) -> usize {
        let key = (function, types);
        let id = if let Some(id) = self.ids.get(&key) {
            *id
        } else {
            let id = self.alloc_id(function);
            self.ids.insert(key, id);
            id
        };
        // 別の呼び出し元から既に要求されていても、各依存を記録する。
        // 最初にたどる経路は、要求順ではなく走査順で決まる。
        let calls = std::rc::Rc::new(CallTrace {
            parent: parent.clone(),
            location: call,
            function_value,
        });
        self.queue.push_back(Instance {
            function,
            types,
            id,
            calls,
        });
        id
    }
}

pub(super) struct ResolvedTypes {
    pub(super) int: Option<Type>,
    pub(super) float: Option<Type>,
}
impl ResolvedTypes {
    pub fn resolve(&self, ty: Type) -> Type {
        match ty {
            Type::Pointer { .. } => self
                .resolve(ty.pointee().unwrap())
                .pointer()
                .with_readonly(ty.is_readonly_pointer())
                .with_nilable(ty.is_nilable()),
            Type::GenericInt => self.int.unwrap(),
            Type::GenericFloat => self.float.unwrap(),
            _ => ty,
        }
    }
    pub fn concrete(&self) -> GenericTypes {
        GenericTypes {
            int: self.int.map(|ty| match ty {
                Type::Integer(t) => GenericIntType::Integer(t),
                Type::Range(r) => GenericIntType::Range(r),
                _ => unreachable!("instantiation requires concrete types"),
            }),
            float: self.float.map(|ty| match ty {
                Type::Float(t) => t,
                _ => unreachable!("instantiation requires concrete types"),
            }),
        }
    }
}

pub(super) fn without_groups(mut expr: &Expression) -> &Expression {
    while let ExpressionKind::Group(inner) = &expr.kind {
        expr = inner;
    }
    expr
}
fn candidates(
    signature: &Signature,
    arguments: &[Expression],
    family: Family,
    scope: &Scope,
    into: &mut Vec<Type>,
) {
    for (parameter, argument) in signature.parameters.iter().zip(arguments) {
        if Family::of(parameter.leaf()) != Some(family) {
            continue;
        }
        let argument = without_groups(argument);
        if let ExpressionKind::Call {
            name, arguments, ..
        } = &argument.kind
            && let Some(inner) = scope.functions.get(name)
            && Family::of(inner.result.leaf()) == Some(family)
        {
            // [num.fn-nested] 既定型を適用する前に、つながった呼び出しを集める。
            candidates(inner, arguments, family, scope, into);
            continue;
        }
        if matches!(
            argument.kind,
            ExpressionKind::Integer { .. } | ExpressionKind::Float(_)
        ) {
            continue;
        }
        let known = expression::operand_type(argument, scope).or_else(|| {
            super::exact::is_operator(argument).then_some(
                if expression::has_float_source(argument, scope) {
                    Type::Float(FloatType::F64)
                } else {
                    Type::Integer(IntegerType::I64)
                },
            )
        });
        if let Some(ty) = known.map(Type::leaf)
            && family.contains(ty)
        {
            into.push(ty);
        }
    }
}
pub(super) fn resolve(
    signature: &Signature,
    arguments: &[Expression],
    expected: Option<Type>,
    scope: &Scope,
    location: Location,
) -> Result<ResolvedTypes, Diagnostic> {
    let mut result = ResolvedTypes {
        int: None,
        float: None,
    };
    for family in [Family::Int, Family::Float] {
        if !signature.declares(family) {
            continue;
        }
        let mut types = Vec::new();
        candidates(signature, arguments, family, scope, &mut types);
        if Family::of(signature.result.leaf()) == Some(family)
            && let Some(ty) = expected.map(Type::leaf)
            && family.contains(ty)
        {
            types.push(ty);
        }
        // 通常整数型（len_t含む）が候補に含まれる場合は、順序によらず先に通常整数型を処理して
        // 異なる値域制限型同士の混在（例: fix r: u8 = add(note, velocity)）も共通の通常整数型へ解決する。
        if family == Family::Int && types.iter().any(|t| matches!(t, Type::Integer(_))) {
            types.sort_by_key(|t| usize::from(!matches!(t, Type::Integer(_))));
        }
        let mut joined = None;
        for ty in types {
            joined = Some(match joined {
                None => ty,
                Some(from) => super::exact::join(from, ty).ok_or_else(|| {
                    location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "num.fn-resolve",
                            "generic arguments have no common numeric type"
                        ),
                    )
                })?,
            });
        }
        if let Some(ty @ Type::Numeric(_)) = joined {
            scope.defer_rule(|i| {
                domain::at(ty, i).is_none().then(|| {
                    location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "num.fn-resolve",
                            "generic arguments have no common numeric type"
                        ),
                    )
                })
            });
        }
        match family {
            Family::Int => result.int = Some(joined.unwrap_or(Type::Integer(IntegerType::I64))),
            Family::Float => result.float = Some(joined.unwrap_or(Type::Float(FloatType::F64))),
        }
    }
    Ok(result)
}
pub(super) fn call_operand_type(
    name: &str,
    arguments: &[Expression],
    scope: &Scope,
) -> Option<Type> {
    if let Some(binding) = scope.get(name) {
        return if let Type::StaticFunction(id) | Type::Function(id) = binding.ty {
            Some(scope.function_types.borrow()[id].result)
        } else {
            None
        };
    }
    let signature = scope.functions.get(name)?;
    let Some(family) = Family::of(signature.result.leaf()) else {
        return Some(signature.result);
    };
    let mut types = Vec::new();
    candidates(signature, arguments, family, scope, &mut types);
    let mut result = expression::joined_type(types.into_iter().map(Some))?;
    if let Type::Pointer { leaf: _, shape } = signature.result {
        let Type::Pointer { leaf, .. } = result.pointer() else {
            unreachable!()
        };
        result = Type::Pointer { leaf, shape };
    }
    Some(result)
}

#[cfg(test)]
thread_local! { static WORK_BUDGET: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) }; }
#[cfg(test)]
pub(super) fn work() {
    WORK_BUDGET.with(|budget| {
        if let Some(left) = budget.get() {
            budget.set(Some(
                left.checked_sub(1)
                    .expect("generic checking exceeded its traversal budget"),
            ));
        }
    });
}
#[cfg(test)]
pub(super) fn with_work_budget<T>(budget: usize, run: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            WORK_BUDGET.with(|budget| budget.set(None));
        }
    }
    WORK_BUDGET.with(|value| value.set(Some(budget)));
    let _reset = Reset;
    run()
}
