//! 元ソースの行・列とバイト位置の対応。引用前にUTF-8としての妥当性を要求しない。

/// 名前と入力バイト列を借用する。行頭索引はファイルごとに1回だけ作る。
pub struct SourceFile<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub(crate) starts: Vec<usize>,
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
        }
    }
    pub fn offset(&self, line: usize, column: usize) -> Option<usize> {
        let mut offset = *self.starts.get(line.checked_sub(1)?)?;
        let end = self.line_end(line - 1);
        for _ in 1..column {
            if offset >= end {
                return None;
            }
            offset = self.scalar_end(offset);
        }
        (column > 0).then_some(offset)
    }
    pub fn position(&self, offset: usize) -> Option<(usize, usize)> {
        if offset > self.bytes.len() {
            return None;
        }
        let line = self.line_index(offset);
        let mut at = self.starts[line];
        let mut column = 1;
        while at < offset {
            at = self.scalar_end(at);
            column += 1;
        }
        Some((line + 1, column))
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
