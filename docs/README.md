# 文書目録

## 仕様

| 文書 | 内容 |
|---|---|
| [言語仕様](spec.md) | Suzの文法・型・評価規則・診断 |
| [ランタイム仕様](runtime.md) | 生成プログラムの実行環境・環境層・ログ・パニック |
| [ツール仕様](tool.md) | `suz` のコマンド・配布物・対応環境・外部ツール |
| [仕様例集](spec-cases.md) | 言語仕様の具体例と期待結果 |

## 開発

| 文書 | 内容 |
|---|---|
| [開発への参加](../CONTRIBUTING.md) | イシューの書き方・更新方法、実装STEP（正本：[TappoyGK/suzrin](https://github.com/TappoyGK/suzrin)） |
| [ソースの開発規約](development.md) | 配置・命名、コメント、ターミナル出力、テスト、整形・リント（共通正本：[TappoyGK/suzrin](https://github.com/TappoyGK/suzrin)） |
| [PRの作業手順](pr.md) | PR本文、作業ブランチ、コミット、レビュー、スタック管理（正本：[TappoyGK/suzrin](https://github.com/TappoyGK/suzrin)） |
| [仕様の執筆・レビュー基準](spec-writing.md) | 保証の書き方・規則の配置・編集時の確認（共通正本：[TappoyGK/suzrin](https://github.com/TappoyGK/suzrin)） |
| [設計記録](design.md) | 設計の理由と経緯 |
| [コンパイラ](../compiler/README.md) | ビルド・利用方法・検証方法 |
| [テスト基盤](../compiler/tests/README.md) | テストの実行方法と例集の検証契約 |
| [ランタイム実装](../runtime/README.md) | Cランタイムの構成と同梱ライブラリ |

### 共有文書の更新

- `CONTRIBUTING.md`・`.github/ISSUE_TEMPLATE.md`・`.github/PULL_REQUEST_TEMPLATE.md`・`docs/pr.md` の正本は [TappoyGK/suzrin](https://github.com/TappoyGK/suzrin) にあり、変更は `suzrin` 側で行ってから `suzrin` の `scripts/sync.py` で各リポジトリへ反映する。
- `docs/spec-writing.md` と `docs/development.md` の共通部分を変更するときも、[TappoyGK/suzrin](https://github.com/TappoyGK/suzrin) の文書（`docs/spec-writing-common.md`・`docs/development-common.md`）を更新する。

## リリース

| 文書 | 内容 |
|---|---|
| [リリース手順](releasing.md) | 検査・配布バイナリの生成・公開 |
| [変更履歴](changelog.md) | バージョンごとの利用者向け変更点 |
