//! `embed_text`・`embed_bytes` の式を、検査の前に読んだ内容の定数にする。
//!
//! 利用元: [`crate::check::expression`]。
//! 主な対象規則: `[embed.type]`、`[embed.const]`。

use super::ir::{CheckedExpression, Value};
use crate::check::scope::Scope;
use crate::{
    Diagnostic, ErrorKind,
    ast::{IntegerType, Location, Type},
};

/// 埋め込みの型。`text` はそのまま、バイト列は非nilの読み取り専用の `.[u8]` とする。
pub(super) fn ty(text: bool, bindings: &Scope) -> Type {
    if text {
        return Type::Text;
    }
    bindings
        .structs
        .arrays
        .borrow_mut()
        .intern_dims(Type::Integer(IntegerType::U8), vec![None], false)
        .array_reference(true)
}

pub(super) fn expression(
    text: bool,
    path: &str,
    location: Location,
    bindings: &Scope,
) -> Result<CheckedExpression, Diagnostic> {
    let Some(file) = bindings.outputs.embeds.get(path) else {
        return Err(location.error(
            ErrorKind::Unsupported,
            crate::diagnostic!("embed.file", "embedded file was not resolved: {path}"),
        ));
    };
    let end = file.bytes().len() as u64;
    Ok(CheckedExpression {
        proof: 0,
        ty: ty(text, bindings),
        value: Value::Embed {
            file,
            text,
            location,
            start: 0,
            end,
        },
    })
}
