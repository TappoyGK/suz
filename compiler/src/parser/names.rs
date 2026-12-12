//! 宣言の種類に応じて名前の綴りを検査する。
//!
//! 利用元: [`crate::parser::functions`]、[`crate::parser::structs`]、[`crate::parser::enums`]。
//! 主な対象規則: `[name.top-level-binding]`、`[name.type]`、`[name.value]`、`[name.variant]`。

use crate::{Diagnostic, ErrorKind, ast::Location};

pub(super) enum Shape {
    TopLevelBinding,
    Value,
    Type,
    TypeParameter,
    Variant,
}

pub(crate) fn is_type_spelling(name: &str) -> bool {
    // ほかのモジュールの宣言の内部名は、修飾を除いた名前のつづりで判定する。
    let bytes = crate::modules::local_name(name).as_bytes();
    bytes.first().is_some_and(u8::is_ascii_uppercase) && bytes.iter().any(u8::is_ascii_lowercase)
}

/// `[name.type-parameter]` の綴り（大文字1文字と数字）か。
pub(crate) fn is_type_parameter_spelling(name: &str) -> bool {
    let name = crate::modules::local_name(name);
    let bytes = name.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_uppercase) && bytes[1..].iter().all(u8::is_ascii_digit)
}

pub(crate) fn is_value_spelling(name: &str) -> bool {
    let name = crate::modules::local_name(name);
    let bytes = name.as_bytes();
    let first = bytes.first().copied().unwrap_or_default();
    let separated = !name.ends_with('_') && !name.contains("__");
    first.is_ascii_lowercase()
        && bytes
            .iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
        && separated
}

pub(super) fn check(shape: Shape, name: &str, location: Location) -> Result<(), Diagnostic> {
    // ほかのモジュールの宣言は、モジュールの修飾を除いた綴りを検査する（[module.qualified]）。
    let name = crate::modules::local_name(name);
    let bytes = name.as_bytes();
    let first = bytes.first().copied().unwrap_or_default();
    let separated = !name.ends_with('_') && !name.contains("__");
    let (valid, rule, description) = match shape {
        Shape::TopLevelBinding => (
            first.is_ascii_uppercase()
                && bytes
                    .iter()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
                && separated,
            "name.top-level-binding",
            "top-level binding names must start with an uppercase letter and contain only uppercase letters, digits, and single separating underscores",
        ),
        Shape::Value => (
            first.is_ascii_lowercase()
                && bytes
                    .iter()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
                && separated,
            "name.value",
            "function, variable, parameter, and field names must start with a lowercase letter and contain only lowercase letters, digits, and single separating underscores",
        ),
        Shape::Type => (
            first.is_ascii_uppercase()
                && bytes.iter().all(u8::is_ascii_alphanumeric)
                && bytes.iter().any(u8::is_ascii_lowercase)
                && !bytes
                    .windows(2)
                    .any(|pair| pair.iter().all(u8::is_ascii_uppercase)),
            "name.type",
            "type names must start with an uppercase letter, contain only letters and digits, include a lowercase letter, and have no adjacent uppercase letters",
        ),
        // 型の名前（小文字を必ず含む）と綴りで区別できるよう、大文字1文字と数字だけにする。
        Shape::TypeParameter => (
            first.is_ascii_uppercase() && bytes[1..].iter().all(u8::is_ascii_digit),
            "name.type-parameter",
            "type parameter names must be one uppercase letter optionally followed by digits",
        ),
        Shape::Variant => (
            first.is_ascii_uppercase() && bytes.iter().all(u8::is_ascii_alphanumeric),
            "name.variant",
            "enum variant names must start with an uppercase letter and contain only letters and digits",
        ),
    };
    if valid {
        Ok(())
    } else {
        Err(location.error(
            ErrorKind::InvalidSource,
            crate::diagnostic!(rule, "invalid name '{name}': {description}"),
        ))
    }
}
