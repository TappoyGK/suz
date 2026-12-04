//! 同じ寿命効果を持つ確保候補をまとめ、元の候補と診断経路を共有して残す。
//! 利用元: [`super::Summary`] と呼び出し時の寿命解析。

use super::*;
use std::cmp::Ordering;

#[derive(Clone, Debug)]
/// 元の確保元と全経路を共有する。警告で先に現れる確保元と、破棄診断の最小位置は別に保持する。
pub(in crate::check::arena::lifetimes) struct Group(Rc<GroupData>);

#[derive(Debug)]
struct GroupData {
    first: Object,
    first_trace: Option<(Object, accumulation::Trace)>,
    minimum: Option<(Object, accumulation::Trace)>,
    count: usize,
    node: GroupNode,
}

#[derive(Debug)]
enum GroupNode {
    Single(Object, Option<accumulation::Trace>),
    Union(Vec<Group>),
    Through(Group, Location, Vec<CallNote>),
}

impl PartialEq for Group {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Group {}
impl PartialOrd for Group {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Group {
    fn cmp(&self, other: &Self) -> Ordering {
        #[cfg(test)]
        tests::GROUP_COMPARES.set(tests::GROUP_COMPARES.get() + 1);
        // 要約の内部共有だけに使う。診断の選択には確保元の順序を使う。
        Rc::as_ptr(&self.0).cmp(&Rc::as_ptr(&other.0))
    }
}

impl Group {
    fn single(object: Object, trace: Option<accumulation::Trace>) -> Self {
        let chosen = trace.clone().map(|trace| (object, trace));
        Self(Rc::new(GroupData {
            first: object,
            first_trace: chosen.clone(),
            minimum: chosen,
            count: 1,
            node: GroupNode::Single(object, trace),
        }))
    }

    fn union(groups: Vec<Self>) -> Self {
        if groups.len() == 1 {
            return groups.into_iter().next().unwrap();
        }
        let first = groups.iter().map(|g| g.0.first).min().unwrap();
        let first_trace = groups
            .iter()
            .filter_map(|g| g.0.first_trace.as_ref())
            .min_by_key(|(o, _)| *o)
            .cloned();
        let minimum = groups
            .iter()
            .filter_map(|g| g.0.minimum.as_ref())
            .min_by_key(|(o, t)| (t.origin(), *o))
            .cloned();
        let count = groups.iter().map(|g| g.0.count).sum();
        Self(Rc::new(GroupData {
            first,
            first_trace,
            minimum,
            count,
            node: GroupNode::Union(groups),
        }))
    }

    pub(super) fn through(&self, call: &Call) -> Self {
        let forward = |choice: &Option<(Object, accumulation::Trace)>| {
            choice.as_ref().map(|(o, t)| (*o, t.through(call)))
        };
        Self(Rc::new(GroupData {
            first: self.0.first,
            first_trace: forward(&self.0.first_trace),
            minimum: forward(&self.0.minimum),
            count: self.0.count,
            node: GroupNode::Through(
                self.clone(),
                call.location,
                call.notes.iter().cloned().collect(),
            ),
        }))
    }

    pub(in crate::check::arena::lifetimes) fn minimum(&self) -> Option<accumulation::Trace> {
        self.0.minimum.as_ref().map(|(_, t)| t.clone())
    }

    fn first_trace(&self) -> Option<accumulation::Trace> {
        self.0.first_trace.as_ref().map(|(_, t)| t.clone())
    }

    /// 複数呼び出しの確保元が重なる場合に、元の候補識別を復元する。
    fn expand(&self) -> BTreeMap<Object, Option<accumulation::Trace>> {
        let mut out = BTreeMap::new();
        let mut pending = vec![(self, Vec::<(Location, &Vec<CallNote>)>::new())];
        while let Some((group, calls)) = pending.pop() {
            #[cfg(test)]
            tests::EXPANSIONS.set(tests::EXPANSIONS.get() + 1);
            match &group.0.node {
                GroupNode::Single(object, trace) => {
                    let mut trace = trace.clone();
                    for (site, notes) in calls.iter().rev() {
                        trace = trace.map(|t| t.through_parts(*site, (*notes).clone()));
                    }
                    out.insert(*object, trace);
                }
                GroupNode::Union(groups) => {
                    pending.extend(groups.iter().map(|g| (g, calls.clone())));
                }
                GroupNode::Through(parent, site, notes) => {
                    let mut calls = calls;
                    calls.push((*site, notes));
                    pending.push((parent, calls));
                }
            }
        }
        out
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    Returned(Vec<usize>),
    Destination(StoreInfo),
    Value(StoreInfo),
    Append(StoreInfo),
    Kept,
    CurrentArena,
}

impl Summary {
    /// 型と全効果での現れ方が一致する通常の確保だけをまとめる。
    pub(super) fn compact_allocations(&mut self) {
        let mut roles: BTreeMap<Object, Vec<(Role, Vec<usize>, bool)>> = self
            .objects
            .keys()
            .filter(|o| matches!(o, Object::Allocation(..)))
            .map(|o| (*o, Vec::new()))
            .collect();
        if roles.len() < 2 {
            return;
        }
        let mut record = |role: Role, endpoints: &BTreeSet<Endpoint>| {
            for endpoint in endpoints {
                #[cfg(test)]
                tests::SIGNATURE_VISITS.set(tests::SIGNATURE_VISITS.get() + 1);
                if let Some(signature) = roles.get_mut(&endpoint.object) {
                    signature.push((role.clone(), endpoint.path.clone(), endpoint.limited));
                }
            }
        };
        for (path, endpoints) in &self.returned {
            record(Role::Returned(path.clone()), endpoints);
        }
        for (info, effect) in &self.stores {
            record(Role::Destination(*info), &effect.destinations);
            record(Role::Value(*info), &effect.values);
            record(Role::Append(*info), &effect.append_requirements);
        }
        record(Role::Kept, &self.kept);
        record(Role::CurrentArena, &self.current_arena);
        let mut classes = BTreeMap::<_, Vec<Object>>::new();
        for (object, signature) in roles {
            classes
                .entry((self.objects[&object].ty, signature))
                .or_default()
                .push(object);
        }
        let mut remap = BTreeMap::new();
        for objects in classes.into_values().filter(|objects| objects.len() > 1) {
            let representative = objects[0];
            let groups = objects
                .iter()
                .map(|object| {
                    self.groups.remove(object).unwrap_or_else(|| {
                        Group::single(*object, self.allocations.get(object).cloned())
                    })
                })
                .collect();
            let group = Group::union(groups);
            for object in objects {
                remap.insert(object, representative);
                self.allocations.remove(&object);
                if object != representative {
                    self.objects.remove(&object);
                }
            }
            if let Some(trace) = group.first_trace() {
                self.allocations.insert(representative, trace);
            }
            self.groups.insert(representative, group);
        }
        if remap.is_empty() {
            return;
        }
        self.map_endpoints(|endpoint| {
            let mut endpoint = endpoint.clone();
            endpoint.object = remap
                .get(&endpoint.object)
                .copied()
                .unwrap_or(endpoint.object);
            vec![endpoint]
        });
    }

    fn map_endpoints(&mut self, mut map: impl FnMut(&Endpoint) -> Vec<Endpoint>) {
        let mut apply = |set: &mut BTreeSet<Endpoint>| {
            *set = set.iter().flat_map(&mut map).collect();
        };
        for set in self.returned.values_mut() {
            apply(set);
        }
        for effect in self.stores.values_mut() {
            apply(&mut effect.destinations);
            apply(&mut effect.values);
            apply(&mut effect.append_requirements);
        }
        apply(&mut self.kept);
        apply(&mut self.current_arena);
    }

    /// 複数呼び出し・再帰では、確保元の部分的な重なりを元の識別で扱う。
    pub(super) fn expanded_allocations(&self) -> Self {
        let mut out = self.clone();
        if out.groups.is_empty() {
            return out;
        }
        let mut members = BTreeMap::new();
        for (object, group) in std::mem::take(&mut out.groups) {
            let info = out.objects.remove(&object).unwrap();
            out.allocations.remove(&object);
            let entries = group.expand();
            members.insert(object, entries.keys().copied().collect::<Vec<_>>());
            for (original, trace) in entries {
                out.objects.insert(original, info.clone());
                if let Some(trace) = trace {
                    out.allocations.insert(original, trace);
                }
            }
        }
        out.map_endpoints(|endpoint| {
            members.get(&endpoint.object).map_or_else(
                || vec![endpoint.clone()],
                |objects| {
                    objects
                        .iter()
                        .map(|object| Endpoint {
                            object: *object,
                            ..endpoint.clone()
                        })
                        .collect()
                },
            )
        });
        out
    }
}

#[cfg(test)]
pub(in crate::check::arena::lifetimes) mod tests;
