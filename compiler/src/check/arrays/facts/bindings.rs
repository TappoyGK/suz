//! 束縛の等式を平坦な代表項の表で保持し、忘却・合流・捕捉で表とグラフを接続する。
//! 利用元: [`super::Facts`]。主要規則: `[array.bounds-proof]`。

use super::aliases::AliasMap;
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub(super) value: Affine,
    pub(super) origins: Origins,
}

#[derive(Clone, Default, Debug)]
pub(super) struct Bindings {
    pub(super) names: AliasMap<usize, Binding>,
    /// 代表の変更時は、その代表に属する名前だけを引く。
    representatives: AliasMap<(Term, usize), ()>,
}

impl Bindings {
    fn insert(&mut self, id: usize, binding: Binding) {
        self.remove(id);
        self.representatives
            .insert((binding.value.term.clone(), id), ());
        self.names.insert(id, binding);
    }

    fn remove(&mut self, id: usize) -> Option<Binding> {
        #[cfg(test)]
        tests::REMOVALS.set(tests::REMOVALS.get() + 1);
        let binding = self.names.get(&id)?.clone();
        self.names.remove(&id);
        self.representatives
            .remove(&(binding.value.term.clone(), id));
        Some(binding)
    }
}

impl Facts {
    /// 文を越えて参照されない評価用の項を除き、残る束縛への関係を投影する。
    pub fn forget_value(&mut self, id: usize) {
        self.materialize_mut();
        // 取得用の整数別名は正規化済みで、辺もほかの別名もこの名前を経由しない。
        // 独自の型・述語を持たない別名の削除に、寸法を含む全辺の走査は不要。
        if self.bindings.names.get(&id).is_some()
            && self
                .extra
                .as_ref()
                .is_none_or(|extra| extra.local_counts.get(&id).is_none())
            && self.nonneg_locals.get(&id).is_none()
            && !self.range_locals.iter().any(|(local, _, _)| *local == id)
        {
            Rc::make_mut(&mut self.bindings).remove(id);
            return;
        }
        self.forget_local(id);
        let mut dimensions = BTreeSet::new();
        let compare_dimension = |term: &Term| match term {
            Term::Dim(root, _) => root.cmp(&id),
            Term::Zero | Term::Local(_) => std::cmp::Ordering::Less,
            Term::PathDim(..) | Term::Field(..) => std::cmp::Ordering::Greater,
        };
        // 一時値の破棄は頻繁に行うため、対応する寸法の隣接辺だけを調べる。
        for edges in [&self.edges, &self.reverse_edges] {
            edges.for_each_matching(
                &mut |(term, _)| compare_dimension(term),
                &mut |(term, _), _| {
                    dimensions.insert(term.clone());
                },
            );
        }
        self.bindings.representatives.for_each_matching(
            &mut |(term, _)| compare_dimension(term),
            &mut |(term, _), _| {
                dimensions.insert(term.clone());
            },
        );
        if dimensions.is_empty() {
            return;
        }
        for term in dimensions {
            self.forget_representative(&term);
        }
        self.forget_where(|term| matches!(term, Term::Dim(root, _) if *root == id));
    }
    pub fn canonical(&self, value: &Affine) -> Option<Affine> {
        self.resolved().normalize(value).map(|(value, _)| value)
    }
    /// 捕捉済み変数のうち、現在の条件に現れるものだけを忘れる。
    /// 呼び出しごとに捕捉の履歴全体を走査せず、忘却の順はID順のまま保つ。
    pub fn forget_locals(&mut self, ids: &BTreeSet<usize>) {
        // 少数の捕捉では既存の索引検索を使い、大きな条件表の列挙を避ける。
        if ids.len() <= 4 {
            for &id in ids {
                self.forget_local(id);
            }
            return;
        }
        self.materialize_mut();
        let mut affected = BTreeSet::new();
        let mut record = |term: &Term| {
            if let Term::Local(id) | Term::PathDim(id, ..) | Term::Field(id, _) = term
                && ids.contains(id)
            {
                affected.insert(*id);
            }
        };
        self.bindings.names.for_each(&mut |id, binding| {
            record(&Term::Local(*id));
            record(&binding.value.term);
        });
        self.edges.for_each(&mut |(left, right), _| {
            record(left);
            record(right);
        });
        if let Some(extra) = &self.extra {
            extra
                .local_counts
                .for_each(&mut |id, _| record(&Term::Local(*id)));
        }
        for id in affected {
            self.forget_local(id);
        }
    }

    pub(super) fn normalize(&self, value: &Affine) -> Option<(Affine, Origins)> {
        if let Term::Local(id) = value.term
            && let Some(binding) = self.bindings.names.get(&id)
        {
            return Some((
                binding.value.clone().shifted(value.offset)?,
                binding.origins.clone(),
            ));
        }
        Some((value.clone(), Origins::Empty))
    }

    /// 束縛・単純代入の直後だけ呼び、代表まで正規化した等式を記録する。
    pub fn record_binding(&mut self, id: usize, value: Affine, location: Location) {
        self.record_value(id, value, Origins::One(location));
    }

    /// 評価済みの値の別名を記録する。単なる読み出し位置は条件の根拠へ追加しない。
    pub fn record_value(&mut self, id: usize, value: Affine, source: Origins) {
        self.materialize_mut();
        let Some((value, origins)) = self.normalize(&value) else {
            return;
        };
        if value.term == Term::Local(id) {
            return;
        }
        let binding = Binding {
            value,
            origins: origins.merge(&source),
        };
        Rc::make_mut(&mut self.bindings).insert(id, binding);
        // 代表への別名追加はグラフの区間を変えない。既存の除外がこの名前を
        // 参照するときだけ解釈し直し、無関係な一時別名では索引を保持する。
        if let Some(extra) = &mut self.extra
            && extra.exclusion_locals.get(&id).is_some()
        {
            let extra = Rc::make_mut(extra);
            extra.refined = OnceCell::new();
            extra.refinement_seed = None;
            extra.refinement_dirty = PMap::default();
            extra.exclusion_index = OnceCell::new();
        }
        self.refresh_refined_bindings();
        // 格納先の型が保証する範囲も代表の範囲へ移す。既に導ける制約は追加しない。
        let term = Term::Local(id);
        let (lo, hi) = self.range_of(&term).map_or_else(
            || (self.is_implicit_nonneg(&term).then_some(0), None),
            |(lo, hi)| (Some(lo), Some(hi)),
        );
        // 型から移す制約がなければ、代表の上下限を調べても追加する辺はない。
        if lo.is_none() && hi.is_none() {
            return;
        }
        let (known_lo, known_hi) = self.proven_bounds(&term);
        if let Some(lo) = lo
            && known_lo.is_none_or(|known| known < lo)
            && let Some(bound) = lo.checked_neg()
        {
            self.add_diff(Term::Zero, term.clone(), bound, Origins::Empty);
        }
        if let Some(hi) = hi
            && known_hi.is_none_or(|known| known > hi)
        {
            self.add_diff(term, Term::Zero, hi, Origins::Empty);
        }
    }

    fn refresh_refined_bindings(&mut self) {
        if let Some(extra) = &mut self.extra
            && (extra.refined.get().is_some() || extra.refinement_seed.is_some())
        {
            let extra = Rc::make_mut(extra);
            if let Some(mut refined) = extra.refined.take() {
                Rc::make_mut(&mut refined).bindings = self.bindings.clone();
                let _ = extra.refined.set(refined);
            }
            if let Some(seed) = &mut extra.refinement_seed {
                Rc::make_mut(seed).bindings = self.bindings.clone();
            }
        }
    }

    /// 経路で異なる記録と、代表を捕捉できない名前だけをグラフに戻す。
    pub(super) fn materialize_binding(&mut self, id: usize) {
        let Some(binding) = Rc::make_mut(&mut self.bindings).remove(id) else {
            return;
        };
        if let Some(extra) = &mut self.extra
            && extra.exclusion_locals.get(&id).is_some()
        {
            Rc::make_mut(extra).exclusion_index = OnceCell::new();
        }
        self.add_binding_edges(id, binding);
    }

    /// 束縛表を変更せず、等式の両方向の辺を元の根拠とともに追加する。
    fn add_binding_edges(&mut self, id: usize, binding: Binding) {
        self.add_raw_diff(
            Term::Local(id),
            binding.value.term.clone(),
            binding.value.offset,
            binding.origins.clone(),
        );
        if let Some(bound) = binding.value.offset.checked_neg() {
            self.add_raw_diff(binding.value.term, Term::Local(id), bound, binding.origins);
        }
    }

    /// 代表を忘れる際は、残る名前の一つへ座標と根拠を移す。
    fn forget_representative(&mut self, term: &Term) {
        let mut names = Vec::new();
        self.bindings
            .representatives
            .for_each_matching(&mut |(root, _)| root.cmp(term), &mut |(_, id), _| {
                names.push(*id)
            });
        let Some(&chosen) = names.first() else {
            return;
        };
        let representative = self.bindings.names.get(&chosen).unwrap().clone();
        let offset = representative.value.offset;
        if names.iter().any(|id| {
            self.bindings
                .names
                .get(id)
                .unwrap()
                .value
                .offset
                .checked_sub(offset)
                .is_none()
        }) {
            // オフセット差が表せないときは片方向の制約を含めて従来の消去に任せる。
            for id in names {
                self.materialize_binding(id);
            }
            return;
        }
        let new_term = Term::Local(chosen);
        let mut edges = Vec::new();
        self.edges
            .for_each_matching(&mut |(u, _)| u.cmp(term), &mut |(u, v), edge| {
                edges.push((u.clone(), v.clone(), edge.clone()));
            });
        self.reverse_edges
            .for_each_matching(&mut |(v, _)| v.cmp(term), &mut |(v, u), edge| {
                edges.push((u.clone(), v.clone(), edge.clone()));
            });
        for (u, v, _) in &edges {
            self.edges = self.edges.remove(&(u.clone(), v.clone()));
            self.reverse_edges = self.reverse_edges.remove(&(v.clone(), u.clone()));
        }
        let (lo, hi) = self.range_of(term).map_or_else(
            || (self.is_implicit_nonneg(term).then_some(0), None),
            |(lo, hi)| (Some(lo), Some(hi)),
        );
        if let Some(bound) = lo.and_then(i128::checked_neg) {
            edges.push((
                Term::Zero,
                term.clone(),
                Edge {
                    bound,
                    origins: Origins::Empty,
                },
            ));
        }
        if let Some(bound) = hi {
            edges.push((
                term.clone(),
                Term::Zero,
                Edge {
                    bound,
                    origins: Origins::Empty,
                },
            ));
        }
        // 辺も型の境界もない代表の付け替えは、無関係な除外の区間を変えない。
        if !edges.is_empty() {
            self.invalidate_bounds_cache();
        }
        let bindings = Rc::make_mut(&mut self.bindings);
        bindings.remove(chosen);
        for id in names.into_iter().filter(|&id| id != chosen) {
            let old = bindings.names.get(&id).unwrap().clone();
            bindings.insert(
                id,
                Binding {
                    value: Affine {
                        term: new_term.clone(),
                        offset: old.value.offset.checked_sub(offset).unwrap(),
                    },
                    origins: old.origins.merge(&representative.origins),
                },
            );
        }
        for (mut u, mut v, edge) in edges {
            let bound = if u == *term {
                u = new_term.clone();
                edge.bound.checked_add(offset)
            } else {
                v = new_term.clone();
                edge.bound.checked_sub(offset)
            };
            if let Some(bound) = bound {
                self.add_raw_diff(u, v, bound, edge.origins.merge(&representative.origins));
            }
        }
        self.refresh_refined_bindings();
    }

    pub(super) fn forget_binding_path(&mut self, root: usize, fields: &[usize]) {
        if fields.is_empty() && Rc::make_mut(&mut self.bindings).remove(root).is_none() {
            self.forget_representative(&Term::Local(root));
        }
        let mut dimensions = BTreeSet::new();
        self.bindings.representatives.for_each_matching(
            &mut |(term, _)| match term {
                Term::PathDim(id, ..) => id.cmp(&root),
                Term::Field(..) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Less,
            },
            &mut |(term, _), _| {
                if let Term::PathDim(_, path, _) = term
                    && (path.starts_with(fields) || fields.starts_with(path))
                {
                    dimensions.insert(term.clone());
                }
            },
        );
        self.bindings.representatives.for_each_matching(
            &mut |(term, _)| match term {
                Term::Field(id, _) => id.cmp(&root),
                Term::PathDim(..) | Term::Dim(..) | Term::Local(_) | Term::Zero => {
                    std::cmp::Ordering::Less
                }
            },
            &mut |(term, _), _| {
                if let Term::Field(_, path) = term
                    && (path.starts_with(fields) || fields.starts_with(path))
                {
                    dimensions.insert(term.clone());
                }
            },
        );
        for term in dimensions {
            self.forget_representative(&term);
        }
    }

    /// 根 `root` の経路 `prefix` 以下のフィールドの整数値の項のうち、条件を覚えているもの。
    /// 値のコピーで写す対象を、型の全フィールドではなく覚えている経路に限る。
    pub fn field_terms(&self, root: usize, prefix: &[usize]) -> Vec<Term> {
        let this = self.resolved();
        let mut out = BTreeSet::new();
        let cmp = |term: &Term| match term {
            Term::Field(id, _) => id.cmp(&root),
            Term::PathDim(..) | Term::Dim(..) | Term::Local(_) | Term::Zero => {
                std::cmp::Ordering::Less
            }
        };
        let mut keep = |term: &Term| {
            if let Term::Field(_, steps) = term
                && steps.starts_with(prefix)
            {
                out.insert(term.clone());
            }
        };
        for edges in [&this.edges, &this.reverse_edges] {
            edges.for_each_matching(&mut |(u, _)| cmp(u), &mut |(u, _), _| keep(u));
        }
        this.bindings
            .representatives
            .for_each_matching(&mut |(term, _)| cmp(term), &mut |(term, _), _| keep(term));
        out.into_iter().collect()
    }

    /// 条件 `matches(root, steps)` を満たすフィールドの整数値の項（[facts.model]）を忘れる。
    /// 代表の項は、残る名前（取得済みの値）へ関係を移してから消す。
    pub(super) fn forget_fields(&mut self, mut matches: impl FnMut(usize, &[usize]) -> bool) {
        let mut representatives = BTreeSet::new();
        self.bindings.representatives.for_each_matching(
            &mut |(term, _)| match term {
                Term::Field(..) => std::cmp::Ordering::Equal,
                _ => std::cmp::Ordering::Less,
            },
            &mut |(term, _), _| {
                if let Term::Field(root, steps) = term
                    && matches(*root, steps)
                {
                    representatives.insert(term.clone());
                }
            },
        );
        for term in representatives {
            self.forget_representative(&term);
        }
        let mut removed = BTreeSet::new();
        for edges in [&self.edges, &self.reverse_edges] {
            edges.for_each_matching(
                &mut |(u, _)| match u {
                    Term::Field(..) => std::cmp::Ordering::Equal,
                    _ => std::cmp::Ordering::Less,
                },
                &mut |(u, _), _| {
                    if let Term::Field(root, steps) = u
                        && matches(*root, steps)
                    {
                        removed.insert(u.clone());
                    }
                },
            );
        }
        if !removed.is_empty() {
            self.forget_terms(&removed.into_iter().collect::<Vec<_>>());
        }
    }

    pub(super) fn prepare_binding_join(paths: &[Facts]) -> (Vec<Facts>, Rc<Bindings>) {
        let mut paths: Vec<Facts> = paths.iter().map(|p| p.resolved().clone()).collect();
        let Some(first) = paths.first() else {
            return (paths, Rc::default());
        };
        let mut common = first.bindings.clone();
        let mut changed = BTreeSet::new();
        for path in &paths[1..] {
            common.names.diff_keys(&path.bindings.names, &mut changed);
        }
        for id in changed {
            // 共通値でも根拠が変わる。古い別名で正規化した除外索引は再利用しない。
            for path in &mut paths {
                if let Some(extra) = &mut path.extra
                    && extra.exclusion_locals.get(&id).is_some()
                {
                    let extra = Rc::make_mut(extra);
                    extra.exclusion_index = OnceCell::new();
                    extra.clear_refinement();
                }
            }
            let records: Vec<_> = paths
                .iter()
                .map(|p| p.bindings.names.get(&id).cloned())
                .collect();
            if let Some(Some(first)) = records.first()
                && records
                    .iter()
                    .all(|r| r.as_ref().is_some_and(|r| r.value == first.value))
            {
                let origins = records
                    .iter()
                    .flatten()
                    .fold(Origins::Empty, |origins, r| origins.merge(&r.origins));
                Rc::make_mut(&mut common).insert(
                    id,
                    Binding {
                        value: first.value.clone(),
                        origins,
                    },
                );
            } else {
                Rc::make_mut(&mut common).remove(id);
                for (path, record) in paths.iter_mut().zip(records) {
                    if let Some(binding) = record {
                        path.add_binding_edges(id, binding);
                    }
                }
            }
        }
        // 各経路の束縛は、この後は隣接表で値域付きの名前を除外するためだけに使う。
        // 非共通の等式は既に辺へ戻したので、名前の集合が同じ共通表を共有できる。
        // 捨てる経路ごとに永続木の削除・複製を行わない。
        for path in &mut paths {
            path.bindings = common.clone();
        }
        (paths, common)
    }

    pub fn project_captures(
        &self,
        locals: &[usize],
        mut map_term: impl FnMut(&Term) -> Option<Term>,
    ) -> Facts {
        let mut source = self.resolved().clone();
        let mut kept = Bindings::default();
        for &id in locals {
            let Some(binding) = source.bindings.names.get(&id).cloned() else {
                continue;
            };
            if let (Some(Term::Local(new_id)), Some(term)) =
                (map_term(&Term::Local(id)), map_term(&binding.value.term))
            {
                kept.insert(
                    new_id,
                    Binding {
                        value: Affine {
                            term,
                            offset: binding.value.offset,
                        },
                        origins: binding.origins,
                    },
                );
            } else {
                source.materialize_binding(id);
            }
        }
        let mut out = source.project_graph_captures(locals, map_term);
        out.bindings = Rc::new(kept);
        out
    }
}

#[cfg(test)]
#[path = "bindings_tests.rs"]
mod tests;
