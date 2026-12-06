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
    }
}

fn predicate_affine(expr: &PredExpr) -> Option<Affine> {
    match expr {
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

impl Facts {
    pub(super) fn exclusion_candidates(&self, value: &Affine) -> Vec<(i128, Location)> {
        let this = self.resolved();
        let Some((value, _)) = this.normalize(value) else {
            return Vec::new();
        };
        let mut candidates = Vec::new();
        if let Some(extra) = &this.extra {
            extra.predicates.for_each(&mut |expr, meta| {
                let PredExpr::Compare {
                    op: ComparisonOperator::NotEqual,
                    left,
                    right,
                    invertible: true,
                } = expr
                else {
                    return;
                };
                let Some((left, _)) = predicate_affine(left).and_then(|a| this.normalize(&a))
                else {
                    return;
                };
                let Some((right, _)) = predicate_affine(right).and_then(|a| this.normalize(&a))
                else {
                    return;
                };
                let (excluded, constant) = if right.term == Term::Zero {
                    (left, right.offset)
                } else if left.term == Term::Zero {
                    (right, left.offset)
                } else {
                    return;
                };
                if excluded.term == value.term
                    && let Some(constant) = constant
                        .checked_sub(excluded.offset)
                        .and_then(|c| c.checked_add(value.offset))
                {
                    candidates.push((constant, meta.location));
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
        let Some(extra) = &this.extra else {
            return false;
        };
        let mut found = false;
        extra.predicates.for_each(&mut |expr, _| {
            let PredExpr::Compare {
                op: ComparisonOperator::NotEqual,
                left: a,
                right: b,
                invertible: true,
            } = expr
            else {
                return;
            };
            let Some((a, _)) = predicate_affine(a).and_then(|a| this.normalize(&a)) else {
                return;
            };
            let Some((b, _)) = predicate_affine(b).and_then(|b| this.normalize(&b)) else {
                return;
            };
            found |= (a == left && b == right) || (a == right && b == left);
        });
        found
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
        let Some(extra) = &this.extra else {
            return false;
        };
        let mut found = false;
        extra.predicates.for_each(&mut |expr, _| {
            let PredExpr::Compare {
                op: ComparisonOperator::NotEqual,
                left,
                right,
                invertible: true,
            } = expr
            else {
                return;
            };
            let Some(left) = predicate_affine(left)
                .and_then(|a| this.normalize(&a))
                .map(|p| p.0)
            else {
                return;
            };
            let Some(right) = predicate_affine(right)
                .and_then(|a| this.normalize(&a))
                .map(|p| p.0)
            else {
                return;
            };
            let (term, offset) = if right.term == Term::Zero {
                (left.term, right.offset.checked_sub(left.offset))
            } else if left.term == Term::Zero {
                (right.term, left.offset.checked_sub(right.offset))
            } else {
                return;
            };
            found |= term == value.term && offset == Some(constant);
        });
        found
    }

    /// 値のコピーに属する除外を、書き換え対象以外の代表へ移す。
    /// 変数名に対する条件を消しても、既に取得した値の条件は失わない。
    pub(super) fn preserve_exclusions(&mut self, removed: &Term) {
        let Some(extra) = &self.extra else { return };
        let mut retained = Vec::new();
        extra.predicates.for_each(&mut |expr, meta| {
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
            let mut exclusions = Vec::new();
            extra.predicates.for_each(&mut |expr, meta| {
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
                let Some((left, lo)) = this.normalize(&left) else {
                    return;
                };
                let Some((right, ro)) = this.normalize(&right) else {
                    return;
                };
                let (value, constant) = if right.term == Term::Zero {
                    (left, right.offset)
                } else if left.term == Term::Zero {
                    (right, left.offset)
                } else {
                    return;
                };
                if let Some(constant) = constant.checked_sub(value.offset)
                    && (value.term != Term::Zero || constant == 0)
                {
                    exclusions.push((
                        value.term,
                        constant,
                        lo.merge(&ro).merge(&Origins::One(meta.location)),
                    ));
                }
            });
            let mut out = this.clone();
            // キャッシュから元のキャッシュ自身へ参照を作らない。
            out.extra = None;
            loop {
                let previous = out.edges.clone();
                for (term, constant, origins) in &exclusions {
                    let (lo, hi) = out.normalized_bounds(term);
                    if lo == Some(*constant)
                        && let Some(next) = constant.checked_add(1)
                        && let Some(bound) = next.checked_neg()
                    {
                        let mut source = origins.clone();
                        if let Some(proof) = out.proves_normalized_le(
                            &Affine::constant(*constant),
                            &Affine::term(term.clone()),
                        ) {
                            source = source.merge(&Origins::from_vec(proof));
                        }
                        out.add_raw_diff(Term::Zero, term.clone(), bound, source);
                    }
                    if hi == Some(*constant)
                        && let Some(bound) = constant.checked_sub(1)
                    {
                        let mut source = origins.clone();
                        if let Some(proof) = out.proves_normalized_le(
                            &Affine::term(term.clone()),
                            &Affine::constant(*constant),
                        ) {
                            source = source.merge(&Origins::from_vec(proof));
                        }
                        out.add_raw_diff(term.clone(), Term::Zero, bound, source);
                    }
                }
                if out.edges.ptr_eq(&previous) || out.infeasible() {
                    break;
                }
            }
            Box::new(out)
        })
    }
}
