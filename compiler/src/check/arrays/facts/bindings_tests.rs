//! 合流の束縛表共有と、経路ごとに束縛を削除する参照処理との一致を検証する。
//! 利用元: [`super`] の単体テスト。

use super::*;

thread_local! {
    pub(super) static REMOVALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn loc(line: usize) -> Location {
    Location { line, column: 1 }
}

#[test]
fn join_removes_differing_bindings_only_from_the_common_table() {
    for arms in [2, 4, 8] {
        let mut base = Facts::default();
        for id in 1..=128 {
            base.record_binding(id, Affine::term(Term::Local(0)), loc(id));
        }
        let paths: Vec<_> = (0..arms)
            .map(|arm| {
                let mut path = base.clone();
                path.record_binding(129, Affine::constant(arm as i128), loc(200 + arm));
                path
            })
            .collect();
        let original_tables: Vec<_> = paths.iter().map(|p| p.bindings.clone()).collect();
        let before = REMOVALS.get();
        let (prepared, common) = Facts::prepare_binding_join(&paths);
        // 合流後に残す表の1回だけ。各経路用の表の削除が戻れば腕数に応じて増える。
        assert_eq!(REMOVALS.get() - before, 1);
        assert!(common.names.get(&129).is_none());
        for ((path, original), prepared) in paths.iter().zip(original_tables).zip(prepared) {
            assert!(Rc::ptr_eq(&path.bindings, &original));
            assert!(Rc::ptr_eq(&prepared.bindings, &common));
            assert!(path.bindings.names.get(&129).is_some());
            assert!(prepared.get_edge(&Term::Local(129), &Term::Zero).is_some());
        }
    }
}

/// 各経路で削除していた処理を保ち、共有する表とグラフの境界を照合する。
fn prepare_by_removing_from_each_path(paths: &[Facts]) -> (Vec<Facts>, Rc<Bindings>) {
    let mut paths: Vec<_> = paths.iter().map(|p| p.resolved().clone()).collect();
    let mut common = paths[0].bindings.clone();
    let mut changed = BTreeSet::new();
    for path in &paths[1..] {
        common.names.diff_keys(&path.bindings.names, &mut changed);
    }
    for id in changed {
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
            for path in &mut paths {
                path.materialize_binding(id);
            }
        }
    }
    (paths, common)
}

fn table_values(table: &Bindings) -> Vec<(usize, Affine, Vec<Location>)> {
    let mut out = Vec::new();
    table.names.for_each(&mut |id, binding| {
        out.push((*id, binding.value.clone(), binding.origins.to_vec()))
    });
    out
}

#[test]
fn shared_join_tables_preserve_range_vertices_edge_order_and_all_origins() {
    for offset in [i128::MIN, -1, 0, 1, i128::MAX] {
        let paths: Vec<_> = (0..4)
            .map(|arm| {
                let mut path = Facts::default();
                path.mark_range(1, 0, 9);
                path.mark_nonneg(2);
                path.record_binding(
                    1,
                    Affine::term(Term::Local(0)).shifted(arm).unwrap(),
                    loc(10 + arm as usize),
                );
                if arm != 3 {
                    path.record_binding(
                        2,
                        Affine::term(Term::Local(0)).shifted(offset).unwrap(),
                        loc(20 + arm as usize),
                    );
                }
                // 同じ値で根拠だけ異なる記録も共通表に残る。
                path.record_binding(3, Affine::constant(5), loc(30 + arm as usize));
                path.mark_range(3, 0, 9);
                path
            })
            .collect();
        let (expected, expected_table) = prepare_by_removing_from_each_path(&paths);
        let (actual, actual_table) = Facts::prepare_binding_join(&paths);
        assert_eq!(table_values(&actual_table), table_values(&expected_table));
        for (a, e) in actual.iter().zip(&expected) {
            let (at, aa) = a.adjacency();
            let (et, ea) = e.adjacency();
            assert_eq!(at, et);
            assert_eq!(aa.len(), ea.len());
            for (a_edges, e_edges) in aa.iter().zip(&ea) {
                let contents = |edges: &Vec<(usize, Edge)>| {
                    edges
                        .iter()
                        .map(|(v, e)| (*v, e.bound, e.origins.to_vec()))
                        .collect::<Vec<_>>()
                };
                assert_eq!(contents(a_edges), contents(e_edges));
            }
        }
    }
}
