use super::*;

#[test]
fn removing_intermediate_terms_projects_bounds_and_origins_without_dropping_unrelated_edges() {
    for target in [Term::Local(7), Term::PathDim(7, vec![2], 0)] {
        let mut facts = Facts::default();
        facts.add_diff(Term::Local(1), target.clone(), 3, Origins::One(loc(1)));
        facts.add_diff(target.clone(), Term::Local(9), 5, Origins::One(loc(2)));
        facts.add_diff(Term::Local(10), Term::Local(11), 6, Origins::One(loc(3)));
        facts.forget_local(7);
        let edge = facts.get_edge(&Term::Local(1), &Term::Local(9)).unwrap();
        assert_eq!(edge.bound, 8);
        assert_eq!(edge.origins.to_vec(), vec![loc(1), loc(2)]);
        assert_eq!(
            facts
                .get_edge(&Term::Local(10), &Term::Local(11))
                .unwrap()
                .bound,
            6
        );
        facts.edges.for_each(&mut |(u, v), edge| {
            assert_ne!(u, &target);
            assert_ne!(v, &target);
            assert_eq!(
                facts
                    .reverse_edges
                    .get(&(v.clone(), u.clone()))
                    .unwrap()
                    .bound,
                edge.bound
            );
        });
    }
}

#[test]
fn forgetting_temporary_dimensions_preserves_captured_values_and_other_roots() {
    for axis in [0, 1, 3] {
        for copied in [false, true] {
            let mut facts = Facts::default();
            let dim = Term::Dim(7, axis);
            facts.add_diff(dim.clone(), Term::Zero, 9, Origins::Empty);
            facts.add_diff(Term::Zero, dim.clone(), -2, Origins::Empty);
            facts.add_diff(Term::Dim(8, axis), Term::Zero, 4, Origins::Empty);
            if copied {
                facts.record_value(10, Affine::term(dim.clone()), Origins::Empty);
            }
            facts.forget_value(7);
            assert_eq!(facts.proven_bounds(&dim), (Some(0), None));
            assert_eq!(facts.proven_bounds(&Term::Dim(8, axis)), (Some(0), Some(4)));
            if copied {
                assert_eq!(facts.proven_bounds(&Term::Local(10)), (Some(2), Some(9)));
            }
        }
    }
}

#[test]
fn unchanged_exclusion_bounds_do_not_repeat_failed_graph_search() {
    let mut facts = Facts::default();
    facts.add_diff(Term::Local(0), Term::Local(1), 0, Origins::Empty);
    facts.add_diff(Term::Local(2), Term::Local(3), 0, Origins::Empty);
    facts.add_comparison(
        &Affine::term(Term::Local(1)),
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    let before = SEARCH_RUNS.get();
    assert!(
        facts
            .proves_le(&Affine::term(Term::Local(0)), &Affine::term(Term::Local(3)))
            .is_none()
    );
    assert_eq!(SEARCH_RUNS.get() - before, 1);
    facts.mark_nonneg(1);
    assert!(
        facts
            .proves_le(&Affine::constant(1), &Affine::term(Term::Local(1)))
            .is_some()
    );
}

#[test]
fn common_exclusions_survive_join_without_leaking_branch_bounds_or_aliases() {
    let a = Affine::term(Term::Local(0));
    let b = Affine::term(Term::Local(1));
    let c = Affine::term(Term::Local(2));
    let mut base = Facts::default();
    base.add_comparison(
        &a,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    let mut left = base.clone();
    let mut right = base.clone();
    left.record_value(0, b.clone(), Origins::Empty);
    right.record_value(0, c.clone(), Origins::Empty);
    assert!(left.proves_nonzero(&b));
    assert!(right.proves_nonzero(&c));
    let joined = Facts::join_all_eager(&[left, right]);
    assert!(joined.proves_nonzero(&a));
    assert!(!joined.proves_nonzero(&b));
    assert!(!joined.proves_nonzero(&c));

    let mut left = base.clone();
    let mut right = base.clone();
    left.record_value(0, b.clone(), Origins::One(loc(2)));
    right.record_value(0, b.clone(), Origins::One(loc(3)));
    left.mark_nonneg(1);
    right.mark_nonneg(1);
    assert_eq!(left.proven_bounds(&b.term).0, Some(1));
    assert_eq!(right.proven_bounds(&b.term).0, Some(1));
    let joined = Facts::join_all_eager(&[left, right]);
    let origins = joined.proves_le(&Affine::constant(1), &b).unwrap();
    for expected in [loc(1), loc(2), loc(3)] {
        assert!(origins.contains(&expected));
    }

    let mut left = base.clone();
    left.mark_nonneg(0);
    assert_eq!(left.proven_bounds(&a.term).0, Some(1));
    let joined = Facts::join_all_eager(&[left, base]);
    assert!(joined.proves_nonzero(&a));
    assert_eq!(joined.proven_bounds(&a.term).0, None);
}

#[test]
fn unrelated_branch_predicates_keep_exclusion_index_and_removal_drops_it() {
    let x = Affine::term(Term::Local(0));
    let mut base = Facts::default();
    base.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    assert!(base.proves_nonzero(&x));
    let groups = base
        .extra
        .as_ref()
        .unwrap()
        .exclusion_index
        .get()
        .unwrap()
        .clone();
    for id in 1..65 {
        let mut left = base.clone();
        let mut right = base.clone();
        left.add_predicate(PredExpr::Local(id), loc(id));
        right.add_predicate(PredExpr::Not(Box::new(PredExpr::Local(id))), loc(id));
        base = Facts::join_all_eager(&[left, right]);
        assert!(base.proves_nonzero(&x));
        assert!(groups.shares_groups(base.extra.as_ref().unwrap().exclusion_index.get().unwrap()));
    }
    base.forget_local(0);
    assert!(!base.proves_nonzero(&x));
}

#[test]
fn forgetting_local_removes_incoming_outgoing_and_nested_path_edges_only() {
    for reversed in [false, true] {
        for target in [
            Term::Local(7),
            Term::PathDim(7, vec![], 1),
            Term::PathDim(7, vec![3, 4], 2),
        ] {
            let mut facts = Facts::default();
            let other = Term::Local(9);
            let (u, v) = if reversed {
                (other, target.clone())
            } else {
                (target.clone(), other)
            };
            facts.add_diff(u, v, 3, Origins::Empty);
            facts.add_diff(Term::Local(8), Term::Zero, 4, Origins::Empty);
            facts.forget_local(7);
            facts.edges.for_each(&mut |(u, v), _| {
                assert_ne!(u, &target);
                assert_ne!(v, &target);
            });
            assert_eq!(facts.proven_bounds(&Term::Local(8)).1, Some(4));
        }
    }
}

#[test]
fn unrelated_representative_replacement_preserves_refinement_and_detaches_the_old_value() {
    let mut facts = Facts::default();
    facts.mark_nonneg(0);
    facts.record_value(2, Affine::term(Term::Local(1)), Origins::Empty);
    let x = Affine::term(Term::Local(0));
    facts.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    assert_eq!(facts.proven_bounds(&x.term).0, Some(1));
    let refined = facts.extra.as_ref().unwrap().refined.get().unwrap().clone();
    let graph = refined.edges.clone();
    facts.forget_local(1);
    assert!(graph.ptr_eq(&facts.extra.as_ref().unwrap().refined.get().unwrap().edges));
    assert_eq!(facts.proven_bounds(&Term::Local(2)), (None, None));
    facts.mark_range(1, 5, 5);
    assert_eq!(facts.proven_bounds(&Term::Local(2)), (None, None));
    assert_eq!(facts.proven_bounds(&x.term).0, Some(1));
}

#[test]
fn removing_an_absent_type_fact_preserves_refinement_but_removing_a_bound_does_not() {
    let mut facts = Facts::default();
    facts.mark_nonneg(0);
    let x = Affine::term(Term::Local(0));
    facts.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    assert_eq!(facts.proven_bounds(&x.term).0, Some(1));
    let refined = facts.extra.as_ref().unwrap().refined.get().unwrap().clone();
    facts.unmark_nonneg(1);
    assert!(Rc::ptr_eq(
        &refined,
        facts.extra.as_ref().unwrap().refined.get().unwrap()
    ));
    facts.unmark_nonneg(0);
    assert_eq!(facts.proven_bounds(&x.term).0, None);
}

#[test]
fn incremental_exclusions_keep_branch_isolation_and_activate_interior_holes() {
    let x = Affine::term(Term::Local(0));
    let mut facts = Facts::default();
    facts.mark_range(0, 0, 1000);
    for n in 0..64 {
        let before = facts.clone();
        facts.add_comparison(
            &x,
            ComparisonOperator::NotEqual,
            &Affine::constant(n),
            false,
            loc(n as usize + 1),
        );
        assert_eq!(facts.proven_bounds(&x.term), (Some(n + 1), Some(1000)));
        assert_eq!(before.proven_bounds(&x.term).0, Some(n));
        assert!(!before.proves_ne(&x, &Affine::constant(n)));
        assert!(facts.proves_ne(&x, &Affine::constant(n)));
        facts.record_value(1, x.clone(), Origins::Empty);
        assert_eq!(facts.proven_bounds(&Term::Local(1)).0, Some(n + 1));
    }
    facts.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(99),
        false,
        loc(100),
    );
    assert_eq!(facts.proven_bounds(&x.term).0, Some(64));
    facts.add_comparison(
        &x,
        ComparisonOperator::GreaterEqual,
        &Affine::constant(99),
        false,
        loc(101),
    );
    assert_eq!(facts.proven_bounds(&x.term).0, Some(100));
    facts.forget_local(0);
    assert_eq!(facts.proven_bounds(&Term::Local(1)).0, Some(100));
    assert!(!facts.proves_ne(&x, &Affine::constant(99)));
}

#[test]
fn excluded_endpoint_revisits_connected_terms_but_keeps_independent_bounds() {
    let mut facts = Facts::default();
    for id in 0..3 {
        facts.mark_range(id, 0, 10);
    }
    let x = Affine::term(Term::Local(0));
    let y = Affine::term(Term::Local(1));
    facts.add_diff(x.term.clone(), y.term.clone(), 0, Origins::Empty);
    facts.add_comparison(
        &y,
        ComparisonOperator::NotEqual,
        &Affine::constant(1),
        false,
        loc(1),
    );
    assert_eq!(facts.proven_bounds(&y.term).0, Some(0));
    facts.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(2),
    );
    assert_eq!(facts.proven_bounds(&x.term).0, Some(1));
    assert_eq!(facts.proven_bounds(&y.term).0, Some(2));
    assert_eq!(facts.proven_bounds(&Term::Local(2)), (Some(0), Some(10)));
}

#[test]
fn result_join_preserves_interior_exclusions_across_distinct_representatives() {
    let mut left = Facts::default();
    left.add_comparison(
        &Affine::term(Term::Local(1)),
        ComparisonOperator::NotEqual,
        &Affine::constant(3),
        false,
        loc(1),
    );
    left.record_value(10, Affine::term(Term::Local(1)), Origins::Empty);
    let mut right = Facts::default();
    right.add_comparison(
        &Affine::term(Term::Local(2)),
        ComparisonOperator::NotEqual,
        &Affine::constant(3),
        false,
        loc(2),
    );
    right.record_value(10, Affine::term(Term::Local(2)), Origins::Empty);
    let joined = Facts::join_value(&[left.clone(), right], 10);
    assert!(joined.proves_ne(&Affine::term(Term::Local(10)), &Affine::constant(3)));
    let joined = Facts::join_value(&[left, Facts::default()], 10);
    assert!(!joined.proves_ne(&Affine::term(Term::Local(10)), &Affine::constant(3)));
}

#[test]
fn result_join_projects_indirect_bounds_even_for_a_common_result_alias() {
    let mut paths = Vec::new();
    for intermediate in [1, 2] {
        let mut path = Facts::default();
        path.add_diff(Term::Local(0), Term::Local(intermediate), 0, Origins::Empty);
        path.add_diff(
            Term::Local(intermediate),
            Term::Local(3),
            -1,
            Origins::Empty,
        );
        path.record_value(10, Affine::term(Term::Local(0)), Origins::Empty);
        paths.push(path);
    }
    let joined = Facts::join_value(&paths, 10);
    assert!(
        joined
            .proves_lt(
                &Affine::term(Term::Local(10)),
                &Affine::term(Term::Local(3))
            )
            .is_some()
    );
}

#[test]
fn excluding_the_only_value_terminates_and_marks_the_arm_unreachable() {
    let mut path = Facts::default();
    path.mark_range(0, 0, 0);
    path.add_comparison(
        &Affine::term(Term::Local(0)),
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    assert!(path.infeasible());
    let mut constant = Facts::default();
    constant.record_value(0, Affine::constant(3), Origins::Empty);
    constant.add_comparison(
        &Affine::term(Term::Local(0)),
        ComparisonOperator::NotEqual,
        &Affine::constant(3),
        false,
        loc(1),
    );
    assert!(constant.infeasible());
    // 入れ子の全腕が到達不能なら、外側の合流でも到達可能へ戻さない。
    assert!(Facts::join_value(&[path, constant], 10).infeasible());
}

#[test]
fn excluded_endpoints_propagate_in_any_insertion_order() {
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut facts = Facts::default();
        let x = Affine::term(Term::Local(0));
        for item in order {
            let (op, constant) = match item {
                0 => (ComparisonOperator::GreaterEqual, 0),
                1 => (ComparisonOperator::NotEqual, 1),
                _ => (ComparisonOperator::NotEqual, 0),
            };
            facts.add_comparison(&x, op, &Affine::constant(constant), false, loc(item));
            let _ = facts.proven_bounds(&x.term);
        }
        assert_eq!(facts.proven_bounds(&x.term).0, Some(2));
        assert!(facts.proves_le(&Affine::constant(2), &x).is_some());
        facts.add_diff(Term::Local(0), Term::Local(1), 0, Origins::Empty);
        assert_eq!(facts.proven_bounds(&Term::Local(1)).0, Some(2));
    }
}

#[test]
fn excluded_endpoints_do_not_escape_branch_or_reassignment() {
    let x = Affine::term(Term::Local(0));
    let mut base = Facts::default();
    base.mark_nonneg(0);
    let mut branch = base.clone();
    branch.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    assert_eq!(branch.proven_bounds(&x.term).0, Some(1));
    assert_eq!(
        Facts::join_all(&[base, branch.clone()])
            .proven_bounds(&x.term)
            .0,
        Some(0)
    );
    branch.forget_local(0);
    assert_eq!(branch.proven_bounds(&x.term).0, Some(0));
}

#[test]
fn interior_exclusions_follow_copied_values_after_source_assignment() {
    let mut facts = Facts::default();
    let x = Affine::term(Term::Local(0));
    facts.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(4),
        false,
        loc(1),
    );
    facts.record_binding(1, x.clone().shifted(2).unwrap(), loc(2));
    facts.forget_local(0);
    let y = Affine::term(Term::Local(1));
    facts.add_comparison(
        &y,
        ComparisonOperator::GreaterEqual,
        &Affine::constant(6),
        false,
        loc(3),
    );
    assert_eq!(facts.proven_bounds(&y.term).0, Some(7));
    assert_eq!(facts.proven_bounds(&x.term), (None, None));
}

#[test]
fn adding_value_alias_invalidates_refined_graph() {
    let mut facts = Facts::default();
    let x = Affine::term(Term::Local(0));
    facts.mark_nonneg(0);
    facts.add_comparison(
        &x,
        ComparisonOperator::NotEqual,
        &Affine::constant(0),
        false,
        loc(1),
    );
    assert_eq!(facts.proven_bounds(&x.term).0, Some(1));
    facts.record_value(1, x, Origins::Empty);
    assert_eq!(facts.proven_bounds(&Term::Local(1)).0, Some(1));
}

thread_local! {
    pub(super) static BOUNDS_QUERIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static SEARCH_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn unrestricted_binding_skips_bounds_queries_but_retains_offset_and_origins() {
    let mut facts = Facts::default();
    facts.add_diff(Term::Local(0), Term::Zero, 20, Origins::One(loc(10)));
    let before = BOUNDS_QUERIES.get();
    for id in 1..=32 {
        facts.record_binding(
            id,
            Affine::term(Term::Local(id - 1)).shifted(1).unwrap(),
            loc(id + 20),
        );
    }
    assert_eq!(BOUNDS_QUERIES.get(), before);
    assert_eq!(facts.proven_bounds(&Term::Local(32)).1, Some(52));
    let proof = facts
        .proves_le(&Affine::term(Term::Local(32)), &Affine::constant(52))
        .unwrap();
    assert_eq!(
        proof,
        std::iter::once(loc(10))
            .chain((21..=52).map(loc))
            .collect::<Vec<_>>()
    );
}

#[test]
fn restricted_bindings_still_transfer_bounds_to_representatives() {
    let mut facts = Facts::default();
    facts.mark_range(1, -4, 9);
    let before = BOUNDS_QUERIES.get();
    facts.record_binding(1, Affine::term(Term::Local(0)).shifted(2).unwrap(), loc(1));
    assert!(BOUNDS_QUERIES.get() > before);
    assert_eq!(facts.proven_bounds(&Term::Local(0)), (Some(-6), Some(7)));
    facts.mark_nonneg(3);
    facts.record_binding(3, Affine::term(Term::Local(2)).shifted(-1).unwrap(), loc(2));
    assert_eq!(facts.proven_bounds(&Term::Local(2)).0, Some(1));
}

#[test]
fn join_skips_unreachable_later_paths_and_reuses_each_source() {
    let mut first = Facts::default();
    first.add_diff(Term::Local(1), Term::Local(2), 1, Origins::One(loc(1)));
    first.add_diff(Term::Local(1), Term::Local(3), 2, Origins::One(loc(2)));
    let mut second = Facts::default();
    second.add_diff(Term::Local(1), Term::Local(2), 3, Origins::One(loc(3)));
    second.add_diff(Term::Local(1), Term::Local(3), 4, Origins::One(loc(4)));
    // この逆方向の辺は最初の経路では導けず、2経路目の始点2は探索不要。
    second.add_diff(Term::Local(2), Term::Local(1), 5, Origins::One(loc(5)));
    let before = SEARCH_RUNS.get();
    let joined = Facts::join_all_eager(&[first, second]);
    assert_eq!(SEARCH_RUNS.get() - before, 3);
    assert_eq!(
        joined
            .get_edge(&Term::Local(1), &Term::Local(2))
            .unwrap()
            .bound,
        3
    );
    assert_eq!(
        joined
            .get_edge(&Term::Local(1), &Term::Local(3))
            .unwrap()
            .origins
            .to_vec(),
        vec![loc(2), loc(4)]
    );
    assert!(joined.get_edge(&Term::Local(2), &Term::Local(1)).is_none());
}

/// 変更前と同じく全始点を先に探索する。テスト入力は束縛表を持たないグラフに限定する。
fn eager_join_edges(paths: &[Facts]) -> BTreeMap<(Term, Term), (i128, Vec<Location>)> {
    let mut pairs = std::collections::BTreeSet::new();
    for path in paths {
        assert!(path.bindings.names.is_empty());
        path.edges.for_each(&mut |pair, _| {
            pairs.insert(pair.clone());
        });
    }
    let graphs: Vec<_> = paths.iter().map(Facts::adjacency).collect();
    let distances: Vec<Vec<_>> = graphs
        .iter()
        .map(|(terms, adj)| {
            (0..terms.len())
                .map(|i| Facts::shortest_from(i, terms.len(), adj))
                .collect()
        })
        .collect();
    let mut out = BTreeMap::new();
    for (u, v) in pairs {
        if let Some(edge) = paths[0].get_edge(&u, &v)
            && paths[1..].iter().all(|p| p.get_edge(&u, &v) == Some(edge))
        {
            out.insert((u, v), (edge.bound, edge.origins.to_vec()));
            continue;
        }
        let mut bound = i128::MIN;
        let mut origins = Origins::Empty;
        let mut complete = true;
        for (idx, (terms, _)) in graphs.iter().enumerate() {
            let edge = terms.binary_search(&u).ok().and_then(|ui| {
                terms
                    .binary_search(&v)
                    .ok()
                    .and_then(|vi| distances[idx][ui][vi].as_ref())
            });
            let Some(edge) = edge else {
                complete = false;
                break;
            };
            bound = bound.max(edge.bound);
            origins = origins.merge(&edge.origins);
        }
        if complete {
            out.insert((u, v), (bound, origins.to_vec()));
        }
    }
    out
}

#[test]
fn demand_driven_join_matches_eager_search_with_cycles_ties_and_overflow() {
    let weights = [0, 1, -1, i128::MIN, i128::MAX];
    for seed in 0..100usize {
        let paths: Vec<_> = (0..3)
            .map(|arm| {
                let mut facts = Facts::default();
                for u in 1..=4 {
                    for v in 1..=4 {
                        let selector = seed.wrapping_mul(31) + arm * 17 + u * 11 + v * 7;
                        if u != v && selector % 3 != 0 {
                            facts.add_diff(
                                Term::Local(u),
                                Term::Local(v),
                                weights[selector % weights.len()],
                                Origins::One(loc(arm * 20 + u * 4 + v)),
                            );
                        }
                    }
                }
                facts
            })
            .collect();
        let expected = eager_join_edges(&paths);
        let joined = Facts::join_all_eager(&paths);
        let mut actual = BTreeMap::new();
        joined.edges.for_each(&mut |pair, edge| {
            actual.insert(pair.clone(), (edge.bound, edge.origins.to_vec()));
        });
        assert_eq!(actual, expected, "seed {seed}");
    }
}

#[test]
fn shared_pending_join_isolates_added_predicates_and_shares_base() {
    let loc1 = Location { line: 1, column: 1 };
    let loc2 = Location { line: 2, column: 1 };
    let loc3 = Location { line: 3, column: 1 };
    let p_common = PredExpr::compare(
        ComparisonOperator::NotEqual,
        PredExpr::Local(1),
        PredExpr::Int(0),
        true,
    );
    let p_only_a = PredExpr::compare(
        ComparisonOperator::NotEqual,
        PredExpr::Local(2),
        PredExpr::Int(0),
        true,
    );

    let mut left = Facts::default();
    left.add_predicate(p_common.clone(), loc1);
    left.add_diff(Term::Zero, Term::Local(1), -5, Origins::One(loc1));

    let mut right = Facts::default();
    right.add_predicate(p_common.clone(), loc2);
    right.add_diff(Term::Zero, Term::Local(1), -3, Origins::One(loc2));

    let mut joined_a = Facts::join_all(&[left, right]);
    let joined_b = joined_a.clone();
    // 両者とも未解決のまま共有している。
    let base_a = joined_a.pending_join.as_ref().unwrap().base.clone();
    let base_b = joined_b.pending_join.as_ref().unwrap().base.clone();
    assert!(Rc::ptr_eq(&base_a, &base_b));
    assert!(base_a.resolved.get().is_none());

    // 片方だけへ述語を追加しても、もう片方には波及しない。
    joined_a.add_predicate(p_only_a.clone(), loc3);
    assert!(Rc::ptr_eq(
        &joined_a.pending_join.as_ref().unwrap().base,
        &base_b
    ));
    assert_eq!(joined_a.has_predicate(&p_only_a), Some(loc3));
    assert_eq!(joined_b.has_predicate(&p_only_a), None);
    // 共通の条件・辺は双方で導け、共有された LazyJoin は実体化済み。
    assert_eq!(joined_a.has_predicate(&p_common), Some(loc1));
    assert_eq!(joined_b.has_predicate(&p_common), Some(loc1));
    assert!(base_a.resolved.get().is_some());
    assert_eq!(joined_b.proven_bounds(&Term::Local(1)).0, Some(3));
}

fn loc(line: usize) -> Location {
    Location { line, column: 1 }
}

#[test]
fn binding_tables_stay_flat_without_growing_the_graph() {
    for count in [2000, 4000] {
        let mut facts = Facts::default();
        for id in 1..=count {
            facts.record_binding(id, Affine::term(Term::Local(id - 1)), loc(id));
        }
        assert!(facts.edges.is_empty());
        for id in 1..=count {
            assert_eq!(
                facts.normalize(&Affine::term(Term::Local(id))).unwrap().0,
                Affine::term(Term::Local(0))
            );
        }
        let mut other = facts.clone();
        other.forget_local(count);
        other.record_binding(count, Affine::term(Term::Local(0)), loc(count + 1));
        let joined = Facts::join_all_eager(&[facts, other]);
        assert!(joined.edges.is_empty());
        assert_eq!(
            joined
                .normalize(&Affine::term(Term::Local(count)))
                .unwrap()
                .0,
            Affine::term(Term::Local(0))
        );
    }
}

#[test]
fn forgetting_a_representative_moves_offsets_bounds_and_origins() {
    let mut facts = Facts::default();
    facts.record_binding(
        1,
        Affine {
            term: Term::Local(0),
            offset: 2,
        },
        loc(1),
    );
    facts.record_binding(
        2,
        Affine {
            term: Term::Local(0),
            offset: 5,
        },
        loc(2),
    );
    facts.add_comparison(
        &Affine::term(Term::Local(0)),
        ComparisonOperator::Equal,
        &Affine::constant(10),
        false,
        loc(3),
    );
    facts.forget_local(0);
    assert_eq!(
        facts.normalize(&Affine::term(Term::Local(2))).unwrap().0,
        Affine {
            term: Term::Local(1),
            offset: 3
        }
    );
    assert_eq!(facts.proven_bounds(&Term::Local(1)), (Some(12), Some(12)));
    assert_eq!(facts.proven_bounds(&Term::Local(2)), (Some(15), Some(15)));
    facts.add_comparison(
        &Affine::term(Term::Local(0)),
        ComparisonOperator::Equal,
        &Affine::constant(99),
        false,
        loc(4),
    );
    assert_eq!(facts.proven_bounds(&Term::Local(2)), (Some(15), Some(15)));
}

#[test]
fn different_bindings_join_as_graph_constraints() {
    let mut first = Facts::default();
    first.record_binding(1, Affine::constant(2), loc(1));
    let mut second = Facts::default();
    second.record_binding(1, Affine::constant(3), loc(2));
    let mut third = Facts::default();
    third.record_binding(1, Affine::constant(1), loc(3));
    let joined = Facts::join_all_eager(&[first, second, third]);
    assert!(joined.bindings.names.is_empty());
    assert_eq!(joined.proven_bounds(&Term::Local(1)), (Some(1), Some(3)));
}

#[test]
fn three_way_join_uses_shortest_bounds_including_indirect_paths() {
    let mut first = Facts::default();
    first.add_diff(Term::Local(1), Term::Local(2), 10, Origins::Empty);
    first.add_diff(Term::Local(1), Term::Local(3), 1, Origins::Empty);
    first.add_diff(Term::Local(3), Term::Local(2), 1, Origins::Empty);
    let mut second = Facts::default();
    second.add_diff(Term::Local(1), Term::Local(2), 3, Origins::Empty);
    let mut third = Facts::default();
    third.add_diff(Term::Local(1), Term::Local(2), 1, Origins::Empty);
    let joined = Facts::join_all_eager(&[first, second, third]);
    assert_eq!(
        joined
            .get_edge(&Term::Local(1), &Term::Local(2))
            .unwrap()
            .bound,
        3
    );
}

#[test]
fn captured_range_aliases_keep_only_representative_vertices() {
    let mut facts = Facts::default();
    facts.mark_range(1, 0, 9);
    facts.record_binding(1, Affine::term(Term::Local(0)), loc(1));
    let captured = facts.project_captures(&[0, 1], |term| match term {
        Term::Zero => Some(Term::Zero),
        Term::Local(id) if *id <= 1 => Some(Term::Local(id + 10)),
        _ => None,
    });
    assert_eq!(captured.proven_bounds(&Term::Local(11)), (Some(0), Some(9)));
    captured.edges.for_each(&mut |(u, v), _| {
        assert_ne!(u, &Term::Local(11));
        assert_ne!(v, &Term::Local(11));
    });
    let detached = facts.project_captures(&[1], |term| match term {
        Term::Zero => Some(Term::Zero),
        Term::Local(1) => Some(Term::Local(10)),
        _ => None,
    });
    assert_eq!(detached.proven_bounds(&Term::Local(10)), (Some(0), Some(9)));
}

#[test]
fn forgetting_captured_locals_preserves_unrelated_bounds_and_aliases() {
    let mut facts = Facts::default();
    facts.record_binding(1, Affine::term(Term::Local(0)), loc(1));
    facts.record_binding(2, Affine::term(Term::Local(0)), loc(2));
    facts.record_binding(4, Affine::term(Term::PathDim(3, vec![0], 0)), loc(3));
    facts.add_comparison(
        &Affine::term(Term::Local(0)),
        ComparisonOperator::Equal,
        &Affine::constant(10),
        false,
        loc(4),
    );
    facts.add_comparison(
        &Affine::term(Term::Local(9)),
        ComparisonOperator::Equal,
        &Affine::constant(7),
        false,
        loc(5),
    );
    let predicate = PredExpr::compare(
        ComparisonOperator::NotEqual,
        PredExpr::Local(8),
        PredExpr::Int(0),
        true,
    );
    facts.add_predicate(predicate.clone(), loc(6));
    let mut expected = facts.clone();
    let captured = [0, 3, 8, 20, 21, 22].into_iter().collect();
    for &id in &captured {
        expected.forget_local(id);
    }
    facts.forget_locals(&captured);
    for id in 0..=9 {
        let term = Term::Local(id);
        assert_eq!(facts.proven_bounds(&term), expected.proven_bounds(&term));
        assert_eq!(
            facts.normalize(&Affine::term(term.clone())).map(|v| v.0),
            expected.normalize(&Affine::term(term)).map(|v| v.0)
        );
    }
    assert_eq!(facts.has_predicate(&predicate), None);
    assert_eq!(facts.proven_bounds(&Term::Local(9)), (Some(7), Some(7)));
    assert_eq!(facts.proven_bounds(&Term::Local(1)), (Some(10), Some(10)));
}

#[test]
fn field_paths_forget_shared_and_overlapping_paths_but_keep_captured_values() {
    let value = Term::Field(1, vec![0]);
    let sibling = Term::Field(1, vec![1]);
    let nested = Term::Field(1, vec![0, 2]);
    let shared = Term::Field(2, vec![DEREF, 0]);
    let mut facts = Facts::default();
    for (term, line) in [(&value, 1), (&sibling, 2), (&nested, 3), (&shared, 4)] {
        facts.add_comparison(
            &Affine::term(term.clone()),
            ComparisonOperator::LessEqual,
            &Affine::constant(3),
            false,
            loc(line),
        );
    }
    // 読み出した共有先の値は、取得済みの値の項を代表にしても範囲を保つ。
    facts.record_value(9, Affine::term(shared.clone()), Origins::Empty);
    assert_eq!(
        facts.field_terms(1, &[]),
        vec![value.clone(), nested.clone(), sibling.clone()]
    );
    assert_eq!(
        facts.field_terms(1, &[0]),
        vec![value.clone(), nested.clone()]
    );
    facts.forget_shared();
    assert_eq!(facts.proven_bounds(&shared).1, None);
    assert_eq!(facts.proven_bounds(&Term::Local(9)).1, Some(3));
    assert_eq!(facts.proven_bounds(&value).1, Some(3));
    facts.forget_path(1, &[0]);
    assert_eq!(facts.proven_bounds(&value).1, None);
    assert_eq!(facts.proven_bounds(&nested).1, None);
    assert_eq!(facts.proven_bounds(&sibling).1, Some(3));
    facts.forget_local(1);
    assert_eq!(facts.proven_bounds(&sibling).1, None);
}

#[test]
fn field_terms_round_trip_through_condition_predicates() {
    let term = Term::Field(4, vec![1, DEREF, 0]);
    let predicate = exclusions::term_predicate(&term);
    assert_eq!(
        predicate,
        PredExpr::Field(
            Box::new(PredExpr::Deref(Box::new(PredExpr::Field(
                Box::new(PredExpr::Local(4)),
                1
            )))),
            0
        )
    );
    let mut facts = Facts::default();
    facts.add_predicate(
        PredExpr::compare(
            ComparisonOperator::NotEqual,
            predicate,
            PredExpr::Int(0),
            true,
        ),
        loc(1),
    );
    assert!(facts.proves_nonzero(&Affine::term(term)));
}
