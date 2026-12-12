//! 制御の流れの中で判定済みの整数・配列寸法の条件を疎な差分制約グラフ（u - v <= c）として保持し、
//! 推移・定数加減算・合流・忘却と関連診断の由来位置を管理する。

mod aliases;
mod bindings;
mod diagnostics;
mod exclusions;
mod pmap;
mod predicates;
mod search;
mod terms;

pub(in crate::check) use predicates::PredExpr;
pub(in crate::check) use terms::{Affine, DEREF, Origins, Term};

use crate::ast::{ComparisonOperator, Location};
use bindings::Bindings;
use pmap::PMap;
use predicates::Predicate;
use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

type BoundsCache = BTreeMap<Term, (Option<i128>, Option<i128>)>;

/// 取得時に不変の名前を再検索せず利用するための、可変束縛IDの共有索引。
#[derive(Clone, Default)]
pub(in crate::check) struct MutableNames(PMap<usize, ()>);
impl MutableNames {
    pub fn set(&mut self, id: usize, mutable: bool) {
        if mutable && !self.contains(id) {
            self.0.insert_mut(id, ());
        } else if !mutable && self.contains(id) {
            self.0 = self.0.remove(&id);
        }
    }
    pub fn contains(&self, id: usize) -> bool {
        self.0.get(&id).is_some()
    }
}

#[derive(Clone, Default, Debug)]
struct ExtraFacts {
    predicates: PMap<PredExpr, Predicate>,
    /// 索引の再構築を除外条件だけに限定する。通常の条件とは永続木を分ける。
    exclusion_predicates: PMap<PredExpr, Predicate>,
    /// 別名の変更が正規化済みの除外に影響するかを判定する。
    exclusion_locals: PMap<usize, u32>,
    /// 各ローカル変数に依存する述語の個数（未依存の `forget_local` を O(log V) で打ち切る）。
    local_counts: PMap<usize, u32>,
    /// 共有参照先・配列要素に依存する述語の個数（0 なら `forget_shared` を O(1) で打ち切る）。
    shared_count: usize,
    bounds_cache: RefCell<Option<Rc<BoundsCache>>>,
    /// 除外定数で端点を縮めたグラフ。条件の追加時は変更された項から更新する。
    refined: OnceCell<Rc<Facts>>,
    refinement_seed: Option<Rc<Facts>>,
    refinement_dirty: PMap<Term, ()>,
    exclusion_index: OnceCell<exclusions::Index>,
    exclusions: usize,
}

impl ExtraFacts {
    fn rebuild_from_kept(
        previous: &Self,
        mut keep: impl FnMut(&PredExpr, &Predicate) -> bool,
    ) -> Self {
        let mut out = previous.clone();
        previous.predicates.for_each(&mut |expr, pred| {
            if !keep(expr, pred) {
                out.remove_predicate(expr);
            }
        });
        out.clear_refinement();
        out
    }

    fn clear_refinement(&mut self) {
        self.bounds_cache = RefCell::new(None);
        self.refined = OnceCell::new();
        self.refinement_seed = None;
        self.refinement_dirty = PMap::default();
    }

    fn remove_predicate(&mut self, expr: &PredExpr) {
        let Some(meta) = self.predicates.get(expr).cloned() else {
            return;
        };
        fn decrement(counts: &mut PMap<usize, u32>, id: usize) {
            let count = *counts.get(&id).unwrap();
            if count == 1 {
                counts.remove_mut(&id);
            } else {
                counts.insert_mut(id, count - 1);
            }
        }
        self.predicates.remove_mut(expr);
        if meta.depends_on_shared {
            self.shared_count -= 1;
        }
        for &id in &meta.locals {
            decrement(&mut self.local_counts, id);
        }
        if self.exclusion_predicates.get(expr).is_some() {
            self.exclusion_predicates.remove_mut(expr);
            self.exclusions -= 1;
            for &id in &meta.locals {
                decrement(&mut self.exclusion_locals, id);
            }
            self.exclusion_index = OnceCell::new();
        }
        self.clear_refinement();
    }

    fn insert_predicate(&mut self, expr: PredExpr, meta: Predicate) {
        self.refined = OnceCell::new();
        self.refinement_seed = None;
        self.refinement_dirty = PMap::default();
        self.exclusion_index = OnceCell::new();
        if matches!(
            expr,
            PredExpr::Compare {
                op: ComparisonOperator::NotEqual,
                invertible: true,
                ..
            }
        ) {
            self.exclusions += 1;
            self.exclusion_predicates
                .insert_mut(expr.clone(), meta.clone());
            for &id in &meta.locals {
                let next = self.exclusion_locals.get(&id).copied().unwrap_or(0) + 1;
                self.exclusion_locals.insert_mut(id, next);
            }
        }
        if meta.depends_on_shared {
            self.shared_count += 1;
        }
        for &id in &meta.locals {
            let next = self.local_counts.get(&id).copied().unwrap_or(0) + 1;
            self.local_counts.insert_mut(id, next);
        }
        self.predicates.insert_mut(expr, meta);
    }
}

/// 制約 `u - v <= bound` と、その根拠となった条件のソース位置群。
#[derive(Clone, PartialEq, Eq, Debug)]
struct Edge {
    bound: i128,
    origins: Origins,
}

/// 遅延合流の共有本体：複製された `PendingJoin` 同士で合流計算の結果を共有する。
#[derive(Debug)]
struct LazyJoin {
    paths: Vec<Facts>,
    resolved: OnceCell<Box<Facts>>,
}

impl LazyJoin {
    fn resolve(&self) -> &Facts {
        self.resolved
            .get_or_init(|| Box::new(Facts::join_all_eager(&self.paths)))
    }
}

/// 遅延合流：合流結果が実際に参照・変更されるまでグラフ計算を先送りする。
#[derive(Clone, Debug)]
struct PendingJoin {
    base: Rc<LazyJoin>,
    extra_predicates: Vec<(PredExpr, Location)>,
    resolved: OnceCell<Box<Facts>>,
}

impl PendingJoin {
    fn resolve(&self) -> &Facts {
        if self.extra_predicates.is_empty() {
            return self.base.resolve();
        }
        self.resolved.get_or_init(|| {
            let mut joined = self.base.resolve().clone();
            for (expr, location) in &self.extra_predicates {
                joined.add_predicate(expr.clone(), *location);
            }
            Box::new(joined)
        })
    }
}

/// 判定済みの条件集合（疎グラフ表現）。
#[derive(Clone, Default, Debug)]
pub(in crate::check) struct Facts {
    lost: PMap<(Location, PredExpr), Origins>,
    edges: PMap<(Term, Term), Edge>,
    reverse_edges: PMap<(Term, Term), Edge>,
    bindings: Rc<Bindings>,
    /// 符号なし整数型・`len_t` のローカル束縛（常に 0 以上であり、代入でも失われない）。
    nonneg_locals: PMap<usize, ()>,
    /// 値域制限型のローカル束縛（常に `lo <= x <= hi` であり、代入でも失われない）。
    range_locals: Vec<(usize, i128, i128)>,
    /// 一般 bool 条件と `Term::Zero` 上下限キャッシュ（1 ポインタにまとめてスタック幅を抑える）。
    extra: Option<Rc<ExtraFacts>>,
    /// まだ実体化していない遅延合流。
    pending_join: Option<Rc<PendingJoin>>,
}

impl Facts {
    fn resolved(&self) -> &Facts {
        match &self.pending_join {
            None => self,
            Some(pending) => pending.resolve(),
        }
    }

    fn materialize_mut(&mut self) {
        if let Some(pending) = self.pending_join.take() {
            *self = pending.resolve().clone();
        }
    }

    fn invalidate_bounds_cache(&mut self) {
        if let Some(extra) = &mut self.extra
            && (extra.refined.get().is_some() || extra.refinement_seed.is_some())
        {
            let extra = Rc::make_mut(extra);
            extra.refined = OnceCell::new();
            extra.refinement_seed = None;
            extra.refinement_dirty = PMap::default();
        }
        if let Some(extra) = &mut self.extra
            && extra.bounds_cache.borrow().is_some()
        {
            if extra.predicates.is_empty() {
                self.extra = None;
            } else {
                *Rc::make_mut(extra).bounds_cache.get_mut() = None;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        let this = self.resolved();
        this.edges.is_empty()
            && this.bindings.names.is_empty()
            && this.range_locals.is_empty()
            && this
                .extra
                .as_deref()
                .is_none_or(|e| e.predicates.is_empty())
    }

    pub fn clear_edges(&mut self) {
        self.materialize_mut();
        self.edges = PMap::default();
        self.reverse_edges = PMap::default();
        self.bindings = Rc::default();
        self.extra = None;
    }

    pub fn add_predicate(&mut self, expr: PredExpr, location: Location) {
        if matches!(expr, PredExpr::Bool(true)) {
            return;
        }
        if let Some(pending) = &mut self.pending_join {
            if pending.resolved.get().is_none() {
                Rc::make_mut(pending)
                    .extra_predicates
                    .push((expr, location));
                return;
            }
            self.materialize_mut();
        }
        let expr = self.canonical_predicate(&expr);
        if let Some(extra) = &self.extra
            && extra.predicates.get(&expr).is_some()
        {
            return;
        }
        let meta = Predicate::new(&expr, location);
        let exclusion = exclusions::normalized_pair(&expr, self, location);
        let extra = Rc::make_mut(
            self.extra
                .get_or_insert_with(|| Rc::new(ExtraFacts::default())),
        );
        let mut index = extra.exclusion_index.take();
        let seed = extra
            .refined
            .take()
            .or_else(|| extra.refinement_seed.take());
        let mut dirty = std::mem::take(&mut extra.refinement_dirty);
        extra.insert_predicate(expr, meta);
        if let Some((left, right, origins)) = exclusion {
            if let Some((term, _)) = exclusions::constant_pair(&left, &right) {
                dirty.insert_mut(term, ());
            }
            if let Some(index) = &mut index {
                index.insert(left, right, origins, location);
            }
        }
        if let Some(index) = index {
            let _ = extra.exclusion_index.set(index);
        }
        extra.refinement_seed = seed;
        extra.refinement_dirty = dirty;
    }

    pub fn has_predicate(&self, expr: &PredExpr) -> Option<Location> {
        let this = self.resolved();
        let expr = this.canonical_predicate(expr);
        this.extra
            .as_deref()?
            .predicates
            .get(&expr)
            .map(|p| p.location)
    }

    /// 共有された参照先・配列要素に依存する条件を忘れる（配列参照の `len` は忘れない）。
    /// 共有先経路のフィールドの整数値（[facts.model]）もすべて忘れ、取得済みの値の項へ関係を移す。
    pub fn forget_shared(&mut self) {
        self.materialize_mut();
        self.forget_fields(|_, steps| steps.contains(&DEREF));
        if let Some(extra) = &mut self.extra
            && extra.shared_count > 0
        {
            let rebuilt = ExtraFacts::rebuild_from_kept(extra, |_, p| !p.depends_on_shared);
            let cache = extra.bounds_cache.borrow().clone();
            if rebuilt.predicates.is_empty() && cache.is_none() {
                self.extra = None;
            } else {
                *rebuilt.bounds_cache.borrow_mut() = cache;
                *extra = Rc::new(rebuilt);
            }
        }
    }

    pub fn mark_nonneg(&mut self, id: usize) {
        self.materialize_mut();
        if self.nonneg_locals.get(&id).is_none() {
            self.nonneg_locals.insert_mut(id, ());
            self.invalidate_bounds_cache();
        }
    }

    pub fn mark_range(&mut self, id: usize, lo: i128, hi: i128) {
        self.materialize_mut();
        if let Some(entry) = self.range_locals.iter_mut().find(|(x, _, _)| *x == id) {
            entry.1 = lo;
            entry.2 = hi;
        } else {
            self.range_locals.push((id, lo, hi));
        }
        self.invalidate_bounds_cache();
        if lo >= 0 {
            self.mark_nonneg(id);
        }
    }

    fn range_of(&self, term: &Term) -> Option<(i128, i128)> {
        let Term::Local(id) = term else {
            return None;
        };
        self.range_locals
            .iter()
            .find(|(x, _, _)| *x == *id)
            .map(|&(_, lo, hi)| (lo, hi))
    }

    pub fn unmark_nonneg(&mut self, id: usize) {
        self.materialize_mut();
        if self.nonneg_locals.get(&id).is_some() {
            self.nonneg_locals = self.nonneg_locals.remove(&id);
            self.invalidate_bounds_cache();
        }
    }

    fn is_implicit_nonneg(&self, term: &Term) -> bool {
        match term {
            Term::Dim(..) | Term::PathDim(..) => true,
            Term::Local(id) => self.nonneg_locals.get(id).is_some(),
            Term::Zero | Term::Field(..) => false,
        }
    }

    fn get_edge(&self, u: &Term, v: &Term) -> Option<&Edge> {
        self.edges
            .get_by(|(eu, ev)| u.cmp(eu).then_with(|| v.cmp(ev)))
    }

    /// `u - v <= bound` を記録する。既存の制約より厳しい場合のみ更新する。
    pub fn add_diff(&mut self, u: Term, v: Term, bound: i128, origins: Origins) {
        self.materialize_mut();
        let Some((u, u_origins)) = self.normalize(&Affine::term(u)) else {
            return;
        };
        let Some((v, v_origins)) = self.normalize(&Affine::term(v)) else {
            return;
        };
        let Some(bound) = bound
            .checked_sub(u.offset)
            .and_then(|b| b.checked_add(v.offset))
        else {
            return;
        };
        self.add_raw_diff(
            u.term,
            v.term,
            bound,
            origins.merge(&u_origins).merge(&v_origins),
        );
    }

    fn add_raw_diff(&mut self, u: Term, v: Term, bound: i128, origins: Origins) {
        if u == v && bound >= 0 {
            return;
        }
        if u == Term::Zero && self.is_implicit_nonneg(&v) && bound >= 0 && origins.is_empty() {
            return;
        }
        let key = (u, v);
        if let Some(existing) = self.edges.get(&key)
            && bound >= existing.bound
        {
            return;
        }
        let edge = Edge { bound, origins };
        self.reverse_edges
            .insert_mut((key.1.clone(), key.0.clone()), edge.clone());
        self.edges.insert_mut(key, edge);
        self.invalidate_bounds_cache();
    }

    /// グラフ全体を組み直す従来の消去・合流で、代表付け替え用の逆索引もそろえる。
    fn replace_edges(&mut self, edges: Vec<((Term, Term), Edge)>) {
        let mut reversed: Vec<_> = edges
            .iter()
            .map(|((u, v), edge)| ((v.clone(), u.clone()), edge.clone()))
            .collect();
        reversed.sort_by(|a, b| a.0.cmp(&b.0));
        self.reverse_edges = PMap::from_sorted(reversed);
        self.edges = PMap::from_sorted(edges);
    }

    /// `left op right`（`negated` なら否定）を記録する。
    pub fn add_comparison(
        &mut self,
        left: &Affine,
        op: ComparisonOperator,
        right: &Affine,
        negated: bool,
        location: Location,
    ) {
        let op = if negated {
            match op {
                ComparisonOperator::Less => ComparisonOperator::GreaterEqual,
                ComparisonOperator::LessEqual => ComparisonOperator::Greater,
                ComparisonOperator::Greater => ComparisonOperator::LessEqual,
                ComparisonOperator::GreaterEqual => ComparisonOperator::Less,
                ComparisonOperator::Equal => ComparisonOperator::NotEqual,
                ComparisonOperator::NotEqual => ComparisonOperator::Equal,
            }
        } else {
            op
        };
        let origins = Origins::One(location);
        match op {
            ComparisonOperator::Less => {
                if let Some(b) = right
                    .offset
                    .checked_sub(left.offset)
                    .and_then(|d| d.checked_sub(1))
                {
                    self.add_diff(left.term.clone(), right.term.clone(), b, origins);
                }
            }
            ComparisonOperator::LessEqual => {
                if let Some(b) = right.offset.checked_sub(left.offset) {
                    self.add_diff(left.term.clone(), right.term.clone(), b, origins);
                }
            }
            ComparisonOperator::Greater => {
                if let Some(b) = left
                    .offset
                    .checked_sub(right.offset)
                    .and_then(|d| d.checked_sub(1))
                {
                    self.add_diff(right.term.clone(), left.term.clone(), b, origins);
                }
            }
            ComparisonOperator::GreaterEqual => {
                if let Some(b) = left.offset.checked_sub(right.offset) {
                    self.add_diff(right.term.clone(), left.term.clone(), b, origins);
                }
            }
            ComparisonOperator::Equal => {
                if let Some(b) = right.offset.checked_sub(left.offset) {
                    self.add_diff(left.term.clone(), right.term.clone(), b, origins.clone());
                }
                if let Some(b) = left.offset.checked_sub(right.offset) {
                    self.add_diff(right.term.clone(), left.term.clone(), b, origins);
                }
            }
            ComparisonOperator::NotEqual => self.add_exclusion(left, right, location),
        }
    }

    /// `left <= right` が導けるなら、その根拠となった条件のソース位置を返す。
    pub fn proves_le(&self, left: &Affine, right: &Affine) -> Option<Vec<Location>> {
        Some(self.proves_le_origins(left, right)?.to_vec())
    }

    pub fn proves_le_without_origins(&self, left: &Affine, right: &Affine) -> bool {
        self.proves_le_origins(left, right).is_some()
    }

    fn proves_le_origins(&self, left: &Affine, right: &Affine) -> Option<Origins> {
        // 既存の辺だけで足りる問い合わせには、除外からの強い境界も全根拠も不要。
        let this = self.resolved();
        let (left, lo) = this.normalize(left)?;
        let (right, ro) = this.normalize(right)?;
        let origins = this.proves_normalized_le(&left, &right).or_else(|| {
            let refined = this.refined();
            // 除外が端点を縮めなければ、同じグラフで失敗した探索を繰り返さない。
            if this.edges.ptr_eq(&refined.edges) {
                None
            } else {
                refined.proves_normalized_le(&left, &right)
            }
        })?;
        Some(origins.merge(&lo).merge(&ro))
    }

    fn proves_normalized_le(&self, left: &Affine, right: &Affine) -> Option<Origins> {
        let this = self;
        let needed = right.offset.checked_sub(left.offset)?;
        if left.term == right.term {
            return (0 <= needed).then_some(Origins::Empty);
        }
        if left.term == Term::Zero && this.is_implicit_nonneg(&right.term) && 0 <= needed {
            return Some(Origins::Empty);
        }
        if left.term == Term::Zero
            && let Some((lo, _)) = this.range_of(&right.term)
            && let Some(neg_lo) = lo.checked_neg()
            && neg_lo <= needed
        {
            return Some(Origins::Empty);
        }
        if right.term == Term::Zero
            && let Some((_, hi)) = this.range_of(&left.term)
            && hi <= needed
        {
            return Some(Origins::Empty);
        }
        if this.edges.is_empty() && this.range_locals.is_empty() {
            return None;
        }
        // 直接辺で満たせる場合は探索を省く。
        if let Some(edge) = this.get_edge(&left.term, &right.term)
            && edge.bound <= needed
        {
            return Some(edge.origins.clone());
        }
        // 始点から出る辺、または終点へ入る辺がなければ推移では到達しない。
        // Zero と型の暗黙の辺がある項は、隣接表で従来どおり調べる。
        let incident = |edges: &PMap<(Term, Term), Edge>, term: &Term| {
            edges.any_matching(&mut |(u, _)| u.cmp(term), &mut |_, _| true)
        };
        if (left.term != Term::Zero
            && this.range_of(&left.term).is_none()
            && !incident(&this.edges, &left.term))
            || (right.term != Term::Zero
                && this.range_of(&right.term).is_none()
                && !this.is_implicit_nonneg(&right.term)
                && !incident(&this.reverse_edges, &right.term))
        {
            return None;
        }
        let (terms, adj) = this.adjacency();
        let ui = terms.binary_search(&left.term).ok()?;
        let vi = terms.binary_search(&right.term).ok()?;
        let dist = Self::shortest_from(ui, terms.len(), &adj);
        let edge = dist[vi].as_ref()?;
        (edge.bound <= needed).then(|| edge.origins.clone())
    }

    /// `left < right` が導けるなら、その根拠となった条件のソース位置を返す。
    pub fn proves_lt(&self, left: &Affine, right: &Affine) -> Option<Vec<Location>> {
        let shifted = right.clone().shifted(-1)?;
        self.proves_le(left, &shifted)
    }

    /// `left == right` が導けるなら、その根拠となった条件のソース位置を返す。
    pub fn proves_eq(&self, left: &Affine, right: &Affine) -> Option<Vec<Location>> {
        let mut a = self.proves_le(left, right)?;
        let b = self.proves_le(right, left)?;
        a.extend(b);
        a.sort_by_key(|l| (l.line, l.column));
        a.dedup();
        Some(a)
    }

    /// `term` の証明済み定数上下限 `(min, max)` を返す（キャッシュを使って O(log V) で応答する）。
    pub fn proven_bounds(&self, term: &Term) -> (Option<i128>, Option<i128>) {
        #[cfg(test)]
        tests::BOUNDS_QUERIES.set(tests::BOUNDS_QUERIES.get() + 1);
        let this = self.refined();
        let Some((affine, _)) = this.normalize(&Affine::term(term.clone())) else {
            return (None, None);
        };
        let (lo, hi) = this.normalized_bounds(&affine.term);
        (
            lo.and_then(|lo| lo.checked_add(affine.offset)),
            hi.and_then(|hi| hi.checked_add(affine.offset)),
        )
    }

    fn normalized_bounds(&self, term: &Term) -> (Option<i128>, Option<i128>) {
        let this = self;
        if *term == Term::Zero {
            return (Some(0), Some(0));
        }
        let mut base_lo = this
            .range_of(term)
            .map(|(l, _)| l)
            .or_else(|| this.is_implicit_nonneg(term).then_some(0));
        let mut base_hi = this.range_of(term).map(|(_, h)| h);
        if this.edges.is_empty() {
            return (base_lo, base_hi);
        }
        // `term` が非 Zero 間の関係辺（u != Zero && v != Zero）に一度も現れなければ、
        // Zero との直接辺だけで厳密な上下限が決まるため SPFA を完全に省ける。
        if let Some(lo) = this
            .get_edge(&Term::Zero, term)
            .and_then(|e| e.bound.checked_neg())
        {
            base_lo = Some(base_lo.map_or(lo, |cur| cur.max(lo)));
        }
        if let Some(edge) = this.get_edge(term, &Term::Zero) {
            base_hi = Some(base_hi.map_or(edge.bound, |cur| cur.min(edge.bound)));
        }
        let relational = |edges: &PMap<(Term, Term), Edge>| {
            edges.any_matching(&mut |(u, _)| u.cmp(term), &mut |(_, v), _| *v != Term::Zero)
        };
        if !relational(&this.edges) && !relational(&this.reverse_edges) {
            return (base_lo, base_hi);
        }
        let anchored = |edges: &PMap<(Term, Term), Edge>| {
            edges.any_matching(&mut |(u, _)| u.cmp(&Term::Zero), &mut |_, _| true)
        };
        if this.nonneg_locals.is_empty()
            && this.range_locals.is_empty()
            && !anchored(&this.edges)
            && !anchored(&this.reverse_edges)
        {
            return (base_lo, base_hi);
        }
        let cache = if let Some(extra) = &this.extra {
            let mut slot = extra.bounds_cache.borrow_mut();
            if let Some(existing) = slot.as_ref() {
                existing.clone()
            } else {
                let computed = Rc::new(this.compute_all_bounds());
                *slot = Some(computed.clone());
                computed
            }
        } else {
            Rc::new(this.compute_all_bounds())
        };
        let (c_lo, c_hi) = cache.get(term).copied().unwrap_or((None, None));
        let lo = match (base_lo, c_lo) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let hi = match (base_hi, c_hi) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        (lo, hi)
    }

    /// `term + offset != 0` が導けるかを返す。
    pub fn proves_nonzero(&self, affine: &Affine) -> bool {
        if self.excludes(affine, 0) {
            return true;
        }
        let (lo, hi) = self.proven_bounds(&affine.term);
        if let Some(l) = lo.and_then(|v| v.checked_add(affine.offset))
            && l > 0
        {
            return true;
        }
        if let Some(h) = hi.and_then(|v| v.checked_add(affine.offset))
            && h < 0
        {
            return true;
        }
        if affine.offset == 0
            && let Term::Local(id) = affine.term
        {
            let target = PredExpr::compare(
                ComparisonOperator::NotEqual,
                PredExpr::Local(id),
                PredExpr::Int(0),
                true,
            );
            if self.has_predicate(&target).is_some() {
                return true;
            }
        }
        self.excludes(affine, 0)
    }

    /// 特定の条件を満たす項を削除する（削除対象ノードのみ局所的に Fourier-Motzkin 消去する）。
    pub fn forget_where(&mut self, mut predicate: impl FnMut(&Term) -> bool) {
        self.materialize_mut();
        if self.edges.is_empty() {
            return;
        }
        let mut removed = Vec::new();
        self.edges.for_each(&mut |(u, v), _| {
            if predicate(u) && !removed.contains(u) {
                removed.push(u.clone());
            }
            if predicate(v) && !removed.contains(v) {
                removed.push(v.clone());
            }
        });
        if removed.is_empty() {
            return;
        }
        self.forget_terms(&removed);
    }

    fn forget_terms(&mut self, removed: &[Term]) {
        for target in removed {
            let mut incoming: Vec<(Term, Edge)> = Vec::new();
            let mut outgoing: Vec<(Term, Edge)> = Vec::new();
            self.reverse_edges.for_each_matching(
                &mut |(v, _)| v.cmp(target),
                &mut |(_, u), edge| {
                    if u != target {
                        incoming.push((u.clone(), edge.clone()));
                    }
                },
            );
            self.edges
                .for_each_matching(&mut |(u, _)| u.cmp(target), &mut |(_, v), edge| {
                    if v != target {
                        outgoing.push((v.clone(), edge.clone()));
                    }
                });
            // 対象項の辺だけを削除し、無関係な永続部分木を共有したまま残す。
            for (u, v) in incoming
                .iter()
                .map(|(u, _)| (u.clone(), target.clone()))
                .chain(outgoing.iter().map(|(v, _)| (target.clone(), v.clone())))
                .chain(std::iter::once((target.clone(), target.clone())))
            {
                self.edges.remove_mut(&(u.clone(), v.clone()));
                self.reverse_edges.remove_mut(&(v, u));
            }
            if let Some((lo, hi)) = self.range_of(target) {
                if let Some(neg_lo) = lo.checked_neg() {
                    incoming.push((
                        Term::Zero,
                        Edge {
                            bound: neg_lo,
                            origins: Origins::Empty,
                        },
                    ));
                }
                outgoing.push((
                    Term::Zero,
                    Edge {
                        bound: hi,
                        origins: Origins::Empty,
                    },
                ));
            } else if self.is_implicit_nonneg(target) {
                incoming.push((
                    Term::Zero,
                    Edge {
                        bound: 0,
                        origins: Origins::Empty,
                    },
                ));
            }
            for (u, e1) in &incoming {
                if removed.contains(u) {
                    continue;
                }
                for (v, e2) in &outgoing {
                    if removed.contains(v) || u == v {
                        continue;
                    }
                    if let Some(bound) = e1.bound.checked_add(e2.bound) {
                        self.add_diff(u.clone(), v.clone(), bound, e1.origins.merge(&e2.origins));
                    }
                }
            }
        }
        self.invalidate_bounds_cache();
    }

    /// ローカル変数 `id`（およびそれを根とするフィールド経路）に関する条件を忘れる。
    pub fn forget_local(&mut self, id: usize) {
        self.materialize_mut();
        self.preserve_exclusions(&Term::Local(id));
        if let Some(extra) = &mut self.extra
            && extra.local_counts.get(&id).is_some()
        {
            let rebuilt = ExtraFacts::rebuild_from_kept(extra, |_, p| !p.locals.contains(&id));
            let cache = extra.bounds_cache.borrow().clone();
            if rebuilt.predicates.is_empty() && cache.is_none() {
                self.extra = None;
            } else {
                *rebuilt.bounds_cache.borrow_mut() = cache;
                *extra = Rc::new(rebuilt);
            }
        }
        self.forget_binding_path(id, &[]);
        let mut removed = std::collections::BTreeSet::new();
        for edges in [&self.edges, &self.reverse_edges] {
            edges.for_each_matching(&mut |(u, _)| u.cmp(&Term::Local(id)), &mut |(u, _), _| {
                removed.insert(u.clone());
            });
            edges.for_each_matching(
                &mut |(u, _)| match u {
                    Term::PathDim(root, ..) => root.cmp(&id),
                    _ => u.cmp(&Term::PathDim(id, Vec::new(), 0)),
                },
                &mut |(u, _), _| {
                    removed.insert(u.clone());
                },
            );
            edges.for_each_matching(
                &mut |(u, _)| match u {
                    Term::Field(root, _) => root.cmp(&id),
                    _ => u.cmp(&Term::Field(id, Vec::new())),
                },
                &mut |(u, _), _| {
                    removed.insert(u.clone());
                },
            );
        }
        if !removed.is_empty() {
            self.forget_terms(&removed.into_iter().collect::<Vec<_>>());
        }
    }

    /// `var` 構造体 `root_id` のフィールド経路 `fields` への代入・`#` メソッド呼び出しで影響する条件を忘れる。
    pub fn forget_path(&mut self, root_id: usize, fields: &[usize]) {
        self.materialize_mut();
        if fields.is_empty() {
            self.forget_local(root_id);
            return;
        }
        if let Some(extra) = &mut self.extra
            && extra.local_counts.get(&root_id).is_some()
        {
            let rebuilt = ExtraFacts::rebuild_from_kept(extra, |_, p| !p.locals.contains(&root_id));
            let cache = extra.bounds_cache.borrow().clone();
            if rebuilt.predicates.is_empty() && cache.is_none() {
                self.extra = None;
            } else {
                *rebuilt.bounds_cache.borrow_mut() = cache;
                *extra = Rc::new(rebuilt);
            }
        }
        self.forget_binding_path(root_id, fields);
        self.forget_where(|t| match t {
            Term::PathDim(x, path, _) | Term::Field(x, path) if *x == root_id => {
                path.starts_with(fields) || fields.starts_with(path)
            }
            _ => false,
        });
    }

    /// 複数経路の合流：合流結果が実際に参照・変更されるまで遅延する。
    pub fn join_all(paths: &[Facts]) -> Facts {
        match paths {
            [] => Facts::default(),
            [only] => only.clone(),
            _ => Facts {
                pending_join: Some(Rc::new(PendingJoin {
                    base: Rc::new(LazyJoin {
                        paths: paths.to_vec(),
                        resolved: OnceCell::new(),
                    }),
                    extra_predicates: Vec::new(),
                    resolved: OnceCell::new(),
                })),
                ..Facts::default()
            },
        }
    }
}

#[cfg(test)]
mod tests;
