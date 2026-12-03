//! 文字コードと改行の不正より前に、独立した字句違反があるかを調べる。
//! 不正位置以降の文字や閉じ記号を補わず、切断による未完の字句は候補にしない。

use crate::{Diagnostic, ErrorKind};

pub(crate) fn normalize(bytes: &[u8]) -> Result<String, Diagnostic> {
    let (source, mut fault) = match std::str::from_utf8(bytes) {
        Ok(source) => (source, None),
        Err(error) => {
            let source = std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap();
            (
                source,
                Some((source.len(), "src.encoding", "source is not valid UTF-8")),
            )
        }
    };
    if let Some((offset, _)) = source
        .match_indices('\r')
        .find(|&(offset, _)| source.as_bytes().get(offset + 1) != Some(&b'\n'))
    {
        fault = Some((offset, "src.newline", "CR must be followed by LF"));
    }
    if let Some((offset, rule, message)) = fault {
        let prefix = &source[..offset];
        let (line, column) = super::position(prefix);
        let normalized = prefix.replace("\r\n", "\n");
        if let Err(error) = super::lex(&normalized)
            && !error.incomplete_input
            && (error.line, error.column) < (line, column)
        {
            return Err(error);
        }
        return Err(Diagnostic::new(
            ErrorKind::InvalidSource,
            line,
            column,
            rule,
            message,
        ));
    }
    Ok(source.replace("\r\n", "\n"))
}
