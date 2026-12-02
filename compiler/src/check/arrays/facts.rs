//! 制御の流れの中で判定済みの整数・配列寸法の条件を疎な差分制約グラフ（u - v <= c）として保持し、
//! 推移・定数加減算・合流・忘却と関連診断の由来位置を管理する。

mod pmap;
mod predicates;
mod terms;

pub(in crate::check) use predicates::PredExpr;
pub(in crate::check) use terms::{Affine, Origins, Term};

use crate::ast::{ComparisonOperator, Location};
use pmap::PMap;
use predicates::Predicate;
use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

type BoundsCache = BTreeMap<Term, (Option<i128>, Option<i128>)>;

#[derive(Clone, Default, Debug)]
struct ExtraFacts {
    predicates: PMap<PredExpr, Predicate>,
    /// 各ローカル変数に依存する述語の個数（未依存の `forget_local` を O(log V) で打ち切る）。
    local_counts: PMap<usize, u32>,
    /// 共有参照先・配列要素に依存する述語の個数（0 なら `forget_shared` を O(1) で打ち切る）。
    shared_count: usize,
    bounds_cache: RefCell<Option<Rc<BoundsCache>>>,
}

impl ExtraFacts {
    fn rebuild_from_kept(
        predicates: &PMap<PredExpr, Predicate>,
        mut keep: impl FnMut(&PredExpr, &Predicate) -> bool,
    ) -> Self {
        let mut out = Self::default();
        predicates.for_each(&mut |expr, pred| {
            if keep(expr, pred) {
                out.insert_predicate(expr.clone(), pred.clone());
            }
        });
        out
    }

    fn insert_predicate(&mut self, expr: PredExpr, meta: Predicate) {
        if meta.depends_on_shared {
            self.shared_count += 1;
        }
        for &id in &meta.locals {
            let next = self.local_counts.get(&id).copied().unwrap_or(0) + 1;
            self.local_counts = self.local_counts.insert(id, next);
        }
        self.predicates = self.predicates.insert(expr, meta);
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
    edges: PMap<(Term, Term), Edge>,
    /// 非 Zero 間の関係辺に現れる項の集合（未登録の項は `Zero` との直接辺だけで O(log E) 判定できる）。
    relational_terms: PMap<Term, ()>,
    /// `Term::PathDim` の根として辺に現れるローカル変数番号の集合。
    path_dim_roots: PMap<usize, ()>,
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
            && this.range_locals.is_empty()
            && this
                .extra
                .as_deref()
                .is_none_or(|e| e.predicates.is_empty())
    }

    pub fn clear_edges(&mut self) {
        self.materialize_mut();
        self.edges = PMap::default();
        self.relational_terms = PMap::default();
        self.path_dim_roots = PMap::default();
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
        if let Some(extra) = &self.extra
            && extra.predicates.get(&expr).is_some()
        {
            return;
        }
        let meta = Predicate::new(&expr, location);
        let extra = Rc::make_mut(
            self.extra
                .get_or_insert_with(|| Rc::new(ExtraFacts::default())),
        );
        extra.insert_predicate(expr, meta);
    }

    pub fn has_predicate(&self, expr: &PredExpr) -> Option<Location> {
        let this = self.resolved();
        this.extra
            .as_deref()?
            .predicates
            .get(expr)
            .map(|p| p.location)
    }

    /// 共有された参照先・配列要素に依存する条件を忘れる（配列参照の `len` は忘れない）。
    pub fn forget_shared(&mut self) {
        self.materialize_mut();
        if let Some(extra) = &mut self.extra
            && extra.shared_count > 0
        {
            let rebuilt =
                ExtraFacts::rebuild_from_kept(&extra.predicates, |_, p| !p.depends_on_shared);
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
            self.nonneg_locals = self.nonneg_locals.insert(id, ());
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
        }
    }

    fn is_implicit_nonneg(&self, term: &Term) -> bool {
        match term {
            Term::Dim(..) | Term::PathDim(..) => true,
            Term::Local(id) => self.nonneg_locals.get(id).is_some(),
            Term::Zero => false,
        }
    }

    fn get_edge(&self, u: &Term, v: &Term) -> Option<&Edge> {
        self.edges
            .get_by(|(eu, ev)| u.cmp(eu).then_with(|| v.cmp(ev)))
    }

    /// `u - v <= bound` を記録する。既存の制約より厳しい場合のみ更新する。
    pub fn add_diff(&mut self, u: Term, v: Term, bound: i128, origins: Origins) {
        self.materialize_mut();
        if u == v {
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
        self.index_edge_terms(&key.0, &key.1);
        self.edges = self.edges.insert(key, Edge { bound, origins });
        self.invalidate_bounds_cache();
    }

    fn index_edge_terms(&mut self, u: &Term, v: &Term) {
        if *u != Term::Zero && *v != Term::Zero {
            if self.relational_terms.get(u).is_none() {
                self.relational_terms = self.relational_terms.insert(u.clone(), ());
            }
            if self.relational_terms.get(v).is_none() {
                self.relational_terms = self.relational_terms.insert(v.clone(), ());
            }
        }
        for t in [u, v] {
            if let Term::PathDim(r, ..) = t
                && self.path_dim_roots.get(r).is_none()
            {
                self.path_dim_roots = self.path_dim_roots.insert(*r, ());
            }
        }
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
                ComparisonOperator::Equal => return,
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
            ComparisonOperator::NotEqual => {}
        }
    }

    /// 疎グラフの隣接リスト（`u -> [(v, Edge)]`）を構築する。
    fn adjacency(&self) -> (Vec<Term>, Vec<Vec<(usize, Edge)>>) {
        let mut terms_set = BTreeSet::new();
        terms_set.insert(Term::Zero);
        self.edges.for_each(&mut |(u, v), _| {
            terms_set.insert(u.clone());
            terms_set.insert(v.clone());
        });
        for &(id, _, _) in &self.range_locals {
            terms_set.insert(Term::Local(id));
        }
        let terms: Vec<Term> = terms_set.into_iter().collect();
        let n = terms.len();
        let mut adj: Vec<Vec<(usize, Edge)>> = vec![Vec::new(); n];
        let index_of = |t: &Term| terms.binary_search(t).unwrap();
        let zero_idx = index_of(&Term::Zero);
        for (i, term) in terms.iter().enumerate() {
            if let Some((lo, hi)) = self.range_of(term) {
                if let Some(neg_lo) = lo.checked_neg() {
                    adj[zero_idx].push((
                        i,
                        Edge {
                            bound: neg_lo,
                            origins: Origins::Empty,
                        },
                    ));
                }
                adj[i].push((
                    zero_idx,
                    Edge {
                        bound: hi,
                        origins: Origins::Empty,
                    },
                ));
            } else if self.is_implicit_nonneg(term) {
                adj[zero_idx].push((
                    i,
                    Edge {
                        bound: 0,
                        origins: Origins::Empty,
                    },
                ));
            }
        }
        self.edges.for_each(&mut |(u, v), edge| {
            let ui = index_of(u);
            let vi = index_of(v);
            adj[ui].push((vi, edge.clone()));
        });
        (terms, adj)
    }

    /// 単一始点最短路（SPFA、緩和回数上限で負閉路でも必ず停止）。
    fn shortest_from(start: usize, n: usize, adj: &[Vec<(usize, Edge)>]) -> Vec<Option<Edge>> {
        let mut dist: Vec<Option<Edge>> = vec![None; n];
        let mut in_queue = vec![false; n];
        let mut relax_count = vec![0usize; n];
        let mut queue = VecDeque::new();
        dist[start] = Some(Edge {
            bound: 0,
            origins: Origins::Empty,
        });
        queue.push_back(start);
        in_queue[start] = true;
        while let Some(u) = queue.pop_front() {
            in_queue[u] = false;
            let Some(du) = dist[u].clone() else {
                continue;
            };
            for (v, edge) in &adj[u] {
                let Some(cand) = du.bound.checked_add(edge.bound) else {
                    continue;
                };
                let better = match &dist[*v] {
                    None => true,
                    Some(cur) => cand < cur.bound,
                };
                if better && relax_count[*v] < n {
                    dist[*v] = Some(Edge {
                        bound: cand,
                        origins: du.origins.merge(&edge.origins),
                    });
                    relax_count[*v] += 1;
                    if !in_queue[*v] {
                        queue.push_back(*v);
                        in_queue[*v] = true;
                    }
                }
            }
        }
        dist
    }

    /// `left <= right` が導けるなら、その根拠となった条件のソース位置を返す。
    pub fn proves_le(&self, left: &Affine, right: &Affine) -> Option<Vec<Location>> {
        let this = self.resolved();
        let needed = right.offset.checked_sub(left.offset)?;
        if left.term == right.term {
            return (0 <= needed).then(Vec::new);
        }
        if left.term == Term::Zero && this.is_implicit_nonneg(&right.term) && 0 <= needed {
            return Some(Vec::new());
        }
        if left.term == Term::Zero
            && let Some((lo, _)) = this.range_of(&right.term)
            && let Some(neg_lo) = lo.checked_neg()
            && neg_lo <= needed
        {
            return Some(Vec::new());
        }
        if right.term == Term::Zero
            && let Some((_, hi)) = this.range_of(&left.term)
            && hi <= needed
        {
            return Some(Vec::new());
        }
        if this.edges.is_empty() && this.range_locals.is_empty() {
            return None;
        }
        // 直接辺で満たせる場合は探索を省く。
        if let Some(edge) = this.get_edge(&left.term, &right.term)
            && edge.bound <= needed
        {
            return Some(edge.origins.to_vec());
        }
        let (terms, adj) = this.adjacency();
        let ui = terms.binary_search(&left.term).ok()?;
        let vi = terms.binary_search(&right.term).ok()?;
        let dist = Self::shortest_from(ui, terms.len(), &adj);
        let edge = dist[vi].as_ref()?;
        (edge.bound <= needed).then(|| edge.origins.to_vec())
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
        let this = self.resolved();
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
        if let Some(e) = this.get_edge(&Term::Zero, term)
            && let Some(lo) = e.bound.checked_neg()
        {
            base_lo = Some(base_lo.map_or(lo, |cur| cur.max(lo)));
        }
        if let Some(e) = this.get_edge(term, &Term::Zero) {
            base_hi = Some(base_hi.map_or(e.bound, |cur| cur.min(e.bound)));
        }
        // 非 Zero 間の関係辺に現れない項は Zero との直接辺だけで厳密な上下限が決まる。
        if this.relational_terms.get(term).is_none() {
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

    /// `Term::Zero` からの順方向・逆方向 SPFA 各 1 回で全頂点の定数上下限を一括計算する。
    fn compute_all_bounds(&self) -> BoundsCache {
        let (terms, adj) = self.adjacency();
        let n = terms.len();
        let Ok(zero_i) = terms.binary_search(&Term::Zero) else {
            return BoundsCache::new();
        };
        // 順方向: 0 - term <= d  <=>  term >= -d
        let from_zero = Self::shortest_from(zero_i, n, &adj);
        // 逆方向グラフ: term -> 0 を 0 -> term へ反転して SPFA 1 回で全頂点の term - 0 <= d を求める。
        let mut rev_adj: Vec<Vec<(usize, Edge)>> = vec![Vec::new(); n];
        for (u, edges) in adj.iter().enumerate() {
            for (v, edge) in edges {
                rev_adj[*v].push((u, edge.clone()));
            }
        }
        let to_zero = Self::shortest_from(zero_i, n, &rev_adj);
        let mut out = BoundsCache::new();
        for (i, term) in terms.into_iter().enumerate() {
            if i == zero_i {
                continue;
            }
            let lo = from_zero[i].as_ref().and_then(|e| e.bound.checked_neg());
            let hi = to_zero[i].as_ref().map(|e| e.bound);
            if lo.is_some() || hi.is_some() {
                out.insert(term, (lo, hi));
            }
        }
        out
    }

    /// `term + offset != 0` が導けるかを返す。
    pub fn proves_nonzero(&self, affine: &Affine) -> bool {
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
        false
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
        for target in &removed {
            let mut incoming: Vec<(Term, Edge)> = Vec::new();
            let mut outgoing: Vec<(Term, Edge)> = Vec::new();
            self.edges.for_each(&mut |(u, v), edge| {
                if v == target && u != target {
                    incoming.push((u.clone(), edge.clone()));
                } else if u == target && v != target {
                    outgoing.push((v.clone(), edge.clone()));
                }
            });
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
            let mut kept = Vec::new();
            self.edges.for_each(&mut |(u, v), edge| {
                if u != target && v != target {
                    kept.push(((u.clone(), v.clone()), edge.clone()));
                }
            });
            self.edges = PMap::from_sorted(kept);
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
        if let Some(extra) = &mut self.extra
            && extra.local_counts.get(&id).is_some()
        {
            let rebuilt =
                ExtraFacts::rebuild_from_kept(&extra.predicates, |_, p| !p.locals.contains(&id));
            let cache = extra.bounds_cache.borrow().clone();
            if rebuilt.predicates.is_empty() && cache.is_none() {
                self.extra = None;
            } else {
                *rebuilt.bounds_cache.borrow_mut() = cache;
                *extra = Rc::new(rebuilt);
            }
        }
        let local = Term::Local(id);
        if self.relational_terms.get(&local).is_none() && self.path_dim_roots.get(&id).is_none() {
            let mut changed = false;
            if self.get_edge(&Term::Zero, &local).is_some() {
                self.edges = self.edges.remove(&(Term::Zero, local.clone()));
                changed = true;
            }
            if self.get_edge(&local, &Term::Zero).is_some() {
                self.edges = self.edges.remove(&(local, Term::Zero));
                changed = true;
            }
            if changed {
                self.invalidate_bounds_cache();
            }
            return;
        }
        self.forget_where(|t| {
            matches!(t, Term::Local(x) if *x == id) || matches!(t, Term::PathDim(x, ..) if *x == id)
        });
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
            let rebuilt = ExtraFacts::rebuild_from_kept(&extra.predicates, |_, p| {
                !p.locals.contains(&root_id)
            });
            let cache = extra.bounds_cache.borrow().clone();
            if rebuilt.predicates.is_empty() && cache.is_none() {
                self.extra = None;
            } else {
                *rebuilt.bounds_cache.borrow_mut() = cache;
                *extra = Rc::new(rebuilt);
            }
        }
        self.forget_where(|t| match t {
            Term::PathDim(x, path, _) if *x == root_id => {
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

    /// 複数経路の合流（実体化）：すべての経路で導ける条件のみを残す。
    fn join_all_eager(paths: &[Facts]) -> Facts {
        let resolved: Vec<&Facts> = paths.iter().map(Facts::resolved).collect();
        let Some((&first, rest)) = resolved.split_first() else {
            return Facts::default();
        };
        if rest.is_empty() {
            return first.clone();
        }
        let nonneg_locals = if rest
            .iter()
            .all(|p| p.nonneg_locals.ptr_eq(&first.nonneg_locals))
        {
            first.nonneg_locals.clone()
        } else {
            let mut kept = Vec::new();
            first.nonneg_locals.for_each(&mut |&id, _| {
                if rest.iter().all(|p| p.nonneg_locals.get(&id).is_some()) {
                    kept.push((id, ()));
                }
            });
            PMap::from_sorted(kept)
        };
        let mut range_locals = first.range_locals.clone();
        for p in rest {
            range_locals.retain(|entry| p.range_locals.contains(entry));
        }
        let extra = first.extra.as_ref().and_then(|first_rc| {
            if first_rc.predicates.is_empty() {
                return None;
            }
            if rest.iter().all(|p| {
                p.extra
                    .as_ref()
                    .is_some_and(|e| e.predicates.ptr_eq(&first_rc.predicates))
            }) {
                return Some(first_rc.clone());
            }
            let rebuilt = ExtraFacts::rebuild_from_kept(&first_rc.predicates, |expr, _| {
                rest.iter().all(|p| p.has_predicate(expr).is_some())
            });
            (!rebuilt.predicates.is_empty()).then(|| Rc::new(rebuilt))
        });
        if resolved.iter().any(|f| f.edges.is_empty()) {
            return Facts {
                edges: PMap::default(),
                relational_terms: PMap::default(),
                path_dim_roots: PMap::default(),
                nonneg_locals,
                range_locals,
                extra,
                pending_join: None,
            };
        }
        if rest.iter().all(|p| p.edges.ptr_eq(&first.edges)) {
            return Facts {
                edges: first.edges.clone(),
                relational_terms: first.relational_terms.clone(),
                path_dim_roots: first.path_dim_roots.clone(),
                nonneg_locals,
                range_locals,
                extra,
                pending_join: None,
            };
        }
        let mut joined = Facts {
            edges: PMap::default(),
            relational_terms: PMap::default(),
            path_dim_roots: PMap::default(),
            nonneg_locals,
            range_locals,
            extra,
            pending_join: None,
        };
        // 全経路で完全に一致する辺は探索せずそのまま引き継ぐ。
        let mut common_edges = Vec::new();
        let mut changed_pairs: BTreeSet<(Term, Term)> = BTreeSet::new();
        first.edges.for_each(&mut |(u, v), edge| {
            if rest.iter().all(|p| p.get_edge(u, v) == Some(edge)) {
                joined.index_edge_terms(u, v);
                common_edges.push(((u.clone(), v.clone()), edge.clone()));
            } else {
                changed_pairs.insert((u.clone(), v.clone()));
            }
        });
        joined.edges = PMap::from_sorted(common_edges);
        for p in rest {
            p.edges.for_each(&mut |(u, v), _| {
                if joined.get_edge(u, v).is_none() {
                    changed_pairs.insert((u.clone(), v.clone()));
                }
            });
        }
        if changed_pairs.is_empty() {
            return joined;
        }
        // 差分のある辺の端点について、全経路の最短距離の上限を取る。
        let mut sources: BTreeSet<Term> = BTreeSet::new();
        for (u, _) in &changed_pairs {
            sources.insert(u.clone());
        }
        let graphs: Vec<_> = resolved.iter().map(|f| f.adjacency()).collect();
        let mut dist_cache: Vec<BTreeMap<Term, Vec<Option<Edge>>>> =
            vec![BTreeMap::new(); resolved.len()];
        for src in &sources {
            for (idx, (terms, adj)) in graphs.iter().enumerate() {
                if let Ok(si) = terms.binary_search(src) {
                    dist_cache[idx].insert(src.clone(), Self::shortest_from(si, terms.len(), adj));
                }
            }
        }
        for (u, v) in &changed_pairs {
            let mut max_bound: Option<i128> = None;
            let mut origins = Origins::Empty;
            let mut all_have = true;
            for (idx, (terms, _)) in graphs.iter().enumerate() {
                let Some(dist) = dist_cache[idx].get(u) else {
                    all_have = false;
                    break;
                };
                let Ok(vi) = terms.binary_search(v) else {
                    all_have = false;
                    break;
                };
                let Some(edge) = &dist[vi] else {
                    all_have = false;
                    break;
                };
                max_bound = Some(max_bound.map_or(edge.bound, |m| m.max(edge.bound)));
                origins = origins.merge(&edge.origins);
            }
            if all_have && let Some(bound) = max_bound {
                joined.add_diff(u.clone(), v.clone(), bound, origins);
            }
        }
        joined
    }

    /// クロージャ境界：値キャプチャーで写像できる項だけからなる条件を引き継ぐ。
    pub fn project_captures(&self, mut map_term: impl FnMut(&Term) -> Option<Term>) -> Facts {
        let this = self.resolved();
        let mut out = Facts::default();
        this.nonneg_locals.for_each(&mut |&id, _| {
            if let Some(Term::Local(new_id)) = map_term(&Term::Local(id)) {
                out.mark_nonneg(new_id);
            }
        });
        for &(id, lo, hi) in &this.range_locals {
            if let Some(Term::Local(new_id)) = map_term(&Term::Local(id)) {
                out.mark_range(new_id, lo, hi);
            }
        }
        if let Some(extra) = &this.extra {
            extra.predicates.for_each(&mut |expr, pred| {
                if pred.depends_on_shared {
                    return;
                }
                if let Some(mapped_expr) = expr.map_locals(&mut |id| {
                    if let Some(Term::Local(new_id)) = map_term(&Term::Local(id)) {
                        Some(PredExpr::Local(new_id))
                    } else {
                        None
                    }
                }) {
                    out.add_predicate(mapped_expr, pred.location);
                }
            });
        }
        if this.edges.is_empty() {
            return out;
        }
        let (terms, adj) = this.adjacency();
        let mapped: Vec<Option<Term>> = terms.iter().map(&mut map_term).collect();
        for i in 0..terms.len() {
            let Some(u) = &mapped[i] else {
                continue;
            };
            let dist = Self::shortest_from(i, terms.len(), &adj);
            for j in 0..terms.len() {
                if i == j {
                    continue;
                }
                let Some(v) = &mapped[j] else {
                    continue;
                };
                if u == v {
                    continue;
                }
                if let Some(edge) = &dist[j] {
                    out.add_diff(u.clone(), v.clone(), edge.bound, edge.origins.clone());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
