//! 差分制約グラフの頂点・アフィン式・根拠位置群。

use crate::ast::Location;
use std::rc::Rc;

/// 差分制約グラフの頂点。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(in crate::check) enum Term {
    /// 定数 0。
    Zero,
    /// ローカルの整数束縛（fix / var / 仮引数 / ループ変数）。
    Local(usize),
    /// 配列の寸法（fix 配列・仮引数・寸法名・別名で共有する由来 (source_id, axis)）。
    Dim(usize, usize),
    /// var 配列（fields が空）または構造体フィールド経路の配列寸法 (root_local_id, field_indices, axis)。
    PathDim(usize, Vec<usize>, usize),
    /// 構造体のフィールドの整数値の経路 (root_local_id, steps)。`steps` はフィールドの添字と、
    /// 参照をたどる段の [`DEREF`] からなる。[`DEREF`] を含む経路は共有先経路とする（[facts.model]）。
    Field(usize, Vec<usize>),
}

/// [`Term::Field`] の経路で、参照をたどる段を表す値。
pub(in crate::check) const DEREF: usize = usize::MAX;

impl Term {
    /// 参照の先をたどる共有先経路か（[facts.model]）。
    pub fn is_shared_field(&self) -> bool {
        matches!(self, Self::Field(_, steps) if steps.contains(&DEREF))
    }
}

/// 項 + 定数オフセット（`term + offset`）。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(in crate::check) struct Affine {
    pub term: Term,
    pub offset: i128,
}

impl Affine {
    pub fn constant(value: i128) -> Self {
        Self {
            term: Term::Zero,
            offset: value,
        }
    }

    pub fn term(term: Term) -> Self {
        Self { term, offset: 0 }
    }

    pub fn shifted(self, delta: i128) -> Option<Self> {
        Some(Self {
            term: self.term,
            offset: self.offset.checked_add(delta)?,
        })
    }
}

/// 制約の根拠位置群。和の節点を共有して O(1) で結合し、診断の取得時にだけ整列・重複排除する。
#[derive(Clone, Debug, Default)]
pub(in crate::check) enum Origins {
    #[default]
    Empty,
    One(Location),
    Many(Rc<(Origins, Origins)>),
}

impl Origins {
    pub fn from_vec(mut v: Vec<Location>) -> Self {
        v.sort_by_key(|l| (l.line, l.column));
        v.dedup();
        match v.len() {
            0 => Self::Empty,
            1 => Self::One(v[0]),
            _ => {
                let right = v.split_off(v.len() / 2);
                Self::Many(Rc::new((Self::from_vec(v), Self::from_vec(right))))
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    pub fn to_vec(&self) -> Vec<Location> {
        let mut out = Vec::new();
        let mut pending = vec![self];
        let mut seen = std::collections::HashSet::new();
        while let Some(node) = pending.pop() {
            match node {
                Self::Empty => {}
                Self::One(location) => out.push(*location),
                Self::Many(pair) if seen.insert(Rc::as_ptr(pair)) => {
                    pending.push(&pair.0);
                    pending.push(&pair.1);
                }
                Self::Many(_) => {}
            }
        }
        out.sort_by_key(|l| (l.line, l.column));
        out.dedup();
        out
    }

    pub(super) fn merge(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Empty, b) => b.clone(),
            (a, Self::Empty) => a.clone(),
            (Self::One(a), Self::One(b)) if a == b => Self::One(*a),
            (Self::Many(a), Self::Many(b)) if Rc::ptr_eq(a, b) => self.clone(),
            _ => Self::Many(Rc::new((self.clone(), other.clone()))),
        }
    }
}

// 合流の差分検出では共有した由来を同一とみなし、別の木は保守的に差分として扱う。
impl PartialEq for Origins {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::One(a), Self::One(b)) => a == b,
            (Self::Many(a), Self::Many(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl Eq for Origins {}
