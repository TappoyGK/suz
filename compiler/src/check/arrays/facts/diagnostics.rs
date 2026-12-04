//! 診断用再検査でだけ、実際の忘却前後を比較して失われた条件を記録する。
use super::*;

enum Record {
    Bound(Term, Term, i128, Origins),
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
        match self {
            Self::Bound(u, v, b, o) => (
                PredExpr::compare(
                    ComparisonOperator::LessEqual,
                    term(u),
                    affine(&Affine {
                        term: v.clone(),
                        offset: *b,
                    }),
                    true,
                ),
                o.clone(),
            ),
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
        self.materialize_mut();
        let before = self.records();
        change(self);
        for record in before {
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
        let mut out = PMap::default();
        for path in paths {
            path.resolved().lost.for_each(&mut |key, origins| {
                out = out.insert(key.clone(), origins.clone());
            });
        }
        out
    }
}
