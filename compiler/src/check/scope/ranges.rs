//! 型から参照する値域の失敗を伝える。未確定の上下限で型や添字を検査しない。

use super::Scope;
use crate::{Diagnostic, ast::Type};
use std::collections::BTreeSet;

impl Scope {
    pub fn require_range(&self, id: usize) -> Result<(), Diagnostic> {
        self.invalid_ranges
            .get(&id)
            .map_or(Ok(()), |error| Err(error.clone()))
    }

    pub fn require_type_ranges(&self, ty: Type) -> Result<(), Diagnostic> {
        if self.invalid_ranges.is_empty() {
            return Ok(());
        }
        let mut pending = vec![ty];
        let mut seen = BTreeSet::new();
        let mut failures = crate::check::failures::Failures::default();
        while let Some(ty) = pending.pop() {
            if !seen.insert(ty) {
                continue;
            }
            match ty.leaf() {
                Type::Range(r) => {
                    failures.accept(self.require_range(r.id));
                }
                Type::Array(id) | Type::ArrayRef { id, .. } => {
                    let arrays = self.structs.arrays.borrow();
                    let array = arrays.get(id);
                    pending.push(array.element);
                    for dim in array.dims.iter().flatten() {
                        if let crate::ast::arrays::ArrayIndexType::Range(r) = dim {
                            failures.accept(self.require_range(r.id));
                        }
                    }
                }
                Type::Struct(id) => {
                    pending.extend(self.structs.get(id).fields.iter().map(|f| f.ty));
                }
                Type::StaticFunction(id) | Type::Function(id) => {
                    let signatures = self.function_types.borrow();
                    let signature = &signatures[id];
                    pending.extend(signature.parameters.iter().copied());
                    pending.push(signature.result);
                }
                Type::Application(id) | Type::Shape(id) | Type::StaticShape(id) => {
                    pending.extend(self.structs.application(id).arguments.iter().copied());
                }
                _ => {}
            }
        }
        failures.finish()
    }
}
