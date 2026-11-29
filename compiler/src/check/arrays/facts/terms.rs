//! 差分制約グラフの頂点・アフィン式・根拠位置群。

use crate::ast::Location;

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
}

/// 項 + 定数オフセット（`term + offset`）。
#[derive(Clone, PartialEq, Eq, Debug)]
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

/// 制約の根拠となった条件のソース位置群。0〜1 件ではヒープ確保を避ける。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(in crate::check) enum Origins {
    #[default]
    Empty,
    One(Location),
    Many(Vec<Location>),
}

impl Origins {
    pub fn from_vec(mut v: Vec<Location>) -> Self {
        v.sort_by_key(|l| (l.line, l.column));
        v.dedup();
        match v.len() {
            0 => Self::Empty,
            1 => Self::One(v[0]),
            _ => Self::Many(v),
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    pub fn to_vec(&self) -> Vec<Location> {
        match self {
            Self::Empty => Vec::new(),
            Self::One(l) => vec![*l],
            Self::Many(v) => v.clone(),
        }
    }

    pub(super) fn merge(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Empty, b) => b.clone(),
            (a, Self::Empty) => a.clone(),
            (Self::One(a), Self::One(b)) if a == b => Self::One(*a),
            (Self::One(a), Self::One(b)) => {
                if (a.line, a.column) <= (b.line, b.column) {
                    Self::Many(vec![*a, *b])
                } else {
                    Self::Many(vec![*b, *a])
                }
            }
            _ => {
                let mut out = self.to_vec();
                out.extend(other.to_vec());
                Self::from_vec(out)
            }
        }
    }
}
