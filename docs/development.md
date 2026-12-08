# ソースの開発規約

コンパイラ、ランタイム、スクリプトとテストの規約を定める。仕様文書の書き方は[仕様の執筆・レビュー基準](spec-writing.md)、PRの作成・レビューは[PRの作業手順](pr.md)、公開までの操作は[リリース手順](releasing.md)に従う。

Suz・Rin共通の原則（命名・責務分離、コメントとrustdoc、ターミナル出力と診断、単体テストの配置規約、検証方針、整形・リントの方針）は[TappoyGK/suzrinの共通規約](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md)を正本とする。以下はSuz固有の配置・命名・診断・テスト・検証コマンドを定める。共通規約とSuz固有の規定が重なる場合は、Suz固有の規定に従う。

## 配置・命名・責務（Suz固有）

| 場所 | 置くもの |
|---|---|
| `compiler/src/` | Rustのコンパイラ・CLIと、その内部を直接検証する単体テスト |
| `compiler/tests/spec_cases/` | 公開API、CLI、生成C、環境層の振る舞いを確認するテスト |
| `compiler/tests/support/`・`compiler/tests/fixtures/` | テストの共通処理と入力データ |
| `compiler/third_party/` | コンパイラが依存するRustクレートのライセンス本文 |
| `compiler/examples/` | テスト基盤の解析処理などを共有する開発用コマンド |
| `runtime/` | 自作のCランタイムと環境層 |
| `runtime/third_party/` | 取得元・ライセンスを明記した外部コード |
| `scripts/` | 開発・検査・配布の操作に使うスクリプト |
| `docs/spec-cases/` | 読んで理解でき、継続してビルド・実行を検証するSuzの仕様例 |

Cのランタイムの外部シンボルには`suz_`を付ける。字句解析・構文解析・型検査・C生成・CLIのどこが判断を担当するかを決めてから実装する。その他の命名・責務分離は[共通規約の命名・責務](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md#命名責務)に従う。

## コメント・ターミナル出力・診断（Suz固有）

コメント・rustdocは[共通規約のコメントとrustdoc](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md#コメントとrustdoc)に、ターミナル出力と診断は[共通規約のターミナル出力と診断](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md#ターミナル出力と診断)に従う。

- 共通規約の「設計文書」はSuzでは[設計記録](design.md)を指す。
- SuzのCLIの出力先・診断形式・終了コードは[ツール仕様](tool.md)の「メッセージと終了」に従う。
- Rustの診断は`diagnostic!`など既存の生成経路を使い、規則IDを表示文から解析し直さない。

## テストの配置と書き方

### 単体テストの配置

[共通規約の単体テストの配置](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md#単体テストの配置)に従う。

### 検証する内容

テストの命名・最小入力・一時ディレクトリ分離・時間しきい値禁止などの基本原則は[共通規約の検証する内容](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md#検証する内容)に従う。Suzでの言語の受理・拒否・実行結果については、次のように仕様例集とRust結合テストを分担する。

- **仕様例集（`docs/spec-cases/`）に置くもの**：言語仕様の各規則IDに対する代表的な受理例・拒否例・パニック例、および規則の境界や誤解しやすい相互作用を説明する例。発見の経緯が回帰テストであっても、境界や相互作用を説明する例および意味比較に必要な受理・拒否の対は仕様例集に残す。
- **Rust結合テスト（`compiler/tests/spec_cases/`）に置くもの**：細かなエラー派生パターンの網羅、型・演算子の組み合わせ網羅、生成Cや内部表現・ビルド設定の検査。

既存例を仕様例集からRust結合テストへ移す場合は、移した例のIDを欠番として残して再利用せず、参照している文書リンクを更新する。移行時はPRに旧ID・移管先テスト・保持する検証項目の対応表を記載し、拒否を単なる失敗判定へ弱めたり、実行・出力・診断位置の検証を落としたり、通常テストを配置換えだけを理由に`#[ignore]`へ移したりしない。

生成Cの検査は、評価順序・余分な確保・呼び出し回数など、実行結果だけでは確認できない性質を対象にする。無関係な一時変数名や整形まで固定しない。

配布検査には、配布物の欠落や設置場所への依存など、配布固有の不具合を検出する検査だけを置く。追加する際は、その場所で検証する理由をコメントに書く。詳しい範囲は[リリース手順](releasing.md#配布検査)、例集の書式と通常・リリース検査の分担は[テスト基盤](../compiler/tests/README.md)を参照すること。

## 整形・リント・確認

整形・リント・抑制と確認の基本方針は[共通規約の整形・リント・確認](https://github.com/TappoyGK/suzrin/blob/main/docs/development-common.md#整形リント確認)に従う。Suzでの確認コマンドは次のとおりである。

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --document-private-items
cargo test --locked
git diff --check
```

`docs/spec-cases/log.md`は、空のpanic理由を含む標準エラーの期待出力をバイト列どおり保持するため、`.gitattributes`で行末空白の検査（`blank-at-eol`）だけを除外する。空の理由でも接頭辞末尾の半角空白が出力されるためであり、ほかの空白検査と他ファイルの検査は維持する。
