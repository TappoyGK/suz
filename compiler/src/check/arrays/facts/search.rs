//! 差分制約グラフ上で始点または終点から局所的に最短路を探索し、全体のグラフ構築を省く。
//!
//! 利用元: [`super`]。
//! 主な対象規則: `[array.bounds-proof]`。

use super::{Edge, Facts, Origins, PredExpr, Term};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

impl Facts {
    /// `start` から到達可能な項への最短路を局所的に求める（`Term::Zero` からは展開しない）。
    pub(super) fn local_forward_from(&self, start: &Term) -> BTreeMap<Term, Edge> {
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
            if u == Term::Zero {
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
                        dist.insert(
                            v.clone(),
                            Edge {
                                bound: cand,
                                origins: du.origins.merge(&edge.origins),
                            },
                        );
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
            let mut preds: Vec<Term> = Vec::new();
            self.for_each_incoming(&v, &mut |eu| preds.push(eu.clone()));
            for u in preds {
                let Some(edge) = self.get_edge(&u, &v) else {
                    continue;
                };
                let Some(cand) = dv.bound.checked_add(edge.bound) else {
                    continue;
                };
                let better = match dist.get(&u) {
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
                        queue.push_back(u);
                    }
                }
            }
        }
        best_zero
    }

    /// `start` から `end` への最短路を、`Zero` 経由を含めて局所探索で求める。
    pub(super) fn local_shortest(
        &self,
        start: &Term,
        end: &Term,
        stop_at: Option<i128>,
    ) -> Option<Edge> {
        if *start == Term::Zero {
            return self.local_from_zero_to(end, stop_at);
        }
        let fwd = self.local_forward_from(start);
        let mut best = fwd.get(end).cloned();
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
        let mut mapped_terms: Vec<(Term, Term)> = Vec::new();
        let mut seen = BTreeSet::new();
        seen.insert(Term::Zero);
        if let Some(m) = map_term(&Term::Zero) {
            mapped_terms.push((Term::Zero, m));
        }
        this.edges.for_each(&mut |(u, v), _| {
            for t in [u, v] {
                if seen.insert(t.clone())
                    && let Some(m) = map_term(t)
                {
                    mapped_terms.push((t.clone(), m));
                }
            }
        });
        for &(id, _, _) in &this.range_locals {
            let t = Term::Local(id);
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
            let fwd = this.local_forward_from(orig_u);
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
}
