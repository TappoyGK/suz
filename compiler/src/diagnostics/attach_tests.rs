use super::*;

fn error(line: usize, column: usize) -> crate::Diagnostic {
    crate::Diagnostic::new(
        crate::ErrorKind::InvalidSource,
        line,
        column,
        "type.expected",
        "bad type",
    )
}

fn selected(diagnostic: &crate::Diagnostic) -> std::ops::Range<usize> {
    diagnostic
        .presentation
        .as_ref()
        .unwrap()
        .primary
        .as_ref()
        .unwrap()
        .span
        .range
        .clone()
}

#[test]
fn rescanning_stops_after_the_last_related_line_and_keeps_raw_offsets() {
    // 後続の不正字句まで再解析すると、先頭の完成した字句長も失う。
    // 合成診断で再走査の範囲を検証し、EOFと誤認しないよう終端の改行も含める。
    let bytes = b"true\r\nfalse\r\n\xff";
    let mut diagnostic = error(1, 1);
    diagnostic.related.push(error(2, 1));
    attach(bytes, Some(&mut diagnostic), &mut [], TokenSource::Rescan);
    assert_eq!(selected(&diagnostic), 0..4);
    assert_eq!(selected(&diagnostic.related[0]), 6..11);
}

#[test]
fn known_tokens_and_lexical_fallback_do_not_rescan_the_source() {
    let tokens = crate::lexer::lex("true").unwrap();
    let mut diagnostic = error(1, 1);
    attach(
        b"true\n\xff",
        Some(&mut diagnostic),
        &mut [],
        TokenSource::Known(&tokens),
    );
    assert_eq!(selected(&diagnostic), 0..4);
    let mut diagnostic = error(1, 1);
    attach(
        b"true",
        Some(&mut diagnostic),
        &mut [],
        TokenSource::Unavailable,
    );
    assert_eq!(selected(&diagnostic), 0..1);
    let mut eof = error(1, 5);
    attach(
        b"true",
        Some(&mut eof),
        &mut [],
        TokenSource::Known(&tokens),
    );
    assert_eq!(selected(&eof), 4..4);
}

#[test]
fn interpolation_lengths_are_available_from_known_and_rescanned_tokens() {
    let tokens = crate::lexer::lex("\"${true}\"").unwrap();
    for source in [TokenSource::Known(&tokens), TokenSource::Rescan] {
        let mut diagnostic = error(1, 4);
        attach(
            b"\"${true}\"\r\n\xff",
            Some(&mut diagnostic),
            &mut [],
            source,
        );
        assert_eq!(selected(&diagnostic), 3..7);
    }
}

#[test]
fn raw_positions_handle_notes_in_reverse_order_invalid_bytes_and_eof() {
    let bytes = "\t日e\u{301}\r\nx".as_bytes();
    let mut diagnostic = error(2, 2);
    diagnostic.related.push(error(1, 4));
    diagnostic.related.push(error(1, 2));
    attach(
        bytes,
        Some(&mut diagnostic),
        &mut [],
        TokenSource::Unavailable,
    );
    assert_eq!(selected(&diagnostic), bytes.len()..bytes.len());
    assert_eq!(
        &bytes[selected(&diagnostic.related[0])],
        "\u{301}".as_bytes()
    );
    assert_eq!(&bytes[selected(&diagnostic.related[1])], "日".as_bytes());
    for (bytes, line, column, range) in [
        (b"".as_slice(), 1, 1, 0..0),
        (b"x\r\n".as_slice(), 2, 1, 3..3),
        (b"x\xff".as_slice(), 1, 2, 1..2),
    ] {
        let mut diagnostic = error(line, column);
        attach(
            bytes,
            Some(&mut diagnostic),
            &mut [],
            TokenSource::Unavailable,
        );
        assert_eq!(selected(&diagnostic), range);
    }
}
