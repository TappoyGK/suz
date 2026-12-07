//! 同じ寿命効果を持つ確保候補をまとめ、元の候補と診断経路を共有して残す。
//! 利用元: [`super::Summary`] と呼び出し時の寿命解析。

use super::*;
use std::cmp::Ordering;
mod sets;
pub(super) use sets::Context;

#[derive(Clone, Debug)]
/// 元の確保元と全経路を共有する。警告で先に現れる確保元と、破棄診断の最小位置は別に保持する。
pub(in crate::check::arena::lifetimes) struct Group(Rc<GroupData>);

#[derive(Debug)]
struct GroupData {
    members: Rc<sets::Members>,
    first_trace: Option<(Object, accumulation::Trace)>,
    minimum: Option<(Object, accumulation::Trace)>,
    node: GroupNode,
    children: std::cell::OnceCell<(Group, Group)>,
}

#[derive(Debug)]
enum GroupNode {
    Single,
    Branch(Group, Group),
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
    #[cfg(test)]
    fn single(object: Object, trace: Option<accumulation::Trace>) -> Self {
        Context::default().single(object, trace)
    }

    #[cfg(test)]
    fn union(groups: Vec<Self>) -> Self {
        let mut context = Context::default();
        groups
            .into_iter()
            .reduce(|a, b| context.union(a, b))
            .unwrap()
    }

    pub(super) fn through(&self, call: &Call) -> Self {
        self.through_parts(call.location, call.notes.iter().cloned().collect())
    }

    fn through_parts(&self, site: Location, notes: Vec<CallNote>) -> Self {
        let forward = |choice: &Option<(Object, accumulation::Trace)>| {
            choice
                .as_ref()
                .map(|(o, t)| (*o, t.through_parts(site, notes.clone())))
        };
        Self(Rc::new(GroupData {
            members: self.0.members.clone(),
            first_trace: forward(&self.0.first_trace),
            minimum: forward(&self.0.minimum),
            node: GroupNode::Through(self.clone(), site, notes),
            children: Default::default(),
        }))
    }

    pub(in crate::check::arena::lifetimes) fn minimum(&self) -> Option<accumulation::Trace> {
        self.0.minimum.as_ref().map(|(_, t)| t.clone())
    }

    fn first_trace(&self) -> Option<accumulation::Trace> {
        self.0.first_trace.as_ref().map(|(_, t)| t.clone())
    }

    /// 必要な枝だけに呼び出し履歴を伝播し、同じ枝の分割結果を再利用する。
    /// 長い転送列を初めて分割するときもRustの再帰スタックを使わない。
    fn parts(&self) -> &(Self, Self) {
        let mut pending = Vec::new();
        let mut current = self;
        while current.0.children.get().is_none() {
            #[cfg(test)]
            tests::HISTORY_SPLITS.set(tests::HISTORY_SPLITS.get() + 1);
            match &current.0.node {
                GroupNode::Branch(left, right) => {
                    current
                        .0
                        .children
                        .set((left.clone(), right.clone()))
                        .unwrap();
                }
                GroupNode::Through(parent, site, notes) => {
                    pending.push((current, *site, notes));
                    current = parent;
                }
                GroupNode::Single => unreachable!(),
            }
        }
        for (group, site, notes) in pending.into_iter().rev() {
            let (left, right) = current.0.children.get().unwrap();
            group
                .0
                .children
                .set((
                    left.through_parts(site, notes.clone()),
                    right.through_parts(site, notes.clone()),
                ))
                .unwrap();
            current = group;
        }
        self.0.children.get().unwrap()
    }

    /// 再帰・間接呼び出しへ渡すときだけ、元の候補識別を列挙する。
    fn expand(&self) -> BTreeMap<Object, Option<accumulation::Trace>> {
        let mut out = BTreeMap::new();
        let mut pending = vec![self];
        while let Some(group) = pending.pop() {
            #[cfg(test)]
            tests::EXPANSIONS.set(tests::EXPANSIONS.get() + 1);
            if group.0.members.is_single() {
                out.insert(group.0.members.first, group.first_trace());
            } else {
                let (left, right) = group.parts();
                pending.extend([left, right]);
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
    fn allocation_groups(&self, context: &mut Context) -> BTreeMap<Object, Group> {
        self.objects
            .keys()
            .filter(|o| matches!(o, Object::Allocation(..)))
            .map(|object| {
                (
                    *object,
                    self.groups.get(object).cloned().unwrap_or_else(|| {
                        context.single(*object, self.allocations.get(object).cloned())
                    }),
                )
            })
            .collect()
    }

    fn aligned_allocations(
        &self,
        groups: &BTreeMap<Object, Group>,
        parts: &[Group],
        context: &mut Context,
    ) -> Self {
        let mut out = self.clone();
        let mut replacements = BTreeMap::<Object, Vec<Object>>::new();
        let mut additions = Vec::new();
        for (object, group) in groups {
            out.objects.remove(object).unwrap();
            out.allocations.remove(object);
            out.groups.remove(object);
            let mut pieces = Vec::new();
            for part in parts {
                if let Some(piece) = context.select(group, &part.0.members, true) {
                    pieces.push(piece);
                }
            }
            replacements.insert(*object, pieces.iter().map(|p| p.0.members.first).collect());
            additions.push((self.objects[object].clone(), pieces));
            // 別の代表IDと衝突することがあるため、追加は全削除の後に行う。
        }
        for (info, pieces) in additions {
            for piece in pieces {
                let object = piece.0.members.first;
                out.objects.insert(object, info.clone());
                if let Some(trace) = piece.first_trace() {
                    out.allocations.insert(object, trace);
                }
                if !piece.0.members.is_single() {
                    out.groups.insert(object, piece);
                }
            }
        }
        out.map_endpoints(|endpoint| {
            replacements.get(&endpoint.object).map_or_else(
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

    #[cfg(test)]
    pub(super) fn compact_allocations(&mut self) {
        self.compact_with(&mut Context::default());
    }

    /// 型と全効果での現れ方が一致する通常の確保だけをまとめる。
    pub(super) fn compact_with(&mut self, context: &mut Context) {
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
            let groups: Vec<_> = objects
                .iter()
                .map(|object| {
                    self.groups.remove(object).unwrap_or_else(|| {
                        context.single(*object, self.allocations.get(object).cloned())
                    })
                })
                .collect();
            let group = groups
                .into_iter()
                .reduce(|a, b| context.union(a, b))
                .unwrap();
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

    /// 再帰・間接呼び出しでは、従来の近似規則に渡す元の識別を列挙する。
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

/// 呼び出し先ごとの候補集合を共通の互いに素な区分へ合わせる。
/// 全実体への展開ではなく、共有部分・左右の差だけを分割する。
pub(super) fn align(
    summaries: &BTreeMap<usize, Rc<Summary>>,
    calls: &[Call],
    context: &mut Context,
) -> BTreeMap<usize, Rc<Summary>> {
    let selected: BTreeMap<_, _> = calls
        .iter()
        .filter_map(|call| summaries.get(&call.id).map(|s| (call.id, s)))
        .collect();
    // 候補を持たない補助関数は区分を変えない。圧縮前の単独ID同士も調整不要。
    if selected.values().all(|summary| summary.groups.is_empty())
        || selected
            .values()
            .filter(|summary| {
                summary
                    .objects
                    .keys()
                    .any(|o| matches!(o, Object::Allocation(..)))
            })
            .take(2)
            .count()
            < 2
    {
        return BTreeMap::new();
    }
    let groups: BTreeMap<_, _> = selected
        .iter()
        .map(|(id, summary)| (*id, summary.allocation_groups(context)))
        .collect();
    let mut parts: Vec<Group> = Vec::new();
    let mut seen = BTreeSet::new();
    for group in groups.values().flat_map(|g| g.values()) {
        if !seen.insert(Rc::as_ptr(&group.0.members)) {
            continue;
        }
        let mut remaining = Some(group.clone());
        let mut next = Vec::new();
        for part in parts {
            if let Some(common) = context.select(&part, &group.0.members, true) {
                next.push(common);
            }
            if let Some(rest) = context.select(&part, &group.0.members, false) {
                next.push(rest);
            }
            remaining = remaining.and_then(|rest| context.select(&rest, &part.0.members, false));
        }
        next.extend(remaining);
        parts = next;
    }
    let mut shared = BTreeMap::new();
    selected
        .into_iter()
        .filter(|(id, _)| !groups[id].is_empty())
        .map(|(id, summary)| {
            (
                id,
                shared
                    .entry(Rc::as_ptr(summary))
                    .or_insert_with(|| {
                        Rc::new(summary.aligned_allocations(&groups[&id], &parts, context))
                    })
                    .clone(),
            )
        })
        .collect()
}

#[cfg(test)]
pub(in crate::check::arena::lifetimes) mod tests;
