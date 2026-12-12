//! コンパイラに同梱する `suz:`・`std:` のモジュール（[module.namespaces]）。
//!
//! `suz:` のモジュールは、`.sif` と、そこに宣言した関数ごとのコンパイラの実装からなる。
//! `std:` のモジュールは、利用者のモジュールと同じく `.sif` と `.suz` からなり、分割フォルダ
//! （[module.dir]）の構成でも持てる。どちらもコンパイラが本文を持ち、プロジェクトの
//! ファイルからは探さない。

/// 同梱のモジュールの `.sif` または `.suz`。
#[derive(Clone, Copy, Debug)]
pub enum Source {
    /// ファイルを持たない。
    Absent,
    /// 単一のファイルの本文。
    File(&'static str),
    /// 分割フォルダ（[module.dir]）の構成ファイルの名前（`voice.suz`）と本文。
    /// `std:` のモジュールだけが持てる。
    Folder(&'static [(&'static str, &'static str)]),
}

impl Source {
    /// 構成ファイル。分割フォルダは、ファイル名のバイト列の辞書順に並べる
    /// （[module.dir-order-diagnostics]）。
    pub(crate) fn units(self) -> Vec<super::Unit> {
        let unit = |file: Option<&str>, text: &str| super::Unit {
            file: file.map(str::to_owned),
            bytes: text.as_bytes().to_vec(),
        };
        match self {
            Self::Absent => Vec::new(),
            Self::File(text) => vec![unit(None, text)],
            Self::Folder(files) => {
                let mut files = files.to_vec();
                files.sort_by_key(|(name, _)| name.as_bytes());
                files
                    .into_iter()
                    .map(|(name, text)| unit(Some(name), text))
                    .collect()
            }
        }
    }
}

/// 同梱のモジュール1つ。
#[derive(Clone, Copy, Debug)]
pub struct Bundled {
    /// 接頭辞を含む論理パス（`suz:math`・`std:text/fmt`）。
    pub path: &'static str,
    pub sif: Source,
    /// `std:` のモジュールの実装。`suz:` のモジュールは持たない。
    pub suz: Source,
    /// `suz:` のモジュールの `.sif` に宣言した関数の名前と、コンパイラの実装。
    /// 実装は、生成Cの関数の本体に置くCの文の並びで、仮引数を宣言の順に
    /// `suz_local_0`、`suz_local_1` … の名前で参照する。
    pub implementations: &'static [(&'static str, &'static str)],
}

/// このコンパイラが持つモジュール。
pub const BUNDLED: &[Bundled] = &[];

/// 接頭辞のある論理パスの部分か。同梱のモジュールは、パスの最初の部分に接頭辞を含む。
pub(crate) fn prefixed(path: &[String]) -> bool {
    path.first().is_some_and(|part| part.contains(':'))
}

/// `suz:` のモジュールか。`.sif` の関数は `.suz` を持たず、コンパイラの実装と対応する。
pub(crate) fn compiler_implemented(path: &[String]) -> bool {
    path.first().is_some_and(|part| part.starts_with("suz:"))
}
