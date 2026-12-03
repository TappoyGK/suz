//! 元ソースの行・列とバイト位置の対応。引用前にUTF-8としての妥当性を要求しない。

/// 名前と入力バイト列を借用する。行頭索引はファイルごとに1回だけ作る。
pub struct SourceFile<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub(crate) starts: Vec<usize>,
    indexes: std::cell::RefCell<std::collections::BTreeMap<usize, LineIndex>>,
    #[cfg(test)]
    scanned: std::cell::Cell<usize>,
}

impl<'a> SourceFile<'a> {
    pub fn new(name: &'a str, bytes: &'a [u8]) -> Self {
        let mut starts = vec![0];
        starts.extend(
            bytes
                .iter()
                .enumerate()
                .filter_map(|(i, b)| (*b == b'\n').then_some(i + 1)),
        );
        Self {
            name,
            bytes,
            starts,
            indexes: Default::default(),
            #[cfg(test)]
            scanned: Default::default(),
        }
    }
    pub fn offset(&self, line: usize, column: usize) -> Option<usize> {
        let line = line.checked_sub(1)?;
        self.starts.get(line)?;
        let unit = column.checked_sub(1)?;
        self.with_index(line, |index| {
            (unit <= index.end.unit).then(|| self.seek_unit(index, unit).byte)
        })
    }
    pub fn position(&self, offset: usize) -> Option<(usize, usize)> {
        if offset > self.bytes.len() {
            return None;
        }
        let line = self.line_index(offset);
        let cursor = self.with_index(line, |index| self.seek_byte(index, offset));
        Some((line + 1, cursor.unit + 1))
    }
    fn with_index<T>(&self, line: usize, use_index: impl FnOnce(&LineIndex) -> T) -> T {
        let mut indexes = self.indexes.borrow_mut();
        let index = indexes.entry(line).or_insert_with(|| {
            let end = self.line_end(line);
            let mut cursor = Cursor {
                byte: self.starts[line],
                unit: 0,
                cell: 0,
            };
            let mut checkpoints = vec![cursor];
            while cursor.byte < end {
                self.advance(&mut cursor);
                if cursor.unit.is_multiple_of(128) {
                    checkpoints.push(cursor);
                }
            }
            LineIndex {
                checkpoints,
                end: cursor,
            }
        });
        use_index(index)
    }
    fn advance(&self, cursor: &mut Cursor) {
        #[cfg(test)]
        self.scanned.set(self.scanned.get() + 1);
        let (ch, len) = scalar(&self.bytes[cursor.byte..]).unwrap();
        cursor.cell += width(ch, cursor.cell);
        cursor.byte += len;
        cursor.unit += 1;
    }
    fn seek_unit(&self, index: &LineIndex, unit: usize) -> Cursor {
        let mut cursor = index.checkpoints[unit / 128];
        while cursor.unit < unit {
            self.advance(&mut cursor);
        }
        cursor
    }
    fn seek_byte(&self, index: &LineIndex, byte: usize) -> Cursor {
        let checkpoint = index
            .checkpoints
            .partition_point(|p| p.byte <= byte)
            .saturating_sub(1);
        let mut cursor = index.checkpoints[checkpoint];
        while cursor.byte < byte && cursor.byte < index.end.byte {
            self.advance(&mut cursor);
        }
        cursor
    }
    /// 128単位ごとの索引から最大512単位だけ復元する。逆順のnoteでも行頭を再走査しない。
    pub(crate) fn window_units(&self, line: usize, focus: usize) -> (Vec<Unit>, usize) {
        self.with_index(line, |index| {
            let point = self.seek_byte(index, focus).unit;
            let first = point.saturating_sub(256);
            let last = (point + 256).min(index.end.unit);
            let mut cursor = self.seek_unit(index, first);
            let mut units = Vec::with_capacity(last - first);
            while cursor.unit < last {
                let before = cursor;
                self.advance(&mut cursor);
                units.push((
                    before.byte,
                    cursor.byte,
                    before.cell,
                    cursor.cell - before.cell,
                ));
            }
            (units, index.end.cell)
        })
    }
    pub(crate) fn line_index(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }
    pub(crate) fn line_end(&self, line: usize) -> usize {
        let end = self
            .starts
            .get(line + 1)
            .map_or(self.bytes.len(), |next| next - 1);
        if end > self.starts[line]
            && self.bytes.get(end - 1) == Some(&b'\r')
            && self.bytes.get(end) == Some(&b'\n')
        {
            end - 1
        } else {
            end
        }
    }
    pub(crate) fn scalar_end(&self, start: usize) -> usize {
        start + scalar(&self.bytes[start..]).map_or(0, |(_, len)| len)
    }
    pub(crate) fn normalized_end(&self, start: usize, length: usize) -> usize {
        let mut at = start;
        for _ in 0..length {
            if self.bytes.get(at..at.saturating_add(2)) == Some(b"\r\n") {
                at += 2;
            } else if at < self.bytes.len() {
                at += 1;
            }
        }
        at
    }
}

/// 有効なスカラー値はその長さ、不正UTF-8は1バイトずつ消費する。
pub(crate) fn scalar(bytes: &[u8]) -> Option<(Option<char>, usize)> {
    let first = *bytes.first()?;
    let len = match first {
        0..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 1,
    };
    match bytes
        .get(..len)
        .and_then(|v| std::str::from_utf8(v).ok())
        .and_then(|v| v.chars().next())
    {
        Some(ch) => Some((Some(ch), len)),
        None => Some((None, 1)),
    }
}

// 行全体の文字列や各文字の情報を保持せず、疎な位置索引だけを共有する。
#[derive(Clone, Copy)]
struct Cursor {
    byte: usize,
    unit: usize,
    cell: usize,
}
struct LineIndex {
    checkpoints: Vec<Cursor>,
    end: Cursor,
}
pub(crate) type Unit = (usize, usize, usize, usize);
fn width(ch: Option<char>, cell: usize) -> usize {
    use unicode_width::UnicodeWidthChar;
    match ch {
        None => 4,
        Some(ch) if ch == char::from(9) => 4 - cell % 4,
        Some(ch) if !visible(ch) => {
            4 + ((32 - (ch as u32).leading_zeros()).max(1) as usize).div_ceil(4)
        }
        Some(ch) => ch.width().unwrap_or(1),
    }
}
pub(crate) fn visible(ch: char) -> bool {
    !ch.is_control()
        && !matches!(ch as u32,
        0x061c | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f |
        0xfe0e..=0xfe0f | 0xfeff | 0x1f3fb..=0x1f3ff | 0xe0000..=0xe007f)
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
