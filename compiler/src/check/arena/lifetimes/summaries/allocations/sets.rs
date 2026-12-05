//! 元の確保IDの集合を共有する圧縮二分木。経路の履歴とは独立に同じ集合を共有する。
use super::*;
use std::collections::HashMap;

#[derive(Debug)]
pub(super) struct Members {
    pub first: Object,
    key: u128,
    level: u32,
    children: Option<(Rc<Members>, Rc<Members>)>,
}

/// 解析1回の間だけ集合を正規化する。ハッシュは索引だけで、同一性はキーの完全一致で決める。
#[derive(Default)]
pub(in crate::check::arena::lifetimes::summaries) struct Context {
    members: HashMap<(u32, u128, usize, usize), Rc<Members>>,
}

impl Context {
    pub(super) fn single(&mut self, object: Object, trace: Option<accumulation::Trace>) -> Group {
        let Object::Allocation(function, node) = object else {
            unreachable!()
        };
        let key = ((function as u128) << 64) | node as u128;
        let members = self
            .members
            .entry((0, key, 0, 0))
            .or_insert_with(|| {
                Rc::new(Members {
                    first: object,
                    key,
                    level: 0,
                    children: None,
                })
            })
            .clone();
        let chosen = trace.clone().map(|trace| (object, trace));
        Group(Rc::new(GroupData {
            members,
            first_trace: chosen.clone(),
            minimum: chosen,
            node: GroupNode::Single,
            children: Default::default(),
        }))
    }

    fn branch(&mut self, left: Option<Group>, right: Option<Group>) -> Option<Group> {
        let (left, right) = match (left, right) {
            (Some(left), Some(right)) => (left, right),
            (left, right) => return left.or(right),
        };
        let a = &left.0.members;
        let b = &right.0.members;
        let level = 128 - (a.key ^ b.key).leading_zeros();
        debug_assert!(level > a.level && level > b.level);
        let key = (level, 0, Rc::as_ptr(a) as usize, Rc::as_ptr(b) as usize);
        let members = self
            .members
            .entry(key)
            .or_insert_with(|| {
                Rc::new(Members {
                    first: a.first,
                    key: a.key,
                    level,
                    children: Some((a.clone(), b.clone())),
                })
            })
            .clone();
        let first_trace = left
            .0
            .first_trace
            .clone()
            .or_else(|| right.0.first_trace.clone());
        let minimum = [left.0.minimum.as_ref(), right.0.minimum.as_ref()]
            .into_iter()
            .flatten()
            .min_by_key(|(object, trace)| (trace.origin(), *object))
            .cloned();
        Some(Group(Rc::new(GroupData {
            members,
            first_trace,
            minimum,
            node: GroupNode::Branch(left, right),
            children: Default::default(),
        })))
    }

    /// 重複した元IDの診断は、要約の実体表と同じく後の値を採用する。
    pub(super) fn union(&mut self, left: Group, right: Group) -> Group {
        work();
        let a = &left.0.members;
        let b = &right.0.members;
        if Rc::ptr_eq(a, b) || (a.level == 0 && b.level == 0 && a.key == b.key) {
            return right;
        }
        let level = a
            .level
            .max(b.level)
            .max(128 - (a.key ^ b.key).leading_zeros());
        let (al, ar) = left.at_level(level);
        let (bl, br) = right.at_level(level);
        let mut merge = |a, b| match (a, b) {
            (Some(a), Some(b)) => Some(self.union(a, b)),
            (a, b) => a.or(b),
        };
        let l = merge(al, bl);
        let r = merge(ar, br);
        self.branch(l, r).unwrap()
    }

    /// 共通部分または差を取り、左側の診断履歴を保つ。共有した部分木は走査しない。
    pub(super) fn select(
        &mut self,
        left: &Group,
        right: &Rc<Members>,
        intersection: bool,
    ) -> Option<Group> {
        work();
        let a = &left.0.members;
        if Rc::ptr_eq(a, right) || (a.level == 0 && right.level == 0 && a.key == right.key) {
            return intersection.then(|| left.clone());
        }
        let differing = 128 - (a.key ^ right.key).leading_zeros();
        if differing > a.level.max(right.level) {
            return (!intersection).then(|| left.clone());
        }
        if a.level >= right.level {
            let (al, ar) = left.parts();
            let (bl, br) = right.at_level(a.level);
            let mut select = |a: &Group, b: Option<&Rc<Members>>| match b {
                Some(b) => self.select(a, b, intersection),
                None => (!intersection).then(|| a.clone()),
            };
            let l = select(al, bl);
            let r = select(ar, br);
            self.branch(l, r)
        } else {
            let (bl, br) = right.children.as_ref().unwrap();
            self.select(
                left,
                if a.key & (1 << (right.level - 1)) == 0 {
                    bl
                } else {
                    br
                },
                intersection,
            )
        }
    }
}

impl Members {
    pub(super) fn is_single(&self) -> bool {
        self.level == 0
    }

    fn at_level(self: &Rc<Self>, level: u32) -> (Option<&Rc<Self>>, Option<&Rc<Self>>) {
        if self.level == level {
            let (left, right) = self.children.as_ref().unwrap();
            (Some(left), Some(right))
        } else if self.key & (1 << (level - 1)) == 0 {
            (Some(self), None)
        } else {
            (None, Some(self))
        }
    }
}

impl Group {
    fn at_level(&self, level: u32) -> (Option<Self>, Option<Self>) {
        if self.0.members.level == level {
            let (left, right) = self.parts();
            (Some(left.clone()), Some(right.clone()))
        } else if self.0.members.key & (1 << (level - 1)) == 0 {
            (Some(self.clone()), None)
        } else {
            (None, Some(self.clone()))
        }
    }
}

fn work() {
    #[cfg(test)]
    tests::SET_VISITS.set(tests::SET_VISITS.get() + 1);
}
