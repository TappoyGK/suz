use super::*;

#[test]
fn repeated_and_reverse_positions_reuse_sparse_line_indexes() {
    let text = "\t日e\u{301}x".repeat(4000);
    let source = SourceFile::new("many", text.as_bytes());
    let positions: Vec<_> = text.char_indices().enumerate().step_by(20).collect();
    for &(column, (byte, _)) in positions.iter().chain(positions.iter().rev()) {
        assert_eq!(source.offset(1, column + 1), Some(byte));
        assert_eq!(source.position(byte), Some((1, column + 1)));
        let (units, _) = source.window_units(0, byte);
        assert!(units.len() <= 512);
        assert!(units.iter().any(|unit| unit.0 == byte));
    }
    // 時間ではなくスカラーの走査回数を制限する。索引作成は1回、各検索は定数範囲。
    assert!(source.scanned.get() <= 20_000 + positions.len() * 2 * 1024);
    let indexes = source.indexes.borrow();
    assert_eq!(indexes.len(), 1);
    assert_eq!(indexes[&0].checkpoints.len(), 20_000 / 128 + 1);
}
