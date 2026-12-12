# 変更履歴

利用者に関わる変更をバージョンごとに記載する。

## v0.3.13

- ブロックの出口で後始末を実行する`defer`・`errdefer`を追加した。`errdefer`はエラーで出るときだけ実行する。（[#123](https://github.com/TappoyGK/suz/issues/123)・[#363](https://github.com/TappoyGK/suz/pull/363)）
- 静的ファイルをコンパイル時に埋め込む`embed_text "パス"`・`embed_bytes "パス"`を追加した。（[#138](https://github.com/TappoyGK/suz/issues/138)・[#370](https://github.com/TappoyGK/suz/pull/370)）
- 整数リテラルに2進（`0b`）・8進（`0o`）・16進（`0x`）の表記と、数字の間の`_`を追加した。数値リテラルの直後に識別子の文字が続く綴りは、字句の誤りとした。（[#236](https://github.com/TappoyGK/suz/issues/236)・[#379](https://github.com/TappoyGK/suz/pull/379)）
- バイト列とビット列を分解して束縛する`let [...]`を追加した。（[#122](https://github.com/TappoyGK/suz/issues/122)・[#381](https://github.com/TappoyGK/suz/pull/381)）
- `trusted`の中で、非nilの配列参照の先頭ポインタをC関数の`*T`・`*const T`へコピーせずに渡せるようにした。Cの`void *`に当たる仮引数の型`*void`を追加し、`c_bytes`・`c_byte_len`を配列にも使えるようにした。`len_t`から`_size_t`への変換を常に成功する変換にした。（[#215](https://github.com/TappoyGK/suz/issues/215)・[#383](https://github.com/TappoyGK/suz/pull/383)）
- 成功型が`void`の関数で、本体の末尾まで実行して戻る経路でも`@ensures`を証明するようにした。（[#369](https://github.com/TappoyGK/suz/issues/369)・[#384](https://github.com/TappoyGK/suz/pull/384)）
- `_`と書いたループ変数の値を、生成Cで作らないようにした。（[#366](https://github.com/TappoyGK/suz/issues/366)・[#385](https://github.com/TappoyGK/suz/pull/385)）
- 同じ構造体型を複数のフィールドに持つ構造体を入れ子にしたとき、検査とCの生成で型をたどり直さないようにし、入れ子の深さに対して指数で伸びていた時間を改善した。（[#365](https://github.com/TappoyGK/suz/issues/365)・[#386](https://github.com/TappoyGK/suz/pull/386)）
- C固有整数型になる整数リテラルを、契約式と証明で、同じ型の束縛と同じに扱うようにした。（[#367](https://github.com/TappoyGK/suz/issues/367)・[#389](https://github.com/TappoyGK/suz/pull/389)）
- 汎用の要求の形の誤りと、型引数の値への添字・`as`の診断で、出る規則IDを規則の文から決まるようにした。（[#368](https://github.com/TappoyGK/suz/issues/368)・[#390](https://github.com/TappoyGK/suz/pull/390)）
- 定数の`text`の内容を、使うたびに生成Cへ書き出さず、内容ごとに1回だけ置くようにした。（[#382](https://github.com/TappoyGK/suz/issues/382)・[#391](https://github.com/TappoyGK/suz/pull/391)）
- 構造化並行の`parallel { spawn { ... } }`を追加した。子は外の束縛を読み取り専用で共有し、自分だけが使う外の`var`に結果を書く。データ競合は型と書き込み先の検査でコンパイル時に拒否する。（[#137](https://github.com/TappoyGK/suz/issues/137)・[#395](https://github.com/TappoyGK/suz/pull/395)）
- 配列を要素・行ごとに分けて並行に更新する`parallel for`と、2つの配列の格納範囲が重ならないかを調べる`disjoint(a, b)`を追加した。（[#250](https://github.com/TappoyGK/suz/issues/250)・[#396](https://github.com/TappoyGK/suz/pull/396)）
- Cから非同期に呼ばれる`interrupt fn`を追加した。入口から到達する確保・出力・再帰などを静的に拒否し、Cへ関数ポインタとして渡せるようにした。入口では浮動小数点環境を保存・復元する。Cから受け取るデータポインタを`or`で参照と配列に変換でき、`extern`構造体のポインタのフィールドとnil許容のポインタ仮引数を使えるようにした。（[#173](https://github.com/TappoyGK/suz/issues/173)・[#398](https://github.com/TappoyGK/suz/pull/398)）
- 待たずに値を受け渡す原子セル`atomic T`と、1つの書き手から1つの読み手へ最新の複合値をそろった形で受け渡すつまみ`knob T`を追加した。どちらも`interrupt fn`から使え、ロックを使わずに読み書きする。（[#251](https://github.com/TappoyGK/suz/issues/251)・[#409](https://github.com/TappoyGK/suz/pull/409)）
- 配列型の添字の型の次元に型引数を書けるようにした（`.[E; K]`）。型引数には、列挙型か要素数が上限以内の値域制限型に限る要求`@needs K: index`を付ける。`match type`の配列のパターンで添字の型を束縛し、取り出した要素の型と添字の型の組を保つようにした。（[#364](https://github.com/TappoyGK/suz/issues/364)・[#420](https://github.com/TappoyGK/suz/pull/420)）
- 構造体のフィールドの値についての条件（`b.v < len t`など）を、範囲の証明と契約の証明に使えるようにした。フィールドへの代入では、そのフィールドの条件だけを忘れる。成功型が`void`の呼び出しの`@ensures`も呼び出し元へ引き継ぎ、`ifexpr`・`matchexpr`・`or`の構造体の結果ではフィールドの条件を合流する。（[#387](https://github.com/TappoyGK/suz/issues/387)・[#423](https://github.com/TappoyGK/suz/pull/423)）
- `if`・`elif`・`match`・`let ... else`の腕を`panic`文で抜けたとき、後ろの続行経路で条件の否定を証明に使うようにした。（[#417](https://github.com/TappoyGK/suz/issues/417)・[#430](https://github.com/TappoyGK/suz/pull/430)）
- 成功型が`void`の失敗するメソッドの呼び出しと、フィールドの関数値の呼び出しの文にも、`or return`・`or fail`・制御を移す`or error`の腕を付けられるようにした。（[#415](https://github.com/TappoyGK/suz/issues/415)・[#428](https://github.com/TappoyGK/suz/pull/428)）
- 配列でも`text`でもない値への添字・切り出しの診断を、読み取りと書き込みで`[array.index]`に揃え、位置を対象の式の先頭にした。（[#392](https://github.com/TappoyGK/suz/issues/392)・[#422](https://github.com/TappoyGK/suz/pull/422)）
- 型付きCポインタを書けない位置の`*T`・`*T?`・`**T`の診断の位置を、`*const T`と同じく`*`にした。（[#402](https://github.com/TappoyGK/suz/issues/402)・[#424](https://github.com/TappoyGK/suz/pull/424)）
- キーワードや組み込み型名をフィールド・列挙子・型引数・メソッドなどの名前に書いた違反を、宣言の種類によらず`[src.ident]`にした。（[#407](https://github.com/TappoyGK/suz/issues/407)・[#427](https://github.com/TappoyGK/suz/pull/427)）
- 同じ比較式に比較できない値の比較と、書けない位置の`nil`の2つの違反があるとき、位置が先の違反を報告するようにした。（[#408](https://github.com/TappoyGK/suz/issues/408)・[#429](https://github.com/TappoyGK/suz/pull/429)）
- 小さい仕事の`parallel`・`parallel for`を繰り返したとき、ワーカーへの受け渡しと起床の費用が並列度とともに膨らまないようにした。（[#399](https://github.com/TappoyGK/suz/issues/399)・[#425](https://github.com/TappoyGK/suz/pull/425)）
- `parallel`の子が並行に`log`・`as symbol`を行ったとき、ロックの競合で並列度1より遅くならないようにした。（[#397](https://github.com/TappoyGK/suz/issues/397)・[#426](https://github.com/TappoyGK/suz/pull/426)）
- `static fn`をフィールドへ入れる箇所と、読んで呼ぶ箇所がどちらも多いとき、検査の時間とメモリが2乗で伸びないようにした。（[#411](https://github.com/TappoyGK/suz/issues/411)・[#431](https://github.com/TappoyGK/suz/pull/431)）

## v0.3.12

- `log`・`panic`・`or panic`に通常の式を埋め込めるようにし、本文に`text`式と`symbol`を使えるようにした。直接のテンプレートは本文全体を確保せずに書き出し、除外されるログは呼び出しや確保を生成しないようにした。（[#287](https://github.com/TappoyGK/suz/issues/287)・[#349](https://github.com/TappoyGK/suz/pull/349)）
- `text`を要求する実引数では、実行時のテンプレートの`textbuf`を省略できるようにした（`put("n=${n}")`）。（[#275](https://github.com/TappoyGK/suz/issues/275)・[#351](https://github.com/TappoyGK/suz/pull/351)）
- 値域制限型に`.`・`#`メソッドを定義できるようにした。書き込み可能な配列の要素とそのフィールドを`#`メソッドの受け手にできるようにした。（[#278](https://github.com/TappoyGK/suz/issues/278)・[#352](https://github.com/TappoyGK/suz/pull/352)）
- 演算子メソッドに失敗する戻り値型（`-> T or E`）を宣言できるようにした。呼び出しには関数呼び出しと同じ失敗処理を求め、`@needs`の演算子要求にもエラー指定を書けるようにした。（[#277](https://github.com/TappoyGK/suz/issues/277)・[#353](https://github.com/TappoyGK/suz/pull/353)）
- 列挙型の基底型を省略できるようにした。省略した場合は`u8`として扱う。（[#276](https://github.com/TappoyGK/suz/issues/276)・[#354](https://github.com/TappoyGK/suz/pull/354)）
- C固有整数型の型注釈を付けたトップレベルの`fix`を、整数リテラルで宣言できるようにした。範囲は生成Cのコンパイル時に検査する。（[#280](https://github.com/TappoyGK/suz/issues/280)・[#355](https://github.com/TappoyGK/suz/pull/355)）
- 使わないループ変数を`_`と書けるようにした。2変数形式の片側にも書ける。（[#279](https://github.com/TappoyGK/suz/issues/279)・[#356](https://github.com/TappoyGK/suz/pull/356)）
- 配列と構造体をテンプレートに埋め込んで表示できるようにした。入れ子の文字列は引用符とエスケープ付きで表示し、要素全体を複製せずに書き出す。（[#294](https://github.com/TappoyGK/suz/issues/294)・[#357](https://github.com/TappoyGK/suz/pull/357)）
- 汎用宣言の型引数に、表示可能性の要求`@needs T: ${}`を書けるようにした。（[#295](https://github.com/TappoyGK/suz/issues/295)・[#358](https://github.com/TappoyGK/suz/pull/358)）
- 型引数の名前を、ASCIIの大文字1文字と、それに続く0文字以上の数字（`T`・`K`・`T2`）に限った。`Item`のように小文字を含む名前は使えなくなった。読み取り・書き換えメソッドにメソッド固有の型引数を宣言できるようにした。式の静的な型を表す`typeof(式)`と、型で分岐する`match type`・`matchexpr type`、型引数を列挙した型に限る`@needs T: in(...)`を追加した。具体化では一致した腕だけのコードを生成する。（[#334](https://github.com/TappoyGK/suz/issues/334)・[#361](https://github.com/TappoyGK/suz/pull/361)）

## v0.3.11

- コンパイルエラーの主位置と違反の報告順を統一し、独立した違反と先行エラーから派生する診断を区別した。字句・構文・型・定数・契約の検査で、原因と異なる位置や順序に診断が出る問題を修正した。（[#219](https://github.com/TappoyGK/suz/issues/219)・[#315](https://github.com/TappoyGK/suz/pull/315)）
- 診断に行番号付きのソース引用、該当範囲の下線、関連箇所の`note`、確度を区別した修正案の`help`を追加した。Unicodeの表示幅・CRLF・長い行に対応し、`--color auto|always|never`で診断の色を選べるようにした。診断表示に使うunicode-widthのライセンスを同梱した。（[#303](https://github.com/TappoyGK/suz/issues/303)・[#329](https://github.com/TappoyGK/suz/pull/329)）
- 配列アクセスの`.`・`#`の欠落を原因位置で説明し、読み取り専用の値への書き込みでは制限の由来を表示するようにした。意図が曖昧な入力には、確実な置換として修正を勧めないようにした。（[#288](https://github.com/TappoyGK/suz/issues/288)・[#332](https://github.com/TappoyGK/suz/pull/332)）
- 構文・名前・型・メソッド呼び出しなどの基本エラーに、原因位置と修正案内を追加した。閉じ括弧や必要な`or`の欠落を説明し、不正な文字や途中で終わった入力でも具体的な診断を返すようにした。（[#304](https://github.com/TappoyGK/suz/issues/304)・[#333](https://github.com/TappoyGK/suz/pull/333)）
- 契約・配列の範囲保証に失敗したとき、未証明の条件、引数の対応、覚えていた根拠と代入・呼び出しによって失った条件を示すようにした。診断用の履歴を差分で処理し、失敗する入力の重複走査を削減した。（[#311](https://github.com/TappoyGK/suz/issues/311)・[#336](https://github.com/TappoyGK/suz/pull/336)）
- 寿命・arenaの診断で、参照の由来・確保先・保存先の寿命を対比するようにした。反復内の確保警告では確保経路と回収されない作業領域を示し、報告する診断だけを組み立てることで余分な解析を削減した。（[#312](https://github.com/TappoyGK/suz/issues/312)・[#337](https://github.com/TappoyGK/suz/pull/337)）
- 整数の等式追跡で、不要な上下限の問い合わせ・関係探索・分岐ごとの束縛表更新を削減し、多数の束縛や合流を含む入力の検査を高速化した。（[#300](https://github.com/TappoyGK/suz/issues/300)・[#340](https://github.com/TappoyGK/suz/pull/340)）
- 寿命解析で確保候補と診断履歴を共有し、呼び出し先の結果または新しい実体を返す関数を連ねた際に、検査時間が関数数の2乗で増える問題を改善した。（[#177](https://github.com/TappoyGK/suz/issues/177)・[#341](https://github.com/TappoyGK/suz/pull/341)）
- 整数の区間・項どうしの関係・除外定数を共通の証明モデルへ統合し、算術式、束縛、代入、分岐、代替値をまたいで範囲保証と契約証明に使えるようにした。整数の除算・剰余・ビット演算や定数名の範囲を添字・切り出しへ接続し、非負かつ非零の値から正であることを証明できるようにした。（[#345](https://github.com/TappoyGK/suz/issues/345)・[#346](https://github.com/TappoyGK/suz/pull/346)）
- 構造体の初期化・コピー・`with`・フィールド取得で配列の長さを引き継ぎ、列挙型で選ぶ部分配列の寸法と、呼び出し結果を直接返す場合の`@ensures`を証明に使えるようにした。証明失敗時には分かった範囲と必要な範囲・関係を表示するようにした。（[#345](https://github.com/TappoyGK/suz/issues/345)・[#346](https://github.com/TappoyGK/suz/pull/346)）
- 除外条件の索引と分岐環境を共有し、一時値の破棄では関係する辺だけを更新するようにした。除外条件の問い合わせ・分岐・合流を繰り返す入力で、全条件の再構築と重複探索を削減した。（[#345](https://github.com/TappoyGK/suz/issues/345)・[#346](https://github.com/TappoyGK/suz/pull/346)）

## v0.3.10

- Homebrew配布の既定CコンパイラをLLVM Clang 23系に揃え、`--cc`・`SUZ_CC`・PATHの順で選択できるようにした。macOS SDKを事前検査・コンパイル・リンクへ一貫して渡し、生成Cとランタイムを並列コンパイルするようにした。`emit-c`の出力スクリプトも同じビルド方式に対応した。（[#306](https://github.com/TappoyGK/suz/issues/306)・[#310](https://github.com/TappoyGK/suz/pull/310)）
- 多次元配列の一括書き込みに、軸の束縛・無添字の演算・転置を追加した。（[#205](https://github.com/TappoyGK/suz/issues/205)・[#268](https://github.com/TappoyGK/suz/pull/268)）
- 一括演算の結果から新しい配列を1パスで確保・初期化する構文を追加し、軸の指定・推論とSoA配列に対応した。（[#206](https://github.com/TappoyGK/suz/issues/206)・[#282](https://github.com/TappoyGK/suz/pull/282)）
- 配列のリダクション（`sum`・`min`・`max`・`all`・`any`）を追加した。浮動小数点の総和は8レーンで集約し、`all`・`any`は結果が確定した時点で走査を止めるようにした。（[#207](https://github.com/TappoyGK/suz/issues/207)・[#284](https://github.com/TappoyGK/suz/pull/284)）
- 値域制限型を配列の添字の型として使えるようにし、初期化・反復・一括演算・リダクションに対応した。（[#211](https://github.com/TappoyGK/suz/issues/211)・[#290](https://github.com/TappoyGK/suz/pull/290)）
- 整数・`char`・値域制限型の`match`・`matchexpr`に範囲パターンを追加し、値の全体が言語で決まる型では宣言値域に対する網羅性を検査できるようにした。あわせて`matchexpr`・`ifexpr`のCコード生成で、分岐数に対して非線形に増えていた文字列構築を改善した。（[#212](https://github.com/TappoyGK/suz/issues/212)・[#293](https://github.com/TappoyGK/suz/pull/293)）
- 整数の束縛・単純代入で得られる等式を、配列の範囲保証・契約・整数変換・算術の範囲推論に使えるようにした。あわせてクロージャ検査と寿命解析で局所名の表を複製する処理を削減した。（[#245](https://github.com/TappoyGK/suz/issues/245)・[#296](https://github.com/TappoyGK/suz/pull/296)）
- 値域制限型とトップレベルの定数配列を併用した際の内部エラーを修正した。定数解決の重複評価・全件コピーを減らし、定数配列の要素に対する算術警告の欠落も修正した。（[#269](https://github.com/TappoyGK/suz/issues/269)・[#301](https://github.com/TappoyGK/suz/pull/301)）
- 値域制限型とC固有整数型の間の明示変換が拒否される不具合を修正した。C整数型から値域制限型への変換では、宣言された上下限によって検査・飽和するようにした。（[#270](https://github.com/TappoyGK/suz/issues/270)・[#302](https://github.com/TappoyGK/suz/pull/302)）

## v0.3.9

- 参照と変更権限の型体系を整理し、読み取り専用参照を`ref`・書き込み可能参照を`mut`、読み取り専用配列参照を`.[T]`・書き込み可能配列参照を`#[T]`とした。トップレベルに置ける定数配列と定数での`nil`許容参照にも対応し、空参照リテラルを`null`から`nil`へ改めた。（[#170](https://github.com/TappoyGK/suz/issues/170)・[#178](https://github.com/TappoyGK/suz/pull/178)・[#179](https://github.com/TappoyGK/suz/issues/179)・[#181](https://github.com/TappoyGK/suz/issues/181)・[#184](https://github.com/TappoyGK/suz/pull/184)・[#185](https://github.com/TappoyGK/suz/issues/185)・[#186](https://github.com/TappoyGK/suz/pull/186)・[#187](https://github.com/TappoyGK/suz/issues/187)・[#188](https://github.com/TappoyGK/suz/pull/188)・[#189](https://github.com/TappoyGK/suz/issues/189)・[#190](https://github.com/TappoyGK/suz/pull/190)）
- 文字列を作業領域に置く`textbuf`と追記を追加し、`symbol`は明示的にインターンするときだけ使う形にした。（[#172](https://github.com/TappoyGK/suz/issues/172)・[#176](https://github.com/TappoyGK/suz/pull/176)）
- テンプレートの記法をバッククォートから二重引用符（`"..."`）へ変更し、文字リテラルを`\a`形式へ改めて文字とテンプレートのエスケープ規則をRinと共通化した。（[#199](https://github.com/TappoyGK/suz/issues/199)・[#201](https://github.com/TappoyGK/suz/pull/201)・[#209](https://github.com/TappoyGK/suz/issues/209)・[#220](https://github.com/TappoyGK/suz/pull/220)）
- 制御の流れで判定済みの条件を記憶し、配列の添字・切り出しの範囲保証に使えるようにした。（[#171](https://github.com/TappoyGK/suz/issues/171)・[#191](https://github.com/TappoyGK/suz/pull/191)）
- 1次元配列の一括書き込み・ループ融合・マスク付き一括書き込みを追加し、マスク付き一括書き込みを自動ベクトル化できるループで出力するようにした。（[#136](https://github.com/TappoyGK/suz/issues/136)・[#208](https://github.com/TappoyGK/suz/pull/208)・[#217](https://github.com/TappoyGK/suz/issues/217)・[#237](https://github.com/TappoyGK/suz/pull/237)）
- 列挙型を添字にする配列（1次元および多次元配列の一部次元）と、配列の2変数反復・列挙型・値域制限型の型名反復を追加した。（[#145](https://github.com/TappoyGK/suz/issues/145)・[#204](https://github.com/TappoyGK/suz/pull/204)・[#203](https://github.com/TappoyGK/suz/issues/203)・[#228](https://github.com/TappoyGK/suz/pull/228)・[#202](https://github.com/TappoyGK/suz/issues/202)・[#222](https://github.com/TappoyGK/suz/pull/222)）
- SoA（Structure of Arrays）レイアウト配列を追加した。（[#139](https://github.com/TappoyGK/suz/issues/139)・[#216](https://github.com/TappoyGK/suz/pull/216)）
- 値域制限型（`range`）を追加した。（[#140](https://github.com/TappoyGK/suz/issues/140)・[#213](https://github.com/TappoyGK/suz/pull/213)）
- 基本算術・ラップ演算・シフト・演算子メソッド（`<<%`・`>>%`・`>>>`・`>>>%`・浮動小数点`%`・`%%`・単項`-%`等）および飽和算術（`+|`・`-|`・`*|`・`<<|`）・飽和変換（`as|`）・飽和演算子メソッドを追加した。（[#193](https://github.com/TappoyGK/suz/issues/193)・[#195](https://github.com/TappoyGK/suz/pull/195)・[#121](https://github.com/TappoyGK/suz/issues/121)・[#197](https://github.com/TappoyGK/suz/pull/197)）
- `@expects`・`@ensures`による関数・メソッドの静的契約と範囲保証連携を追加し、汎用関数・汎用構造体メソッド・`#`メソッドの`self`引き継ぎ、寸法名の実引数次元解決、`len self.フィールド`の証明に対応した。（[#124](https://github.com/TappoyGK/suz/issues/124)・[#214](https://github.com/TappoyGK/suz/pull/214)・[#229](https://github.com/TappoyGK/suz/issues/229)・[#230](https://github.com/TappoyGK/suz/pull/230)・[#239](https://github.com/TappoyGK/suz/issues/239)・[#241](https://github.com/TappoyGK/suz/pull/241)・[#244](https://github.com/TappoyGK/suz/issues/244)・[#266](https://github.com/TappoyGK/suz/pull/266)）
- 構造体の値仮引数を生成Cで`const restrict`ポインタ渡しにし、変換・比較の算術式でネイティブ64ビット経路を使うようにした。あわせてパーサー・検査・コード生成の非線形処理と無駄を解消し、大規模ソースのコンパイル速度を改善した。（[#148](https://github.com/TappoyGK/suz/issues/148)・[#192](https://github.com/TappoyGK/suz/pull/192)・[#198](https://github.com/TappoyGK/suz/issues/198)・[#200](https://github.com/TappoyGK/suz/pull/200)・[#223](https://github.com/TappoyGK/suz/issues/223)・[#231](https://github.com/TappoyGK/suz/issues/231)・[#238](https://github.com/TappoyGK/suz/pull/238)・[#240](https://github.com/TappoyGK/suz/issues/240)・[#243](https://github.com/TappoyGK/suz/pull/243)・[#248](https://github.com/TappoyGK/suz/issues/248)・[#252](https://github.com/TappoyGK/suz/pull/252)・[#263](https://github.com/TappoyGK/suz/pull/263)）
- トップレベル`fix`での確保診断、配列参照とスカラー比較の診断、および配列要素型内の汎用構造体具体化における`@needs`・演算子重なり検査と`fnshape`解決を修正した。（[#169](https://github.com/TappoyGK/suz/issues/169)・[#174](https://github.com/TappoyGK/suz/pull/174)・[#210](https://github.com/TappoyGK/suz/issues/210)・[#218](https://github.com/TappoyGK/suz/pull/218)・[#247](https://github.com/TappoyGK/suz/issues/247)・[#261](https://github.com/TappoyGK/suz/pull/261)）

## v0.3.8

- `arena fn`を廃止し、通常の関数・メソッド・クロージャから呼び出し時の作業領域へ確保できるようにした。mainには既定の作業領域を設けた。（[#129](https://github.com/TappoyGK/suz/issues/129)・[#134](https://github.com/TappoyGK/suz/pull/134)）
- ループの各回で不要になる実体が、外側の作業領域に蓄積する場合の警告を追加した。（[#129](https://github.com/TappoyGK/suz/issues/129)・[#134](https://github.com/TappoyGK/suz/pull/134)）
- 作業領域に確保する配列を追加し、多次元配列・部分配列の参照・切り出し・反復に対応した。（[#97](https://github.com/TappoyGK/suz/issues/97)・[#142](https://github.com/TappoyGK/suz/pull/142)）
- 配列の寸法に名前を付け、引数同士の長さの一致を検査できるようにした。添字が範囲内と分かる場合は、境界検査と読み取り時の`or`を不要にした。（[#97](https://github.com/TappoyGK/suz/issues/97)・[#142](https://github.com/TappoyGK/suz/pull/142)）
- 浮動小数点演算で不要な一時変数と、定数のビット変換関数の呼び出しを減らした。（[#142](https://github.com/TappoyGK/suz/pull/142)）
- `--log-arena`で、作業領域ごとの最大使用量をツリー表示できるようにした。全体集計とCSV出力にも対応した。（[#147](https://github.com/TappoyGK/suz/issues/147)・[#151](https://github.com/TappoyGK/suz/pull/151)）
- 浮動小数点型で正確に表せない整数リテラルを、暗黙に丸めずコンパイルエラーにした。（[#126](https://github.com/TappoyGK/suz/issues/126)・[#164](https://github.com/TappoyGK/suz/pull/164)）
- READMEに作業領域によるメモリ管理の説明を加え、仕様書に操作ごとの処理量・資源消費の上限と条件を明記した。仕様例集も拡充した。（[#146](https://github.com/TappoyGK/suz/issues/146)・[#150](https://github.com/TappoyGK/suz/pull/150)・[#152](https://github.com/TappoyGK/suz/issues/152)・[#153](https://github.com/TappoyGK/suz/pull/153)）

## v0.3.7

- 関数・構造体・`fnshape`に型引数を指定できるようにし、関数呼び出しでは実引数から型引数を推論できるようにした。（[#118](https://github.com/TappoyGK/suz/issues/118)・[#119](https://github.com/TappoyGK/suz/pull/119)）
- 型引数に必要な演算子やメソッドを`@needs`で宣言し、`needs`で要求の一覧に名前を付けられるようにした。（[#118](https://github.com/TappoyGK/suz/issues/118)・[#119](https://github.com/TappoyGK/suz/pull/119)）

## v0.3.6

- 参照先の読み出しを`.p`、更新を`#p`に変更し、フィールドへの代入では最後のメンバーを`#`で指定するようにした。（[#106](https://github.com/TappoyGK/suz/issues/106)・[#107](https://github.com/TappoyGK/suz/pull/107)）
- 構造体・列挙型に読み取りメソッドと書き換えメソッドを定義できるようにした。（[#83](https://github.com/TappoyGK/suz/issues/83)・[#109](https://github.com/TappoyGK/suz/pull/109)）
- `unsafe`を`trusted`に変更した。C構造体と型付きポインタに対応し、Arenaの実体をCへ渡せるようにした。Cが呼び出し後もポインタを保持する仮引数には`keep`を指定する。（[#99](https://github.com/TappoyGK/suz/issues/99)・[#110](https://github.com/TappoyGK/suz/pull/110)）
- ASan使用時に、Arenaの回収後・再利用前のアクセスと確保領域の余白へのアクセスを検出するようにした。（[#105](https://github.com/TappoyGK/suz/issues/105)・[#111](https://github.com/TappoyGK/suz/pull/111)）
- 構造体・列挙型に算術・ビット演算・シフト・順序比較・`not`・`len`の演算子メソッドを定義できるようにした。対応する複合代入も使えるようにした。（[#112](https://github.com/TappoyGK/suz/issues/112)・[#113](https://github.com/TappoyGK/suz/pull/113)）

## v0.3.5

- 理由を出力して終了する`panic`文を追加した。（[#80](https://github.com/TappoyGK/suz/issues/80)・[#87](https://github.com/TappoyGK/suz/pull/87)）
- エラー型と失敗する関数を追加し、呼び出し側で失敗の処理を必須にした。（[#85](https://github.com/TappoyGK/suz/issues/85)・[#89](https://github.com/TappoyGK/suz/pull/89)）
- `log debug`・`log error`と`--log-level`を追加し、指定レベル未満のログをコード生成から除くようにした。`--log-ignore`で無視した失敗を記録できるようにした。ログとパニックの埋め込みは名前とフィールド参照に限定した。（[#90](https://github.com/TappoyGK/suz/issues/90)・[#91](https://github.com/TappoyGK/suz/pull/91)）
- `extern`と`unsafe`によるC関数の呼び出しを追加した。外部ヘッダー・オブジェクト・ライブラリの指定と、文字列のバイト列の受け渡しに対応した。（[#92](https://github.com/TappoyGK/suz/issues/92)・[#93](https://github.com/TappoyGK/suz/pull/93)）
- `arena`・`new`・`arena fn`を追加し、スコープ終了時に実体をまとめて回収できるようにした。参照の寿命を検査し、`objection [理由]`で利用者が寿命を保証する箇所を指定できるようにした。作業領域の初期容量・拡張量・上限も設定できるようにした。（[#94](https://github.com/TappoyGK/suz/issues/94)・[#95](https://github.com/TappoyGK/suz/pull/95)）
- `ignore: 理由`を`ignore [理由]`に変更し、`allow`・`objection`と理由の規則を統一した。（[#96](https://github.com/TappoyGK/suz/issues/96)・[#100](https://github.com/TappoyGK/suz/pull/100)）
- `ptr T`を非null、`ptr? T`をnull許容に分け、非nullの参照は`let`なしで使えるようにした。（[#98](https://github.com/TappoyGK/suz/issues/98)・[#101](https://github.com/TappoyGK/suz/pull/101)）
- トップレベルの`var`と`--deny-global-var`を廃止した。変更可能な状態はarenaに確保し、関数の引数で渡す。（[#98](https://github.com/TappoyGK/suz/issues/98)・[#102](https://github.com/TappoyGK/suz/pull/102)）

## v0.3.4

- `const`を廃止し、トップレベルの`fix`・`var`を追加した。大域変数への警告と、大域変数を禁止する`--deny-global-var`を追加した。（[#44](https://github.com/TappoyGK/suz/issues/44)・[#67](https://github.com/TappoyGK/suz/pull/67)）
- 構造体リテラルで、フィールド名と同じ名前の値を使う場合に`: 値`を省略できるようにした。（[#45](https://github.com/TappoyGK/suz/issues/45)・[#69](https://github.com/TappoyGK/suz/pull/69)）
- 構造体の一部のフィールドを変えた値を作る`with`式を追加した。（[#46](https://github.com/TappoyGK/suz/issues/46)・[#71](https://github.com/TappoyGK/suz/pull/71)）
- 関数を値として渡せるようにし、関数の形に名前を付ける`fnshape`を追加した。汎用関数も、要求される型に具体化して渡せるようにした。（[#66](https://github.com/TappoyGK/suz/issues/66)・[#75](https://github.com/TappoyGK/suz/pull/75)・[#78](https://github.com/TappoyGK/suz/pull/78)）
- 保存できる`static fn`と、呼び出し中だけ使える`fn`を追加した。クロージャで外側の値を保持したり、外側の変数を参照して書き換えたりできるようにした。（[#77](https://github.com/TappoyGK/suz/issues/77)・[#78](https://github.com/TappoyGK/suz/pull/78)）
- 構文の入れ子を256段までとし、超過時はコンパイルエラーにした。（[#72](https://github.com/TappoyGK/suz/issues/72)・[#73](https://github.com/TappoyGK/suz/pull/73)）
- コンパイラのメモリ使用量を削減した。（[#74](https://github.com/TappoyGK/suz/issues/74)・[#76](https://github.com/TappoyGK/suz/pull/76)）

## v0.3.3

- 要素数・位置の整数型 `len_t` と、Unicodeスカラー値の個数を返す `len` を追加し、両方を予約語にした。（[#39](https://github.com/TappoyGK/suz/issues/39)・[#63](https://github.com/TappoyGK/suz/pull/63)）
- 文字列の切り出しで、開始位置と終了位置に使う整数の型をそろえる必要をなくした。（[#39](https://github.com/TappoyGK/suz/issues/39)・[#63](https://github.com/TappoyGK/suz/pull/63)）
- 一つの `symbol` のUnicodeスカラー値の個数の上限を2^31−1にした。（[#39](https://github.com/TappoyGK/suz/issues/39)・[#63](https://github.com/TappoyGK/suz/pull/63)）
- 数値型の暗黙の拡大変換、途中結果を切り詰めない整数演算、精度を失わない整数・浮動小数点数の比較を追加した。（[#32](https://github.com/TappoyGK/suz/issues/32)・[#35](https://github.com/TappoyGK/suz/pull/35)）
- `int`・`float` による汎用数値関数を追加した。（[#34](https://github.com/TappoyGK/suz/issues/34)・[#41](https://github.com/TappoyGK/suz/pull/41)）
- 値域で結果が決まる比較と、整数除算を浮動小数点演算に使う箇所への警告を追加した。（[#32](https://github.com/TappoyGK/suz/issues/32)・[#35](https://github.com/TappoyGK/suz/pull/35)）
- 理由付きの警告抑制 `allow`、`--log-allow`、`log warn` を追加した。環境層のログレベルを `suz_log_level` 列挙型に変更した。（[#31](https://github.com/TappoyGK/suz/issues/31)・[#33](https://github.com/TappoyGK/suz/pull/33)）
- 生成CをC23へ移行し、C23と128ビットの `_BitInt` に対応したClangを必須にした。（[#26](https://github.com/TappoyGK/suz/issues/26)・[#27](https://github.com/TappoyGK/suz/pull/27)）
- 浮動小数点演算のベクトル化を可能にし、`SUZ_CFLAGS` による追加ビルドフラグの指定に対応した。（[#47](https://github.com/TappoyGK/suz/issues/47)・[#62](https://github.com/TappoyGK/suz/pull/62)）
- 値の受け渡し・実体の共有・寿命の仕様説明を整理した。（[#43](https://github.com/TappoyGK/suz/issues/43)・[#61](https://github.com/TappoyGK/suz/pull/61)）

## v0.3.2

- `rev` を追加し、整数範囲を逆順に反復できるようにした。（[#6](https://github.com/TappoyGK/suz/issues/6)・[#13](https://github.com/TappoyGK/suz/pull/13)）
- Unicodeスカラー値を表す `char` 型と文字リテラルを追加した。（[#17](https://github.com/TappoyGK/suz/issues/17)・[#18](https://github.com/TappoyGK/suz/pull/18)）
- 文字範囲と文字列を `for`・`rev` で反復できるようにした。（[#17](https://github.com/TappoyGK/suz/issues/17)・[#18](https://github.com/TappoyGK/suz/pull/18)）
- 従来の `text` 型を `symbol` に改名し、文字列テンプレートの値の型も `symbol` に変更した。（[#20](https://github.com/TappoyGK/suz/issues/20)・[#21](https://github.com/TappoyGK/suz/pull/21)）
- 文字列の範囲を参照する新しい `text` 型と、`symbol` との相互変換を追加した。（[#20](https://github.com/TappoyGK/suz/issues/20)・[#21](https://github.com/TappoyGK/suz/pull/21)）
- `symbol`・`text` に、文字列の切り出し `[開始:終了]` と文字の読み取り `[位置]` を追加した。（[#20](https://github.com/TappoyGK/suz/issues/20)・[#21](https://github.com/TappoyGK/suz/pull/21)）
- `text` の切り出し・読み取り・比較・反復・ログ出力で、文字列のコピーと動的メモリ確保を不要にした。（[#20](https://github.com/TappoyGK/suz/issues/20)・[#21](https://github.com/TappoyGK/suz/pull/21)）
- 範囲記法を値として使った場合に、誤った位置や原因を示す診断を修正した。（[#5](https://github.com/TappoyGK/suz/issues/5)・[#7](https://github.com/TappoyGK/suz/pull/7)）

## v0.3.1

- ログ出力で、本文の組み立て用バッファと動的メモリ確保を不要にした。（[#4](https://github.com/TappoyGK/suz/pull/4)）
- 定数の文字列を起動時に登録し、実行中に参照するたびに行っていた検索をなくした。（[#4](https://github.com/TappoyGK/suz/pull/4)）

## v0.3.0

- 宣言の種類に応じた命名規則を追加し、違反をコンパイルエラーにした。（[#3](https://github.com/TappoyGK/suz/pull/3)）

## v0.2.0

- 文字列を値として扱う `text` 型と、等値・順序比較を追加した。（[#2](https://github.com/TappoyGK/suz/pull/2)）
- `text` から数値・真偽値・構造体への変換を追加した。（[#2](https://github.com/TappoyGK/suz/pull/2)）
- 文字列テンプレートで `\0` を扱えるようにした。（[#2](https://github.com/TappoyGK/suz/pull/2)）
- ログ本文がテキストプールに蓄積しないようにした。（[#2](https://github.com/TappoyGK/suz/pull/2)）
- テキストプールの容量を制限する `--text-pool-limit` を追加した。（[#2](https://github.com/TappoyGK/suz/pull/2)）

## v0.1.0

- macOS・Apple Silicon向けにSuzの初版を公開した。（[#1](https://github.com/TappoyGK/suz/pull/1)）
- 数値・真偽値・構造体・列挙型、変数・定数・関数、分岐・反復・パターン照合を実装した。（[#1](https://github.com/TappoyGK/suz/pull/1)）
- 整数演算の実行時検査、ラップ演算、型変換、`or` による失敗処理を実装した。（[#1](https://github.com/TappoyGK/suz/pull/1)）
- `log info` と、ソース位置を示すパニック診断を追加した。（[#1](https://github.com/TappoyGK/suz/pull/1)）
- ソース検査、Cコードの出力、Clangによるビルド・実行に対応した。（[#1](https://github.com/TappoyGK/suz/pull/1)）
