//! 代表項どうしの差分制約の探索・合流・クロージャーへの投影。
//! 利用元: [`super`]。束縛の等式は [`super::bindings`] で正規化する。
use super::*;
use std::collections::{BTreeSet, VecDeque};

impl Facts {
    /// 各腕の結果項と外側の項の関係を、途中の局所項を介した推移も含めて合流する。
    /// 全項対の閉包は作らず、結果からの順方向・逆方向の探索を各腕で一度ずつ行う。
    pub fn join_value(paths: &[Facts], result: usize) -> Facts {
        let result_value = Affine::term(Term::Local(result));
        // 同じ整数グラフから同じ代表値を返す腕では、整数の到達不能性も共通。
        // 明示的なfalseの腕を除き、グラフ探索を繰り返さず同じ関係を残せる。
        if let Some(first) = paths.first().map(Self::resolved)
            && first
                .extra
                .as_ref()
                .is_none_or(|extra| extra.exclusions == 0)
            && paths.iter().skip(1).map(Self::resolved).all(|path| {
                first.edges.ptr_eq(&path.edges)
                    && first.nonneg_locals.ptr_eq(&path.nonneg_locals)
                    && first.range_locals == path.range_locals
                    && first.canonical(&result_value) == path.canonical(&result_value)
                    && path
                        .extra
                        .as_ref()
                        .is_none_or(|extra| extra.exclusions == 0)
            })
        {
            let reachable: Vec<_> = paths
                .iter()
                .filter(|path| path.has_predicate(&PredExpr::Bool(false)).is_none())
                .cloned()
                .collect();
            return if reachable.is_empty() {
                first.clone()
            } else {
                Self::join_all_eager(&reachable)
            };
        }
        let unreachable = paths.first();
        let paths: Vec<_> = paths
            .iter()
            .filter(|path| !path.infeasible())
            .map(|path| {
                let mut refined = path.refined().clone();
                refined.extra = path.resolved().extra.clone();
                refined
            })
            .collect();
        if paths.is_empty() {
            return unreachable.cloned().unwrap_or_default();
        }
        let mut joined = Self::join_all_eager(&paths);
        // 同じグラフで同じ代表値を返す腕は、関係の再探索なしで全推移を保つ。
        // 辺が異なる腕には適用せず、異なる中間項を経由する共通関係も下で求める。
        if let Some(first) = paths.first()
            && paths.iter().skip(1).all(|path| {
                first.edges.ptr_eq(&path.edges)
                    && first.nonneg_locals.ptr_eq(&path.nonneg_locals)
                    && first.range_locals == path.range_locals
                    && first.canonical(&result_value) == path.canonical(&result_value)
                    && path
                        .extra
                        .as_ref()
                        .is_none_or(|extra| extra.exclusions == 0)
            })
            && first
                .extra
                .as_ref()
                .is_none_or(|extra| extra.exclusions == 0)
        {
            return joined;
        }
        let mut exclusions = BTreeMap::new();
        for path in &paths {
            exclusions.extend(path.exclusion_candidates(&result_value));
        }
        for (constant, location) in exclusions {
            if paths
                .iter()
                .all(|path| path.proves_ne(&result_value, &Affine::constant(constant)))
            {
                joined.add_exclusion(&result_value, &Affine::constant(constant), location);
            }
        }
        let (mut prepared, _) = Self::prepare_binding_join(&paths);
        // 全腕で同じ別名であっても、結果を始点とする推移は必要。
        for path in &mut prepared {
            path.materialize_binding(result);
        }
        let value = Term::Local(result);
        let graphs: Vec<_> = prepared.iter().map(Self::adjacency).collect();
        let mut candidates = BTreeSet::new();
        let distances: Vec<_> = graphs
            .iter()
            .map(|(terms, adj)| {
                candidates.extend(terms.iter().cloned());
                let index = terms.binary_search(&value).ok()?;
                let mut reverse = vec![Vec::new(); terms.len()];
                for (u, edges) in adj.iter().enumerate() {
                    for (v, edge) in edges {
                        reverse[*v].push((u, edge.clone()));
                    }
                }
                Some((
                    Self::shortest_from(index, terms.len(), adj),
                    Self::shortest_from(index, terms.len(), &reverse),
                ))
            })
            .collect();
        for term in candidates {
            if term == value {
                continue;
            }
            for reversed in [false, true] {
                let mut maximum = None;
                let mut origins = Origins::Empty;
                let mut complete = true;
                for ((terms, _), distances) in graphs.iter().zip(&distances) {
                    let edge = terms.binary_search(&term).ok().and_then(|i| {
                        let (forward, backward) = distances.as_ref()?;
                        if reversed {
                            backward[i].as_ref()
                        } else {
                            forward[i].as_ref()
                        }
                    });
                    let Some(edge) = edge else {
                        complete = false;
                        break;
                    };
                    maximum = Some(maximum.map_or(edge.bound, |m: i128| m.max(edge.bound)));
                    origins = origins.merge(&edge.origins);
                }
                if complete && let Some(bound) = maximum {
                    let (u, v) = if reversed {
                        (term.clone(), value.clone())
                    } else {
                        (value.clone(), term.clone())
                    };
                    joined.add_diff(u, v, bound, origins);
                }
            }
        }
        joined
    }

    /// 型の範囲・除外による端点縮小を含めた負閉路を検出する。
    /// 合流時にだけ問い合わせ、到達不能な腕も通常の構文・型検査は行う。
    pub(in crate::check) fn infeasible(&self) -> bool {
        if self.has_predicate(&PredExpr::Bool(false)).is_some() {
            return true;
        }
        let this = self.refined();
        let (terms, adj) = this.adjacency();
        let n = terms.len();
        let mut distances = vec![0i128; n];
        for round in 0..n {
            let mut changed = false;
            for (u, edges) in adj.iter().enumerate() {
                for (v, edge) in edges {
                    if let Some(bound) = distances[u].checked_add(edge.bound)
                        && bound < distances[*v]
                    {
                        distances[*v] = bound;
                        changed = true;
                    }
                }
            }
            if !changed {
                return false;
            }
            if round + 1 == n {
                return true;
            }
        }
        false
    }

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

    /// 単一始点最短路。通常はキューで疎な辺だけを処理し、緩和が多い場合は
    /// 全単純路を覆うBellman–Fordへ切り替える。緩和回数を証明の打ち切りには使わない。
    pub(super) fn shortest_from(
        start: usize,
        n: usize,
        adj: &[Vec<(usize, Edge)>],
    ) -> Vec<Option<Edge>> {
        #[cfg(test)]
        tests::SEARCH_RUNS.set(tests::SEARCH_RUNS.get() + 1);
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
                if better && relax_count[*v] >= n {
                    return Self::shortest_bellman(start, n, adj);
                }
                if better {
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

    fn shortest_bellman(start: usize, n: usize, adj: &[Vec<(usize, Edge)>]) -> Vec<Option<Edge>> {
        let mut dist: Vec<Option<Edge>> = vec![None; n];
        dist[start] = Some(Edge {
            bound: 0,
            origins: Origins::Empty,
        });
        for _ in 1..n {
            let previous = dist.clone();
            let mut changed = false;
            for (u, edges) in adj.iter().enumerate() {
                let Some(source) = &previous[u] else { continue };
                for (v, edge) in edges {
                    let Some(bound) = source.bound.checked_add(edge.bound) else {
                        continue;
                    };
                    if dist[*v]
                        .as_ref()
                        .is_none_or(|current| bound < current.bound)
                    {
                        dist[*v] = Some(Edge {
                            bound,
                            origins: source.origins.merge(&edge.origins),
                        });
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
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
                let mut shared = first_rc.as_ref().clone();
                shared.clear_refinement();
                return Some(Rc::new(shared));
            }
            let mut changed = BTreeSet::new();
            for path in rest {
                let Some(extra) = &path.extra else {
                    return None;
                };
                first_rc
                    .predicates
                    .diff_keys(&extra.predicates, &mut changed);
            }
            let mut rebuilt = first_rc.as_ref().clone();
            for expr in changed {
                if rest.iter().any(|p| p.has_predicate(&expr).is_none()) {
                    rebuilt.remove_predicate(&expr);
                }
            }
            rebuilt.clear_refinement();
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
        let graphs: Vec<_> = resolved.iter().map(|f| f.adjacency()).collect();
        let mut dist_cache: Vec<BTreeMap<Term, Vec<Option<Edge>>>> =
            vec![BTreeMap::new(); resolved.len()];
        for (u, v) in &changed_pairs {
            let mut max_bound: Option<i128> = None;
            let mut origins = Origins::Empty;
            let mut all_have = true;
            for (idx, (terms, adj)) in graphs.iter().enumerate() {
                let Ok(ui) = terms.binary_search(u) else {
                    all_have = false;
                    break;
                };
                let Ok(vi) = terms.binary_search(v) else {
                    all_have = false;
                    break;
                };
                // 先行経路で導けない辺のために、後続経路の探索まで先に実行しない。
                // 同じ始点の探索結果は、この合流内でのみ再利用する。
                let dist = dist_cache[idx]
                    .entry(u.clone())
                    .or_insert_with(|| Self::shortest_from(ui, terms.len(), adj));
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
