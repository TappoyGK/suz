//! 実行順によらない候補の包含制約を解く。各保存場所は自身の寿命を持ち、
//! 別名経由のメンバーも同じセルへ合流させる。安全でも候補を絞れない保存は拒否する。
//!
//! **[impl.lifetime-flow]** 参照を含みうる値の流れは、すべて制約（Copy・Limit・Load・Store・Address）へ
//! 変換してから検査し、構文ごとに個別の寿命検査を書かない。式・文・失敗処理で分岐する
//! match には `_` を使わず全種類を列挙する。
mod accumulation;
mod boundaries;
mod bulk;
mod callables;
mod diagnostics;
mod locals;
mod solver;
mod summaries;
mod walk;

use super::*;
use crate::check::CheckedHandler;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
type Node = usize;
// 実体の所属はCellに残す。関数の戻り値に課す利用期間だけを参照側へ付け、
// 短く借りた外側の実体を、内側に確保した実体と取り違えない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Reference {
    target: Node,
    limit: Option<usize>,
}
impl Reference {
    fn object(target: Node) -> Self {
        Self {
            target,
            limit: None,
        }
    }
}
// 構造体内の参照をフィールド番号列で区別する。ポインタ・text・Cのバイト列自身は空の列。
type Shape = BTreeMap<Vec<usize>, Node>;
// 型検査後の呼び出し境界では葉を追加・削除しないため、並びだけを保持する。
type Leaves = Vec<(Vec<usize>, Node)>;

/// 呼び出し先を待つ本体と、検査・要約が済んだ本体を区別する。
/// 呼び出しのない関数の解析グラフを、全具体化が終わるまで保持しない。
#[derive(Clone)]
pub(crate) enum Body {
    Input(Rc<callables::Input>),
    Pending(Rc<Analysis>),
    Resolved(Rc<summaries::Summary>),
}

// ローカル変数またはnewで作る実体の保存場所。別名から到達しても同じroot/pathを使う。
#[derive(Clone)]
struct Cell {
    root: Node,
    ty: Type,
    path: Vec<usize>,
    region: usize,
    location: Location,
    origin: Origin,
}
#[derive(Clone, Copy)]
enum Origin {
    Allocation,
    Permanent,
    Parameter,
    Call,
    /// `*void` から戻した構造体と、そのフィールドから読める実体（[interrupt.convert]）。
    /// 値は戻した構造体のセル。戻した構造体へ保存できるのは、静的な実体と、同じ構造体から
    /// 読んだ実体だけとする。フィールドから読める実体は、呼び出しの間だけ有効とする。
    CBorrow(Node),
}
#[derive(Clone)]
struct Region {
    parent: Option<usize>,
    start: Option<Location>,
    arena: bool,
    expression_iteration: bool,
    end: Location,
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Direct(Node),
    Indirect(Node, Vec<usize>),
}
#[derive(Clone)]
enum Constraint {
    Copy(Node, Node),
    // 参照先を変えずに利用期間を制限する関数境界。
    Limit(Node, Node, usize),
    Load(Node, Place),
    Address(Node, Place),
    Store(Place, Node, Location),
}
#[derive(Clone)]
/// 型検査で作った寿命制約。具体化済みの呼び出し先がそろうまで保持する。
pub(crate) struct Analysis {
    structs: Rc<crate::check::type_parameters::structs::Structs>,
    function_id: usize,
    warn_allocations: bool,
    resolved: bool,
    objects: BTreeMap<Node, summaries::Object>,
    candidate_allocations: BTreeMap<(Location, usize, Type), Node>,
    allocations: BTreeMap<Node, Vec<accumulation::Allocation>>,
    allocation_groups: BTreeMap<Node, summaries::allocations::Group>,
    active_loop: Option<usize>,
    discarded_calls: Vec<accumulation::Discarded>,
    kept: Vec<Node>,
    // 追記先の実体が現在のArenaに属するという前提。呼び出し先の前提もここへ合流する。
    append_requirements: Vec<(Node, usize, Location)>,
    /// 追記結果の保存は、追記先の所属が正しい場合に限って検査する。
    append_store_requirements: BTreeMap<usize, Vec<(Node, usize)>>,
    local_append_requirements: BTreeMap<Location, (Node, usize)>,
    permanent: BTreeMap<Type, Node>,
    returned: Shape,
    direct_calls: Vec<summaries::Call>,
    effect_calls: BTreeMap<usize, Location>,
    effect_notes: BTreeMap<usize, BTreeSet<summaries::CallNote>>,
    candidate_notes: BTreeMap<(usize, Location), BTreeSet<summaries::CallNote>>,
    effect_stores: BTreeMap<usize, summaries::StoreInfo>,
    objection: bool,
    // 字句上のobjection内で作ったStoreの添字。呼出し契約由来の制約は含めない。
    objections: BTreeSet<usize>,
    // 候補集合はnilを表さないため、非nilの証明を値と不変の保存場所に別途保持する。
    nonnil_values: BTreeSet<Node>,
    return_region: Option<usize>,
    recovery: Option<Shape>,
    // 各値が指しうる保存場所。実体の領域は参照変数の宣言位置から独立している。
    targets: Vec<BTreeSet<Reference>>,
    cells: BTreeMap<Node, Cell>,
    projections: BTreeMap<(Node, Vec<usize>), Node>,
    regions: Vec<Region>,
    constraints: Vec<Constraint>,
    locals: locals::Locals,
}

impl Analysis {
    #[cfg(test)]
    fn new(scope: &Scope) -> Self {
        Self::with_structs(scope.structs.clone())
    }
    fn with_structs(structs: Rc<crate::check::type_parameters::structs::Structs>) -> Self {
        Self {
            structs,
            function_id: 0,
            warn_allocations: true,
            resolved: false,
            objects: BTreeMap::new(),
            candidate_allocations: BTreeMap::new(),
            allocations: BTreeMap::new(),
            allocation_groups: BTreeMap::new(),
            active_loop: None,
            discarded_calls: Vec::new(),
            kept: Vec::new(),
            append_requirements: Vec::new(),
            append_store_requirements: BTreeMap::new(),
            local_append_requirements: BTreeMap::new(),
            permanent: BTreeMap::new(),
            returned: Shape::new(),
            direct_calls: Vec::new(),
            effect_calls: BTreeMap::new(),
            effect_notes: BTreeMap::new(),
            candidate_notes: BTreeMap::new(),
            effect_stores: BTreeMap::new(),
            objection: false,
            objections: BTreeSet::new(),
            nonnil_values: BTreeSet::new(),
            return_region: None,
            recovery: None,
            targets: vec![],
            cells: BTreeMap::new(),
            projections: BTreeMap::new(),
            regions: vec![Region {
                parent: None,
                start: None,
                arena: true,
                expression_iteration: false,
                end: Location { line: 1, column: 1 },
            }],
            constraints: vec![],
            locals: locals::Locals::default(),
        }
    }

    fn node(&mut self) -> Node {
        let n = self.targets.len();
        self.targets.push(BTreeSet::new());
        n
    }
    fn cell(&mut self, region: usize, location: Location, ty: Type) -> Node {
        let n = self.node();
        self.cells.insert(
            n,
            Cell {
                origin: Origin::Allocation,
                root: n,
                ty,
                path: vec![],
                region,
                location,
            },
        );
        self.projections.insert((n, vec![]), n);
        n
    }
    fn region(&mut self, parent: usize, end: Location) -> usize {
        let id = self.regions.len();
        self.regions.push(Region {
            parent: Some(parent),
            start: None,
            arena: false,
            expression_iteration: false,
            end,
        });
        id
    }
    fn project(&mut self, cell: Node, path: &[usize]) -> Node {
        let mut metadata = self.cells[&cell].clone();
        metadata.path.extend_from_slice(path);
        let key = (metadata.root, metadata.path.clone());
        if let Some(n) = self.projections.get(&key) {
            return *n;
        }
        let n = self.node();
        self.cells.insert(n, metadata);
        self.projections.insert(key, n);
        n
    }
    fn paths(&self, ty: Type) -> Vec<Vec<usize>> {
        match ty {
            Type::Array(id) => self.paths(self.structs.arrays.borrow().get(id).element),
            Type::ArrayRef { .. }
            | Type::Pointer { .. }
            | Type::Text
            | Type::CPointer
            | Type::CData(_) => {
                vec![vec![]]
            }
            Type::Struct(id) => self
                .structs
                .get(id)
                .fields
                .iter()
                .enumerate()
                .flat_map(|(i, f)| {
                    self.paths(f.ty).into_iter().map(move |mut path| {
                        path.insert(0, i);
                        path
                    })
                })
                .collect(),
            _ => vec![],
        }
    }
    fn shape(&mut self, ty: Type) -> Shape {
        self.paths(ty)
            .into_iter()
            .map(|p| {
                let n = self.node();
                if self.field_type(ty, &p).is_nonnil() {
                    self.nonnil_values.insert(n);
                }
                (p, n)
            })
            .collect()
    }
    fn extended(place: Place, path: &[usize]) -> Place {
        match place {
            Place::Direct(n) if path.is_empty() => Place::Direct(n),
            Place::Direct(_) => unreachable!("direct projection is normalized by at"),
            Place::Indirect(n, mut prefix) => {
                prefix.extend_from_slice(path);
                Place::Indirect(n, prefix)
            }
        }
    }
    fn at(&mut self, place: Place, path: &[usize]) -> Place {
        match place {
            Place::Direct(n) => Place::Direct(self.project(n, path)),
            p => Self::extended(p, path),
        }
    }
    fn read(&mut self, ty: Type, place: Place) -> Shape {
        let result = self.shape(ty);
        for (path, &n) in &result {
            let place = self.at(place.clone(), path);
            self.constraints.push(Constraint::Load(n, place));
        }
        result
    }
    fn write(&mut self, place: Place, value: Shape, location: Location) {
        for (path, source) in value {
            let destination = self.at(place.clone(), &path);
            if self.objection {
                self.objections.insert(self.constraints.len());
            }
            self.constraints
                .push(Constraint::Store(destination, source, location));
        }
    }
    fn join(&mut self, result: &Shape, value: Shape) {
        for (path, source) in value {
            if let Some(&dst) = result.get(&path) {
                self.constraints.push(Constraint::Copy(dst, source));
            }
        }
    }
    // 分岐で候補を合流する。非nil性は分岐の結果型で決まる。
    fn alternatives(&mut self, ty: Type, alternatives: Vec<Shape>) -> Shape {
        let result = self.shape(ty);
        for shape in alternatives {
            self.join(&result, shape);
        }
        result
    }
    fn destinations(&mut self, place: &Place) -> Vec<Node> {
        match place {
            Place::Direct(n) => vec![*n],
            Place::Indirect(n, path) => self.targets[*n]
                .clone()
                .into_iter()
                .map(|reference| self.project(reference.target, path))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }
    }
    // 文字列の本文もnewと同じ確保・蓄積の情報を持つ。本文にはSuzから参照解除できる型を付けない。
    fn allocation(&mut self, arena: Option<usize>, location: Location, ty: Type) -> usize {
        let cell = self.cell(arena.expect("allocation has a current arena"), location, ty);
        self.objects
            .insert(cell, summaries::Object::Allocation(self.function_id, cell));
        if self.warn_allocations {
            self.allocations.insert(
                cell,
                vec![accumulation::Allocation {
                    site: location,
                    trace: accumulation::Trace::allocation(location),
                    loop_region: self.active_loop,
                }],
            );
        }
        cell
    }
    // 静的な実体も型ごとの候補として残す。空集合にすると、分岐でArenaのtextと合流した際に
    // 「必ず現在のArenaに属する」と誤判定してしまう。
    fn permanent_cell(&mut self, ty: Type) -> Node {
        if let Some(cell) = self.permanent.get(&ty) {
            return *cell;
        }
        let cell = self.cell(0, self.regions[0].end, ty);
        self.cells.get_mut(&cell).unwrap().origin = Origin::Permanent;
        self.objects.insert(cell, summaries::Object::Permanent(ty));
        self.permanent.insert(ty, cell);
        cell
    }
    fn permanent_text(&mut self, ty: Type) -> Shape {
        if reference_target(ty).is_none() {
            return Shape::new();
        }
        let cell = self.permanent_cell(Type::Void);
        let node = self.node();
        self.targets[node].insert(Reference::object(cell));
        BTreeMap::from([(vec![], node)])
    }
    fn validate_appends(&self) -> Result<(), Diagnostic> {
        let mut failures = crate::check::failures::Failures::default();
        for &(source, region, location) in &self.append_requirements {
            if !self.valid_append(source, region) {
                failures.record(location.error(ErrorKind::InvalidSource, crate::diagnostic!(
                    "text.append-arena", "append destination must belong to the current arena; use textbuf to copy it"
                )));
            }
        }
        failures.finish()
    }
    fn valid_append(&self, source: Node, region: usize) -> bool {
        !self.targets[source].is_empty()
            && self.targets[source].iter().all(|r| {
                let cell = &self.cells[&r.target];
                !matches!(cell.origin, Origin::Permanent) && cell.region == region
            })
    }

    fn store_append_requirements(
        &self,
        index: usize,
        location: Location,
    ) -> impl Iterator<Item = (Node, usize)> {
        let inherited = self.append_store_requirements.get(&index);
        inherited.into_iter().flatten().copied().chain(
            self.local_append_requirements
                .get(&location)
                .filter(|_| inherited.is_none())
                .copied(),
        )
    }
    fn text_allocations(&mut self, ty: Type, arena: Option<usize>, location: Location) -> Shape {
        match ty {
            Type::Text => {
                let cell = self.allocation(arena, location, Type::Void);
                let n = self.node();
                self.targets[n].insert(Reference::object(cell));
                BTreeMap::from([(vec![], n)])
            }
            Type::Struct(id) => {
                let types: Vec<_> = self.structs.get(id).fields.iter().map(|f| f.ty).collect();
                let mut result = Shape::new();
                for (index, ty) in types.into_iter().enumerate() {
                    for (mut path, node) in self.text_allocations(ty, arena, location) {
                        path.insert(0, index);
                        result.insert(path, node);
                    }
                }
                result
            }
            _ => Shape::new(),
        }
    }
    /// Cのデータポインタから変換した参照と配列は、その関数の呼び出しの借用とする
    /// （[interrupt.convert]）。関数の本体の領域に置き、戻り値や外へ出る値への保存を拒否する。
    /// ただし、`*void` から戻したSuzの構造体は、呼び出しより長く残る実体として扱う
    /// （[interrupt.convert]）。呼び出しの間だけ有効な借用を、そのフィールドへ保存させない。
    fn c_borrow(&mut self, ty: Type, region: usize, location: Location, single: bool) -> Shape {
        let mut body = region;
        while let Some(parent) = self.regions[body].parent
            && parent != 0
        {
            body = parent;
        }
        let Some(target) = reference_target(ty) else {
            return Shape::new();
        };
        // `*void` から戻した構造体は、フィールドへ保存する値には呼び出しより長く残る実体として
        // 扱う。参照の値そのものは呼び出しの借用なので、利用期間を呼び出しに限る
        // （[interrupt.convert]）。
        let reference = if single && matches!(target, Type::Struct(_)) {
            let cell = self.cell(0, location, target);
            self.cells.get_mut(&cell).unwrap().origin = Origin::CBorrow(cell);
            self.borrowed_fields(cell, cell, target, body, &mut BTreeMap::new());
            Reference {
                target: cell,
                limit: Some(body),
            }
        } else {
            Reference::object(self.cell(body, location, target))
        };
        let n = self.node();
        self.targets[n].insert(reference);
        self.nonnil_values.insert(n);
        BTreeMap::from([(vec![], n)])
    }
    /// 戻した構造体 `root` のフィールドが指す実体を、型ごとに1つのセルで表す。フィールドに
    /// 何が入っているかは変換を書いた関数から分からないので、呼び出しの本体 `body` の間だけ
    /// 有効とする（[interrupt.convert]）。再帰する型も、型ごとのセルを共有して有限にする。
    fn borrowed_fields(
        &mut self,
        root: Node,
        holder: Node,
        ty: Type,
        body: usize,
        cells: &mut BTreeMap<Type, Node>,
    ) {
        let location = self.cells[&root].location;
        for path in self.paths(ty) {
            let Some(target) = reference_target(self.field_type(ty, &path)) else {
                continue;
            };
            let field = match cells.get(&target) {
                Some(&cell) => cell,
                None => {
                    let cell = self.cell(body, location, target);
                    self.cells.get_mut(&cell).unwrap().origin = Origin::CBorrow(root);
                    cells.insert(target, cell);
                    self.borrowed_fields(root, cell, target, body, cells);
                    cell
                }
            };
            let projection = self.project(holder, &path);
            self.targets[projection].insert(Reference::object(field));
        }
    }
    /// 戻した構造体 `destination` へ、`source` を保存できるか（[interrupt.convert]）。
    fn borrowed_store(&self, source: Reference, destination: Node) -> Option<bool> {
        let Origin::CBorrow(root) = self.cells[&destination].origin else {
            return None;
        };
        Some(match self.cells[&source.target].origin {
            Origin::Permanent => true,
            Origin::CBorrow(other) => other == root,
            Origin::Allocation | Origin::Parameter | Origin::Call => false,
        })
    }
    fn outlives(&self, source: usize, mut destination: usize) -> bool {
        // 借用先は呼び出し中ずっと有効。ただし借用した実体への参照保存は別途禁止する。

        loop {
            if source == destination {
                return true;
            }
            let Some(parent) = self.regions[destination].parent else {
                return false;
            };
            destination = parent;
        }
    }
    fn member_path(&self, cell: Node) -> String {
        let cell = &self.cells[&cell];
        let mut ty = cell.ty;
        if let Type::Array(id) = ty {
            ty = self.structs.arrays.borrow().get(id).element;
        }
        let mut names = Vec::new();
        for &index in &cell.path {
            let Type::Struct(id) = ty else {
                unreachable!("checked member path")
            };
            let declaration = self.structs.get(id);
            let field = &declaration.fields[index];
            names.push(field.name.clone());
            ty = field.ty;
        }
        if names.is_empty() {
            String::new()
        } else {
            format!(" in member '{}'", names.join("."))
        }
    }
    fn reference_outlives(&self, source: Reference, destination: usize) -> bool {
        (matches!(self.cells[&source.target].origin, Origin::Permanent)
            || self.outlives(self.cells[&source.target].region, destination))
            && source
                .limit
                .is_none_or(|limit| self.outlives(limit, destination))
    }
    fn solve(&mut self) -> Result<(), Diagnostic> {
        // 制約は固定し、候補集合と保存場所だけを更新する。列全体の複製は不要。
        let constraints = std::mem::take(&mut self.constraints);
        solver::propagate(self, &constraints);
        let result = self.validate(&constraints);
        self.constraints = constraints;
        result
    }
    fn call_diagnostic(&self, index: usize, mut error: Diagnostic) -> Diagnostic {
        if let Some(notes) = self.effect_notes.get(&index) {
            for note in notes {
                error.related.push(note.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.call-diagnostic", "{}", note.message),
                ));
            }
        }
        if let Some(location) = self.effect_calls.get(&index) {
            error.related.push(location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arena.call-diagnostic",
                    "this call applies the store to its actual arguments"
                ),
            ));
        }
        error
    }
    // 候補の収束後に判定し、走査順でまだ見えていない参照先を安全と取り違えない。
    fn root_references_only(&self) -> bool {
        // 全参照が呼び出し元のArenaに属し、より短い利用期間もなければ、
        // 本体内の保存先より長命である。局所変数のアドレスや内側のArena、
        // 独立した借用先を含む場合は通常の検査に回す。
        self.regions
            .iter()
            .skip(1)
            .all(|region| region.parent.is_some())
            && self.direct_calls.iter().all(|call| call.region == 0)
            && self.targets.iter().flatten().all(|source| {
                self.cells[&source.target].region == 0
                    && source.limit.is_none_or(|limit| limit == 0)
            })
    }

    fn validate(&mut self, constraints: &[Constraint]) -> Result<(), Diagnostic> {
        let mut failures = crate::check::failures::Failures::default();
        failures.accept(self.validate_appends());
        if self.root_references_only() {
            return failures.finish();
        }
        let mut selected = None;
        for (index, constraint) in constraints.iter().enumerate() {
            let Constraint::Store(place, src, location) = constraint else {
                continue;
            };
            if self
                .store_append_requirements(index, *location)
                .any(|(node, region)| !self.valid_append(node, region))
            {
                continue;
            }
            let destinations = self.destinations(place);
            // 実行される保存について、非nilで全候補対が違反する場合だけを証明済みとする。
            // 候補の空集合は証明に使わない。集合が変わらない状態で全保存先をまとめて判定する。
            let proven = self.nonnil_values.contains(src)
                && !destinations.is_empty()
                && !self.targets[*src].is_empty()
                && destinations.iter().all(|dst| {
                    self.targets[*src]
                        .iter()
                        .all(|source| !self.reference_outlives(*source, self.cells[dst].region))
                });
            // 戻り値の利用期間は明示的な契約であり、objectionでは延長できない。
            // 実体の所属は変えず、外側の実体でも参照値そのものの持ち出しを拒否する。
            for &destination in &destinations {
                for source in &self.targets[*src] {
                    if let Some(limit) = source.limit
                        && !self.outlives(limit, self.cells[&destination].region)
                    {
                        if !self.outlives(
                            self.cells[&source.target].region,
                            self.cells[&destination].region,
                        ) {
                            continue;
                        }
                        diagnostics::Violation {
                            index,
                            source: *source,
                            destination,
                            location: *location,
                            value: *src,
                            limit: Some(limit),
                            proven,
                        }
                        .select(&mut selected);
                    }
                }
            }
            let limited = destinations.iter().any(|dst| {
                self.targets[*src].iter().any(|source| {
                    source
                        .limit
                        .is_some_and(|limit| !self.outlives(limit, self.cells[dst].region))
                })
            });
            if self.objections.contains(&index) && !proven && !limited {
                continue;
            }
            for destination in destinations {
                for &source in &self.targets[*src] {
                    let violates = match self.borrowed_store(source, destination) {
                        Some(allowed) => !allowed,
                        None => {
                            !self.outlives(
                                self.cells[&source.target].region,
                                self.cells[&destination].region,
                            ) && !matches!(self.cells[&source.target].origin, Origin::Permanent)
                        }
                    };
                    if violates {
                        diagnostics::Violation {
                            index,
                            source,
                            destination,
                            location: *location,
                            value: *src,
                            limit: None,
                            proven,
                        }
                        .select(&mut selected);
                    }
                }
            }
        }
        if let Some(selected) = selected
            && !failures.precedes(selected.location)
        {
            failures.record(self.storage_diagnostic(&selected, constraints));
        }
        failures.finish()
    }
}

pub(super) fn check(
    scope: &Scope,
    function: &crate::ast::Function,
    references: &BTreeMap<String, super::Binding>,
    id: usize,
) -> Result<Body, Diagnostic> {
    let parameter_metadata = function
        .parameters
        .iter()
        .enumerate()
        .map(|(index, p)| {
            (
                scope.resolve_type_at(p.ty, p.location).unwrap(),
                p.location,
                references.contains_key(&p.name)
                    || (index == 0 && function.method.is_some_and(|m| m.mutable)),
            )
        })
        .collect();
    Ok(Body::Input(Rc::new(callables::Input {
        base: None,
        structs: scope.structs.clone(),
        function_id: id,
        callables: scope.callables_used.get() || function.name.is_empty(),
        parameter_metadata,
        end: function.end,
        region: 0,
        arena: None,
        parameters: function
            .parameters
            .iter()
            .map(|p| scope.resolve_type_at(p.ty, p.location).unwrap())
            .collect(),
        name: function.name.clone(),
        location: function.location,
        result: scope.result,
        errors: function.errors.clone(),
        function_types: scope.function_types.clone(),
        statements: Vec::new(),
    })))
}

pub(in crate::check) use callables::check_program;
