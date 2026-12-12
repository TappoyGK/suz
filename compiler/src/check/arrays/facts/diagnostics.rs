//! 診断用再検査でだけ、実際の忘却前後を比較して失われた条件を記録する。
use super::*;

/// 永続木の根だけを保存する。条件の複製・合流の実体化は行わない。
struct Snapshot {
    edges: PMap<(Term, Term), Edge>,
    bindings: aliases::AliasMap<usize, bindings::Binding>,
    predicates: PMap<PredExpr, predicates::Predicate>,
}

impl Snapshot {
    fn new(facts: &Facts) -> Self {
        Self {
            edges: facts.edges.clone(),
            bindings: facts.bindings.names.clone(),
            predicates: facts
                .extra
                .as_ref()
                .map(|e| e.predicates.clone())
                .unwrap_or_default(),
        }
    }
    fn same(&self, other: &Self) -> bool {
        self.edges.ptr_eq(&other.edges)
            && self.bindings.ptr_eq(&other.bindings)
            && self.predicates.ptr_eq(&other.predicates)
    }
    fn changed_records(&self, after: &Self) -> Vec<Record> {
        let mut out = Vec::new();
        let mut edges = std::collections::BTreeSet::new();
        self.edges.diff_keys(&after.edges, &mut edges);
        for (u, v) in edges {
            if let Some(e) = self.edges.get(&(u.clone(), v.clone())) {
                out.push(Record::Bound(u, v, e.bound, e.origins.clone()));
            }
        }
        let mut bindings = std::collections::BTreeSet::new();
        self.bindings.diff_keys(&after.bindings, &mut bindings);
        for id in bindings {
            if let Some(b) = self.bindings.get(&id) {
                out.push(Record::Binding(id, b.value.clone(), b.origins.clone()));
            }
        }
        let mut predicates = std::collections::BTreeSet::new();
        self.predicates
            .diff_keys(&after.predicates, &mut predicates);
        for p in predicates {
            if let Some(meta) = self.predicates.get(&p) {
                out.push(Record::Predicate(p, meta.location));
            }
        }
        out
    }
}

enum Record {
    Bound(Term, Term, i128, Origins),
    Equal(Term, Term, i128, Origins),
    Binding(usize, Affine, Origins),
    Predicate(PredExpr, Location),
}

fn term(value: &Term) -> PredExpr {
    match value {
        Term::Zero => PredExpr::Int(0),
        Term::Local(id) => PredExpr::Local(*id),
        Term::Dim(id, axis) => PredExpr::Len(Box::new(PredExpr::Local(*id)), *axis),
        Term::PathDim(id, fields, axis) => {
            let mut value = PredExpr::Local(*id);
            for field in fields {
                value = PredExpr::Field(Box::new(value), *field);
            }
            PredExpr::Len(Box::new(value), *axis)
        }
        Term::Field(id, steps) => super::exclusions::field_predicate(*id, steps),
    }
}

fn affine(value: &Affine) -> PredExpr {
    if value.term == Term::Zero {
        return PredExpr::Int(value.offset);
    }
    let base = term(&value.term);
    if value.offset == 0 {
        base
    } else {
        PredExpr::Binary(
            crate::ast::BinaryOperator::Add,
            Box::new(base),
            Box::new(PredExpr::Int(value.offset)),
        )
    }
}

impl Record {
    fn present(&self, facts: &Facts) -> bool {
        match self {
            Self::Equal(u, v, b, _) => facts
                .proves_eq(
                    &Affine::term(u.clone()),
                    &Affine {
                        term: v.clone(),
                        offset: *b,
                    },
                )
                .is_some(),
            Self::Bound(u, v, b, _) => facts
                .proves_le(
                    &Affine::term(u.clone()),
                    &Affine {
                        term: v.clone(),
                        offset: *b,
                    },
                )
                .is_some(),
            Self::Binding(id, v, _) => facts
                .proves_eq(&Affine::term(Term::Local(*id)), v)
                .is_some(),
            Self::Predicate(p, _) => facts.has_predicate(p).is_some(),
        }
    }
    fn describe(&self) -> (PredExpr, Origins) {
        fn relation(op: ComparisonOperator, u: &Term, v: &Term, b: i128) -> PredExpr {
            if *u == Term::Zero
                && let Some(n) = b.checked_neg()
            {
                return PredExpr::compare(op, PredExpr::Int(n), term(v), true);
            }
            PredExpr::compare(
                op,
                term(u),
                affine(&Affine {
                    term: v.clone(),
                    offset: b,
                }),
                true,
            )
        }
        match self {
            Self::Bound(u, v, b, o) => {
                (relation(ComparisonOperator::LessEqual, u, v, *b), o.clone())
            }
            Self::Equal(u, v, b, o) => (relation(ComparisonOperator::Equal, u, v, *b), o.clone()),
            Self::Binding(id, v, o) => (
                PredExpr::compare(
                    ComparisonOperator::Equal,
                    PredExpr::Local(*id),
                    affine(v),
                    true,
                ),
                o.clone(),
            ),
            Self::Predicate(p, l) => (p.clone(), Origins::One(*l)),
        }
    }
}

impl Facts {
    fn records(&self) -> Vec<Record> {
        let this = self.resolved();
        let mut out = Vec::new();
        this.edges.for_each(&mut |(u, v), e| {
            if let Some(reverse) = this.get_edge(v, u)
                && e.bound.checked_neg() == Some(reverse.bound)
            {
                if u <= v {
                    out.push(Record::Equal(
                        u.clone(),
                        v.clone(),
                        e.bound,
                        e.origins.merge(&reverse.origins),
                    ));
                }
                return;
            }
            out.push(Record::Bound(
                u.clone(),
                v.clone(),
                e.bound,
                e.origins.clone(),
            ))
        });
        this.bindings.names.for_each(&mut |id, b| {
            out.push(Record::Binding(*id, b.value.clone(), b.origins.clone()))
        });
        if let Some(extra) = &this.extra {
            extra
                .predicates
                .for_each(&mut |p, m| out.push(Record::Predicate(p.clone(), m.location)));
        }
        out
    }

    pub fn change_at(&mut self, location: Location, change: impl FnOnce(&mut Self)) {
        if !crate::check::proof_diagnostics::tracing() {
            change(self);
            return;
        }
        let pending = self.pending_join.clone();
        let before = Snapshot::new(self);
        change(self);
        let same_join = match (&pending, &self.pending_join) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        if same_join && before.same(&Snapshot::new(self)) {
            return;
        }
        let before = pending
            .as_ref()
            .map(|p| Snapshot::new(p.resolve()))
            .unwrap_or(before);
        let after = Snapshot::new(self.resolved());
        for record in before.changed_records(&after) {
            if !record.present(self) {
                let (pred, origins) = record.describe();
                if !origins.is_empty() {
                    self.lost = self.lost.insert((location, pred), origins);
                }
            }
        }
    }

    pub fn diagnostic_facts(&self) -> Vec<(PredExpr, Vec<Location>, Option<Location>)> {
        let mut out: Vec<_> = self
            .records()
            .into_iter()
            .map(|r| {
                let (p, o) = r.describe();
                (p, o.to_vec(), None)
            })
            .collect();
        self.resolved()
            .lost
            .for_each(&mut |(at, p), o| out.push((p.clone(), o.to_vec(), Some(*at))));
        out
    }

    pub(super) fn joined_losses(paths: &[Facts]) -> PMap<(Location, PredExpr), Origins> {
        if !crate::check::proof_diagnostics::tracing() {
            return PMap::default();
        }
        let Some((first, rest)) = paths.split_first() else {
            return PMap::default();
        };
        let mut out = first.resolved().lost.clone();
        for path in rest {
            let lost = &path.resolved().lost;
            if out.ptr_eq(lost) {
                continue;
            }
            let mut changed = std::collections::BTreeSet::new();
            out.diff_keys(lost, &mut changed);
            for key in changed {
                // 片方だけの記録は残し、同じキーの根拠は従来どおり後の経路を使う。
                if let Some(origins) = lost.get(&key) {
                    out = out.insert(key, origins.clone());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_losses_preserve_full_union_and_shared_history() {
        let paths = crate::check::proof_diagnostics::with_trace(|| {
            let at = Location { line: 1, column: 1 };
            let mut common = Facts::default();
            for id in 0..1000 {
                common.lost = common
                    .lost
                    .insert((at, PredExpr::Local(id)), Origins::One(at));
            }
            let shared = Facts::joined_losses(&[common.clone(), common.clone()]);
            assert!(shared.ptr_eq(&common.lost));
            let mut left = common.clone();
            let mut right = common.clone();
            left.lost = left
                .lost
                .insert((at, PredExpr::Local(1000)), Origins::One(at));
            let later = Location { line: 2, column: 1 };
            right.lost = right
                .lost
                .insert((at, PredExpr::Local(1001)), Origins::One(later));
            right.lost = right
                .lost
                .insert((at, PredExpr::Local(0)), Origins::One(later));
            let paths = vec![left, common, right];
            let mut expected = std::collections::BTreeMap::new();
            for path in &paths {
                path.lost.for_each(&mut |key, origins| {
                    expected.insert(key.clone(), origins.to_vec());
                });
            }
            let mut actual = std::collections::BTreeMap::new();
            Facts::joined_losses(&paths).for_each(&mut |key, origins| {
                actual.insert(key.clone(), origins.to_vec());
            });
            assert_eq!(actual, expected);
            assert!(Facts::joined_losses(&[]).is_empty());
            paths
        });
        assert!(Facts::joined_losses(&paths).is_empty());
    }

    #[test]
    fn differential_losses_match_full_comparison_and_skip_shared_roots() {
        crate::check::proof_diagnostics::with_trace(|| {
            let at = Location { line: 1, column: 1 };
            let mut source = Facts::default();
            for id in 1..1001 {
                source.record_binding(id, Affine::term(Term::Local(0)), at);
            }
            source.add_predicate(PredExpr::Local(1), at);
            source.add_diff(Term::Local(1), Term::Zero, 10, Origins::One(at));
            let before = Snapshot::new(&source);
            source.change_at(at, |_| {});
            assert!(before.same(&Snapshot::new(&source)));
            assert!(source.lost.is_empty());
            let mut expected = source.clone();
            expected.forget_local(1);
            let all = source.records();
            let wanted: std::collections::BTreeSet<_> = all
                .into_iter()
                .filter(|r| !r.present(&expected))
                .map(|r| r.describe().0)
                .collect();
            source.change_at(at, |f| f.forget_local(1));
            let mut actual = std::collections::BTreeSet::new();
            source.lost.for_each(&mut |(_, p), _| {
                actual.insert(p.clone());
            });
            assert_eq!(actual, wanted);

            let mut joined = Facts::join_all(&[source.clone(), source]);
            let pending = joined.pending_join.as_ref().unwrap().clone();
            joined.change_at(at, |_| {});
            assert!(Rc::ptr_eq(&pending, joined.pending_join.as_ref().unwrap()));
            assert!(pending.base.resolved.get().is_none());
        });
    }
}
