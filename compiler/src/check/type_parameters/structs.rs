//! 構造体とfnshapeを型引数ごとに展開する。両者の相互参照も同じ具体化へ戻す。
use crate::{
    Diagnostic, ErrorKind,
    ast::{
        Location, Program, StructDeclaration, Type,
        generics::{Application, TypeParameter},
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

/// スコープ間で共有する構造体表。登録済み宣言はRcで読み、展開中に借用を持ち越さない。
#[derive(Default)]
pub(in crate::check) struct Structs {
    pub shapes: super::shapes::Shapes,
    pub arrays: RefCell<crate::ast::arrays::Types>,
    declarations: RefCell<Vec<Rc<StructDeclaration>>>,
    applications: Vec<Application>,
    typeofs: Rc<Vec<crate::ast::Expression>>,
    /// 型を決めている途中の `typeof`。自身の型を必要とする循環を検出する。
    pub typeof_active: RefCell<Vec<usize>>,
    /// `typeof` の式の中で使った、型がまだ決まっていない戻り値型（`StaticOf`）の番号。
    /// その式の違反は、循環か、それらが決まった後に検査し直す違反とする（[type.typeof]）。
    pub typeof_unresolved: RefCell<Vec<usize>>,
    instances: RefCell<BTreeMap<Application, usize>>,
    aliases: RefCell<BTreeMap<usize, usize>>,
    names: BTreeSet<String>,
    need_names: BTreeSet<String>,
    original_count: usize,
    enums: Vec<crate::ast::EnumDeclaration>,
    ranges: Vec<crate::ast::RangeDeclaration>,
    contains_array_ref_cache: RefCell<BTreeMap<usize, bool>>,
    contains_pointer_cache: RefCell<BTreeMap<usize, bool>>,
    contains_arena_ref_cache: RefCell<BTreeMap<usize, bool>>,
    contains_function_cache: RefCell<BTreeMap<usize, bool>>,
    contains_c_data_cache: RefCell<BTreeMap<usize, bool>>,
    contains_arena_mutable_cache: RefCell<BTreeMap<usize, bool>>,
    contains_c_type_cache: RefCell<BTreeMap<usize, bool>>,
    contains_atomic_cache: RefCell<BTreeMap<usize, bool>>,
    reaches_atomic_cache: RefCell<BTreeMap<usize, bool>>,
    minimum_size_cache: RefCell<BTreeMap<usize, u64>>,
    /// つまみの値に使える構造体か（[knob.type]）。1回の検査の中で1回だけ判定する。
    pub knob_value_cache: RefCell<BTreeMap<usize, bool>>,
    /// つまみの値の構造体の、生成Cでの大きさと整列（[runtime.knob]）。
    pub knob_layout_cache: RefCell<BTreeMap<usize, (u64, u64)>>,
    /// プログラムに `sealed struct` があるか（[sealed.nested-cast]）。具体化した構造体は、
    /// 宣言の `sealed` を引き継ぐので、宣言になければない。
    pub any_sealed: bool,
    /// 構造体から、フィールドの型（入れ子を含む）でたどれる構造体のうち `sealed struct` の
    /// もの。たどった順に、重複なく並べる（[sealed.nested-cast]）。
    pub sealed_reach_cache: RefCell<BTreeMap<usize, Rc<[usize]>>>,
    /// 型として書いたつまみの値の型。作成も操作もしないつまみの型も、生成Cで型名を使う
    /// （[runtime.knob]）。
    pub knob_types: RefCell<BTreeSet<crate::ast::KnobLeaf>>,
    #[cfg(test)]
    pub(in crate::check) property_cache_misses: std::cell::Cell<usize>,
}
impl From<Vec<StructDeclaration>> for Structs {
    fn from(declarations: Vec<StructDeclaration>) -> Self {
        Self {
            names: declarations.iter().map(|d| d.name.clone()).collect(),
            original_count: declarations.len(),
            any_sealed: declarations.iter().any(|d| d.sealed.is_some()),
            declarations: RefCell::new(declarations.into_iter().map(Rc::new).collect()),
            ..Self::default()
        }
    }
}
impl Structs {
    /// `typeof(式)` の式。
    pub fn typeof_expression(&self, id: usize) -> &crate::ast::Expression {
        &self.typeofs[id]
    }
    pub fn new(program: &Program) -> Self {
        Self {
            need_names: program.need_groups.iter().map(|g| g.name.clone()).collect(),
            arrays: RefCell::new(program.arrays.clone()),
            applications: program.applications.clone(),
            typeofs: Rc::new(program.typeofs.clone()),
            shapes: super::shapes::Shapes::new(program),
            enums: program.enums.clone(),
            ranges: program.ranges.clone(),
            ..Self::from(program.structs.clone())
        }
    }
    pub fn get(&self, id: usize) -> Rc<StructDeclaration> {
        self.declarations.borrow()[self.canonical_id(id)].clone()
    }
    fn type_contains(
        &self,
        ty: Type,
        cache: &RefCell<BTreeMap<usize, bool>>,
        leaf: fn(Type) -> bool,
    ) -> bool {
        match ty {
            Type::Struct(id) => {
                let id = self.canonical_id(id);
                if let Some(&cached) = cache.borrow().get(&id) {
                    return cached;
                }
                #[cfg(test)]
                self.property_cache_misses
                    .set(self.property_cache_misses.get() + 1);
                let declaration = self.declarations.borrow()[id].clone();
                let result = declaration
                    .fields
                    .iter()
                    .any(|field| self.type_contains(field.ty, cache, leaf));
                cache.borrow_mut().insert(id, result);
                result
            }
            other => leaf(other),
        }
    }
    pub fn contains_array_reference(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_array_ref_cache, |t| {
            t.array_id().is_some()
        })
    }
    pub fn contains_pointer(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_pointer_cache, |t| {
            matches!(
                t,
                Type::ArrayRef { .. } | Type::Pointer { .. } | Type::CPointer | Type::CData(_)
            )
        })
    }
    pub fn contains_arena_references(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_arena_ref_cache, |t| {
            matches!(
                t,
                Type::ArrayRef { .. } | Type::Text | Type::CPointer | Type::CData(_)
            ) || t.pointee().is_some()
        })
    }
    pub fn contains_function(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_function_cache, |t| {
            matches!(
                t,
                Type::StaticFunction(_) | Type::Function(_) | Type::Interrupt(..)
            )
        })
    }
    /// Cのデータポインタを含むか（[interrupt.pointer]）。
    pub fn contains_c_data(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_c_data_cache, |t| {
            matches!(t, Type::CData(_))
        })
    }
    pub fn contains_arena_mutable_or_pointer(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_arena_mutable_cache, |t| {
            matches!(
                t,
                Type::Pointer { .. } | Type::ArrayRef { mutable: true, .. }
            ) || matches!(t, Type::CData(leaf) if !leaf.readonly)
        })
    }
    /// 値として原子セルを含むか（[atomic.copy]）。構造体ごとに結果を覚え、式ごとにたどり直さない。
    pub fn contains_atomic(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_atomic_cache, |t| {
            matches!(t, Type::Atomic(_) | Type::Knob(_))
        })
    }
    /// 参照・配列の要素・構造体のフィールドをたどって原子セルに届くか（[atomic.parallel]）。
    /// 参照を通して自身へ戻る構造体があるので、たどった型を覚える。結果は構造体ごとに覚え、
    /// 参照・配列の型から調べ始めた場合も、中の構造体の結果を使う。
    pub fn reaches_atomic(&self, ty: Type) -> bool {
        // 参照と配列は、中の型が1つなので、外した先の型の結果と同じになる。
        let mut root = ty;
        loop {
            root = match root {
                Type::Pointer { .. } => match root.pointee() {
                    Some(inner) => inner,
                    None => break,
                },
                Type::ArrayRef { id, .. } | Type::Array(id) => self.arrays.borrow().get(id).element,
                _ => break,
            };
        }
        let Type::Struct(root) = root else {
            return matches!(root, Type::Atomic(_) | Type::Knob(_));
        };
        let root = self.canonical_id(root);
        if let Some(&cached) = self.reaches_atomic_cache.borrow().get(&root) {
            return cached;
        }
        let mut stack = vec![Type::Struct(root)];
        let mut seen = BTreeSet::new();
        let mut result = false;
        while let Some(ty) = stack.pop() {
            match ty {
                Type::Atomic(_) | Type::Knob(_) => {
                    result = true;
                    break;
                }
                Type::Pointer { .. } => stack.extend(ty.pointee()),
                Type::ArrayRef { id, .. } | Type::Array(id) => {
                    stack.push(self.arrays.borrow().get(id).element);
                }
                Type::Struct(id) => {
                    let id = self.canonical_id(id);
                    match self.reaches_atomic_cache.borrow().get(&id) {
                        Some(true) => {
                            result = true;
                            break;
                        }
                        Some(false) => continue,
                        None => {}
                    }
                    if seen.insert(id) {
                        stack.extend(self.get(id).fields.iter().map(|f| f.ty));
                    }
                }
                _ => {}
            }
        }
        // 届かずに終わったら、たどった構造体はどれも届かない。届いたら、途中の構造体の結果は
        // 決まらないので、調べ始めた構造体だけを覚える。
        let mut cache = self.reaches_atomic_cache.borrow_mut();
        if result {
            cache.insert(root, true);
        } else {
            cache.extend(seen.into_iter().map(|id| (id, false)));
        }
        result
    }
    pub fn contains_c_type(&self, ty: Type) -> bool {
        self.type_contains(ty, &self.contains_c_type_cache, |t| {
            matches!(t, Type::CPointer | Type::CInteger(_))
        })
    }
    pub fn minimum_size(&self, ty: Type) -> u64 {
        match ty {
            Type::Integer(t) => u64::from(t.bits().div_ceil(8)),
            Type::Range(t) => u64::from(t.base.bits().div_ceil(8)),
            Type::Enum(t) => u64::from(t.base.bits().div_ceil(8)),
            Type::Float(crate::ast::FloatType::F64) => 8,
            Type::Float(crate::ast::FloatType::F32) | Type::Char => 4,
            Type::Text => 17,
            Type::Struct(id) => {
                let id = self.canonical_id(id);
                if let Some(&cached) = self.minimum_size_cache.borrow().get(&id) {
                    return cached;
                }
                #[cfg(test)]
                self.property_cache_misses
                    .set(self.property_cache_misses.get() + 1);
                let declaration = self.declarations.borrow()[id].clone();
                let total: u64 = declaration
                    .fields
                    .iter()
                    .fold(0u64, |acc, f| acc.saturating_add(self.minimum_size(f.ty)));
                self.minimum_size_cache.borrow_mut().insert(id, total);
                total
            }
            _ => 1,
        }
    }
    fn canonical_id(&self, mut id: usize) -> usize {
        while let Some(&next) = self.aliases.borrow().get(&id) {
            id = next;
        }
        id
    }
    fn normalize(&self, ty: Type) -> Type {
        if let Some(inner) = ty.pointee() {
            return self
                .normalize(inner)
                .pointer()
                .with_readonly(ty.is_readonly_pointer())
                .with_nilable(ty.is_nilable());
        }
        match ty {
            Type::Array(id) => {
                let array = self.arrays.borrow().get(id).clone();
                let element = self.normalize(array.element);
                self.arrays
                    .borrow_mut()
                    .intern_dims(element, array.dims, array.soa)
            }
            Type::ArrayRef {
                id,
                mutable,
                nilable,
            } => {
                let array = self.arrays.borrow().get(id).clone();
                let element = self.normalize(array.element);
                let Type::Array(id) = self
                    .arrays
                    .borrow_mut()
                    .intern_dims(element, array.dims, array.soa)
                else {
                    unreachable!()
                };
                Type::ArrayRef {
                    id,
                    mutable,
                    nilable,
                }
            }
            Type::Struct(id) => Type::Struct(self.canonical_id(id)),
            Type::Knob(
                leaf @ (crate::ast::KnobLeaf::Struct(_) | crate::ast::KnobLeaf::StaticFunction(_)),
            ) => crate::ast::KnobLeaf::from_type(self.normalize(leaf.ty())).map_or(ty, Type::Knob),
            _ => self.shapes.normalize(ty),
        }
    }
    // 再帰の途中で予約番号を参照したフィールドも、確定した関数型へ揃える。
    // 型引数に関数型を含む構造体も同じキーで再利用できるよう、双方の表を更新する。
    fn normalize_instances(&self) {
        loop {
            let before = self.shapes.alias_count() + self.aliases.borrow().len();
            let mut instances = self.instances.borrow_mut();
            instances.clear();
            self.contains_array_ref_cache.borrow_mut().clear();
            self.contains_pointer_cache.borrow_mut().clear();
            self.contains_arena_ref_cache.borrow_mut().clear();
            self.contains_function_cache.borrow_mut().clear();
            self.contains_c_data_cache.borrow_mut().clear();
            self.contains_arena_mutable_cache.borrow_mut().clear();
            self.contains_c_type_cache.borrow_mut().clear();
            self.contains_atomic_cache.borrow_mut().clear();
            self.reaches_atomic_cache.borrow_mut().clear();
            self.minimum_size_cache.borrow_mut().clear();
            self.knob_value_cache.borrow_mut().clear();
            self.knob_layout_cache.borrow_mut().clear();
            let count = self.declarations.borrow().len();
            for id in 0..count {
                if self.aliases.borrow().contains_key(&id) {
                    continue;
                }
                let mut declaration = self.get(id).as_ref().clone();
                for field in &mut declaration.fields {
                    field.ty = self.normalize(field.ty);
                }
                if let Some(app) = &mut declaration.application {
                    for argument in &mut app.arguments {
                        *argument = self.normalize(*argument);
                    }
                    declaration.symbolic = app.arguments.iter().any(|ty| self.unresolved(*ty));
                    if let Some(&existing) = instances.get(app) {
                        self.aliases.borrow_mut().insert(id, existing);
                    } else {
                        instances.insert(app.clone(), id);
                    }
                }
                self.declarations.borrow_mut()[id] = Rc::new(declaration);
            }
            drop(instances);
            self.shapes.recanonicalize(|ty| self.normalize(ty));
            if before == self.shapes.alias_count() + self.aliases.borrow().len() {
                break;
            }
        }
    }
    pub fn contains_name(&self, name: &str) -> bool {
        self.names.contains(name) || self.need_names.contains(name)
    }
    pub fn snapshot(&self) -> Vec<StructDeclaration> {
        self.declarations
            .borrow()
            .iter()
            .map(|d| d.as_ref().clone())
            .collect()
    }
    fn validate_layout(&self, start: usize) -> Result<(), Diagnostic> {
        let declarations = self.declarations.borrow();
        crate::parser::structs::validate_layout_range(
            start,
            declarations.len(),
            |id| declarations[id].as_ref(),
            &self.arrays.borrow(),
        )
    }
    pub fn prepare(&self) -> Result<(), Diagnostic> {
        self.shapes.prepare_plain(&self.arrays.borrow());
        // 直接参照する関数型を先に登録し、長い宣言列を再帰でたどらない。
        let mut order: Vec<_> = (0..self.shapes.declarations.len()).collect();
        order.sort_by_key(|id| self.shapes.declarations[*id].type_id);
        for id in order {
            if self.shapes.plain_types.borrow()[id].is_some() {
                continue;
            }
            let declaration = &self.shapes.declarations[id];
            let app = Application {
                declaration: id,
                arguments: (0..declaration.type_parameters.len())
                    .map(Type::Parameter)
                    .collect(),
            };
            let ty = self.transaction(|| {
                self.instantiate_shape(
                    app,
                    declaration.location,
                    &mut Vec::new(),
                    &declaration.type_parameters,
                )
                .map(Type::StaticFunction)
            })?;
            if declaration.type_parameters.is_empty() {
                let Type::StaticFunction(type_id) = ty else {
                    unreachable!()
                };
                self.shapes.plain_types.borrow_mut()[id] = Some(type_id);
            }
        }
        for id in 0..self.original_count {
            let declaration = self.get(id);
            if !declaration.type_parameters.is_empty() {
                continue;
            }
            let mut resolved = declaration.as_ref().clone();
            for field in &mut resolved.fields {
                // extern 構造体の `interrupt fn Shape` は、Cの関数ポインタの型にする（[interrupt.pass]）。
                field.ty = if matches!(field.ty, Type::InterruptShape(..)) {
                    self.plain_shape(field.ty).unwrap_or(Type::Unresolved)
                } else {
                    self.resolve(field.ty, &[], field.location)?
                };
            }
            self.declarations.borrow_mut()[id] = Rc::new(resolved);
        }
        self.validate_layout(0)
    }
    /// 型引数のないfnshapeはprepareで解決済みなので、使用ごとに具体化表を引かない。
    pub fn plain_shape(&self, ty: Type) -> Option<Type> {
        let (id, persistent) = match ty {
            Type::StaticShape(id) => (id, true),
            Type::Shape(id) => (id, false),
            Type::InterruptShape(id, nilable) => {
                return match self.plain_shape(Type::StaticShape(id))? {
                    Type::StaticFunction(id) => Some(Type::Interrupt(id, nilable)),
                    _ => None,
                };
            }
            _ => return None,
        };
        let declaration = self.applications[id].declaration;
        let id = self.shapes.plain_types.borrow()[declaration]?;
        let id = self.shapes.canonical_id(id);
        Some(if persistent {
            Type::StaticFunction(id)
        } else {
            Type::Function(id)
        })
    }
    pub fn application(&self, id: usize) -> &Application {
        &self.applications[id]
    }
    #[inline]
    pub fn symbolic(&self, ty: Type) -> bool {
        match ty.leaf() {
            Type::Array(id) | Type::ArrayRef { id, .. } => {
                let (element, parameter_dim) = {
                    let arrays = self.arrays.borrow();
                    let array = arrays.get(id);
                    (array.element, array.has_parameter_dim())
                };
                parameter_dim || self.symbolic(element)
            }
            Type::Parameter(_) => true,
            Type::Struct(id) => self.get(id).symbolic,
            Type::Knob(
                leaf @ (crate::ast::KnobLeaf::Struct(_) | crate::ast::KnobLeaf::Application(_)),
            ) => self.symbolic(leaf.ty()),
            Type::Application(id) | Type::StaticShape(id) | Type::Shape(id) => self.applications
                [id]
                .arguments
                .iter()
                .any(|ty| self.symbolic(*ty)),
            Type::StaticFunction(_) | Type::Function(_) => {
                self.symbolic_inner(ty, &mut BTreeSet::new())
            }
            _ => false,
        }
    }
    fn symbolic_inner(&self, ty: Type, seen: &mut BTreeSet<usize>) -> bool {
        match ty.leaf() {
            Type::Array(id) | Type::ArrayRef { id, .. } => {
                let (element, parameter_dim) = {
                    let arrays = self.arrays.borrow();
                    let array = arrays.get(id);
                    (array.element, array.has_parameter_dim())
                };
                parameter_dim || self.symbolic_inner(element, seen)
            }
            Type::Parameter(_) => true,
            Type::Struct(id) => self.get(id).symbolic,
            Type::StaticFunction(id) | Type::Function(id) => {
                if !seen.insert(id) {
                    return false;
                }
                let signature = self.shapes.types.borrow()[id].clone();
                signature
                    .parameters
                    .iter()
                    .chain([&signature.result])
                    .any(|t| self.symbolic_inner(*t, seen))
            }
            Type::Application(id) | Type::StaticShape(id) | Type::Shape(id) => self.applications
                [id]
                .arguments
                .iter()
                .any(|t| self.symbolic_inner(*t, seen)),
            _ => false,
        }
    }
    /// コード生成前に解決する型。名前付き型引数と、既存のint・floatの両方を含む。
    pub fn unresolved(&self, ty: Type) -> bool {
        if let Type::Array(id) | Type::ArrayRef { id, .. } = ty.leaf() {
            let (element, parameter_dim) = {
                let arrays = self.arrays.borrow();
                let array = arrays.get(id);
                (array.element, array.has_parameter_dim())
            };
            return parameter_dim || self.unresolved(element);
        }
        ty.leaf().symbolic() || self.symbolic(ty)
    }
    pub fn name(&self, ty: Type) -> String {
        if let Some(inner) = ty.pointee() {
            return format!(
                "{}{} {}",
                if ty.is_readonly_pointer() {
                    "ref"
                } else {
                    "mut"
                },
                if ty.is_nilable() { "?" } else { "" },
                self.name(inner)
            );
        }
        match ty {
            Type::Array(id) => {
                let (element_ty, dims) = {
                    let arrays = self.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.element,
                        array.format_dims(&self.enums, &self.ranges, &|id| {
                            self.name(Type::Parameter(id))
                        }),
                    )
                };
                let element = self.name(element_ty);
                if let Some(dims) = dims {
                    format!("[{element}; {dims}]")
                } else {
                    format!("[{element}]")
                }
            }
            Type::ArrayRef {
                id,
                mutable,
                nilable,
            } => {
                let (element_ty, dims) = {
                    let arrays = self.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.element,
                        array.format_dims(&self.enums, &self.ranges, &|id| {
                            self.name(Type::Parameter(id))
                        }),
                    )
                };
                let element = self.name(element_ty);
                let prefix = if mutable { "#" } else { "." };
                let suffix = if nilable { "?" } else { "" };
                if let Some(dims) = dims {
                    format!("{prefix}[{element}; {dims}]{suffix}")
                } else {
                    format!("{prefix}[{element}]{suffix}")
                }
            }
            Type::Struct(id) => self.get(id).name.clone(),
            Type::Enum(ty) => self.enums[ty.id].name.clone(),
            Type::Range(ty) => self.ranges[ty.id].name.clone(),
            Type::Parameter(id) => format!("T{}", id + 1),
            Type::Application(id) => {
                let app = &self.applications[id];
                format!(
                    "{}[{}]",
                    self.get(app.declaration).name,
                    app.arguments
                        .iter()
                        .map(|t| self.name(*t))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            _ => ty.name().into(),
        }
    }
    pub fn name_with_parameters(&self, ty: Type, parameters: &[TypeParameter]) -> String {
        if let Some(inner) = ty.pointee() {
            return format!(
                "{}{} {}",
                if ty.is_readonly_pointer() {
                    "ref"
                } else {
                    "mut"
                },
                if ty.is_nilable() { "?" } else { "" },
                self.name_with_parameters(inner, parameters)
            );
        }
        match ty {
            Type::Array(id) => {
                let (element_ty, dims) = {
                    let arrays = self.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.element,
                        array.format_dims(&self.enums, &self.ranges, &|id| {
                            self.name_with_parameters(Type::Parameter(id), parameters)
                        }),
                    )
                };
                let element = self.name_with_parameters(element_ty, parameters);
                if let Some(dims) = dims {
                    format!("[{element}; {dims}]")
                } else {
                    format!("[{element}]")
                }
            }
            Type::ArrayRef {
                id,
                mutable,
                nilable,
            } => {
                let (element_ty, dims) = {
                    let arrays = self.arrays.borrow();
                    let array = arrays.get(id);
                    (
                        array.element,
                        array.format_dims(&self.enums, &self.ranges, &|id| {
                            self.name_with_parameters(Type::Parameter(id), parameters)
                        }),
                    )
                };
                let element = self.name_with_parameters(element_ty, parameters);
                let prefix = if mutable { "#" } else { "." };
                let suffix = if nilable { "?" } else { "" };
                if let Some(dims) = dims {
                    format!("{prefix}[{element}; {dims}]{suffix}")
                } else {
                    format!("{prefix}[{element}]{suffix}")
                }
            }
            Type::Parameter(id) => parameters
                .get(id)
                .map_or_else(|| self.name(ty), |p| p.name.clone()),
            Type::Struct(id) if self.get(id).application.is_some() => {
                let declaration = self.get(id);
                let app = declaration.application.as_ref().unwrap();
                format!(
                    "{}[{}]",
                    self.get(app.declaration).name,
                    app.arguments
                        .iter()
                        .map(|t| self.name_with_parameters(*t, parameters))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            _ => self.name(ty),
        }
    }
    pub fn contains_argument(&self, old: Type, new: Type) -> bool {
        if old == new {
            return true;
        }
        let mut pending = vec![old];
        let mut seen = BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if ty == new {
                return true;
            }
            if !seen.insert(ty) {
                continue;
            }
            if let Some(inner) = ty.pointee() {
                pending.push(inner);
                continue;
            }
            match ty {
                Type::Array(id) | Type::ArrayRef { id, .. } => {
                    pending.push(self.arrays.borrow().get(id).element)
                }
                Type::Struct(id) => {
                    if let Some(app) = &self.get(id).application {
                        pending.extend(&app.arguments);
                    }
                }
                Type::Knob(leaf @ crate::ast::KnobLeaf::Struct(_)) => pending.push(leaf.ty()),
                Type::StaticFunction(id) | Type::Function(id) => {
                    let signature = &self.shapes.types.borrow()[id];
                    pending.extend(&signature.parameters);
                    pending.push(signature.result);
                }
                _ => {}
            }
        }
        false
    }
    pub fn apply(
        &self,
        declaration: usize,
        arguments: Vec<Type>,
        location: Location,
    ) -> Result<Type, Diagnostic> {
        self.transaction(|| {
            self.instantiate(
                Application {
                    declaration,
                    arguments,
                },
                location,
                &mut Vec::new(),
                &self.get(declaration).type_parameters,
            )
        })
    }
    pub fn resolve(
        &self,
        ty: Type,
        arguments: &[Type],
        location: Location,
    ) -> Result<Type, Diagnostic> {
        self.resolve_with_parameters(ty, arguments, location, &[])
    }
    /// 値の型を解決した後の、つまみの値の型。値の型の制約とセルの大きさは、型引数が決まった
    /// 具体化ごとに確かめる（[knob.type]）。型引数を含む間は、決まっている部分だけを確かめる。
    fn knob(&self, value: Type, location: Location) -> Result<crate::ast::KnobLeaf, Diagnostic> {
        let Some(leaf) = crate::ast::KnobLeaf::from_type(value) else {
            return Err(location.error(
                crate::ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "knob.type",
                    "knob requires a scalar, symbol, static fn or a struct of them"
                ),
            ));
        };
        crate::check::atomic::knob_value_in(value, location, self)?;
        if !self.symbolic(value) {
            self.knob_types.borrow_mut().insert(leaf);
        }
        Ok(leaf)
    }
    /// `knob static fn Shape` の関数型（[knob.type]）。
    fn knob_shape(
        &self,
        id: usize,
        location: Location,
    ) -> Result<crate::ast::KnobLeaf, Diagnostic> {
        let Some(Type::StaticFunction(function)) = self.plain_shape(Type::StaticShape(id)) else {
            return Err(location.error(
                crate::ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "knob.type",
                    "knob static fn requires a fnshape without type parameters"
                ),
            ));
        };
        let leaf = crate::ast::KnobLeaf::StaticFunction(function);
        self.knob_types.borrow_mut().insert(leaf);
        Ok(leaf)
    }
    pub fn resolve_with_parameters(
        &self,
        ty: Type,
        arguments: &[Type],
        location: Location,
        parameters: &[TypeParameter],
    ) -> Result<Type, Diagnostic> {
        // 型引数自体の置換では新しい型を展開しない。確定した実引数をそのまま使う。
        if let Type::Parameter(id) = ty {
            return Ok(self.normalize(arguments.get(id).copied().unwrap_or(ty)));
        }
        if let Some(ty) = self.plain_shape(ty) {
            return Ok(ty);
        }
        // つまみの値の型を解決する（[knob.type]）。`knob Box[i32]` の型適用と、型引数を含む構造体は
        // 具体的な構造体へ、`knob static fn Shape` は関数型へ解決する。
        if let Type::Knob(leaf)
        | Type::Pointer {
            leaf: crate::ast::PointerLeaf::Knob(leaf),
            ..
        } = ty
        {
            let leaf = match leaf {
                crate::ast::KnobLeaf::Application(_) | crate::ast::KnobLeaf::Struct(_) => {
                    let value =
                        self.resolve_with_parameters(leaf.ty(), arguments, location, parameters)?;
                    self.knob(value, location)?
                }
                crate::ast::KnobLeaf::Shape(id) => self.knob_shape(id, location)?,
                _ => self.knob(leaf.ty(), location)?,
            };
            return Ok(match ty {
                Type::Pointer { shape, .. } => Type::Pointer {
                    leaf: crate::ast::PointerLeaf::Knob(leaf),
                    shape,
                },
                _ => Type::Knob(leaf),
            });
        }
        match ty.leaf() {
            Type::Array(_)
            | Type::ArrayRef { .. }
            | Type::Application(_)
            | Type::StaticShape(_)
            | Type::Shape(_)
            | Type::InterruptShape(..) => {}
            Type::Parameter(_) | Type::Struct(_) | Type::StaticFunction(_) | Type::Function(_) => {
                // 既に解決した型へ置き換える型引数がなければ、展開表に触れない。
                if arguments.is_empty() {
                    return Ok(self.normalize(ty));
                }
            }
            _ => return Ok(ty),
        }
        self.transaction(|| {
            self.resolve_inner(ty, arguments, location, &mut Vec::new(), parameters)
        })
    }
    // 型ヒントは診断を捨てて再検査することがある。失敗した展開を表に残すと、
    // 再検査が未完成の宣言を成功済みとして使うため、追加分をまとめて戻す。
    fn transaction(
        &self,
        resolve: impl FnOnce() -> Result<Type, Diagnostic>,
    ) -> Result<Type, Diagnostic> {
        let start = self.declarations.borrow().len();
        let array_start = self.arrays.borrow().entries.len();
        // 関数型のないプログラムでは、関数型表の巻き戻しや予約番号の更新は不要。
        let shape_state = (!self.shapes.declarations.is_empty()
            || !self.shapes.types.borrow().is_empty())
        .then(|| (self.shapes.checkpoint(), self.shapes.revision()));
        let result = resolve().and_then(|ty| {
            if shape_state.is_some() {
                // 予約中の関数型はまだ署名が空なので、展開完了後に記号型の有無を確定する。
                let count = self.declarations.borrow().len();
                for id in start..count {
                    let declaration = self.get(id);
                    if let Some(app) = &declaration.application {
                        let symbolic = app.arguments.iter().any(|ty| self.unresolved(*ty));
                        if symbolic != declaration.symbolic {
                            let mut resolved = declaration.as_ref().clone();
                            resolved.symbolic = symbolic;
                            self.declarations.borrow_mut()[id] = Rc::new(resolved);
                        }
                    }
                }
            }
            self.validate_layout(start)?;
            if let Some((_, alias_start)) = shape_state {
                if self.shapes.revision() != alias_start {
                    self.normalize_instances();
                }
                Ok(self.normalize(ty))
            } else {
                Ok(ty)
            }
        });
        if result.is_err() {
            self.arrays.borrow_mut().truncate(array_start);
            if let Some((shape_start, _)) = shape_state {
                self.shapes.rollback(shape_start);
            }
            let mut declarations = self.declarations.borrow_mut();
            let mut instances = self.instances.borrow_mut();
            for declaration in &declarations[start..] {
                if let Some(application) = &declaration.application {
                    instances.remove(application);
                }
            }
            declarations.truncate(start);
        }
        result
    }
    /// 型引数の次元を、置き換えた添字の型へ解決する（[generic.needs-index]）。
    fn resolve_dims(
        &self,
        dims: &[Option<crate::ast::arrays::ArrayIndexType>],
        arguments: &[Type],
        location: Location,
    ) -> Result<Vec<Option<crate::ast::arrays::ArrayIndexType>>, Diagnostic> {
        use crate::ast::arrays::ArrayIndexType;
        dims.iter()
            .map(|dim| {
                let Some(ArrayIndexType::Parameter(id)) = *dim else {
                    return Ok(*dim);
                };
                let Some(&argument) = arguments.get(id) else {
                    return Ok(*dim);
                };
                let argument = self.normalize(argument);
                // 値域制限型の実引数は、宣言の位置で上下限を解決済みである。
                let index = ArrayIndexType::from_type(argument)
                    .filter(|d| d.is_parameter() || d.count_len().is_some());
                index.map(Some).ok_or_else(|| {
                    location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "generic.needs-check",
                            "type {} cannot be an array index type; use an enum or a range type with at most 2147483647 values",
                            self.name(argument)
                        ),
                    )
                })
            })
            .collect()
    }
    fn resolve_inner(
        &self,
        ty: Type,
        arguments: &[Type],
        location: Location,
        path: &mut Vec<Application>,
        parameters: &[TypeParameter],
    ) -> Result<Type, Diagnostic> {
        if let Some(ty) = self.plain_shape(ty) {
            return Ok(ty);
        }
        if let Some(inner) = ty.pointee() {
            let inner = self.resolve_inner(inner, arguments, location, path, parameters)?;
            if matches!(inner.leaf(), Type::Function(_)) {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.ptr-type", "pointer requires a stored value type"),
                ));
            }
            return Ok(inner
                .pointer()
                .with_readonly(ty.is_readonly_pointer())
                .with_nilable(ty.is_nilable()));
        }
        // つまみの値の型も、型引数を置き換えて具体的な型にする（[knob.type]）。
        if let Type::Knob(leaf) = ty {
            let leaf = match leaf {
                crate::ast::KnobLeaf::Application(_) | crate::ast::KnobLeaf::Struct(_) => {
                    let value =
                        self.resolve_inner(leaf.ty(), arguments, location, path, parameters)?;
                    self.knob(value, location)?
                }
                crate::ast::KnobLeaf::Shape(id) => self.knob_shape(id, location)?,
                _ => leaf,
            };
            return Ok(Type::Knob(leaf));
        }
        if let Type::InterruptShape(id, nilable) = ty {
            return match self.resolve_shape(
                Type::StaticShape(id),
                arguments,
                location,
                path,
                parameters,
            )? {
                Type::StaticFunction(id) => Ok(Type::Interrupt(id, nilable)),
                _ => Ok(Type::Unresolved),
            };
        }
        if let Type::Interrupt(..) = ty {
            return Ok(ty);
        }
        if matches!(
            ty,
            Type::StaticShape(_) | Type::Shape(_) | Type::StaticFunction(_) | Type::Function(_)
        ) {
            return self.resolve_shape(ty, arguments, location, path, parameters);
        }
        if let Type::Array(id) = ty {
            let array = self.arrays.borrow().get(id).clone();
            let element =
                self.resolve_inner(array.element, arguments, location, path, parameters)?;
            if element == Type::Void
                || matches!(
                    element,
                    Type::Function(_) | Type::Interrupt(..) | Type::CData(_)
                )
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.type", "array elements require stored value types"),
                ));
            }
            if array.soa && !matches!(element, Type::Struct(_) | Type::Parameter(_)) {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.soa-type", "soa array elements must be structs"),
                ));
            }
            let dims = self.resolve_dims(&array.dims, arguments, location)?;
            return Ok(self
                .arrays
                .borrow_mut()
                .intern_dims(element, dims, array.soa));
        }
        if let Type::ArrayRef {
            id,
            mutable,
            nilable,
        } = ty
        {
            let array = self.arrays.borrow().get(id).clone();
            let element =
                self.resolve_inner(array.element, arguments, location, path, parameters)?;
            if element == Type::Void
                || matches!(
                    element,
                    Type::Function(_) | Type::Interrupt(..) | Type::CData(_)
                )
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.type", "array elements require stored value types"),
                ));
            }
            if array.soa && !matches!(element, Type::Struct(_) | Type::Parameter(_)) {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("array.soa-type", "soa array elements must be structs"),
                ));
            }
            let dims = self.resolve_dims(&array.dims, arguments, location)?;
            let Type::Array(id) = self
                .arrays
                .borrow_mut()
                .intern_dims(element, dims, array.soa)
            else {
                unreachable!()
            };
            return Ok(Type::ArrayRef {
                id,
                mutable,
                nilable,
            });
        }
        let application = match ty {
            Type::Parameter(id) => return Ok(arguments.get(id).copied().unwrap_or(ty)),
            Type::Application(id) => self.applications[id].clone(),
            Type::Struct(id) => match self.get(id).application.clone() {
                Some(app) => app,
                None => return Ok(ty),
            },
            _ => return Ok(ty),
        };
        let arguments = application
            .arguments
            .iter()
            .map(|t| self.resolve_inner(*t, arguments, location, path, parameters))
            .collect::<Result<Vec<_>, _>>()?;
        self.instantiate(
            Application {
                arguments,
                ..application
            },
            location,
            path,
            parameters,
        )
    }
    fn resolve_shape(
        &self,
        ty: Type,
        arguments: &[Type],
        location: Location,
        path: &mut Vec<Application>,
        parameters: &[TypeParameter],
    ) -> Result<Type, Diagnostic> {
        if arguments.is_empty() && matches!(ty, Type::StaticFunction(_) | Type::Function(_)) {
            return Ok(self.normalize(ty));
        }
        let (app, static_type) = match ty {
            Type::StaticShape(id) => (Some(self.applications[id].clone()), true),
            Type::Shape(id) => (Some(self.applications[id].clone()), false),
            Type::StaticFunction(id) => (self.shapes.origin(id), true),
            Type::Function(id) => (self.shapes.origin(id), false),
            _ => unreachable!(),
        };
        let id = if let Some(app) = app {
            if app.arguments.is_empty() && matches!(ty, Type::StaticFunction(_) | Type::Function(_))
            {
                return Ok(self.normalize(ty));
            }
            let resolved = app
                .arguments
                .iter()
                .map(|t| self.resolve_inner(*t, arguments, location, path, parameters))
                .collect::<Result<Vec<_>, _>>()?;
            let application = Application {
                declaration: app.declaration,
                arguments: resolved.clone(),
            };
            self.instantiate_shape(application, location, path, parameters)?
        } else {
            let id = match ty {
                Type::StaticFunction(id) | Type::Function(id) => id,
                _ => unreachable!(),
            };
            let mut signature = self.shapes.types.borrow()[id].clone();
            for ty in signature
                .parameters
                .iter_mut()
                .chain([&mut signature.result])
            {
                *ty = self.resolve_inner(*ty, arguments, location, path, parameters)?;
            }
            self.shapes.intern(signature)
        };
        Ok(if static_type {
            Type::StaticFunction(id)
        } else {
            Type::Function(id)
        })
    }
    fn instantiate_shape(
        &self,
        application: Application,
        location: Location,
        path: &mut Vec<Application>,
        parameters: &[TypeParameter],
    ) -> Result<usize, Diagnostic> {
        let resolved = application.arguments.clone();
        self.validate_recursion(
            &application,
            location,
            &self.shapes.active.borrow(),
            parameters,
        )?;
        self.shapes.instantiate(application, |template| {
            let mut signature = template.clone();
            for ty in signature
                .parameters
                .iter_mut()
                .chain([&mut signature.result])
            {
                *ty = self.resolve_inner(*ty, &resolved, location, path, parameters)?;
            }
            if matches!(signature.result, Type::Function(_))
                || signature.parameters.contains(&Type::Void)
            {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "generic.storage",
                        "function types require non-void parameters and a stored return type"
                    ),
                ));
            }
            Ok(signature)
        })
    }
    fn validate_recursion(
        &self,
        application: &Application,
        location: Location,
        path: &[Application],
        parameters: &[TypeParameter],
    ) -> Result<(), Diagnostic> {
        for previous in path
            .iter()
            .filter(|a| a.declaration == application.declaration && *a != application)
        {
            let symbolic = previous.arguments.iter().any(|t| self.unresolved(*t));
            // 記号から具体型への置換は、その具体化で判定する。定義時には型を包み続ける
            // 拡大だけを止め、固定された型への遷移や型引数の入れ替えを展開できるようにする。
            let invalid = if symbolic {
                previous
                    .arguments
                    .iter()
                    .zip(&application.arguments)
                    .any(|(old, new)| old != new && self.contains_argument(*new, *old))
            } else {
                !previous
                    .arguments
                    .iter()
                    .zip(&application.arguments)
                    .all(|(old, new)| self.contains_argument(*old, *new))
            };
            if invalid {
                return Err(location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "generic.recursion",
                        "recursive type instantiation changes [{}] to [{}] without shrinking",
                        previous
                            .arguments
                            .iter()
                            .map(|t| self.name_with_parameters(*t, parameters))
                            .collect::<Vec<_>>()
                            .join(", "),
                        application
                            .arguments
                            .iter()
                            .map(|t| self.name_with_parameters(*t, parameters))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
        }
        Ok(())
    }
    fn instantiate(
        &self,
        application: Application,
        location: Location,
        path: &mut Vec<Application>,
        parameters: &[TypeParameter],
    ) -> Result<Type, Diagnostic> {
        self.validate_recursion(&application, location, path, parameters)?;
        if let Some(&id) = self.instances.borrow().get(&application) {
            return Ok(Type::Struct(id));
        }
        let template = self.get(application.declaration);
        let mut declaration = template.as_ref().clone();
        declaration.name = format!(
            "{}[{}]",
            template.name,
            application
                .arguments
                .iter()
                .map(|t| self.name(*t))
                .collect::<Vec<_>>()
                .join(", ")
        );
        declaration.symbolic = application.arguments.iter().any(|t| self.unresolved(*t));
        declaration.type_parameters.clear();
        declaration.application = Some(application.clone());
        declaration.fields.clear();
        // 具体化の入口を本文に、展開先で起きた違反を注記に残す。
        // 記号的な定義検査では、違反した定義位置をそのまま報告する。
        let report_use = path.is_empty() && !declaration.symbolic;
        let id = self.declarations.borrow().len();
        self.declarations
            .borrow_mut()
            .push(Rc::new(declaration.clone()));
        self.instances.borrow_mut().insert(application.clone(), id);
        path.push(application.clone());
        for field in &template.fields {
            let mut field = field.clone();
            field.ty = self
                .resolve_inner(
                    field.ty,
                    &application.arguments,
                    field.location,
                    path,
                    parameters,
                )
                .map_err(|error| {
                    if !report_use {
                        return error;
                    }
                    let mut diagnostic = location.error(
                        error.kind,
                        crate::diagnostic!(
                            "generic.check",
                            "generic struct '{}' is invalid for these type arguments",
                            declaration.name
                        ),
                    );
                    diagnostic.related.push(error);
                    diagnostic
                })?;
            if matches!(field.ty, Type::Function(_) | Type::Void) {
                return Err(field.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "generic.storage",
                        "struct fields require stored value types"
                    ),
                ));
            }
            declaration.fields.push(field);
        }
        path.pop();
        self.declarations.borrow_mut()[id] = Rc::new(declaration);
        Ok(Type::Struct(id))
    }
}

#[cfg(test)]
mod tests;
