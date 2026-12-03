# 警告と診断設定

[目次と書式](../spec-cases.md)

警告設定は `--warn-unhandled-arithmetic`、強制設定は `--deny-unhandled-arithmetic`。

### diag-067 括弧付き引数の型不一致は外側の式の先頭を指す
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[type.expected]` 2:35

```suz
fn take(value: u8) -> u8 { return value }
fn main() -> u8 { return take(    ((true))) }
```

### diag-068 メソッドの所有型が不正でも構文違反を先に報告する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:32

```suz
fn Missing.read() -> u8 { return 0 }
fn main() -> u8 { fix broken = }
```

### diag-069 禁止した演算子の定義でも本体の構文を検査する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:52

```suz
struct Item { value: u8 }
fn Item.==(other: Item) -> bool { fix broken =     }
fn main() -> u8 { return 0 }
```

### diag-064 不正なUTF-8より前の不正文字を報告する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:1

**入力図：**

```text
$ <FF><EOF>
```

**保存用のバイト列（16進数）：**

```text
24 20 ff
```

### diag-065 単独のCRより前の不正文字を報告する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:1

**入力図：**

```text
$ <CR><EOF>
```

**保存用のバイト列（16進数）：**

```text
24 20 0d
```

### diag-066 不正バイトによる切断を文字列の閉じ忘れと扱わない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[src.encoding]` 1:3

**入力図：**

```text
"a<FF>"<EOF>
```

**保存用のバイト列（16進数）：**

```text
22 61 ff 22
```

### diag-062 代入後の値が未確定でも宣言済みの型を失わない
- 主根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[type.expected]` 4:22

```suz
fn first() -> void {
    var value: u8 = 0
    value = BROKEN
    fix next: bool = value
}
fix BROKEN: u8 = false
fn main() -> u8 { return 0 }
```

### diag-063 初期値が未確定でも明示した型の不一致は独立に検査する
- 主根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[type.expected]` 3:22

```suz
fn first() -> void {
    fix value: u8 = BROKEN
    fix next: bool = value
}
fix BROKEN: u8 = false
fn main() -> u8 { return 0 }
```

### diag-060 不正な定数の参照後も独立した本体違反を検査する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[type.expected]` 3:20

```suz
fn first() -> void {
    fix value = BROKEN
    fix flag: u8 = true
}
fix BROKEN: u8 = false
fn main() -> u8 { return 0 }
```

### diag-061 初期値が未確定の局所名から派生診断を作らない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[type.expected]` 5:18

```suz
fn first() -> void {
    fix value = BROKEN
    fix next: u8 = value
}
fix BROKEN: u8 = false
fn main() -> u8 { return 0 }
```

### diag-059 範囲演算子の空白違反と不正文字を主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[for.range-spacing]` 2:16

```suz
fn main() -> u8 {
    for i in 0 ..<1 {}
    $
    return 0
}
```

### diag-056 要求一覧の循環より構文違反を優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
needs Cycle[T] {
    Cycle[T]
}
fn main() -> u8 { return 0 }
```

### diag-057 局所名の重複と要求一覧の循環を主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[decl.duplicate]` 3:9

```suz
fn first() -> void {
    fix value = 0
    fix value = 1
}
needs Cycle[T] {
    Cycle[T]
}
fn main() -> u8 { return 0 }
```

### diag-058 循環する要求一覧も構文を検査する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[generic.needs-group]` 2:14

```suz
needs Cycle[T] {
    Cycle[T] junk
}
fn main() -> u8 { return 0 }
```

### diag-053 関数型の先行収集より構文違反の主位置を優先する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
fnshape Broken(u8) u8
fn main() -> u8 { return 0 }
```

### diag-054 構造体の先行収集より構文違反の主位置を優先する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
struct Broken
fn main() -> u8 { return 0 }
```

### diag-055 要求一覧の先行収集より構文違反の主位置を優先する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
needs Broken[T]
fn main() -> u8 { return 0 }
```

### diag-050 列挙型の基底型制約より関数の構文違反を優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
enum Bad: f64 { One }
fn main() -> u8 { return 0 }
```

### diag-051 不正な型宣言の参照から未定義型を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[enum.base]` 2:11

```suz
fn first(value: Bad) -> void {}
enum Bad: f64 { One }
fn main() -> u8 { return 0 }
```

### diag-052 値域の先行収集より構文違反の主位置を優先する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
range Bad: u8 = 0..<)
fn main() -> u8 { return 0 }
```

### diag-046 局所名の重複は別関数の本体違反より優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[decl.duplicate]` 4:9

```suz
fn first() -> u8 { return true }
fn later() -> void {
    fix value = 0
    fix value = 1
}
fn main() -> u8 { return 0 }
```

### diag-047 局所名の重複と後方の型名違反を主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[decl.duplicate]` 3:9

```suz
fn first() -> void {
    fix value = 0
    fix value = 1
}
fn later(value: Missing) -> void {}
fn main() -> u8 { return 0 }
```

### diag-048 定数式の制約は型名の解決より後に検査する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[type.name]` 2:15

```suz
fix VALUE = ready()
fn ready() -> Missing { return 0 }
fn main() -> u8 { return 0 }
```

### diag-049 定数式の制約より後方の構文欠落を優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:30

```suz
fix VALUE = ready()
fn ready() -> void { fix x = }
fn main() -> u8 { return 0 }
```

### diag-045 禁止された追記から保存の寿命違反を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[text.append-arena]` 5:13

外側の作業領域のtextへの追記が禁止されるため、追記結果の保存を独立した違反として前方のメソッド位置へ報告しない。

```suz
struct Message { body: text }
fn append(p: mut Message) -> void { p#body <- "!" }
fn main() -> u8 {
    fix p = new Message { body: textbuf "outer" }
    arena { append(p) }
    return 0
}
```

### diag-040 保存と追記の寿命違反は主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[arena.store]` 3:13

追記先の検査が先に走っても、前方の保存の違反を報告する。

```suz
fn main() -> u8 {
    var saved: mut? i32 = nil
    arena { saved = new (1 as i32) }
    var buffer = "static"
    buffer <- ""
    return 0
}
```

### diag-041 関数本体と値域の定数評価を主位置で比較する
- 主根拠：`[diagnostic.body-order]`
- 結果：コンパイルエラー `[type.expected]` 1:34

値域を先に評価しても、前方の関数本体の独立した型不一致を報告する。

```suz
fn first() -> void { fix x: u8 = true }
range Band: u8 = 4..<2
fn main() -> u8 { return 0 }
```

### diag-042 不正な値域から範囲外の値を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[range.bounds]` 2:7

型注釈が前方にあっても、仮の上下限で初期値を検査しない。

```suz
fn first() -> void { fix x: Band = 1 }
range Band: u8 = 4..<2
fn main() -> u8 { return 0 }
```

### diag-043 不正な値域を使う配列寸法は原因の違反を引き継ぐ
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[range.bounds]` 2:7

```suz
fn first() -> void { fix xs = new #[0; Band] }
range Band: u8 = 4..<2
fn main() -> u8 { return 0 }
```

### diag-044 不正な定数の呼び出しから未定義関数を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[type.expected]` 2:18

```suz
fn first() -> void { BROKEN() }
fix BROKEN: u8 = true
fn main() -> u8 { return 0 }
```

### diag-033 型宣言の先行収集より構文違反の主位置を優先する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

後方の列挙型にも不正な末尾コンマがあるが、前方の関数にある初期値の欠落を報告する。

```suz
fn first() -> void { fix x = }
enum Item: u8 { One, }
fn main() -> u8 { return 0 }
```

### diag-034 後方の字句違反は前方の構文違反より優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:1

閉じ丸括弧の欠落より、トークンを作れない入力文字を先に報告する。同じ規則IDでも違反の条件により段階が異なる。

```suz
fn main() -> u8 { return (1 }
$
```

### diag-035 後方の本体の型不一致は前方の寿命違反より優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[type.expected]` 2:27

firstは自身の作業領域に作った値への参照を返すが、先に本体の型不一致を報告する。

```suz
fn first() -> mut i32 { return new (1 as i32) }
fn later() -> u8 { return true }
fn main() -> u8 { return 0 }
```

### diag-036 引数の型不一致から契約の証明失敗を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[type.expected]` 3:28

hを指す位置のほうがtrueより前でも、引数がi32にならない以上、契約の証明を行う前提が成立しない。

```suz
@expects(x > 0)
fn h(x: i32) -> u8 { return 0 }
fn main() -> u8 { return h(true) }
```

### diag-037 関連位置がより前でも主診断の順序を変えない
- 主根拠：`[diagnostic.selection]`
- 補助根拠：`[diagnostic.declaration-order]`
- 結果：コンパイルエラー `[decl.duplicate]` 3:6

Laterの重複の主位置は3行目で、Earlierの重複の主位置は4行目である。Earlierの最初の宣言が1行目にあっても、Laterの重複を選ぶ。

```suz
struct Earlier { value: u8 }
struct Later { value: u8 }
enum Later: u8 { One }
enum Earlier: u8 { One }
fn main() -> u8 { return 0 }
```

### diag-038 mainの宣言制約があっても後続の構文を検査する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:30

mainの戻り値型は不正だが、後の構文違反を先に報告する。

```suz
fn main() -> i32 { return 0 }
fn later() -> void { fix x = }
```

### diag-039 同位置のフィールド名の重複とvoid型禁止では重複を優先する
- 主根拠：`[diagnostic.priority]`
- 結果：コンパイルエラー `[struct.field]` 1:26

後のvalueには名前の重複とvoid型禁止が同じ主位置で成立する。型注釈を先に読んでも、優先表により重複を選ぶ。

```suz
struct Item { value: u8, value: void }
fn main() -> u8 { return 0 }
```

### diag-031 正しいフィールド名の初期値の違反は後続の未定義フィールドより先になる
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[struct.literal]`
- 結果：コンパイルエラー `[type.expected]` 3:30

valueの型は宣言から決まる。後のabsentの所属が決まらなくても、前のtrueの型不一致は独立した違反として残る。

```suz
struct Item { value: u8 }
fn main() -> u8 {
    fix item = Item { value: true, absent: 0 }
    return 0
}
```

### diag-032 未定義フィールドの初期値へ型を仮定しない
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[struct.with-fields]`
- 結果：コンパイルエラー `[struct.with-fields]` 4:31

absentはItemのフィールドではない。初期値のtrueにu8等の型を要求せず、フィールド名を指す。

```suz
struct Item { value: u8 }
fn main() -> u8 {
    fix item = Item { value: 0 }
    fix changed = item with { absent: true }
    return 0
}
```

### diag-026 異なる種類の重複宣言は後の名前を指す
- 主根拠：`[diagnostic.declaration-order]`
- 補助根拠：`[decl.duplicate]`
- 結果：コンパイルエラー `[decl.duplicate]` 2:6

列挙型を構造体より先に収集しても、後の列挙型の名前を主位置とする。関連位置は先の構造体名の1行8列となる。

```suz
struct Item { value: u8 }
enum Item: u8 { One }
fn main() -> u8 { return 0 }
```

### diag-027 重複宣言は前の本体の違反より優先する
- 主根拠：`[diagnostic.declaration-order]`
- 補助根拠：`[decl.duplicate]`
- 結果：コンパイルエラー `[decl.duplicate]` 4:4

最初の関数の本体に型不一致があっても、宣言の重複を先に報告する。

```suz
fn first() -> void {
    fix value: u8 = true
}
fn first() -> void {}
fn main() -> u8 { return 0 }
```

### diag-028 同位置の宣言名の綴りと重複では綴りを優先する
- 主根拠：`[diagnostic.declaration-order]`
- 補助根拠：`[name.value]`
- 結果：コンパイルエラー `[name.value]` 2:4

Itemは構造体名として正しいが関数名としては不正で、同時にトップレベル名の重複でもある。同じ主位置では綴りの違反を報告する。

```suz
struct Item { value: u8 }
fn Item() -> void {}
fn main() -> u8 { return 0 }
```

### diag-022 後方の構文違反は前方の未定義型より優先する
- 主根拠：`[diagnostic.type-order]`
- 補助根拠：`[syntax.grammar]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:29

型名の解決より構文の成立を先に診断する。閉じ丸括弧を置く位置で遭遇した閉じ波括弧を指す。

```suz
fn first(x: Missing) -> void {}
fn main() -> u8 { return (1 }
```

### diag-023 局所型注釈とフィールドの型名を主位置で選ぶ
- 主根拠：`[diagnostic.type-order]`
- 補助根拠：`[type.name]`
- 結果：コンパイルエラー `[type.name]` 2:16

構造体の型宣言を先に収集しても、前方の局所型注釈を優先する。

```suz
fn first() -> void {
    fix value: Earlier = 0
}
struct Item { value: Later }
fn main() -> u8 { return 0 }
```

### diag-024 局所型注釈と別関数の仮引数型を主位置で選ぶ
- 主根拠：`[diagnostic.type-order]`
- 補助根拠：`[type.name]`
- 結果：コンパイルエラー `[type.name]` 2:16

未定義型の診断分類は、型注釈を置いた場所で変わらない。

```suz
fn first() -> void {
    fix value: Earlier = 0
}
fn later(value: Later) -> void {}
fn main() -> u8 { return 0 }
```

### diag-025 型名解決は前方の本体の型不一致より優先する
- 主根拠：`[diagnostic.type-order]`
- 補助根拠：`[type.name]`
- 結果：コンパイルエラー `[type.name]` 4:17

解決済みのu8とtrueの不一致は本体の違反である。後方でも宣言の型名解決を優先する。

```suz
fn first() -> void {
    fix value: u8 = true
}
fn later(value: Missing) -> void {}
fn main() -> u8 { return 0 }
```

### diag-019 関数本体と定数初期値の違反は主位置で選ぶ
- 主根拠：`[diagnostic.body-order]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 2:21

定数の評価を先に行っても、ソース上で前にある関数本体の型不一致を報告する。

```suz
fn first() -> void {
    fix value: u8 = true
}
fix GLOBAL: u8 = false
fn main() -> u8 { return 0 }
```

### diag-020 不正な定数の参照から未定義名の違反を作らない
- 主根拠：`[diagnostic.body-order]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 4:18

GLOBALは宣言されているが初期値が不正である。参照位置へ未定義名や型不一致の派生診断を作らず、初期値の型不一致を報告する。

```suz
fn first() -> u8 {
    return GLOBAL
}
fix GLOBAL: u8 = false
fn main() -> u8 { return 0 }
```

### diag-021 定数の前方依存による評価順で主診断を変えない
- 主根拠：`[diagnostic.body-order]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 3:21

最初の定数が参照する後方の定数に違反があっても、その間にある独立した関数本体の違反が先である。

```suz
fix FIRST: u8 = LAST
fn first() -> void {
    fix value: u8 = true
}
fix LAST: u8 = false
fn main() -> u8 { return 0 }
```

### diag-016 配列比較の禁止は右辺の名前解決に依存しない
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[array.value]`
- 結果：コンパイルエラー `[array.value]` 3:19

配列参照である左辺だけで比較禁止が成立する。主位置は右辺の未定義名より前の比較演算子となる。

```suz
fn main() -> u8 {
    fix a = new #[1]
    fix value = a < missing
    return 0
}
```

### diag-017 比較演算子より前の未定義名を報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[decl.local-scope]`
- 結果：コンパイルエラー `[decl.local-scope]` 3:17

右辺の配列参照による比較禁止も成立するが、左辺の未定義名の主位置が先にある。

```suz
fn main() -> u8 {
    fix a = new #[1]
    fix value = missing < a
    return 0
}
```

### diag-018 不正な呼び出しの戻り値型から比較禁止を作らない
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 5:28

呼び出しは引数の型不一致で成立しない。戻り値の型ヒントを根拠に、より前の比較演算子へ派生診断を作らない。

```suz
fn values(n: u8) -> #[u8] {
    return new #[n]
}
fn main() -> u8 {
    fix value = 1 < values(true)
    return 0
}
```

### diag-001 安全な値でもorなしの整数演算を診断
- 主根拠：`[diagnostic.arithmetic]`
- 補助根拠：`[diagnostic.arithmetic-target]`
- 結果（通常）：正常終了 3
- 結果（警告）：正常終了 3 / 警告：`[diagnostic.arithmetic]` 2:23
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 2:23

対象は+の1箇所。通常時の終了コードは3。

```suz
fn main() -> u8 {
    fix value: u8 = 1 + 2
    return value
}
```

### diag-002 orは算術式全体の失敗を処理する
- 主根拠：`[diagnostic.arithmetic]`
- 補助根拠：`[diagnostic.arithmetic-target]`
- 結果（通常）：正常終了 4
- 結果（警告）：正常終了 4
- 結果（強制）：正常終了 4

算術式全体にorがあるため、警告設定でも警告せず、強制設定でも受理する。

```suz
fn main() -> u8 {
    fix a: u8 = 1
    fix value = ((a + 1) * 2) or 0
    return value
}
```

### diag-003 複合代入も診断対象
- 主根拠：`[diagnostic.arithmetic]`
- 補助根拠：`[diagnostic.arithmetic-target]`
- 結果（通常）：正常終了 1
- 結果（警告）：正常終了 1 / 警告：`[diagnostic.arithmetic]` 3:11
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 3:11

対象は+=の1箇所。通常時の終了コードは1。

```suz
fn main() -> u8 {
    var count: u8 = 0
    count += 1
    return count
}
```

### diag-004 実行されない分岐の整数演算も診断する
- 主根拠：`[diagnostic.arithmetic]`
- 補助根拠：`[diagnostic.arithmetic-target]`
- 結果（通常）：正常終了
- 結果（警告）：正常終了 / 警告：`[diagnostic.arithmetic]` 4:26
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 4:26

対象は+の1箇所。分岐が実行されなくても診断対象になる。通常時の終了コードは0。

```suz
fn main() -> u8 {
    fix top: u8 = 255
    if false {
        fix result = top + 1
    }
    return 0
}
```

### diag-005 負の整数リテラルとreturn後の演算を診断する
- 主根拠：`[diagnostic.arithmetic]`
- 補助根拠：`[diagnostic.arithmetic-target]`
- 結果（通常）：正常終了
- 結果（警告）：正常終了 / 警告：`[diagnostic.arithmetic]` 2:21, `[diagnostic.arithmetic]` 4:17
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 2:21

i8の最小値を作る単項マイナスと、return後の実行されない単項マイナスの両方が対象となる。警告設定では2件の警告を出して実行でき、強制設定では最初の演算をエラーにする。

```suz
fn main() -> u8 {
    fix small: i8 = -128
    return 0
    fix other = -1
}
```

### diag-006 全演算に失敗処理を付ける
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[expr.arithmetic-scope]`
- 結果（通常）：正常終了 4
- 結果（警告）：正常終了 4
- 結果（強制）：正常終了 4

```suz
fn main() -> u8 {
    fix a: u8 = 1
    fix value = (((a + 1) or 0) * 2) or 0
    return value
}
```

### diag-007 ラップ演算は警告対象に含まれない
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[expr.wrap]`、`[expr.as-trunc]`
- 結果（通常）：正常終了 1
- 結果（警告）：正常終了 1
- 結果（強制）：正常終了 1

```suz
fn main() -> u8 {
    fix value: u8 = 255 +% 1
    fix low = 257 as% u8
    return value +% low
}
```

### diag-008 右辺の失敗処理とは別に複合代入を診断する
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[expr.arithmetic-scope]`
- 結果（通常）：正常終了 11
- 結果（警告）：正常終了 11 / 警告：`[diagnostic.arithmetic]` 4:11
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 4:11

除算には対応するorがあり、診断対象は+=の1箇所。通常時の終了コードは11。

```suz
fn main() -> u8 {
    var count: u8 = 10
    fix divisor: u8 = 1
    count += (1 / divisor) or 0
    return count
}
```

### diag-009 キャストのor必須ルールは診断設定で変わらない
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[expr.cast-handler]`
- 結果（通常）：コンパイルエラー `[expr.cast-handler]` 2:21
- 結果（警告）：コンパイルエラー `[expr.cast-handler]` 2:21
- 結果（強制）：コンパイルエラー `[expr.cast-handler]` 2:21

範囲の分からない仮引数rawからu8への変換にはorが必要。警告設定でもエラーを警告には変更しない。

```suz
fn convert(raw: i64) -> u8 {
    fix value = raw as u8
    return value
}

fn main() -> u8 {
    return convert(1)
}
```

### diag-015 飽和左シフトは失敗しうる右オペランドだけを診断対象にする
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[expr.sat-shift]`
- 結果（通常）：正常終了
- 結果（警告）：正常終了 / 警告：`[diagnostic.arithmetic]` 5:27
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 5:27

```suz
fn main() -> u8 {
    fix u: u8 = 1
    fix s: i32 = 1
    fix a: i8 = (1 as i8) <<| u
    fix b: i8 = (1 as i8) <<| s
    return ifexpr a == 2 && b == 2 { 0 } else { 1 }
}
```

### diag-013 範囲だけで決まる比較を通常設定で警告する
- 主根拠：`[diagnostic.constant-comparison]`
- 結果：正常終了 / 警告：`[diagnostic.constant-comparison]` 2:28

左側の範囲は1以上256以下なので常に真となる。整数演算の警告オプションを指定しなくても、比較演算子に警告する。

```suz
fn check(value: u8) -> u8 {
    fix result = value + 1 < 1000
    return ifexpr result { 0 } else { 1 }
}

fn main() -> u8 {
    return check(7)
}
```

### diag-014 浮動小数点演算に先行する整数除算を警告する
- 主根拠：`[diagnostic.integer-division-to-float]`
- 結果：正常終了 / 警告：`[diagnostic.integer-division-to-float]` 4:27

truncatedでは先に整数の商0を求めるため警告する。fractionは浮動小数点除算となる。intendedは理由付きで警告を抑制する。

```suz
fn main() -> u8 {
    fix frame: i32 = 3
    fix frames: i32 = 10
    fix truncated = frame / frames * 2.0
    fix fraction = frame * 2.0 / frames
    fix intended = frame / frames * 2.0 allow [diagnostic.integer-division-to-float: whole frames]
    return ifexpr truncated == 0.0 && fraction == 0.6 && intended == 0.0 { 0 } else { 1 }
}
```

### diag-010 allowは警告を抑え、強制設定のエラーは抑えない
- 主根拠：`[allow.clause]`
- 結果（通常）：正常終了 4
- 結果（警告）：正常終了 4
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 3:22

演算は同じ結果を返し、警告だけを抑える。強制設定では演算子の位置を診断する。

```suz
fn main() -> u8 {
    fix count: u8 = 3
    fix next = count + 1 allow [diagnostic.arithmetic: count is 3]
    return next
}
```

### diag-011 ブロックを含む式の末尾にはallowを書けない
- 主根拠：`[allow.contains-block]`
- 結果：コンパイルエラー `[allow.contains-block]` 2:34

丸括弧で囲んでも、exprのブロックを含む文の末尾には指定できない。

```suz
fn main() -> u8 {
    fix value = (expr { 1 + 2 }) allow [diagnostic.arithmetic: small]
    return value
}
```

### diag-012 警告設定を省略しても不要なallowを拒否する
- 主根拠：`[allow.unused]`
- 結果：コンパイルエラー `[allow.unused]` 2:29

警告対象の演算がないため、指定したallowを診断する。

```suz
fn main() -> u8 {
    fix value: u8 = 1 allow [diagnostic.arithmetic: no operation]
    return value
}
```

### diag-029 日本語とタブを含むCRLFの行でも文字単位で列を数える
- 主根拠：`[diagnostic.position]`
- 結果：コンパイルエラー `[src.statement-end]` 2:20

**入力図：**

```text
fn main() -> u8 {<CR><LF>
	fix value = "日本語" return 0<CR><LF>
}<CR><LF><EOF>
```

**保存用のバイト列（16進数）：**

```text
66 6e 20 6d 61 69 6e 28 29 20 2d 3e 20 75 38 20
7b 0d 0a 09 66 69 78 20 76 61 6c 75 65 20 3d 20
22 e6 97 a5 e6 9c ac e8 aa 9e 22 20 72 65 74 75
72 6e 20 30 0d 0a 7d 0d 0a
```

### diag-030 末尾のCRLFの後のEOFは次の行の1列目となる
- 主根拠：`[diagnostic.position]`
- 結果：コンパイルエラー `[syntax.grammar]` 4:1

**入力図：**

```text
// 日本語<CR><LF>
fn main() -> u8 {<CR><LF>
	return 0<CR><LF><EOF>
```

**保存用のバイト列（16進数）：**

```text
2f 2f 20 e6 97 a5 e6 9c ac e8 aa 9e 0d 0a 66 6e
20 6d 61 69 6e 28 29 20 2d 3e 20 75 38 20 7b 0d
0a 09 72 65 74 75 72 6e 20 30 0d 0a
```
