# 主診断位置・選択順・独立した違反

[目次と書式](../spec-cases.md)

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

### diag-073 型の決まったvarの再代入不足は後方の型違反と独立に選ぶ
- 主根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[var.never-reassigned]` 2:5

```suz
fn main() -> u8 {
var value = 0
fix wrong: u8 = true
return 0
}
```

### diag-084 値が未確定でも独立した演算子型違反は残す
- 主根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[expr.operator-types]` 4:19

xの値は不正な定数に依存するが、boolを加算できないことはその値によらない。

```suz
fn main() -> u8 {
    var x: u8 = 0
    if BAD > 0 { x = 1 }
    fix q: u8 = x + true
    return x
}
fix BAD: u8 = 300 + 1
```

### diag-085 算術式の型違反が後続の未定義名より先なら型違反を選ぶ
- 主根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:22

diag-080とオペランドを入れ替えた例。boolの加算禁止はnopeの検査結果によらず成立する。

```suz
fn main() -> u8 {
    fix q: u8 = true + nope
    return 0
}
```

### diag-087 boolの順序比較禁止は後続の未定義名によらず成立する
- 主根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:18

```suz
fn main() -> u8 {
    fix q = true < nope
    return 0
}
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

### diag-082 閉じない構造体は区切りを要求する位置のトークンを指す
- 主根拠：`[diagnostic.position]`
- 結果：コンパイルエラー `[src.list-comma]` 2:1

```suz
struct Pt { x: u8
fn main() -> u8 {
    return 0
}
```

### diag-067 括弧付き引数の型不一致は外側の式の先頭を指す
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[type.expected]` 2:35

```suz
fn take(value: u8) -> u8 { return value }
fn main() -> u8 { return take(    ((true))) }
```

### diag-081 左辺がboolの算術式も演算子を主位置とする
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[expr.operator-types]` 3:23

```suz
fn main() -> u8 {
    fix a: i32 = 1
    fix q: i32 = true + a
    return 0
}
```

### diag-088 幅付き演算の右辺がboolでも演算子を主位置とする
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[expr.operator-types]` 3:15

```suz
fn main() -> u8 {
    fix a: u8 = 1
    fix q = a & true
    return q
}
```

### diag-090 左がboolの等値比較も演算子を主位置とする
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[expr.operator-types]` 3:18

右辺への型要求ではなく、boolと整数を比較できないことを演算子の位置で報告する。

```suz
fn main() -> u8 {
    fix a: u8 = 1
    fix q = true == a
    return 0
}
```

### diag-091 構造体とboolの等値比較は演算子を主位置とする
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[expr.operator-types]` 4:15

```suz
struct Pt { x: u8 }
fn main() -> u8 {
    fix p = Pt { x: 1 }
    fix q = p == true
    return 0
}
```

### diag-092 文字列と整数の等値比較は演算子を主位置とする
- 主根拠：`[diagnostic.primary]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:17

```suz
fn main() -> u8 {
    fix q = "a" == 1
    return 0
}
```

### diag-019 関数本体と定数初期値の違反は主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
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

### diag-041 関数本体と値域の定数評価を主位置で比較する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[type.expected]` 1:34

値域を先に評価しても、前方の関数本体の独立した型不一致を報告する。

```suz
fn first() -> void { fix x: u8 = true }
range Band: u8 = 4..<2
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

### diag-052 値域の先行収集より構文違反の主位置を優先する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
range Bad: u8 = 0..<)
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

### diag-070 循環する構造体と後方の宣言名違反を主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[struct.recursion]` 1:8

```suz
struct First { next: First }
fn main() -> u8 { fix BadName = 1
return 0 }
```

### diag-074 非定数の呼び出しより前の未定義な依存先を報告する
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[const.expression]` 1:9

```suz
fix A = MISSING + f()
fn f() -> u8 { return 0 }
fn main() -> u8 { return 0 }
```

### diag-075 必須初期化の循環と値の循環を主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[arena.recursive-struct]` 1:8

```suz
struct Node { next: mut Node }
struct Cycle { value: Cycle }
fn main() -> u8 { return 0 }
```

### diag-076 メソッド名の衝突と後方の未定義型を宣言の位置順で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[method.name]` 2:4

```suz
struct Item { value: u8 }
fn Item.value() -> u8 { return 0 }
fn later(value: Missing) -> void {}
fn main() -> u8 { return 0 }
```

### diag-078 補間内の不正文字と後続の不正エスケープを主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:31

```suz
fn main() -> u8 { log info "${$}\q"
return 0 }
```

### diag-080 算術式の独立した違反では先行する未定義名を選ぶ
- 主根拠：`[diagnostic.selection]`
- 補助根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:17

```suz
fn main() -> u8 {
    fix q: u8 = nope + true
    return 0
}
```

### diag-086 幅付き演算の独立した違反では先行する未定義名を選ぶ
- 主根拠：`[diagnostic.selection]`
- 補助根拠：`[diagnostic.independent]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:13

右辺のboolによる演算子の違反も独立した候補だが、主位置が先の未定義名を選ぶ。

```suz
fn main() -> u8 {
    fix q = nope & true
    return 0
}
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

### diag-051 不正な型宣言の参照から未定義型を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[enum.base]` 2:11

```suz
fn first(value: Bad) -> void {}
enum Bad: f64 { One }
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

### diag-089 未定義の右オペランドから整数幅の違反を派生させない
- 主根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:18

左辺の整数だけではラップ加算の禁止は成立しない。未定義の右辺に型を仮定して整数幅の違反を作らない。

```suz
fn main() -> u8 {
    fix q = 1 +% nope
    return 0
}
```

### diag-039 同位置のフィールド名の重複とvoid型禁止では重複を優先する
- 主根拠：`[diagnostic.priority]`
- 結果：コンパイルエラー `[struct.field]` 1:26

後のvalueには名前の重複とvoid型禁止が同じ主位置で成立する。型注釈を先に読んでも、優先表により重複を選ぶ。

```suz
struct Item { value: u8, value: void }
fn main() -> u8 { return 0 }
```

### diag-093 nil許容でないポインタとnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

`r` の比較禁止の主位置（比較演算子）が、`nil` の [arena.nil] より前にある。

```suz
fn f(r: mut i32) -> i32 {
    if r == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-094 先にあるnilの違反をポインタの比較禁止より先に報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:8

`nil` の位置が、右の `r` の比較禁止の主位置（比較演算子）より前にある。

```suz
fn f(r: mut i32) -> i32 {
    if nil == r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-095 refポインタとnilの不等比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

```suz
fn f(r: ref i32) -> i32 {
    if r != nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-096 ポインタとnilの順序比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

```suz
fn f(r: mut i32) -> i32 {
    if r < nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-097 左のnilとポインタの順序比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:8

```suz
fn f(r: mut i32) -> i32 {
    if nil < r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-098 nil許容のポインタとnilの比較ではnilを正しく型付けする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:12

`nil` は `ref? i32` を要求されるので違反ではない。比較の禁止だけが残る。

```suz
fn f(r: ref? i32) -> i32 {
    if nil != r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-099 nil許容のmutポインタとnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

```suz
fn f(r: mut? i32) -> i32 {
    if r == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-100 丸括弧で囲んだ左のnilの違反を報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:9

```suz
fn f(r: mut i32) -> i32 {
    if (nil) == r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-101 丸括弧で囲んだ右のnilより比較演算子の違反を先に報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

```suz
fn f(r: mut i32) -> i32 {
    if r == (nil) { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-102 比較の連鎖の後ろのnilより先頭のポインタの比較禁止を報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

先頭のオペランドの比較禁止の主位置は、最初の比較演算子とする。

```suz
fn f(r: mut i32) -> i32 {
    if r == r == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-103 比較の連鎖の先頭のnilの違反を報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:8

```suz
fn f(r: mut i32) -> i32 {
    if nil == r == r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-104 比較演算子より前の未定義名を、ポインタの比較禁止より先に報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[decl.local-scope]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:8

```suz
fn f(r: mut i32) -> i32 {
    if missing == nil == r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-105 後ろの未定義名があってもポインタの比較禁止を報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 2:10

`r` だけで比較の禁止が成立する。

```suz
fn f(r: mut i32) -> i32 {
    if r == nil == missing { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-106 左のnilと配列参照の比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:8

`#[i32]` は nil 許容でないので、`nil` の違反が配列の比較禁止より前に成立する。

```suz
fn f(a: #[i32]) -> i32 {
    if nil == a { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-107 左のnilと読み取り専用の配列参照の比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:8

```suz
fn f(a: .[i32]) -> i32 {
    if nil == a { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-108 nil許容の配列参照と左のnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[array.value]`
- 結果：コンパイルエラー `[array.value]` 2:12

`nil` は `.[i32]?` を要求されるので違反ではない。

```suz
fn f(a: .[i32]?) -> i32 {
    if nil == a { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-109 左のnilとSoA配列参照の比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 3:8

```suz
struct Point { x: i32 }
fn f(a: soa #[Point]) -> i32 {
    if nil == a { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-110 nil許容のSoA配列参照と左のnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[array.value]`
- 結果：コンパイルエラー `[array.value]` 3:12

```suz
struct Point { x: i32 }
fn f(a: soa .[Point]?) -> i32 {
    if nil == a { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-111 空の配列リテラルと左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:13

空の配列リテラルは nil 許容の参照型にならないので、要素型が決まらなくても `nil` の違反が成立する。

```suz
fn main() -> u8 {
    fix m = nil == .[]
    return 0
}
```

### diag-112 空の配列リテラルと右のnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[array.value]`
- 結果：コンパイルエラー `[array.value]` 2:17

```suz
fn main() -> u8 {
    fix m = .[] == nil
    return 0
}
```

### diag-113 関数値とnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[fn.value-compare]`
- 結果：コンパイルエラー `[fn.value-compare]` 3:10

```suz
fnshape Fs() -> i32
fn f(g: static fn Fs) -> i32 {
    if g == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-114 左のnilと関数値の比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 3:8

```suz
fnshape Fs() -> i32
fn f(g: static fn Fs) -> i32 {
    if nil == g { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-115 関数値を含む構造体と左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 4:8

```suz
fnshape Fs() -> i32
struct Holder { g: static fn Fs }
fn f(h: Holder) -> i32 {
    if nil == h { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-116 関数値を含む構造体とnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[fn.value-compare]`
- 結果：コンパイルエラー `[fn.value-compare]` 4:10

```suz
fnshape Fs() -> i32
struct Holder { g: static fn Fs }
fn f(h: Holder) -> i32 {
    if h == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-117 ポインタを含む構造体と左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 3:8

```suz
struct Holder { p: mut i32 }
fn f(h: Holder) -> i32 {
    if nil == h { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-118 ポインタを含む構造体とnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 3:10

```suz
struct Holder { p: mut i32 }
fn f(h: Holder) -> i32 {
    if h == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-119 nil許容のinterrupt fn型の値と左のnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[fn.value-compare]`
- 結果：コンパイルエラー `[fn.value-compare]` 6:12

`nil` は `interrupt fn Tick?` を要求されるので違反ではない。

```suz
fnshape Tick(_int) -> void
extern "x.h" { struct hk as Hk { tick: interrupt fn Tick? } }
interrupt fn tick(n: _int) -> void { }
fn main() -> u8 {
    fix a = Hk { tick: fn tick }
    if nil == a.tick { return 2 }
    return 0
}
```

### diag-120 ?のないinterrupt fn型の値と左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 6:8

```suz
fnshape Tick(_int) -> void
extern "x.h" { struct hk as Hk { tick: interrupt fn Tick } }
interrupt fn tick(n: _int) -> void { }
fn main() -> u8 {
    fix a = Hk { tick: fn tick }
    if nil == a.tick { return 2 }
    return 0
}
```

### diag-121 ?のないデータポインタと左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:8

右の `q == nil` の形は、比較演算子の [interrupt.pointer]（ffi-164）。

```suz
interrupt fn f(q: *i32) -> i32 {
    if nil == q { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-122 ?付きのデータポインタと左のnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 2:12

`nil` は `*i32?` を要求されるので違反ではない。

```suz
interrupt fn f(q: *i32?) -> i32 {
    if nil == q { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-123 externの構造体の*const voidのフィールドと左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 3:8

`?` のない `*const void` のフィールドには `nil` を書けない。

```suz
extern "x.h" { struct hd as Hd { p: *const void } }
fn f(h: Hd) -> i32 {
    if nil == h.p { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-124 externの構造体の*const voidのフィールドとnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 3:12

```suz
extern "x.h" { struct hd as Hd { p: *const void } }
fn f(h: Hd) -> i32 {
    if h.p == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-125 c_bytesのポインタと左のnilの比較はnilの違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 3:21

```suz
fn main() -> u8 {
    trusted { fix p = c_bytes "hello"
        fix equal = nil == p }
    return 0
}
```

### diag-126 c_bytesのポインタとnilの比較は比較演算子の違反にする
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[ffi.pointer-operations]`
- 結果：コンパイルエラー `[ffi.pointer-operations]` 3:23

```suz
fn main() -> u8 {
    trusted { fix p = c_bytes "hello"
        fix equal = p == nil }
    return 0
}
```

### diag-127 nil同士の比較では比較禁止を作らない
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[arena.nil]` 2:13

比較禁止の型の根拠がないので、先頭の `nil` の違反だけが残る。

```suz
fn main() -> u8 {
    fix m = nil == nil
    return 0
}
```

### diag-128 同じ比較演算子の位置では型の組み合わせの違反を報告する
- 主根拠：`[diagnostic.independent]`
- 補助根拠：`[expr.operator-types]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:14

2 つ目の比較演算子の位置に、`1` と `r` の型の組み合わせの違反と、`r` の比較禁止が成立する。この PR の前と同じく、型の組み合わせの違反を報告する。

```suz
fn f(r: mut i32, x: i32) -> i32 {
    if x < 1 < r { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### diag-129 nilと比較しない通常の比較と演算子メソッドの比較を受理する
- 主根拠：`[diagnostic.independent]`
- 結果：正常終了

数値・text・列挙型・構造体の等値比較と、演算子メソッドの比較は変わらない。

```suz
enum Color: u8 { Red, Blue }
struct Pair { a: i32, b: i32 }
struct Vec2 { x: i32, y: i32 }
fn Vec2.<(other: Vec2) -> bool { return self.x < other.x }
fn main() -> u8 {
    fix x = 1
    fix t = "a"
    fix c = Color.Red
    fix p = Pair { a: 1, b: 2 }
    fix v = Vec2 { x: 1, y: 2 }
    fix q = Pair { a: 1, b: 2 }
    fix w = Vec2 { x: 2, y: 2 }
    if x == 1 && 0 < x < 2 && t == "a" && c == Color.Red && p == q && v < w {
        return 0
    }
    return 1
}
```
