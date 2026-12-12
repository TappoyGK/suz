//! 寿命解析で確定した実体・領域を関連診断に写す。保存先の別名から寿命を推測しない。
//! 利用元: 保存制約の検証と反復内確保の警告。[arena.store]・[arena.loop-allocation]。
use super::*;

/// 表示情報を組み立てる前に、主位置・規則の優先順位だけで違反を選ぶ。
pub(super) struct Violation {
    pub index: usize,
    pub source: Reference,
    pub destination: Node,
    pub location: Location,
    pub value: Node,
    pub limit: Option<usize>,
    pub proven: bool,
}

impl Violation {
    pub fn select(self, selected: &mut Option<Self>) {
        let key = |v: &Self| (v.location, v.limit.is_none());
        if selected
            .as_ref()
            .is_none_or(|previous| key(&self) < key(previous))
        {
            *selected = Some(self);
        }
    }
}

impl Analysis {
    pub(super) fn storage_diagnostic(
        &mut self,
        violation: &Violation,
        constraints: &[Constraint],
    ) -> Diagnostic {
        #[cfg(test)]
        tests::BUILT.with(|count| count.set(count.get() + 1));
        let v = violation;
        let borrowed = matches!(self.cells[&v.source.target].origin, Origin::CBorrow(_));
        let message = if v.limit.is_some() && !borrowed {
            crate::diagnostic!(
                "arena.return-lifetime",
                "returned reference cannot be stored beyond its permitted lifetime"
            )
        } else {
            crate::diagnostic!(
                "arena.store",
                "{}{}",
                if v.proven {
                    "proven lifetime violation: reference outlives its arena"
                } else {
                    "reference may outlive its arena"
                },
                self.member_path(v.destination)
            )
        };
        let mut error = v.location.error(ErrorKind::InvalidSource, message);
        let source = &self.cells[&v.source.target];
        let multiple = self.targets[v.value]
            .iter()
            .any(|r| r.target != v.source.target);
        error.related.push(source.location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "arena.lifetime-diagnostic",
                "{}",
                match source.origin {
                    Origin::Allocation if multiple =>
                        "one possible referenced object is allocated here",
                    Origin::Allocation => "referenced object is allocated here",
                    Origin::Call => "this call may allocate the referenced object",
                    Origin::Parameter if multiple =>
                        "one possible referenced object comes from this parameter",
                    Origin::Parameter => "referenced object comes from this parameter",
                    Origin::Permanent => "referenced object has permanent storage",
                    Origin::CBorrow(_) =>
                        "this conversion borrows the referenced object only for this call",
                }
            ),
        ));
        let region = &self.regions[source.region];
        if source.region != 0 && region.arena {
            error.related.push(region.end.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arena.lifetime-diagnostic", "its arena ends here"),
            ));
        }
        if let Some(limit) = v.limit {
            let region = &self.regions[limit];
            if limit == 0 {
                if let Some(start) = region.start {
                    error.related.push(start.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!(
                            "arena.lifetime-diagnostic",
                            "its permitted lifetime is limited to this function's current arena"
                        ),
                    ));
                }
            } else {
                error.related.push(region.end.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!(
                        "arena.lifetime-diagnostic",
                        "its permitted lifetime ends here"
                    ),
                ));
            }
        }
        self.describe_storage(&mut error, v.source.target, v.destination);
        self.describe_value_calls(&mut error, v.value, v.source.target, constraints);
        self.call_diagnostic(v.index, error)
    }

    // 選択した違反にだけ逆向きの索引を一度作る。呼び出しの全走査を違反ごとに繰り返さない。
    fn describe_value_calls(
        &mut self,
        error: &mut Diagnostic,
        value: Node,
        target: Node,
        constraints: &[Constraint],
    ) {
        if self.direct_calls.is_empty() {
            return;
        }
        let mut previous: BTreeMap<Node, Vec<Node>> = BTreeMap::new();
        for constraint in constraints {
            match constraint {
                Constraint::Copy(dst, src) | Constraint::Limit(dst, src, _) => {
                    previous.entry(*dst).or_default().push(*src);
                }
                Constraint::Load(dst, place) => {
                    previous
                        .entry(*dst)
                        .or_default()
                        .extend(self.destinations(place));
                }
                Constraint::Store(place, src, _) => {
                    for dst in self.destinations(place) {
                        previous.entry(dst).or_default().push(*src);
                    }
                }
                Constraint::Address(..) => {}
            }
        }
        let mut calls: BTreeMap<Node, Vec<&summaries::Call>> = BTreeMap::new();
        for call in &self.direct_calls {
            for (_, node) in &call.result {
                calls.entry(*node).or_default().push(call);
            }
        }
        let mut pending = vec![value];
        let mut visited = BTreeSet::new();
        let mut shown = BTreeSet::new();
        let mut notes = BTreeSet::new();
        while let Some(node) = pending.pop() {
            if !visited.insert(node) || !self.targets[node].iter().any(|r| r.target == target) {
                continue;
            }
            if let Some(calls) = calls.get(&node) {
                for call in calls {
                    let origin = &self.cells[&target];
                    // 確保元の呼び出しは由来の注記で表示済み。候補の注記は残す。
                    let is_origin =
                        matches!(origin.origin, Origin::Call) && origin.location == call.location;
                    if shown.insert(call.location) && !is_origin {
                        error.related.push(call.location.error(
                            ErrorKind::InvalidSource,
                            crate::diagnostic!(
                                "arena.call-diagnostic",
                                "this call may return the referenced object to the stored value"
                            ),
                        ));
                    }
                    notes.extend(call.notes.iter());
                }
                continue;
            }
            if let Some(sources) = previous.get(&node) {
                pending.extend(sources);
            }
        }
        for note in notes {
            error.related.push(note.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("arena.call-diagnostic", "{}", note.message),
            ));
        }
    }

    pub(super) fn describe_region(&self, notes: &mut Vec<Diagnostic>, region: usize) {
        if let Some(start) = self.regions[region].start {
            notes.push(start.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arena.lifetime-diagnostic",
                    "{}",
                    if region == 0 {
                        "this function uses the current allocation arena"
                    } else if self.regions[region].arena {
                        "the allocation arena starts here"
                    } else {
                        "the referenced storage scope starts here"
                    }
                ),
            ));
        }
    }

    pub(super) fn describe_storage(&self, error: &mut Diagnostic, source: Node, destination: Node) {
        self.describe_region(&mut error.related, self.cells[&source].region);
        let cell = &self.cells[&destination];
        let returned = self
            .returned
            .values()
            .any(|&node| self.cells[&node].root == cell.root);
        let destination_location = if returned {
            self.regions[0].start.unwrap_or(cell.location)
        } else {
            cell.location
        };
        error.related.push(destination_location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(
                "arena.lifetime-diagnostic",
                "{}{}",
                if returned {
                    "the returned reference must remain valid in the caller's arena"
                } else if matches!(cell.origin, Origin::Parameter) {
                    "the destination object comes from this parameter; stored references must outlive that object"
                } else if matches!(cell.origin, Origin::Call) {
                    "the destination object may be allocated by this call; stored references must outlive that object"
                } else {
                    "the destination storage is declared or allocated here; stored references must outlive this storage"
                },
                self.member_path(destination)
            ),
        ));
        if !returned && let Some(start) = self.regions[cell.region].start {
            error.related.push(start.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arena.lifetime-diagnostic",
                    "the destination requires references valid for this enclosing region"
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    std::thread_local! { pub(super) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

    #[test]
    fn only_the_selected_violation_builds_its_diagnostic() {
        let mut analysis = Analysis::new(&Scope::default());
        let at = Location { line: 1, column: 1 };
        let inner = analysis.region(0, at);
        let object = analysis.cell(inner, at, Type::Bool);
        let value = analysis.node();
        analysis.targets[value].insert(Reference::object(object));
        let destination = analysis.cell(0, at, Type::Bool.pointer());
        for line in (1..=1000).rev() {
            analysis.constraints.push(Constraint::Store(
                Place::Direct(destination),
                value,
                Location { line, column: 1 },
            ));
        }
        BUILT.with(|count| count.set(0));
        let error = analysis.solve().unwrap_err();
        assert_eq!((error.rule(), error.line), ("arena.store", 1));
        BUILT.with(|count| assert_eq!(count.get(), 1));
        BUILT.with(|count| count.set(0));
        Analysis::new(&Scope::default()).solve().unwrap();
        BUILT.with(|count| assert_eq!(count.get(), 0));
    }
}
