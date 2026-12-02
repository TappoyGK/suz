//! エラー分岐のパターンと腕を解析する。腕は値ブロックではなく、独自のrecover先を持つ。
use super::Parser;
use crate::{
    Diagnostic, ErrorKind,
    ast::{ErrorArmBody, ExpressionKind, FailureHandler},
    lexer::Kind,
};

impl Parser<'_, '_> {
    pub(super) fn ignore_reason(&mut self) -> Result<Box<crate::ast::Ignore>, Diagnostic> {
        let location = self.location();
        self.cursor += 1;
        let Kind::IgnoreReason(reason) = self.token().kind else {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("err.or-ignore", "ignore requires [reason]"),
            ));
        };
        let reason = reason.to_owned();
        self.cursor += 1;
        Ok(Box::new(crate::ast::Ignore { location, reason }))
    }

    pub(super) fn error_handler(&mut self) -> Result<FailureHandler, Diagnostic> {
        let location = self.location();
        if self.constant_expression {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!(
                    "const.expression",
                    "error handlers are not constant expressions"
                ),
            ));
        }
        self.cursor += 1;
        let arms = self.match_arms(Self::error_arm)?;
        for arm in &arms {
            match &arm.pattern {
                crate::ast::MatchPattern::Wildcard => {}
                crate::ast::MatchPattern::Value(pattern)
                    if matches!(pattern.kind, ExpressionKind::Variant { .. }) => {}
                crate::ast::MatchPattern::Value(pattern) => {
                    return Err(pattern.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("err.or-error", "error patterns must be variants or _"),
                    ));
                }
                crate::ast::MatchPattern::Range { .. } => {
                    return Err(arm.location.error(
                        ErrorKind::InvalidSource,
                        crate::diagnostic!("err.or-error", "error patterns must be variants or _"),
                    ));
                }
            }
        }
        Ok(FailureHandler::Errors(Box::new(crate::ast::ErrorHandler {
            arms,
            location,
        })))
    }

    fn error_arm(&mut self) -> Result<ErrorArmBody, Diagnostic> {
        if self.token().kind == Kind::Keyword("recover") {
            return Err(self.error(
                ErrorKind::InvalidSource,
                crate::diagnostic!("err.recover", "recover requires a block arm"),
            ));
        }
        let saved = self.in_value;
        // 外側の値式から脱出できるかは制御検査で判定する。腕内部の通常の値ブロックは従来どおり制限する。
        self.in_value = false;
        let result = if self.token().kind == Kind::Symbol("{") {
            self.block()
                .map(|(body, _)| ErrorArmBody::Statements { body, block: true })
        } else if matches!(
            self.token().kind,
            Kind::Keyword("return" | "fail" | "break" | "continue" | "panic" | "ignore")
        ) {
            self.nested(self.location(), Self::statement)
                .map(|statement| ErrorArmBody::Statements {
                    body: vec![statement],
                    block: false,
                })
        } else {
            self.nested(self.location(), Self::expression)
                .map(|value| ErrorArmBody::Value(Box::new(value)))
        };
        self.in_value = saved;
        result
    }
}
