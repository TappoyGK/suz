//! 通常束縛の永続木と、評価中だけ生きる取得値の小さな索引を分離する。
//! 取得値の追加・削除で数千の通常束縛を含む木の経路を複製しない。
use super::{Term, pmap::PMap};
use std::{cmp::Ordering, collections::BTreeSet};

pub(super) trait AliasKey: Ord + Clone {
    fn temporary(&self) -> bool;
}
impl AliasKey for usize {
    fn temporary(&self) -> bool {
        *self > usize::MAX / 2
    }
}
impl AliasKey for (Term, usize) {
    fn temporary(&self) -> bool {
        self.1.temporary()
    }
}

#[derive(Clone, Debug)]
pub(super) struct AliasMap<K, V> {
    stable: PMap<K, V>,
    temporary: PMap<K, V>,
}
impl<K, V> Default for AliasMap<K, V> {
    fn default() -> Self {
        Self {
            stable: PMap::default(),
            temporary: PMap::default(),
        }
    }
}
impl<K: AliasKey, V: Clone> AliasMap<K, V> {
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        if key.temporary() {
            self.temporary.get(key)
        } else {
            self.stable.get(key)
        }
    }
    pub(super) fn insert(&mut self, key: K, value: V) {
        if key.temporary() {
            self.temporary.insert_mut(key, value);
        } else {
            self.stable.insert_mut(key, value);
        }
    }
    pub(super) fn remove(&mut self, key: &K) {
        if key.temporary() {
            self.temporary.remove_mut(key);
        } else {
            self.stable.remove_mut(key);
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        self.stable.is_empty() && self.temporary.is_empty()
    }
    pub(super) fn ptr_eq(&self, other: &Self) -> bool {
        self.stable.ptr_eq(&other.stable) && self.temporary.ptr_eq(&other.temporary)
    }
    pub(super) fn for_each(&self, f: &mut impl FnMut(&K, &V)) {
        self.stable.for_each(f);
        self.temporary.for_each(f);
    }
    pub(super) fn for_each_matching(
        &self,
        compare: &mut impl FnMut(&K) -> Ordering,
        f: &mut impl FnMut(&K, &V),
    ) {
        self.stable.for_each_matching(compare, f);
        self.temporary.for_each_matching(compare, f);
    }
}
impl<K: AliasKey, V: Clone + PartialEq> AliasMap<K, V> {
    pub(super) fn diff_keys(&self, other: &Self, out: &mut BTreeSet<K>) {
        self.stable.diff_keys(&other.stable, out);
        self.temporary.diff_keys(&other.temporary, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acquired_values_share_stable_bindings_and_isolate_branches() {
        let mut values = AliasMap::default();
        for id in 0..4000 {
            values.insert(id, id);
        }
        let initial = values.clone();
        values.insert(usize::MAX - 1, 7);
        assert!(values.stable.ptr_eq(&initial.stable));
        let branch = values.clone();
        values.insert(usize::MAX - 1, 9);
        assert_eq!(branch.get(&(usize::MAX - 1)), Some(&7));
        let mut changed = BTreeSet::new();
        values.diff_keys(&branch, &mut changed);
        assert_eq!(changed, BTreeSet::from([usize::MAX - 1]));
        values.remove(&(usize::MAX - 1));
        assert!(values.stable.ptr_eq(&initial.stable));
        changed.clear();
        values.diff_keys(&initial, &mut changed);
        assert!(changed.is_empty());
    }
}
