//! O(1) 複製・O(log n) 挿入・検索と O(n) 整列構築を提供する永続 AVL 木。

use std::rc::Rc;

#[derive(Clone, Debug)]
struct PMapNode<K, V> {
    key: K,
    val: V,
    height: u8,
    left: Option<Rc<PMapNode<K, V>>>,
    right: Option<Rc<PMapNode<K, V>>>,
}

#[derive(Clone, Debug)]
pub(super) struct PMap<K, V> {
    root: Option<Rc<PMapNode<K, V>>>,
}

impl<K, V> Default for PMap<K, V> {
    fn default() -> Self {
        Self { root: None }
    }
}

impl<K: Ord + Clone, V: Clone> PMap<K, V> {
    pub(super) fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    pub(super) fn ptr_eq(&self, other: &Self) -> bool {
        match (&self.root, &other.root) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.get_by(|node_key| key.cmp(node_key))
    }

    pub(super) fn get_by(&self, mut cmp: impl FnMut(&K) -> std::cmp::Ordering) -> Option<&V> {
        let mut cur = self.root.as_deref();
        while let Some(node) = cur {
            match cmp(&node.key) {
                std::cmp::Ordering::Less => cur = node.left.as_deref(),
                std::cmp::Ordering::Greater => cur = node.right.as_deref(),
                std::cmp::Ordering::Equal => return Some(&node.val),
            }
        }
        None
    }

    pub(super) fn from_sorted(entries: Vec<(K, V)>) -> Self {
        fn build<K: Ord + Clone, V: Clone>(
            iter: &mut std::vec::IntoIter<(K, V)>,
            len: usize,
        ) -> Option<Rc<PMapNode<K, V>>> {
            if len == 0 {
                return None;
            }
            let left_len = len / 2;
            let left = build(iter, left_len);
            let (key, val) = iter.next().unwrap();
            let right = build(iter, len - left_len - 1);
            Some(PMap::make_node(key, val, left, right))
        }
        let len = entries.len();
        let mut iter = entries.into_iter();
        Self {
            root: build(&mut iter, len),
        }
    }

    pub(super) fn insert(&self, key: K, val: V) -> Self {
        Self {
            root: Some(Self::insert_node(self.root.as_ref(), key, val)),
        }
    }

    /// 共有している経路だけ複製し、単独所有の節は再利用して挿入する。
    /// 分岐環境の O(1) 複製を保ち、直列の束縛追加では木の再確保を避ける。
    pub(super) fn insert_mut(&mut self, key: K, val: V) {
        Self::insert_mut_node(&mut self.root, key, val);
    }

    fn insert_mut_node(root: &mut Option<Rc<PMapNode<K, V>>>, key: K, val: V) {
        let Some(node) = root else {
            *root = Some(Self::make_node(key, val, None, None));
            return;
        };
        let node = Rc::make_mut(node);
        match key.cmp(&node.key) {
            std::cmp::Ordering::Less => Self::insert_mut_node(&mut node.left, key, val),
            std::cmp::Ordering::Greater => Self::insert_mut_node(&mut node.right, key, val),
            std::cmp::Ordering::Equal => {
                node.val = val;
                return;
            }
        }
        Self::balance_mut(root);
    }

    fn balance_mut(root: &mut Option<Rc<PMapNode<K, V>>>) {
        let Some(node) = root else { return };
        let node = Rc::make_mut(node);
        Self::update_height(node);
        let balance =
            Self::node_height(node.left.as_ref()) - Self::node_height(node.right.as_ref());
        if balance > 1 {
            let left = node.left.as_ref().unwrap();
            if Self::node_height(left.left.as_ref()) < Self::node_height(left.right.as_ref()) {
                Self::rotate_mut(&mut node.left, true);
            }
            Self::rotate_mut(root, false);
        } else if balance < -1 {
            let right = node.right.as_ref().unwrap();
            if Self::node_height(right.right.as_ref()) < Self::node_height(right.left.as_ref()) {
                Self::rotate_mut(&mut node.right, false);
            }
            Self::rotate_mut(root, true);
        }
    }

    fn update_height(node: &mut PMapNode<K, V>) {
        node.height = (1 + Self::node_height(node.left.as_ref())
            .max(Self::node_height(node.right.as_ref()))) as u8;
    }

    fn rotate_mut(root: &mut Option<Rc<PMapNode<K, V>>>, left: bool) {
        let mut old = root.take().unwrap();
        let node = Rc::make_mut(&mut old);
        let mut next = if left {
            node.right.take()
        } else {
            node.left.take()
        }
        .unwrap();
        let promoted = Rc::make_mut(&mut next);
        if left {
            node.right = promoted.left.take();
        } else {
            node.left = promoted.right.take();
        }
        Self::update_height(node);
        if left {
            promoted.left = Some(old);
        } else {
            promoted.right = Some(old);
        }
        Self::update_height(promoted);
        *root = Some(next);
    }

    pub(super) fn remove(&self, key: &K) -> Self {
        Self {
            root: Self::remove_node(self.root.as_ref(), key),
        }
    }

    /// 使い終わった取得値を消す際も、共有していない経路の節を再利用する。
    pub(super) fn remove_mut(&mut self, key: &K) {
        Self::remove_mut_node(&mut self.root, key);
    }

    fn remove_mut_node(root: &mut Option<Rc<PMapNode<K, V>>>, key: &K) {
        let Some(node) = root else { return };
        let node = Rc::make_mut(node);
        match key.cmp(&node.key) {
            std::cmp::Ordering::Less => Self::remove_mut_node(&mut node.left, key),
            std::cmp::Ordering::Greater => Self::remove_mut_node(&mut node.right, key),
            std::cmp::Ordering::Equal => {
                if node.left.is_none() {
                    *root = node.right.take();
                    return;
                }
                if node.right.is_none() {
                    *root = node.left.take();
                    return;
                }
                (node.key, node.val) = Self::take_min_mut(&mut node.right);
            }
        }
        Self::balance_mut(root);
    }

    fn take_min_mut(root: &mut Option<Rc<PMapNode<K, V>>>) -> (K, V) {
        if root.as_ref().unwrap().left.is_none() {
            let node = Rc::unwrap_or_clone(root.take().unwrap());
            *root = node.right;
            return (node.key, node.val);
        }
        let result = Self::take_min_mut(&mut Rc::make_mut(root.as_mut().unwrap()).left);
        Self::balance_mut(root);
        result
    }

    fn remove_min(node: &Rc<PMapNode<K, V>>) -> (K, V, Option<Rc<PMapNode<K, V>>>) {
        if let Some(left) = node.left.as_ref() {
            let (k, v, new_l) = Self::remove_min(left);
            (
                k,
                v,
                Some(Self::balance(
                    node.key.clone(),
                    node.val.clone(),
                    new_l,
                    node.right.clone(),
                )),
            )
        } else {
            (node.key.clone(), node.val.clone(), node.right.clone())
        }
    }

    fn remove_node(node: Option<&Rc<PMapNode<K, V>>>, key: &K) -> Option<Rc<PMapNode<K, V>>> {
        let n = node?;
        match key.cmp(&n.key) {
            std::cmp::Ordering::Less => {
                let new_l = Self::remove_node(n.left.as_ref(), key);
                Some(Self::balance(
                    n.key.clone(),
                    n.val.clone(),
                    new_l,
                    n.right.clone(),
                ))
            }
            std::cmp::Ordering::Greater => {
                let new_r = Self::remove_node(n.right.as_ref(), key);
                Some(Self::balance(
                    n.key.clone(),
                    n.val.clone(),
                    n.left.clone(),
                    new_r,
                ))
            }
            std::cmp::Ordering::Equal => match (n.left.as_ref(), n.right.as_ref()) {
                (None, r) => r.cloned(),
                (l, None) => l.cloned(),
                (Some(_), Some(r)) => {
                    let (k, v, new_r) = Self::remove_min(r);
                    Some(Self::balance(k, v, n.left.clone(), new_r))
                }
            },
        }
    }

    fn node_height(node: Option<&Rc<PMapNode<K, V>>>) -> i32 {
        node.map_or(0, |n| i32::from(n.height))
    }

    fn make_node(
        key: K,
        val: V,
        left: Option<Rc<PMapNode<K, V>>>,
        right: Option<Rc<PMapNode<K, V>>>,
    ) -> Rc<PMapNode<K, V>> {
        let hl = Self::node_height(left.as_ref());
        let hr = Self::node_height(right.as_ref());
        let height = (hl.max(hr) + 1) as u8;
        Rc::new(PMapNode {
            key,
            val,
            height,
            left,
            right,
        })
    }

    fn balance(
        key: K,
        val: V,
        left: Option<Rc<PMapNode<K, V>>>,
        right: Option<Rc<PMapNode<K, V>>>,
    ) -> Rc<PMapNode<K, V>> {
        let bf = Self::node_height(left.as_ref()) - Self::node_height(right.as_ref());
        if bf > 1 {
            let l = left.expect("left child exists when bf > 1");
            if Self::node_height(l.left.as_ref()) >= Self::node_height(l.right.as_ref()) {
                let new_r = Self::make_node(key, val, l.right.clone(), right);
                Self::make_node(l.key.clone(), l.val.clone(), l.left.clone(), Some(new_r))
            } else {
                let lr = l.right.as_ref().expect("left-right child exists");
                let new_l = Self::make_node(
                    l.key.clone(),
                    l.val.clone(),
                    l.left.clone(),
                    lr.left.clone(),
                );
                let new_r = Self::make_node(key, val, lr.right.clone(), right);
                Self::make_node(lr.key.clone(), lr.val.clone(), Some(new_l), Some(new_r))
            }
        } else if bf < -1 {
            let r = right.expect("right child exists when bf < -1");
            if Self::node_height(r.right.as_ref()) >= Self::node_height(r.left.as_ref()) {
                let new_l = Self::make_node(key, val, left, r.left.clone());
                Self::make_node(r.key.clone(), r.val.clone(), Some(new_l), r.right.clone())
            } else {
                let rl = r.left.as_ref().expect("right-left child exists");
                let new_l = Self::make_node(key, val, left, rl.left.clone());
                let new_r = Self::make_node(
                    r.key.clone(),
                    r.val.clone(),
                    rl.right.clone(),
                    r.right.clone(),
                );
                Self::make_node(rl.key.clone(), rl.val.clone(), Some(new_l), Some(new_r))
            }
        } else {
            Self::make_node(key, val, left, right)
        }
    }

    fn insert_node(node: Option<&Rc<PMapNode<K, V>>>, key: K, val: V) -> Rc<PMapNode<K, V>> {
        let Some(n) = node else {
            return Self::make_node(key, val, None, None);
        };
        match key.cmp(&n.key) {
            std::cmp::Ordering::Less => {
                let new_l = Self::insert_node(n.left.as_ref(), key, val);
                Self::balance(n.key.clone(), n.val.clone(), Some(new_l), n.right.clone())
            }
            std::cmp::Ordering::Greater => {
                let new_r = Self::insert_node(n.right.as_ref(), key, val);
                Self::balance(n.key.clone(), n.val.clone(), n.left.clone(), Some(new_r))
            }
            std::cmp::Ordering::Equal => Self::make_node(key, val, n.left.clone(), n.right.clone()),
        }
    }

    pub(super) fn for_each(&self, f: &mut impl FnMut(&K, &V)) {
        fn walk<K, V>(node: Option<&Rc<PMapNode<K, V>>>, f: &mut impl FnMut(&K, &V)) {
            if let Some(n) = node {
                walk(n.left.as_ref(), f);
                f(&n.key, &n.val);
                walk(n.right.as_ref(), f);
            }
        }
        walk(self.root.as_ref(), f);
    }

    /// 連続範囲に条件を満たす要素があれば、その場で探索を終える。
    pub(super) fn any_matching(
        &self,
        cmp: &mut impl FnMut(&K) -> std::cmp::Ordering,
        predicate: &mut impl FnMut(&K, &V) -> bool,
    ) -> bool {
        fn walk<K, V>(
            node: Option<&Rc<PMapNode<K, V>>>,
            cmp: &mut impl FnMut(&K) -> std::cmp::Ordering,
            predicate: &mut impl FnMut(&K, &V) -> bool,
        ) -> bool {
            let Some(n) = node else { return false };
            match cmp(&n.key) {
                std::cmp::Ordering::Less => walk(n.right.as_ref(), cmp, predicate),
                std::cmp::Ordering::Greater => walk(n.left.as_ref(), cmp, predicate),
                std::cmp::Ordering::Equal => {
                    predicate(&n.key, &n.val)
                        || walk(n.left.as_ref(), cmp, predicate)
                        || walk(n.right.as_ref(), cmp, predicate)
                }
            }
        }
        walk(self.root.as_ref(), cmp, predicate)
    }

    /// `cmp(k) == Equal` となる連続範囲の要素だけを O(log n + k) で走査する。
    pub(super) fn for_each_matching(
        &self,
        cmp: &mut impl FnMut(&K) -> std::cmp::Ordering,
        f: &mut impl FnMut(&K, &V),
    ) {
        fn walk<K, V>(
            node: Option<&Rc<PMapNode<K, V>>>,
            cmp: &mut impl FnMut(&K) -> std::cmp::Ordering,
            f: &mut impl FnMut(&K, &V),
        ) {
            let Some(n) = node else {
                return;
            };
            match cmp(&n.key) {
                std::cmp::Ordering::Less => walk(n.right.as_ref(), cmp, f),
                std::cmp::Ordering::Greater => walk(n.left.as_ref(), cmp, f),
                std::cmp::Ordering::Equal => {
                    walk(n.left.as_ref(), cmp, f);
                    f(&n.key, &n.val);
                    walk(n.right.as_ref(), cmp, f);
                }
            }
        }
        walk(self.root.as_ref(), cmp, f);
    }
}

impl<K: Ord + Clone, V: Clone + PartialEq> PMap<K, V> {
    /// 共有部分木を `Rc::ptr_eq` で飛ばし、2 つの木で有無または値が異なるキーだけを O(k log n) で収集する。
    pub(super) fn diff_keys(&self, other: &Self, out: &mut std::collections::BTreeSet<K>) {
        fn collect_all<K: Ord + Clone, V>(
            node: &Rc<PMapNode<K, V>>,
            out: &mut std::collections::BTreeSet<K>,
        ) {
            if let Some(l) = node.left.as_ref() {
                collect_all(l, out);
            }
            out.insert(node.key.clone());
            if let Some(r) = node.right.as_ref() {
                collect_all(r, out);
            }
        }
        fn join_trees<K: Ord + Clone, V: Clone>(
            key: K,
            val: V,
            left: Option<Rc<PMapNode<K, V>>>,
            right: Option<Rc<PMapNode<K, V>>>,
        ) -> Rc<PMapNode<K, V>> {
            let lh = PMap::node_height(left.as_ref());
            let rh = PMap::node_height(right.as_ref());
            if lh > rh + 1 {
                let l = left.unwrap();
                let new_r = join_trees(key, val, l.right.clone(), right);
                PMap::balance(l.key.clone(), l.val.clone(), l.left.clone(), Some(new_r))
            } else if rh > lh + 1 {
                let r = right.unwrap();
                let new_l = join_trees(key, val, left, r.left.clone());
                PMap::balance(r.key.clone(), r.val.clone(), Some(new_l), r.right.clone())
            } else {
                PMap::make_node(key, val, left, right)
            }
        }
        type SplitResult<K, V> = (
            Option<Rc<PMapNode<K, V>>>,
            Option<V>,
            Option<Rc<PMapNode<K, V>>>,
        );
        fn split_by_key<K: Ord + Clone, V: Clone>(
            node: Option<&Rc<PMapNode<K, V>>>,
            key: &K,
        ) -> SplitResult<K, V> {
            let Some(n) = node else {
                return (None, None, None);
            };
            match key.cmp(&n.key) {
                std::cmp::Ordering::Equal => (n.left.clone(), Some(n.val.clone()), n.right.clone()),
                std::cmp::Ordering::Less => {
                    let (ll, val, lr) = split_by_key(n.left.as_ref(), key);
                    let right = join_trees(n.key.clone(), n.val.clone(), lr, n.right.clone());
                    (ll, val, Some(right))
                }
                std::cmp::Ordering::Greater => {
                    let (rl, val, rr) = split_by_key(n.right.as_ref(), key);
                    let left = join_trees(n.key.clone(), n.val.clone(), n.left.clone(), rl);
                    (Some(left), val, rr)
                }
            }
        }
        fn diff_nodes<K: Ord + Clone, V: Clone + PartialEq>(
            a: Option<&Rc<PMapNode<K, V>>>,
            b: Option<&Rc<PMapNode<K, V>>>,
            out: &mut std::collections::BTreeSet<K>,
        ) {
            match (a, b) {
                (None, None) => {}
                (Some(a), Some(b)) if Rc::ptr_eq(a, b) => {}
                (Some(a), None) => collect_all(a, out),
                (None, Some(b)) => collect_all(b, out),
                (Some(a), Some(b)) => {
                    let (b_left, b_val, b_right) = split_by_key(Some(b), &a.key);
                    if b_val.as_ref() != Some(&a.val) {
                        out.insert(a.key.clone());
                    }
                    diff_nodes(a.left.as_ref(), b_left.as_ref(), out);
                    diff_nodes(a.right.as_ref(), b_right.as_ref(), out);
                }
            }
        }
        diff_nodes(self.root.as_ref(), other.root.as_ref(), out);
    }
}

#[cfg(test)]
mod tests {
    use super::{PMap, PMapNode};
    use std::rc::Rc;

    #[test]
    fn range_existence_matches_enumeration_and_stops_at_first_match() {
        let map = PMap::from_sorted((0..1024).map(|n| ((n / 16, n % 16), n)).collect());
        for group in -1..=64 {
            for wanted in [-1, 0, 7, 15, 16] {
                let mut expected = false;
                map.for_each_matching(&mut |(g, _)| g.cmp(&group), &mut |(_, n), _| {
                    expected |= *n == wanted;
                });
                assert_eq!(
                    map.any_matching(&mut |(g, _)| g.cmp(&group), &mut |(_, n), _| *n == wanted),
                    expected
                );
            }
        }
        let mut visits = 0;
        assert!(
            map.any_matching(&mut |_| std::cmp::Ordering::Equal, &mut |_, _| {
                visits += 1;
                true
            })
        );
        assert_eq!(visits, 1);
    }

    #[test]
    fn in_place_updates_preserve_snapshots_and_avl_balance() {
        for order in [
            (0..257).collect::<Vec<_>>(),
            (0..257).rev().collect(),
            (0..257).map(|i| (i * 79) % 257).collect(),
        ] {
            let mut map = PMap::default();
            let mut expected = std::collections::BTreeMap::new();
            let mut snapshots = Vec::new();
            for (step, key) in order.into_iter().enumerate() {
                if step % 17 == 0 {
                    snapshots.push((map.clone(), expected.clone()));
                }
                map.insert_mut(key, step);
                expected.insert(key, step);
                assert_balanced_bst(map.root.as_ref());
            }
            for key in 0..257 {
                map.insert_mut(key, key + 1000);
                expected.insert(key, key + 1000);
            }
            snapshots.push((map.clone(), expected.clone()));
            for step in 0..257 {
                if step % 17 == 0 {
                    snapshots.push((map.clone(), expected.clone()));
                }
                let key = (step * 113) % 257;
                map.remove_mut(&key);
                expected.remove(&key);
                assert_balanced_bst(map.root.as_ref());
            }
            assert!(map.is_empty());
            snapshots.push((map, expected));
            for (snapshot, expected) in snapshots {
                let mut actual = std::collections::BTreeMap::new();
                snapshot.for_each(&mut |key, val| {
                    actual.insert(*key, *val);
                });
                assert_eq!(actual, expected);
                assert_balanced_bst(snapshot.root.as_ref());
            }
        }
        let mut map = PMap::default();
        map.insert_mut(1, 10);
        let root = Rc::as_ptr(map.root.as_ref().unwrap());
        map.insert_mut(1, 20);
        assert_eq!(root, Rc::as_ptr(map.root.as_ref().unwrap()));
        let before = map.clone();
        map.insert_mut(1, 30);
        assert_eq!(before.get(&1), Some(&20));
        assert_eq!(map.get(&1), Some(&30));
    }

    fn assert_balanced_bst<K: Ord, V>(node: Option<&Rc<PMapNode<K, V>>>) -> i32 {
        let Some(n) = node else {
            return 0;
        };
        if let Some(l) = n.left.as_ref() {
            assert!(l.key < n.key, "left child must be smaller than parent");
        }
        if let Some(r) = n.right.as_ref() {
            assert!(n.key < r.key, "right child must be larger than parent");
        }
        let lh = assert_balanced_bst(n.left.as_ref());
        let rh = assert_balanced_bst(n.right.as_ref());
        assert!(
            (lh - rh).abs() <= 1,
            "AVL balance violated: left={lh}, right={rh}"
        );
        let expected_h = 1 + lh.max(rh);
        assert_eq!(i32::from(n.height), expected_h);
        expected_h
    }

    #[test]
    fn pmap_from_sorted_builds_balanced_avl_tree() {
        for n in 0..=64usize {
            let entries: Vec<(usize, usize)> = (0..n).map(|i| (i * 2, i * 10)).collect();
            let map = PMap::from_sorted(entries);
            assert_balanced_bst(map.root.as_ref());
            let mut visited = Vec::new();
            map.for_each(&mut |k, v| visited.push((*k, *v)));
            assert_eq!(visited.len(), n);
            for (i, &entry) in visited.iter().enumerate() {
                assert_eq!(map.get(&(i * 2)), Some(&(i * 10)));
                assert_eq!(entry, (i * 2, i * 10));
            }
            assert_eq!(map.get(&(n * 2 + 1)), None);
        }
    }

    #[test]
    fn pmap_diff_keys_collects_exact_symmetric_and_value_differences() {
        let mut a = PMap::default();
        for i in 0..64usize {
            a = a.insert(i, i * 10);
        }
        let mut b = a.clone();
        b = b.remove(&3);
        b = b.remove(&40);
        b = b.insert(17, 999);
        b = b.insert(100, 1000);
        let mut diff = std::collections::BTreeSet::new();
        a.diff_keys(&b, &mut diff);
        let expected: std::collections::BTreeSet<usize> = [3, 17, 40, 100].into_iter().collect();
        assert_eq!(diff, expected);
        let mut same_diff = std::collections::BTreeSet::new();
        a.diff_keys(&a, &mut same_diff);
        assert!(same_diff.is_empty());
    }
}
