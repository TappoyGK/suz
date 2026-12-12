//! 一般の bool 条件を正規化して保持するための述語表現と依存情報。

use crate::ast::{BinaryOperator, ComparisonOperator, Location, Type};

/// 一般の bool 条件を正規化して保持するための式表現。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(in crate::check) enum PredExpr {
    Bool(bool),
    Int(i128),
    FloatBits(u64),
    Char(u32),
    Symbol(String),
    /// C固有整数型のリテラル。値は対象環境で決まるので整数として計算せず、
    /// 同じ型・同じ綴りの値どうしだけを同じ項とする（[ffi.literal-range]）。
    CInt(Type, String),
    Nil,
    Local(usize),
    Field(Box<PredExpr>, usize),
    Deref(Box<PredExpr>),
    Len(Box<PredExpr>, usize),
    Index(Box<PredExpr>, Vec<PredExpr>),
    Not(Box<PredExpr>),
    Neg(Box<PredExpr>),
    Binary(BinaryOperator, Box<PredExpr>, Box<PredExpr>),
    /// 正規化済み比較。`invertible` が真（整数比較）のときのみ `not` で逆向きの比較へ反転できる。
    Compare {
        op: ComparisonOperator,
        left: Box<PredExpr>,
        right: Box<PredExpr>,
        invertible: bool,
    },
    And(Box<PredExpr>, Box<PredExpr>),
    Or(Box<PredExpr>, Box<PredExpr>),
    Cast(Box<PredExpr>, Type),
    /// `disjoint(a, b)`。対称なので小さい方を左に置く（[array.disjoint-proof]）。
    Disjoint(Box<PredExpr>, Box<PredExpr>),
}

impl PredExpr {
    pub fn disjoint(left: PredExpr, right: PredExpr) -> Self {
        if left <= right {
            Self::Disjoint(Box::new(left), Box::new(right))
        } else {
            Self::Disjoint(Box::new(right), Box::new(left))
        }
    }
    pub fn compare(
        op: ComparisonOperator,
        left: PredExpr,
        right: PredExpr,
        invertible: bool,
    ) -> Self {
        match op {
            ComparisonOperator::Greater => Self::Compare {
                op: ComparisonOperator::Less,
                left: Box::new(right),
                right: Box::new(left),
                invertible,
            },
            ComparisonOperator::GreaterEqual => Self::Compare {
                op: ComparisonOperator::LessEqual,
                left: Box::new(right),
                right: Box::new(left),
                invertible,
            },
            ComparisonOperator::Equal | ComparisonOperator::NotEqual => {
                if left <= right {
                    Self::Compare {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                        invertible,
                    }
                } else {
                    Self::Compare {
                        op,
                        left: Box::new(right),
                        right: Box::new(left),
                        invertible,
                    }
                }
            }
            ComparisonOperator::Less | ComparisonOperator::LessEqual => Self::Compare {
                op,
                left: Box::new(left),
                right: Box::new(right),
                invertible,
            },
        }
    }

    pub fn negate(self) -> Self {
        match self {
            Self::Bool(b) => Self::Bool(!b),
            Self::Not(inner) => *inner,
            Self::Compare {
                op,
                left,
                right,
                invertible: true,
            } => {
                let inv = match op {
                    ComparisonOperator::Less => ComparisonOperator::GreaterEqual,
                    ComparisonOperator::LessEqual => ComparisonOperator::Greater,
                    ComparisonOperator::Greater => ComparisonOperator::LessEqual,
                    ComparisonOperator::GreaterEqual => ComparisonOperator::Less,
                    ComparisonOperator::Equal => ComparisonOperator::NotEqual,
                    ComparisonOperator::NotEqual => ComparisonOperator::Equal,
                };
                Self::compare(inv, *left, *right, true)
            }
            other => Self::Not(Box::new(other)),
        }
    }

    pub fn collect_deps(&self, locals: &mut Vec<usize>, shared: &mut bool) {
        match self {
            Self::Bool(_)
            | Self::Int(_)
            | Self::FloatBits(_)
            | Self::Char(_)
            | Self::Symbol(_)
            | Self::CInt(..)
            | Self::Nil => {}
            Self::Local(id) => {
                if !locals.contains(id) {
                    locals.push(*id);
                }
            }
            Self::Field(target, _)
            | Self::Not(target)
            | Self::Neg(target)
            | Self::Cast(target, _) => {
                target.collect_deps(locals, shared);
            }
            Self::Len(target, _) => {
                // 配列参照の len は配列要素の内容には依存しない（ポインタ経由で配列参照自体を読む場合のみ shared）。
                target.collect_deps(locals, shared);
            }
            Self::Deref(target) => {
                *shared = true;
                target.collect_deps(locals, shared);
            }
            Self::Index(target, indices) => {
                *shared = true;
                target.collect_deps(locals, shared);
                for idx in indices {
                    idx.collect_deps(locals, shared);
                }
            }
            Self::Binary(_, l, r) | Self::And(l, r) | Self::Or(l, r) => {
                l.collect_deps(locals, shared);
                r.collect_deps(locals, shared);
            }
            Self::Compare { left, right, .. } => {
                left.collect_deps(locals, shared);
                right.collect_deps(locals, shared);
            }
            Self::Disjoint(left, right) => {
                // 保存場所（フィールド）から読み直す配列は、その保存場所の更新や
                // 更新しうる呼び出しで変わるため、共有の事実として扱う（[array.disjoint-proof]）。
                *shared |= left.reads_storage() || right.reads_storage();
                left.collect_deps(locals, shared);
                right.collect_deps(locals, shared);
            }
        }
    }

    fn reads_storage(&self) -> bool {
        match self {
            Self::Field(..) | Self::Deref(_) | Self::Index(..) => true,
            Self::Cast(target, _) => target.reads_storage(),
            _ => false,
        }
    }

    pub fn map_locals(&self, f: &mut impl FnMut(usize) -> Option<PredExpr>) -> Option<PredExpr> {
        Some(match self {
            Self::Bool(b) => Self::Bool(*b),
            Self::Int(n) => Self::Int(*n),
            Self::FloatBits(b) => Self::FloatBits(*b),
            Self::Char(c) => Self::Char(*c),
            Self::Symbol(s) => Self::Symbol(s.clone()),
            Self::CInt(ty, value) => Self::CInt(*ty, value.clone()),
            Self::Nil => Self::Nil,
            Self::Local(id) => f(*id)?,
            Self::Field(t, idx) => Self::Field(Box::new(t.map_locals(f)?), *idx),
            Self::Deref(t) => Self::Deref(Box::new(t.map_locals(f)?)),
            Self::Len(t, dim) => Self::Len(Box::new(t.map_locals(f)?), *dim),
            Self::Index(t, indices) => {
                let t = Box::new(t.map_locals(f)?);
                let mut out = Vec::with_capacity(indices.len());
                for idx in indices {
                    out.push(idx.map_locals(f)?);
                }
                Self::Index(t, out)
            }
            Self::Not(t) => t.map_locals(f)?.negate(),
            Self::Neg(t) => Self::Neg(Box::new(t.map_locals(f)?)),
            Self::Binary(op, l, r) => {
                Self::Binary(*op, Box::new(l.map_locals(f)?), Box::new(r.map_locals(f)?))
            }
            Self::Compare {
                op,
                left,
                right,
                invertible,
            } => Self::compare(*op, left.map_locals(f)?, right.map_locals(f)?, *invertible),
            Self::And(l, r) => Self::And(Box::new(l.map_locals(f)?), Box::new(r.map_locals(f)?)),
            Self::Or(l, r) => Self::Or(Box::new(l.map_locals(f)?), Box::new(r.map_locals(f)?)),
            Self::Cast(t, ty) => Self::Cast(Box::new(t.map_locals(f)?), *ty),
            Self::Disjoint(l, r) => Self::disjoint(l.map_locals(f)?, r.map_locals(f)?),
        })
    }
}

/// 判定済みの一般 bool 条件。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::check) struct Predicate {
    pub locals: Vec<usize>,
    pub depends_on_shared: bool,
    pub location: Location,
}

impl Predicate {
    pub fn new(expr: &PredExpr, location: Location) -> Self {
        let mut locals = Vec::new();
        let mut depends_on_shared = false;
        expr.collect_deps(&mut locals, &mut depends_on_shared);
        Self {
            locals,
            depends_on_shared,
            location,
        }
    }
}
