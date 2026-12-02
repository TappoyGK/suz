use super::*;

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

thread_local! {
    static SEARCH_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn record_search_visit() {
    SEARCH_VISITS.with(|visits| visits.set(visits.get() + 1));
}

#[test]
fn joins_and_capture_queries_do_not_expand_unrelated_aliases() {
    for count in [2000, 4000] {
        let mut facts = Facts::default();
        for id in 1..=count {
            facts.add_diff(Term::Local(id), Term::Dim(0, 0), 0, Origins::Empty);
            facts.add_diff(Term::Dim(0, 0), Term::Local(id), 0, Origins::Empty);
            facts.mark_nonneg(id);
        }
        let mut yes = facts.clone();
        yes.add_diff(Term::Zero, Term::Local(count), -1, Origins::Empty);
        let mut no = facts.clone();
        no.add_diff(Term::Local(count), Term::Zero, 0, Origins::Empty);
        SEARCH_VISITS.with(|visits| visits.set(0));
        let joined = Facts::join_all_eager(&[yes, no]);
        assert_eq!(joined.proven_bounds(&Term::Local(count)), (Some(0), None));
        // 訪問数は別名の個数によらず一定。時間のしきい値を使わない。
        SEARCH_VISITS.with(|visits| {
            assert!(
                visits.get() <= 10,
                "{} visits for {count} aliases",
                visits.get()
            )
        });

        let mut signed = Facts::default();
        for id in 1..=count {
            signed.add_diff(Term::Local(id), Term::Local(0), 0, Origins::Empty);
            signed.add_diff(Term::Local(0), Term::Local(id), 0, Origins::Empty);
        }
        SEARCH_VISITS.with(|visits| visits.set(0));
        let captured = signed.project_captures(&[count], &[], |term| match term {
            Term::Zero => Some(Term::Zero),
            Term::Local(id) if *id == count => Some(Term::Local(1)),
            _ => None,
        });
        assert_eq!(captured.proven_bounds(&Term::Local(1)), (None, None));
        SEARCH_VISITS.with(|visits| {
            assert!(
                visits.get() <= 2,
                "{} visits for {count} captures",
                visits.get()
            )
        });
    }
}

#[test]
fn negative_edge_summary_survives_replacement_forgetting_and_overflow() {
    let mut facts = Facts::default();
    facts.mark_nonneg(1);
    facts.add_diff(Term::Zero, Term::Local(1), -1, Origins::Empty);
    facts.add_diff(Term::Zero, Term::Local(1), -2, Origins::Empty);
    let indices = facts.indices.as_ref().unwrap();
    assert_eq!((indices.negative_edges, indices.negative_total), (1, -2));
    facts.add_diff(Term::Zero, Term::Local(2), i128::MIN, Origins::Empty);
    assert!(facts.indices.as_ref().unwrap().negative_overflow);
    facts.forget_local(2);
    facts.forget_local(1);
    let indices = facts.indices.as_ref().unwrap();
    assert_eq!((indices.negative_edges, indices.negative_total), (0, 0));
    assert!(!indices.negative_overflow);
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
fn local_search_matches_dense_shortest_paths_with_implicit_bounds() {
    let mut seed = 245_u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed
    };
    for _ in 0..80 {
        let terms = [
            Term::Zero,
            Term::Local(1),
            Term::Local(2),
            Term::Local(3),
            Term::Local(4),
            Term::Dim(5, 0),
        ];
        let values = [0_i128, -3, 2, 7, 0, 4];
        let mut facts = Facts::default();
        let mut dist = [[None::<i128>; 6]; 6];
        for (i, row) in dist.iter_mut().enumerate() {
            row[i] = Some(0);
        }
        facts.mark_nonneg(2);
        dist[0][2] = Some(0);
        dist[0][5] = Some(0);
        facts.mark_range(3, 5, 9);
        dist[0][3] = Some(-5);
        dist[3][0] = Some(9);
        for i in 0..6 {
            for j in 0..6 {
                if i == j || next() % 3 != 0 {
                    continue;
                }
                // 同じ値の組を満たす辺から作り、負閉路のないグラフにする。
                let bound = values[i] - values[j] + (next() % 5) as i128;
                facts.add_diff(terms[i].clone(), terms[j].clone(), bound, Origins::Empty);
                dist[i][j] = Some(dist[i][j].map_or(bound, |old| old.min(bound)));
            }
        }
        for k in 0..6 {
            for i in 0..6 {
                for j in 0..6 {
                    if let (Some(a), Some(b)) = (dist[i][k], dist[k][j]) {
                        let bound = a + b;
                        dist[i][j] = Some(dist[i][j].map_or(bound, |old| old.min(bound)));
                    }
                }
            }
        }
        for i in 0..6 {
            for j in 0..6 {
                if i == j {
                    continue;
                }
                assert_eq!(
                    facts
                        .local_shortest(&terms[i], &terms[j], None)
                        .map(|edge| edge.bound),
                    dist[i][j],
                    "{i} -> {j}"
                );
                for limit in [-4, 0, 4] {
                    let got = facts
                        .local_shortest(&terms[i], &terms[j], Some(limit))
                        .map(|edge| edge.bound);
                    assert_eq!(
                        got.is_some_and(|bound| bound <= limit),
                        dist[i][j].is_some_and(|bound| bound <= limit)
                    );
                    if let (Some(got), Some(best)) = (got, dist[i][j]) {
                        assert!(got >= best);
                    }
                }
            }
        }
    }
}
