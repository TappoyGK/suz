//! 代表項どうしの差分制約の探索・合流・クロージャーへの投影。
//! 利用元: [`super`]。束縛の等式は [`super::bindings`] で正規化する。
use super::*;
use std::collections::{BTreeSet, VecDeque};

impl Facts {
    /// 疎グラフの隣接リスト（`u -> [(v, Edge)]`）を構築する。
    pub(super) fn adjacency(&self) -> (Vec<Term>, Vec<Vec<(usize, Edge)>>) {
        let mut terms_set = BTreeSet::new();
        terms_set.insert(Term::Zero);
        self.edges.for_each(&mut |(u, v), _| {
            terms_set.insert(u.clone());
            terms_set.insert(v.clone());
        });
        for &(id, _, _) in &self.range_locals {
            if self.bindings.names.get(&id).is_none() {
                terms_set.insert(Term::Local(id));
            }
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
    pub(super) fn shortest_from(
        start: usize,
        n: usize,
        adj: &[Vec<(usize, Edge)>],
    ) -> Vec<Option<Edge>> {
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

    /// `Term::Zero` からの順方向・逆方向 SPFA 各 1 回で全頂点の定数上下限を一括計算する。
    pub(super) fn compute_all_bounds(&self) -> BoundsCache {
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

    /// 複数経路の合流（実体化）：すべての経路で導ける条件のみを残す。
    pub(super) fn join_all_eager(paths: &[Facts]) -> Facts {
        let (prepared, bindings) = Self::prepare_binding_join(paths);
        let resolved: Vec<&Facts> = prepared.iter().collect();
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
                reverse_edges: PMap::default(),
                nonneg_locals,
                range_locals,
                extra,
                lost: Self::joined_losses(paths),
                pending_join: None,
                bindings,
            };
        }
        if rest.iter().all(|p| p.edges.ptr_eq(&first.edges)) {
            return Facts {
                edges: first.edges.clone(),
                reverse_edges: first.reverse_edges.clone(),
                nonneg_locals,
                range_locals,
                extra,
                lost: Self::joined_losses(paths),
                pending_join: None,
                bindings,
            };
        }
        let mut joined = Facts {
            edges: PMap::default(),
            reverse_edges: PMap::default(),
            nonneg_locals,
            range_locals,
            extra,
            lost: Self::joined_losses(paths),
            pending_join: None,
            bindings,
        };
        // 全経路で完全に一致する辺は探索せずそのまま引き継ぐ。
        let mut common_edges = Vec::new();
        let mut changed_pairs: BTreeSet<(Term, Term)> = BTreeSet::new();
        first.edges.for_each(&mut |(u, v), edge| {
            if rest.iter().all(|p| p.get_edge(u, v) == Some(edge)) {
                common_edges.push(((u.clone(), v.clone()), edge.clone()));
            } else {
                changed_pairs.insert((u.clone(), v.clone()));
            }
        });
        joined.replace_edges(common_edges);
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
    pub(super) fn project_graph_captures(
        &self,
        locals: &[usize],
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
        for &id in locals {
            if let Some((lo, hi)) = this.range_of(&Term::Local(id))
                && let Some(Term::Local(new_id)) = map_term(&Term::Local(id))
            {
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
