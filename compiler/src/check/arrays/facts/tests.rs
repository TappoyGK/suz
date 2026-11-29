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
