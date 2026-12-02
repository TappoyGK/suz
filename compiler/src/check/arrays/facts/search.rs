//! 差分制約グラフ上で始点または終点から局所的に最短路を探索し、全体のグラフ構築を省く。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[array.bounds-proof]`。

use super::{Edge, ExtraFacts, Facts, Origins, PMap, PredExpr, Term};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

impl Facts {
    /// `Term::Zero` へ向かう辺（明示辺または型範囲の上界）が 1 つでも存在するかを O(log E) で判定する。
    pub(super) fn has_any_to_zero(&self) -> bool {
        if !self.range_locals.is_empty() {
            return true;
        }
        let mut found = false;
        self.for_each_incoming(&Term::Zero, &mut |_, _| found = true);
        found
    }

    /// `start` から到達可能な項への最短路を局所的に求める（`Term::Zero` からは展開しない）。
    /// `stop_target` が指定された場合は、その頂点へ `bound <= limit` の経路が見つかった時点で即座に打ち切る。
    pub(super) fn local_forward_from(&self, start: &Term) -> BTreeMap<Term, Edge> {
        self.local_forward_from_until(start, None)
    }

    fn local_forward_from_until(
        &self,
        start: &Term,
        stop_target: Option<(&Term, i128)>,
    ) -> BTreeMap<Term, Edge> {
        let mut dist: BTreeMap<Term, Edge> = BTreeMap::new();
        let mut relax: BTreeMap<Term, usize> = BTreeMap::new();
        let mut queue: VecDeque<Term> = VecDeque::new();
        dist.insert(
            start.clone(),
            Edge {
                bound: 0,
                origins: Origins::Empty,
            },
        );
        queue.push_back(start.clone());
        let mut visited_cap = 16usize;
        while let Some(u) = queue.pop_front() {
            #[cfg(test)]
            super::tests::record_search_visit();
            if u == Term::Zero && *start != Term::Zero {
                continue;
            }
            let Some(du) = dist.get(&u).cloned() else {
                continue;
            };
            let mut nexts: Vec<(Term, Edge)> = Vec::new();
            self.edges
                .for_each_matching(&mut |(eu, _)| eu.cmp(&u), &mut |(_, ev), edge| {
                    nexts.push((ev.clone(), edge.clone()))
                });
            if let Some((_, hi)) = self.range_of(&u) {
                nexts.push((
                    Term::Zero,
                    Edge {
                        bound: hi,
                        origins: Origins::Empty,
                    },
                ));
            }
            for (v, edge) in nexts {
                let Some(cand) = du.bound.checked_add(edge.bound) else {
                    continue;
                };
                let better = match dist.get(&v) {
                    None => true,
                    Some(cur) => cand < cur.bound,
                };
                if better {
                    let count = relax.entry(v.clone()).or_insert(0);
                    visited_cap = visited_cap.max(dist.len() + 1);
                    if *count < visited_cap {
                        *count += 1;
                        let new_edge = Edge {
                            bound: cand,
                            origins: du.origins.merge(&edge.origins),
                        };
                        let reached = stop_target.is_some_and(|(t, lim)| v == *t && cand <= lim);
                        dist.insert(v.clone(), new_edge);
                        if reached {
                            return dist;
                        }
                        queue.push_back(v);
                    }
                }
            }
        }
        dist
    }

    /// `Term::Zero` から `target` への最短路を、`target` から逆向きに局所探索して求める。
    /// `stop_at` が指定された場合は、`bound <= stop_at` を満たす経路が見つかった時点で即座に打ち切る。
    pub(super) fn local_from_zero_to(&self, target: &Term, stop_at: Option<i128>) -> Option<Edge> {
        // 暗黙の下界がないグラフでは Zero の出辺だけから探索できる。
        if self.nonneg_locals.is_empty()
            && self.range_locals.is_empty()
            && self.indices.as_ref().is_none_or(|idx| !idx.has_dimensions)
        {
            return self
                .local_forward_from_until(&Term::Zero, stop_at.map(|limit| (target, limit)))
                .remove(target);
        }
        // 単純経路の重みは、全負辺の総和と暗黙の下界辺の最小値を下回らない。
        // この下限に届いた経路は、指定された上限より大きくても既に最短である。
        let minimum = self
            .indices
            .as_ref()
            .map_or(Some(0), |idx| {
                (!idx.negative_overflow).then_some(idx.negative_total)
            })
            .and_then(|sum| {
                let implicit = self
                    .range_locals
                    .iter()
                    .try_fold(0_i128, |min, &(_, lo, _)| {
                        lo.checked_neg().map(|bound| min.min(bound))
                    })?;
                sum.checked_add(implicit)
            });
        let stop_at = match (stop_at, minimum) {
            (Some(limit), Some(min)) => Some(limit.max(min)),
            (limit, min) => limit.or(min),
        };
        let mut dist: BTreeMap<Term, Edge> = BTreeMap::new();
        let mut relax: BTreeMap<Term, usize> = BTreeMap::new();
        let mut queue: VecDeque<Term> = VecDeque::new();
        dist.insert(
            target.clone(),
            Edge {
                bound: 0,
                origins: Origins::Empty,
            },
        );
        queue.push_back(target.clone());
        let mut best_zero: Option<Edge> = None;
        let mut visited_cap = 16usize;
        while let Some(v) = queue.pop_front() {
            #[cfg(test)]
            super::tests::record_search_visit();
            let Some(dv) = dist.get(&v).cloned() else {
                continue;
            };
            // 暗黙の Zero -> v 辺を反映する。
            let implicit = if let Some((lo, _)) = self.range_of(&v) {
                lo.checked_neg()
            } else if self.is_implicit_nonneg(&v) {
                Some(0)
            } else {
                None
            };
            if let Some(imp) = implicit
                && let Some(cand) = dv.bound.checked_add(imp)
                && best_zero.as_ref().is_none_or(|cur| cand < cur.bound)
            {
                let edge = Edge {
                    bound: cand,
                    origins: dv.origins.clone(),
                };
                if stop_at.is_some_and(|lim| cand <= lim) {
                    return Some(edge);
                }
                best_zero = Some(edge);
            }
            if v == Term::Zero {
                if best_zero.as_ref().is_none_or(|cur| dv.bound < cur.bound) {
                    if stop_at.is_some_and(|lim| dv.bound <= lim) {
                        return Some(dv);
                    }
                    best_zero = Some(dv);
                }
                continue;
            }
            // 明示的な Zero -> v 直接辺を先に調べ、目標を満たせば他の多数の入辺を展開せずに打ち切る。
            if let Some(z_edge) = self.get_edge(&Term::Zero, &v)
                && let Some(cand) = dv.bound.checked_add(z_edge.bound)
                && best_zero.as_ref().is_none_or(|cur| cand < cur.bound)
            {
                let edge = Edge {
                    bound: cand,
                    origins: dv.origins.merge(&z_edge.origins),
                };
                if stop_at.is_some_and(|lim| cand <= lim) {
                    return Some(edge);
                }
                best_zero = Some(edge);
            }
            self.for_each_incoming(&v, &mut |u, edge| {
                let Some(cand) = dv.bound.checked_add(edge.bound) else {
                    return;
                };
                let better = match dist.get(u) {
                    None => true,
                    Some(cur) => cand < cur.bound,
                };
                if better {
                    let count = relax.entry(u.clone()).or_insert(0);
                    visited_cap = visited_cap.max(dist.len() + 1);
                    if *count < visited_cap {
                        *count += 1;
                        dist.insert(
                            u.clone(),
                            Edge {
                                bound: cand,
                                origins: dv.origins.merge(&edge.origins),
                            },
                        );
                        queue.push_back(u.clone());
                    }
                }
            });
        }
        best_zero
    }

    /// 上界の問い合わせは Zero に入る少数の辺から逆探索する。
    fn local_to_zero(&self, start: &Term, stop_at: Option<i128>) -> Option<Edge> {
        let mut queue = VecDeque::from([Term::Zero]);
        let mut dist = BTreeMap::from([(
            Term::Zero,
            Edge {
                bound: 0,
                origins: Origins::Empty,
            },
        )]);
        let mut relax = BTreeMap::<Term, usize>::new();
        while let Some(v) = queue.pop_front() {
            #[cfg(test)]
            super::tests::record_search_visit();
            let dv = dist.get(&v).cloned().unwrap();
            let mut incoming = Vec::new();
            self.for_each_incoming(&v, &mut |u, edge| incoming.push((u.clone(), edge.clone())));
            if v == Term::Zero {
                incoming.extend(self.range_locals.iter().map(|&(id, _, hi)| {
                    (
                        Term::Local(id),
                        Edge {
                            bound: hi,
                            origins: Origins::Empty,
                        },
                    )
                }));
            }
            for (u, edge) in incoming {
                if u == Term::Zero {
                    continue;
                }
                let Some(bound) = edge.bound.checked_add(dv.bound) else {
                    continue;
                };
                if dist.get(&u).is_none_or(|old| bound < old.bound) {
                    let cap = dist.len().max(16);
                    let count = relax.entry(u.clone()).or_default();
                    if *count >= cap {
                        continue;
                    }
                    *count += 1;
                    let candidate = Edge {
                        bound,
                        origins: edge.origins.merge(&dv.origins),
                    };
                    if u == *start && stop_at.is_some_and(|limit| bound <= limit) {
                        return Some(candidate);
                    }
                    dist.insert(u.clone(), candidate);
                    queue.push_back(u);
                }
            }
        }
        dist.remove(start)
    }

    /// 上限が既知の合流候補は逆向きに探し、始点からの直接辺を先に検査する。
    fn bounded_backward(&self, start: &Term, end: &Term, limit: i128) -> Option<Edge> {
        let mut queue = VecDeque::from([end.clone()]);
        let mut dist = BTreeMap::from([(
            end.clone(),
            Edge {
                bound: 0,
                origins: Origins::Empty,
            },
        )]);
        let mut relax = BTreeMap::<Term, usize>::new();
        while let Some(v) = queue.pop_front() {
            #[cfg(test)]
            super::tests::record_search_visit();
            let dv = dist.get(&v).cloned().unwrap();
            if let Some(edge) = self.get_edge(start, &v)
                && let Some(bound) = edge.bound.checked_add(dv.bound)
                && bound <= limit
            {
                return Some(Edge {
                    bound,
                    origins: edge.origins.merge(&dv.origins),
                });
            }
            if v == Term::Zero {
                continue;
            }
            self.for_each_incoming(&v, &mut |u, edge| {
                let Some(bound) = edge.bound.checked_add(dv.bound) else {
                    return;
                };
                if dist.get(u).is_none_or(|old| bound < old.bound) {
                    let cap = dist.len().max(16);
                    let count = relax.entry(u.clone()).or_default();
                    if *count >= cap {
                        return;
                    }
                    *count += 1;
                    dist.insert(
                        u.clone(),
                        Edge {
                            bound,
                            origins: edge.origins.merge(&dv.origins),
                        },
                    );
                    queue.push_back(u.clone());
                }
            });
        }
        None
    }

    /// `start` から `end` への最短路を、`Zero` 経由を含めて局所探索で求める。
    pub(super) fn local_shortest(
        &self,
        start: &Term,
        end: &Term,
        stop_at: Option<i128>,
    ) -> Option<Edge> {
        if start != end
            && *end != Term::Zero
            && !self.is_implicit_nonneg(end)
            && self.range_of(end).is_none()
            && self
                .indices
                .as_ref()
                .is_none_or(|idx| idx.rev_edges.get_by(|(v, _)| end.cmp(v)).is_none())
        {
            return None;
        }
        if start != end
            && *start != Term::Zero
            && self.range_of(start).is_none()
            && self.edges.get_by(|(u, _)| start.cmp(u)).is_none()
        {
            return None;
        }
        // 整合する条件では、往復の重みが 0 の直接辺は既に最短。
        if let Some(direct) = self.get_edge(start, end)
            && (self
                .get_edge(end, start)
                .is_some_and(|reverse| direct.bound.checked_add(reverse.bound) == Some(0))
                || (*end == Term::Zero && direct.bound == 0 && self.is_implicit_nonneg(start)))
        {
            return Some(direct.clone());
        }
        if *start == Term::Zero {
            return self.local_from_zero_to(end, stop_at);
        }
        if let Some(limit) = stop_at
            && let Some(direct) = self.get_edge(start, end)
            && direct.bound <= limit
        {
            return Some(direct.clone());
        }
        if let Some(limit) = stop_at
            && let Some(edge) = self.bounded_backward(start, end, limit)
        {
            return Some(edge);
        }
        if *end == Term::Zero {
            return self.local_to_zero(start, stop_at);
        }
        let fwd = self.local_forward_from_until(start, stop_at.map(|lim| (end, lim)));
        let mut best = fwd.get(end).cloned();
        if let Some(limit) = stop_at
            && best.as_ref().is_some_and(|e| e.bound <= limit)
        {
            return best;
        }
        if let Some(to_zero) = fwd.get(&Term::Zero)
            && let Some(from_zero) = self.local_from_zero_to(end, None)
            && let Some(cand) = to_zero.bound.checked_add(from_zero.bound)
            && best.as_ref().is_none_or(|cur| cand < cur.bound)
        {
            best = Some(Edge {
                bound: cand,
                origins: to_zero.origins.merge(&from_zero.origins),
            });
        }
        best
    }

    /// クロージャ境界：値キャプチャーで写像できる項だけからなる条件を引き継ぐ。
    pub fn project_captures(
        &self,
        locals: &[usize],
        dimensions: &[(usize, usize)],
        mut map_term: impl FnMut(&Term) -> Option<Term>,
    ) -> Facts {
        let this = self.resolved();
        let mut out = Facts::default();
        for &id in locals {
            if this.nonneg_locals.get(&id).is_some()
                && let Some(Term::Local(new_id)) = map_term(&Term::Local(id))
            {
                out.mark_nonneg(new_id);
            }
        }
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
        let mut mapped_terms: Vec<(Term, Term)> = Vec::new();
        let mut seen = BTreeSet::new();
        seen.insert(Term::Zero);
        if let Some(m) = map_term(&Term::Zero) {
            mapped_terms.push((Term::Zero, m));
        }
        let mut candidates: BTreeSet<Term> = locals.iter().copied().map(Term::Local).collect();
        candidates.extend(dimensions.iter().map(|&(id, axis)| Term::Dim(id, axis)));
        for &id in locals {
            // PathDim はフィールド経路を含むので、捕捉した根の範囲だけを両索引から引く。
            let mut collect = |(term, _): &(Term, Term), _: &Edge| {
                candidates.insert(term.clone());
            };
            let mut compare = |(term, _): &(Term, Term)| match term {
                Term::PathDim(root, ..) => root.cmp(&id),
                _ => std::cmp::Ordering::Less,
            };
            this.edges.for_each_matching(&mut compare, &mut collect);
            if let Some(indices) = &this.indices {
                indices
                    .rev_edges
                    .for_each_matching(&mut compare, &mut collect);
            }
        }
        for t in candidates {
            if seen.insert(t.clone())
                && let Some(m) = map_term(&t)
            {
                mapped_terms.push((t, m));
            }
        }
        let mut from_zero: BTreeMap<Term, Option<Edge>> = BTreeMap::new();
        for (orig_v, _) in &mapped_terms {
            if *orig_v != Term::Zero {
                from_zero.insert(orig_v.clone(), this.local_from_zero_to(orig_v, None));
            }
        }
        for (orig_u, mapped_u) in &mapped_terms {
            if *orig_u == Term::Zero {
                for (orig_v, mapped_v) in &mapped_terms {
                    if *orig_v == Term::Zero || mapped_u == mapped_v {
                        continue;
                    }
                    if let Some(Some(edge)) = from_zero.get(orig_v) {
                        out.add_diff(
                            mapped_u.clone(),
                            mapped_v.clone(),
                            edge.bound,
                            edge.origins.clone(),
                        );
                    }
                }
                continue;
            }
            let fwd = if mapped_terms.len() == 2 && mapped_terms[0].0 == Term::Zero {
                this.local_to_zero(orig_u, None)
                    .map(|edge| BTreeMap::from([(Term::Zero, edge)]))
                    .unwrap_or_default()
            } else {
                this.local_forward_from(orig_u)
            };
            let to_zero = fwd.get(&Term::Zero);
            for (orig_v, mapped_v) in &mapped_terms {
                if orig_u == orig_v || mapped_u == mapped_v {
                    continue;
                }
                let mut best = fwd.get(orig_v).cloned();
                if let Some(tz) = to_zero
                    && let Some(Some(fz)) = from_zero.get(orig_v)
                    && let Some(cand) = tz.bound.checked_add(fz.bound)
                    && best.as_ref().is_none_or(|cur| cand < cur.bound)
                {
                    best = Some(Edge {
                        bound: cand,
                        origins: tz.origins.merge(&fz.origins),
                    });
                }
                if let Some(edge) = best {
                    out.add_diff(mapped_u.clone(), mapped_v.clone(), edge.bound, edge.origins);
                }
            }
        }
        out
    }

    /// 複数経路の合流（実体化）：すべての経路で導ける条件のみを残す。
    pub(super) fn join_all_eager(paths: &[Facts]) -> Facts {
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
                indices: None,
                nonneg_locals,
                range_locals,
                extra,
                pending_join: None,
            };
        }
        if rest.iter().all(|p| p.edges.ptr_eq(&first.edges)) {
            return Facts {
                edges: first.edges.clone(),
                indices: first.indices.clone(),
                nonneg_locals,
                range_locals,
                extra,
                pending_join: None,
            };
        }
        // 共有部分木を `Rc::ptr_eq` で飛ばし、経路間で差分のある辺だけを O(k log n) で抽出する。
        let mut changed_pairs: BTreeSet<(Term, Term)> = BTreeSet::new();
        for p in rest {
            first.edges.diff_keys(&p.edges, &mut changed_pairs);
        }
        let mut joined = Facts {
            edges: first.edges.clone(),
            indices: first.indices.clone(),
            nonneg_locals,
            range_locals,
            extra,
            pending_join: None,
        };
        if changed_pairs.is_empty() {
            return joined;
        }
        for key in &changed_pairs {
            if let Some(edge) = joined.edges.get(key) {
                let bound = edge.bound;
                joined.edges = joined.edges.remove(key);
                if let Some(idx) = joined.indices.as_mut().map(Rc::make_mut) {
                    idx.remove_negative(bound);
                    idx.rev_edges = idx.rev_edges.remove(&(key.1.clone(), key.0.clone()));
                }
            }
        }
        for (u, v) in &changed_pairs {
            // 直接辺を持つ経路で最短の上限を求め、他の経路がその上限を満たせば探索を止める。
            let seed = resolved.iter().enumerate().find_map(|(i, p)| {
                p.get_edge(u, v)
                    .and_then(|_| p.local_shortest(u, v, None))
                    .map(|edge| (i, edge))
            });
            let mut max_bound = seed.as_ref().map(|(_, edge)| edge.bound);
            let mut origins = Origins::Empty;
            let mut all_have = true;
            for (i, p) in resolved.iter().enumerate() {
                let edge = if let Some((seed_i, edge)) = &seed
                    && i == *seed_i
                {
                    Some(edge.clone())
                } else {
                    p.local_shortest(u, v, max_bound)
                };
                let Some(edge) = edge else {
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
}
