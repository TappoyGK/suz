//! 配列の一括生成・リダクションに関する寿命解析走査を担う。
//!
//! 利用元: [`super::walk`]。
//! 主な対象規則: `[array.bulk-new]`、`[array.reduction]`、`[array.lifetime]`。
use super::*;

impl Analysis {
    #[inline(never)]
    pub(super) fn array_bulk_init(
        &mut self,
        ty: Type,
        bulk: &crate::check::ir::CheckedArrayBulkInit,
        region: usize,
        arena: Option<usize>,
    ) -> Shape {
        let mut saved_locals = Vec::new();
        let (eval_region, previous_loop) =
            self.enter_bulk_init_kind(&bulk.kind, bulk.location, region, arena, &mut saved_locals);
        let result = self.shape(ty);
        let elem_shape = self.expr(&bulk.element_value, eval_region, arena);
        self.join(&result, elem_shape);
        self.leave_bulk_init_kind(previous_loop, saved_locals);
        result
    }

    #[inline(never)]
    pub(super) fn array_reduction(
        &mut self,
        ty: Type,
        red: &crate::check::ir::CheckedArrayReduction,
        region: usize,
        arena: Option<usize>,
    ) -> Shape {
        let mut saved_locals = Vec::new();
        let (eval_region, previous_loop) = self.enter_bulk_init_kind(
            &red.init_kind,
            red.location,
            region,
            arena,
            &mut saved_locals,
        );
        let _ = self.expr(&red.element_value, eval_region, arena);
        self.leave_bulk_init_kind(previous_loop, saved_locals);
        if let Some(handler) = &red.fallback {
            match handler {
                crate::check::ir::CheckedHandler::Value(expr) => {
                    let _ = self.expr(expr, region, arena);
                }
                crate::check::ir::CheckedHandler::Return { value, location } => {
                    let shape = self.expr(value, region, arena);
                    self.return_value(value.ty, shape, *location);
                }
            }
        }
        self.shape(ty)
    }

    #[inline(never)]
    fn enter_bulk_init_kind(
        &mut self,
        kind: &crate::check::ir::CheckedBulkInitKind,
        location: Location,
        region: usize,
        arena: Option<usize>,
        saved_locals: &mut Vec<(usize, Option<usize>)>,
    ) -> (usize, Option<Option<usize>>) {
        let mut eval_region = region;
        let mut previous_loop = None;
        match kind {
            crate::check::ir::CheckedBulkInitKind::Unindexed { inputs } => {
                for input in inputs {
                    match input {
                        crate::check::ir::BulkInput::Array {
                            elem_id,
                            expr,
                            location,
                            ..
                        } => {
                            let arr_vals = self.expr(expr, region, arena);
                            let elem_ty = self
                                .structs
                                .arrays
                                .borrow()
                                .get(expr.ty.array_id().unwrap())
                                .element;
                            let elem_cell = self.cell(region, *location, elem_ty);
                            if let Some(&ptr) = arr_vals.get(&vec![]) {
                                let read = self.read(elem_ty, Place::Indirect(ptr, vec![]));
                                self.write(Place::Direct(elem_cell), read, *location);
                            }
                            saved_locals.push((*elem_id, self.locals.insert(*elem_id, elem_cell)));
                        }
                        crate::check::ir::BulkInput::Scalar { local_id, expr } => {
                            let val = self.expr(expr, region, arena);
                            let cell = self.cell(region, location, expr.ty);
                            self.write(Place::Direct(cell), val, location);
                            saved_locals.push((*local_id, self.locals.insert(*local_id, cell)));
                        }
                    }
                }
            }
            crate::check::ir::CheckedBulkInitKind::Axes { axes, inputs } => {
                for axis in axes {
                    if let Some((_, expr, _)) = &axis.explicit_length {
                        let _ = self.expr(expr, region, arena);
                    }
                }
                for input in inputs {
                    let arr_vals = self.expr(&input.expr, region, arena);
                    for slot in &input.slots {
                        if let crate::check::ir::AxisIndexSlot::Fixed { expr, .. } = slot {
                            let _ = self.expr(expr, region, arena);
                        }
                    }
                    let elem_ty = self
                        .structs
                        .arrays
                        .borrow()
                        .get(input.expr.ty.array_id().unwrap())
                        .element;
                    let elem_cell = self.cell(region, input.location, elem_ty);
                    if let Some(&ptr) = arr_vals.get(&vec![]) {
                        let read = self.read(elem_ty, Place::Indirect(ptr, vec![]));
                        self.write(Place::Direct(elem_cell), read, input.location);
                    }
                    saved_locals
                        .push((input.elem_id, self.locals.insert(input.elem_id, elem_cell)));
                }
                let iteration = self.region(region, self.regions[region].end);
                self.regions[iteration].start = Some(location);
                self.regions[iteration].expression_iteration = true;
                previous_loop = Some(self.active_loop);
                self.active_loop = self.active_loop.or(Some(iteration));
                eval_region = iteration;
                for axis in axes {
                    let axis_cell = self.cell(iteration, location, axis.ty);
                    saved_locals
                        .push((axis.local_id, self.locals.insert(axis.local_id, axis_cell)));
                }
            }
        }
        (eval_region, previous_loop)
    }

    #[inline(never)]
    fn leave_bulk_init_kind(
        &mut self,
        previous_loop: Option<Option<usize>>,
        saved_locals: Vec<(usize, Option<usize>)>,
    ) {
        if let Some(prev) = previous_loop {
            self.active_loop = prev;
        }
        for (id, prev) in saved_locals.into_iter().rev() {
            if let Some(prev) = prev {
                self.locals.insert(id, prev);
            } else {
                self.locals.remove(&id);
            }
        }
    }
}
