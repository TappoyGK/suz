//! 先行収集で不正だった型宣言を記録し、別の宣言の構文検査を続ける。
//! 不正な宣言の代わりに型や値を作らず、参照する型はUnresolvedとして扱う。

use super::Parser;
use crate::{Diagnostic, lexer::Kind};

impl Parser<'_, '_> {
    pub(super) fn declaration_abort(&self, error: Diagnostic) -> Diagnostic {
        self.failures.record(error.clone());
        self.failures.declaration_abort.set(true);
        error
    }

    pub(super) fn skip_rejected_declaration(&mut self) -> bool {
        let end = self.failures.skipped.borrow().get(&self.cursor).copied();
        if let Some(end) = end {
            self.cursor = end;
            true
        } else {
            false
        }
    }

    pub(super) fn recover_type_declaration(
        &mut self,
        start: usize,
        error: Diagnostic,
    ) -> Result<(), Diagnostic> {
        if error.rule() == "src.nesting-limit" {
            return Err(error);
        }
        if !self.failures.declaration_abort.replace(false) {
            self.failures.record_syntax(error);
        }
        if let Some(token) = self.tokens.get(start + 1)
            && let Kind::Ident(name) = token.kind
        {
            self.failures.invalid_types.borrow_mut().insert(
                name.into(),
                matches!(self.tokens[start].kind, Kind::Keyword("enum" | "error")),
            );
        }
        self.cursor = start;
        let mut depth = 0usize;
        while self.token().kind != Kind::End {
            match self.token().kind {
                Kind::Newline | Kind::BlankLine if depth == 0 => break,
                Kind::Symbol("{" | "(" | "[") => depth += 1,
                Kind::Symbol("}" | ")" | "]") => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.cursor += 1;
            if depth == 0 && self.tokens[self.cursor - 1].kind == Kind::Symbol("}") {
                break;
            }
        }
        self.failures
            .skipped
            .borrow_mut()
            .insert(start, self.cursor);
        Ok(())
    }
}
