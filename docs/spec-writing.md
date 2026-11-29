# 仕様の執筆・レビュー基準

言語の目的は[言語仕様](spec.md)を正本とする。この文書は、その規定を欠落させずに仕様を記述・整理するための基準である。

Suz・Rin共通の原則（処理量・資源消費の定型文、正本配置の判断順、規範と例の区別、規則IDの運用原則、編集と仕様変更の区別、機械・人による確認項目）は[TappoyGK/suzrinの共通基準](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md)を正本とする。以下はSuz固有の配置・規則ID・例外・確認事項を定める。共通基準とSuz固有の規定が重なる場合は、Suz固有の規定に従う。

## 処理量と資源消費の規定

[execution.cost-resources](spec.md)に従い、処理量と資源消費について上限を定める範囲・定めない範囲を読み分けられるように書く。定型文（「処理量の上限を定める。」「処理量の上限を定めない。」）と4項目の表の書き方は[共通基準§1](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md#1-処理量と資源消費の規定)に従う。

## 正本を置く場所

| 内容 | 正本 |
|---|---|
| 文法・型・評価・失敗条件、言語の操作に伴う処理量と資源消費の規定 | [言語仕様](spec.md) |
| CLI、検査を行うコマンド、計測機能の条件・出力・時間と資源への影響 | [ツール仕様](tool.md) |
| 規定を実現する生成C・ランタイム・環境層の実装契約 | [ランタイム仕様](runtime.md) |
| 受理・拒否・実行結果の具体例 | [仕様例集](spec-cases.md) |
| コンパイラAPI・開発方法 | [コンパイラの説明](../compiler/README.md) |
| テストの実行方法・検証手順 | [テスト基盤](../compiler/tests/README.md) |
| 設計の理由・経緯 | [設計記録](design.md) |

配置の判断順（`log`・`ignore`などのソース構文は言語仕様に置き、CLIオプションとの対応や計測機能はツール仕様へ分ける等）は[共通基準§2](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md#2-正本配置の判断順)に、規範・要約・理由・例の区別は[共通基準§3](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md#3-規範要約理由例)に従う。

**計測機能固有のパニックの例外**：失敗条件の正本はツール仕様に置く。言語仕様にはパニック診断IDの入口だけを置き、正本を参照する。入口に条件を追加したり、同じ条件を二重定義したりしない。共通のパニック動作は言語仕様に従う。

## 規則IDと参照

| 接頭辞 | 定義する文書と役割 |
|---|---|
| `rt.` | 言語仕様：実行時の意味・検査・パニック診断 |
| `runtime.` | ランタイム仕様：実装の契約 |
| `tool.` | ツール仕様：コマンドと追加機能の契約 |
| `test.` | テスト基盤：検証の契約 |
| 上記以外（`src.`・`type.`・`arena.`など） | 言語仕様：各分野の言語の契約 |

パニック診断IDは`rt.`とするが、`rt.`をパニックする規則だけに限定しない。`error.*`と`err.*`などの接頭辞を見た目のために全面統一しない。その他の規則IDの運用・改名・移動・参照は[共通基準§4](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md#4-規則idの運用原則)に従う。

## 編集と仕様変更の区別・確認

編集と仕様変更の区別は[共通基準§5](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md#5-編集と仕様変更の区別)に、機械・人による確認項目は[共通基準§6](https://github.com/TappoyGK/suzrin/blob/main/docs/spec-writing-common.md#6-確認)に従う。Suzでは機械的な確認項目として、パニック診断の`rt.`制約も併せて確認する。
