//! コンパイラに同梱する `suz:`・`std:` のモジュール（[module.namespaces]）。
//!
//! `suz:` のモジュールは、`.sif` と、そこに宣言した関数ごとのコンパイラの実装からなる。
//! `std:` のモジュールは、利用者のモジュールと同じく `.sif` と `.suz` からなる。
//! どちらもコンパイラが本文を持ち、プロジェクトのファイルからは探さない。

/// 同梱のモジュール1つ。
#[derive(Clone, Copy, Debug)]
pub struct Bundled {
    /// 接頭辞を含む論理パス（`suz:math`・`std:text/fmt`）。
    pub path: &'static str,
    pub sif: Option<&'static str>,
    /// `std:` のモジュールの実装。`suz:` のモジュールは持たない。
    pub suz: Option<&'static str>,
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
