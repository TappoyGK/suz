//! 埋め込んだファイルを、出力ディレクトリへ複製したデータからC23の `#embed` で読む。
//!
//! 利用元: [`crate::codegen`]、[`crate::compile_in`]。
//! 主な対象規則: `[runtime.embed]`。

use super::ExpressionContext;
use crate::{ast::Type, embed::File};
use std::{fmt::Write, rc::Rc};

/// 内容の後に0を1バイト置く。空ファイルでもCの配列は1バイト以上になり、
/// `text` の先頭はNULで終わる。Suzの長さには、この1バイトを含めない。
pub(super) fn declarations(c: &mut String, files: &[Rc<File>]) {
    for file in files {
        let id = file.id;
        writeln!(
            c,
            "[[maybe_unused]] static unsigned char const suz_embed_{id}[] = {{\n#embed \"{}\" suffix(,)\n0 }};",
            file.name()
        )
        .unwrap();
        writeln!(
            c,
            "_Static_assert(sizeof(suz_embed_{id}) == UINT64_C({}), \"embedded file changed after emit-c [runtime.embed]\");",
            file.bytes().len() as u64 + 1
        )
        .unwrap();
    }
}

pub(super) fn expression(
    file: &File,
    text: bool,
    start: u64,
    end: u64,
    ty: Type,
    context: &mut ExpressionContext,
) -> String {
    let id = file.id;
    if text {
        let chars = file.chars().expect("embedded text is valid UTF-8");
        if ty != Type::Text {
            // symbolへの変換は、内容を記号表へ登録する。
            let text = file.shared_text().expect("embedded text is valid UTF-8");
            return super::text::shared_constant(&crate::check::ir::SharedText(text), context);
        }
        context.uses_text = true;
        return format!(
            "(suz_text_view){{(const char *)suz_embed_{id}, UINT64_C({}), UINT64_C({chars}), NULL}}",
            file.bytes().len()
        );
    }
    format!(
        "({}){{ .data = suz_embed_{id} + {start}{} }}",
        ty.with_nilable(false).c_name(),
        super::arrays::lengths_field_init(&[(end - start).to_string()])
    )
}
