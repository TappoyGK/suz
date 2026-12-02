//! ブロック内で変更した局所名だけを記録し、退出時に逆順で戻す。
use super::Node;
use std::{collections::BTreeMap, ops::Index};

#[derive(Clone, Default)]
pub(super) struct Locals {
    values: BTreeMap<usize, Node>,
    undo: Vec<(usize, Option<Node>)>,
    depth: usize,
}

impl Locals {
    pub(super) fn enter(&mut self) -> usize {
        self.depth += 1;
        self.undo.len()
    }

    pub(super) fn leave(&mut self, checkpoint: usize) {
        while self.undo.len() > checkpoint {
            let (id, previous) = self.undo.pop().unwrap();
            if let Some(value) = previous {
                self.values.insert(id, value);
            } else {
                self.values.remove(&id);
            }
        }
        self.depth -= 1;
    }

    pub(super) fn insert(&mut self, id: usize, value: Node) -> Option<Node> {
        let previous = self.values.insert(id, value);
        if self.depth != 0 {
            self.undo.push((id, previous));
        }
        previous
    }

    pub(super) fn remove(&mut self, id: &usize) -> Option<Node> {
        let previous = self.values.remove(id);
        if self.depth != 0 {
            self.undo.push((*id, previous));
        }
        previous
    }
}

impl Index<&usize> for Locals {
    type Output = Node;
    fn index(&self, id: &usize) -> &Node {
        &self.values[id]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_scopes_restore_replacements_removals_and_temporary_names() {
        let mut locals = Locals::default();
        locals.insert(0, 10);
        let outer = locals.enter();
        locals.insert(0, 20);
        locals.insert(1, 30);
        let inner = locals.enter();
        locals.remove(&0);
        locals.insert(1, 40);
        let previous = locals.insert(2, 50);
        assert_eq!(previous, None);
        locals.remove(&2);
        locals.leave(inner);
        assert_eq!(locals.values, BTreeMap::from([(0, 20), (1, 30)]));
        locals.leave(outer);
        assert_eq!(locals.values, BTreeMap::from([(0, 10)]));
        assert!(locals.undo.is_empty());
        assert_eq!(locals.depth, 0);
    }

    #[test]
    fn scope_history_depends_only_on_changed_names() {
        for count in [2_000, 4_000] {
            let mut locals = Locals::default();
            for id in 0..count {
                locals.insert(id, id);
            }
            for id in 0..count {
                let checkpoint = locals.enter();
                assert!(locals.undo.is_empty());
                locals.insert(id, count);
                assert_eq!(locals.undo.len(), 1);
                locals.leave(checkpoint);
                assert_eq!(locals[&id], id);
            }
        }
    }
}
