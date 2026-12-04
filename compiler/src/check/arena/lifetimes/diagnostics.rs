//! 寿命解析で確定した実体・領域を関連診断に写す。保存先の別名から寿命を推測しない。
//! 利用元: 保存制約の検証と反復内確保の警告。[arena.store]・[arena.loop-allocation]。
use super::*;

impl Analysis {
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
        let origin = &self.cells[&source];
        if error.rule_id == "arena.return-lifetime" {
            error.related.push(origin.location.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "arena.lifetime-diagnostic",
                    "{}",
                    match origin.origin {
                        Origin::Call => "this call may allocate the referenced object",
                        Origin::Parameter => "referenced object comes from this parameter",
                        Origin::Allocation => "referenced object is allocated here",
                        Origin::Permanent => "referenced object has permanent storage",
                    }
                ),
            ));
        }
        if matches!(origin.origin, Origin::Call) {
            let notes: BTreeSet<_> = self
                .direct_calls
                .iter()
                .filter(|call| call.location == origin.location)
                .flat_map(|call| call.notes.iter())
                .collect();
            for note in notes {
                error.related.push(note.location.error(
                    ErrorKind::InvalidSource,
                    crate::diagnostic!("arena.call-diagnostic", "{}", note.message),
                ));
            }
        }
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
        if let Some(start) = self.regions[cell.region].start {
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
