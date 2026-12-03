//! 独立に検査できる本体の違反を、主診断位置で選ぶ。
//!
//! 不正な式の型・値を作らず、成功した検査結果だけを呼び出し元へ返す。

use crate::Diagnostic;

#[derive(Default)]
pub(super) struct Failures {
    first: Option<Diagnostic>,
}

impl Failures {
    pub fn record(&mut self, error: Diagnostic) {
        if self
            .first
            .as_ref()
            .is_none_or(|first| key(&error) < key(first))
        {
            self.first = Some(error);
        }
    }

    pub fn accept<T>(&mut self, result: Result<T, Diagnostic>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.record(error);
                None
            }
        }
    }

    pub fn finish(self) -> Result<(), Diagnostic> {
        self.first.map_or(Ok(()), Err)
    }

    /// 後続の独立した本体に、既存候補より前の主位置がない場合の打ち切り。
    pub fn precedes(&self, location: crate::ast::Location) -> bool {
        self.first
            .as_ref()
            .is_some_and(|error| (error.line, error.column) < (location.line, location.column))
    }
}

/// 同じ保存で独立して成立する寿命違反は、返却値の利用期間、実体の寿命、追記先の順。
fn key(error: &Diagnostic) -> (usize, usize, u8) {
    let priority = match error.rule() {
        "arena.return-lifetime" => 0,
        "arena.store" => 1,
        "text.append-arena" => 2,
        _ => 0,
    };
    (error.line, error.column, priority)
}
