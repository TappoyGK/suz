//! 除外定数を条件集合に保持し、問い合わせ時に区間端点と差制約へ伝播する。
//! 利用元: [`super::Facts`]。中間の除外を捨てず、条件を加える順序に依存させない。

use super::*;
use crate::ast::BinaryOperator;

pub(super) fn term_predicate(term: &Term) -> PredExpr {
    match term {
        Term::Zero => PredExpr::Int(0),
        Term::Local(id) => PredExpr::Local(*id),
        Term::Dim(id, axis) => PredExpr::Len(Box::new(PredExpr::Local(*id)), *axis),
        Term::PathDim(id, fields, axis) => {
            let mut path = PredExpr::Local(*id);
            for field in fields {
                path = PredExpr::Field(Box::new(path), *field);
            }
            PredExpr::Len(Box::new(path), *axis)
        }
        Term::Field(id, steps) => field_predicate(*id, steps),
    }
}

/// フィールドの整数値の項（[facts.model]）を、条件の式の形へ戻す。
pub(super) fn field_predicate(root: usize, steps: &[usize]) -> PredExpr {
    let mut path = PredExpr::Local(root);
    for &step in steps {
        path = if step == DEREF {
            PredExpr::Deref(Box::new(path))
        } else {
            PredExpr::Field(Box::new(path), step)
        };
    }
    path
}

/// 条件の式のフィールドの経路を、フィールドの整数値の項へ写す。フィールドを含まない経路は項にしない。
fn predicate_field(expr: &PredExpr) -> Option<Affine> {
    let mut steps = Vec::new();
    let mut target = expr;
    loop {
        match target {
            PredExpr::Field(inner, field) => {
                steps.push(*field);
                target = inner;
            }
            PredExpr::Deref(inner) => {
                steps.push(DEREF);
                target = inner;
            }
            PredExpr::Local(id) if steps.iter().any(|&s| s != DEREF) => {
                steps.reverse();
                return Some(Affine::term(Term::Field(*id, steps)));
            }
            _ => return None,
        }
    }
}

fn predicate_affine(expr: &PredExpr) -> Option<Affine> {
    match expr {
        PredExpr::Field(..) | PredExpr::Deref(..) => predicate_field(expr),
        PredExpr::Int(n) => Some(Affine::constant(*n)),
        PredExpr::Local(id) => Some(Affine::term(Term::Local(*id))),
        PredExpr::Len(target, axis) => {
            let mut fields = Vec::new();
            let mut target = target.as_ref();
            while let PredExpr::Field(inner, field) = target {
                fields.push(*field);
                target = inner;
            }
            let PredExpr::Local(id) = target else {
                return None;
            };
            fields.reverse();
            Some(Affine::term(Term::PathDim(*id, fields, *axis)))
        }
        PredExpr::Binary(op, left, right) => {
            let left = predicate_affine(left)?;
            let right = predicate_affine(right)?;
            match op {
                BinaryOperator::Add if right.term == Term::Zero => left.shifted(right.offset),
                BinaryOperator::Add if left.term == Term::Zero => right.shifted(left.offset),
                BinaryOperator::Subtract if right.term == Term::Zero => {
                    left.shifted(right.offset.checked_neg()?)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// 代表項ごとの除外集合。条件の追加と一点の照合で全述語を走査しない。
#[derive(Clone, Default, Debug)]
pub(super) struct Index {
    groups: PMap<Term, PMap<i128, (Origins, Location)>>,
    pairs: PMap<(Affine, Affine), ()>,
}

pub(super) fn normalized_pair(
    expr: &PredExpr,
    facts: &Facts,
    at: Location,
) -> Option<(Affine, Affine, Origins)> {
    let PredExpr::Compare {
        op: ComparisonOperator::NotEqual,
        left,
        right,
        invertible: true,
    } = expr
    else {
        return None;
    };
    let (left, lo) = facts.normalize(&predicate_affine(left)?)?;
    let (right, ro) = facts.normalize(&predicate_affine(right)?)?;
    Some((left, right, lo.merge(&ro).merge(&Origins::One(at))))
}

pub(super) fn constant_pair(left: &Affine, right: &Affine) -> Option<(Term, i128)> {
    let (value, constant) = if right.term == Term::Zero {
        (left, right.offset)
    } else if left.term == Term::Zero {
        (right, left.offset)
    } else {
        return None;
    };
    Some((value.term.clone(), constant.checked_sub(value.offset)?))
}

impl Index {
    #[cfg(test)]
    pub(super) fn shares_groups(&self, other: &Self) -> bool {
        self.groups.ptr_eq(&other.groups)
    }

    pub(super) fn insert(&mut self, left: Affine, right: Affine, origins: Origins, at: Location) {
        if let Some((term, constant)) = constant_pair(&left, &right) {
            if term == Term::Zero && constant != 0 {
                return;
            }
            let mut group = self.groups.get(&term).cloned().unwrap_or_default();
            if group.get(&constant).is_none() {
                group.insert_mut(constant, (origins, at));
                self.groups.insert_mut(term, group);
            }
        } else {
            let pair = if left <= right {
                (left, right)
            } else {
                (right, left)
            };
            self.pairs.insert_mut(pair, ());
        }
    }
}

impl Facts {
    fn exclusion_index(&self) -> Option<&Index> {
        let this = self.resolved();
        let extra = this.extra.as_ref()?;
        Some(extra.exclusion_index.get_or_init(|| {
            let mut index = Index::default();
            extra.exclusion_predicates.for_each(&mut |expr, meta| {
                if let Some((left, right, origins)) = normalized_pair(expr, this, meta.location) {
                    index.insert(left, right, origins, meta.location);
                }
            });
            index
        }))
    }
    pub(super) fn exclusion_candidates(&self, value: &Affine) -> Vec<(i128, Location)> {
        let this = self.resolved();
        let Some((value, _)) = this.normalize(value) else {
            return Vec::new();
        };
        let mut candidates = Vec::new();
        if let Some(group) = this
            .exclusion_index()
            .and_then(|index| index.groups.get(&value.term))
        {
            group.for_each(&mut |constant, (_, location)| {
                if let Some(constant) = constant.checked_add(value.offset) {
                    candidates.push((constant, *location));
                }
            });
        }
        candidates
    }
    pub(super) fn canonical_predicate(&self, expr: &PredExpr) -> PredExpr {
        if self.bindings.names.is_empty() {
            return expr.clone();
        }
        expr.map_locals(&mut |id| {
            let (value, _) = self.normalize(&Affine::term(Term::Local(id)))?;
            if value.term == Term::Zero {
                return Some(PredExpr::Int(value.offset));
            }
            let term = term_predicate(&value.term);
            Some(if value.offset == 0 {
                term
            } else {
                PredExpr::Binary(
                    BinaryOperator::Add,
                    Box::new(term),
                    Box::new(PredExpr::Int(value.offset)),
                )
            })
        })
        .unwrap_or_else(|| expr.clone())
    }

    pub fn proves_ne(&self, left: &Affine, right: &Affine) -> bool {
        let this = self.resolved();
        let Some((left, _)) = this.normalize(left) else {
            return false;
        };
        let Some((right, _)) = this.normalize(right) else {
            return false;
        };
        if left.term == right.term {
            return left.offset != right.offset;
        }
        if right.term == Term::Zero && this.excludes(&left, right.offset) {
            return true;
        }
        if left.term == Term::Zero && this.excludes(&right, left.offset) {
            return true;
        }
        let pair = if left <= right {
            (left, right)
        } else {
            (right, left)
        };
        this.exclusion_index()
            .is_some_and(|index| index.pairs.get(&pair).is_some())
    }

    pub(super) fn excludes(&self, value: &Affine, constant: i128) -> bool {
        let this = self.resolved();
        let Some((value, _)) = this.normalize(value) else {
            return false;
        };
        let Some(constant) = constant.checked_sub(value.offset) else {
            return false;
        };
        if value.term == Term::Zero {
            return constant != 0;
        }
        this.exclusion_index()
            .and_then(|index| index.groups.get(&value.term))
            .is_some_and(|group| group.get(&constant).is_some())
    }

    /// 値のコピーに属する除外を、書き換え対象以外の代表へ移す。
    /// 変数名に対する条件を消しても、既に取得した値の条件は失わない。
    pub(super) fn preserve_exclusions(&mut self, removed: &Term) {
        let Some(extra) = &self.extra else { return };
        let root = match removed {
            Term::Local(id) | Term::Dim(id, _) | Term::PathDim(id, ..) | Term::Field(id, _) => *id,
            Term::Zero => return,
        };
        if extra.local_counts.get(&root).is_none() {
            return;
        }
        let mut retained = Vec::new();
        extra.exclusion_predicates.for_each(&mut |expr, meta| {
            let PredExpr::Compare {
                op: ComparisonOperator::NotEqual,
                left,
                right,
                invertible: true,
            } = expr
            else {
                return;
            };
            let Some(left) = predicate_affine(left) else {
                return;
            };
            let Some(right) = predicate_affine(right) else {
                return;
            };
            let (value, constant) = if right.term == Term::Zero {
                (left, right.offset)
            } else if left.term == Term::Zero {
                (right, left.offset)
            } else {
                return;
            };
            if &value.term != removed {
                return;
            }
            let Some((normalized, _)) = self.normalize(&value) else {
                return;
            };
            let Some(constant) = constant.checked_sub(normalized.offset) else {
                return;
            };
            if &normalized.term != removed {
                retained.push((Affine::term(normalized.term), constant, meta.location));
            } else {
                let mut chosen = None;
                self.bindings.names.for_each(&mut |id, binding| {
                    if chosen.is_none()
                        && binding.value.term == *removed
                        && Term::Local(*id) != *removed
                        && let Some(constant) = constant.checked_add(binding.value.offset)
                    {
                        chosen = Some((Affine::term(Term::Local(*id)), constant, meta.location));
                    }
                });
                retained.extend(chosen);
            }
        });
        for (value, constant, location) in retained {
            let expr = PredExpr::compare(
                ComparisonOperator::NotEqual,
                term_predicate(&value.term),
                PredExpr::Int(constant),
                true,
            );
            let extra = Rc::make_mut(
                self.extra
                    .get_or_insert_with(|| Rc::new(ExtraFacts::default())),
            );
            if extra.predicates.get(&expr).is_none() {
                extra.insert_predicate(expr.clone(), Predicate::new(&expr, location));
            }
        }
    }

    pub(super) fn add_exclusion(&mut self, left: &Affine, right: &Affine, location: Location) {
        let (value, constant) = if right.term == Term::Zero {
            (left, right.offset)
        } else if left.term == Term::Zero {
            (right, left.offset)
        } else {
            return;
        };
        let Some(constant) = constant.checked_sub(value.offset) else {
            return;
        };
        self.add_predicate(
            PredExpr::compare(
                ComparisonOperator::NotEqual,
                term_predicate(&value.term),
                PredExpr::Int(constant),
                true,
            ),
            location,
        );
    }

    /// 除外定数が存在するときだけ区間の縮小と推移を計算する。
    /// 各反復で少なくとも一つの端点を除外するため、時間による打ち切りは不要。
    pub(super) fn refined(&self) -> &Facts {
        let this = self.resolved();
        let Some(extra) = &this.extra else {
            return this;
        };
        if extra.exclusions == 0 {
            return this;
        }
        extra.refined.get_or_init(|| {
            let index = this.exclusion_index().unwrap();
            let mut out = extra.refinement_seed.as_deref().unwrap_or(this).clone();
            out.bindings = this.bindings.clone();
            out.extra = None;
            let mut pending = std::collections::BTreeSet::new();
            if extra.refinement_seed.is_some() {
                extra.refinement_dirty.for_each(&mut |term, _| {
                    pending.insert(term.clone());
                });
            } else {
                index.groups.for_each(&mut |term, _| {
                    pending.insert(term.clone());
                });
            }
            while let Some(term) = pending.pop_first() {
                let Some(group) = index.groups.get(&term) else {
                    continue;
                };
                let (lo, hi) = out.normalized_bounds(&term);
                let mut changed = false;
                for (start, lower) in [(lo, true), (hi, false)] {
                    let Some(start) = start else { continue };
                    let mut endpoint = start;
                    let mut source = Origins::Empty;
                    while let Some((origins, _)) = group.get(&endpoint) {
                        if source.is_empty() {
                            let (u, v, bound) = if lower {
                                (Term::Zero, term.clone(), endpoint.checked_neg())
                            } else {
                                (term.clone(), Term::Zero, Some(endpoint))
                            };
                            source = bound
                                .and_then(|b| out.get_edge(&u, &v).filter(|e| e.bound == b))
                                .map(|e| e.origins.clone())
                                .unwrap_or_else(|| {
                                    let a = Affine::constant(endpoint);
                                    let b = Affine::term(term.clone());
                                    if lower {
                                        out.proves_normalized_le(&a, &b)
                                    } else {
                                        out.proves_normalized_le(&b, &a)
                                    }
                                    .unwrap_or_default()
                                });
                        }
                        source = source.merge(origins);
                        let next = if lower {
                            endpoint.checked_add(1)
                        } else {
                            endpoint.checked_sub(1)
                        };
                        let Some(next) = next else {
                            out.add_raw_diff(term.clone(), term.clone(), -1, source.clone());
                            changed = true;
                            break;
                        };
                        endpoint = next;
                    }
                    if endpoint != start {
                        if lower {
                            if let Some(bound) = endpoint.checked_neg() {
                                out.add_raw_diff(Term::Zero, term.clone(), bound, source);
                            }
                        } else {
                            out.add_raw_diff(term.clone(), Term::Zero, endpoint, source);
                        }
                        changed = true;
                    }
                }
                if changed && out.infeasible() {
                    break;
                }
                if changed {
                    // Zeroは全区間に共通する基準であり、他項への依存ではない。
                    // 変化した項につながる成分だけ再検査し、独立した除外集合を走査しない。
                    let mut visited = std::collections::BTreeSet::from([term.clone()]);
                    let mut work = vec![term];
                    while let Some(from) = work.pop() {
                        let mut visit = |to: &Term| {
                            if *to != Term::Zero && visited.insert(to.clone()) {
                                if index.groups.get(to).is_some() {
                                    pending.insert(to.clone());
                                }
                                work.push(to.clone());
                            }
                        };
                        out.edges
                            .for_each_matching(&mut |(u, _)| u.cmp(&from), &mut |(_, v), _| {
                                visit(v)
                            });
                        out.reverse_edges
                            .for_each_matching(&mut |(v, _)| v.cmp(&from), &mut |(_, u), _| {
                                visit(u)
                            });
                    }
                }
            }
            Rc::new(out)
        })
    }
}
