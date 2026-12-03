# 診断の段階優先と宣言の順序

[目次と書式](../spec-cases.md)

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
- 主根拠：`[diagnostic.stage]`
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

### diag-038 mainの宣言制約があっても後続の構文を検査する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:30

mainの戻り値型は不正だが、後の構文違反を先に報告する。

```suz
fn main() -> i32 { return 0 }
fn later() -> void { fix x = }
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

### diag-050 列挙型の基底型制約より関数の構文違反を優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 1:30

```suz
fn first() -> void { fix x = }
enum Bad: f64 { One }
fn main() -> u8 { return 0 }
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

### diag-058 循環する要求一覧も構文を検査する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[generic.needs-group]` 2:14

```suz
needs Cycle[T] {
    Cycle[T] junk
}
fn main() -> u8 { return 0 }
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

### diag-072 補間内の不正文字は前方の構文違反より優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:31

```suz
fn broken() -> void { fix x = }
fn main() -> u8 { log info "${$}"
return 0 }
```

### diag-022 後方の構文違反は前方の未定義型より優先する
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[syntax.grammar]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:29

型名の解決より構文の成立を先に診断する。閉じ丸括弧を置く位置で遭遇した閉じ波括弧を指す。

```suz
fn first(x: Missing) -> void {}
fn main() -> u8 { return (1 }
```

### diag-025 型名解決は前方の本体の型不一致より優先する
- 主根拠：`[diagnostic.stage]`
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

### diag-077 Suz側のCポインタ型の制約より構文違反を優先する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[syntax.grammar]` 2:27

```suz
fn first(value: *mut u8) -> void {}
fn main() -> u8 { fix x = }
```

### diag-079 ptrはポインタ型の修飾語ではない
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[arena.ptr-type]`
- 結果：コンパイルエラー `[var.initializer]` 2:16

ptrはmutやrefのように次の型名を修飾しない。型注釈の後で等号を要求する位置にi32が残るため、ptrの名前解決より先に構文違反を報告する。

```suz
fn main() -> u8 {
    fix p: ptr i32 = new (1 as i32)
    return 0
}
```

### diag-083 関数外のreturnは型名解決より先に診断する
- 主根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[fn.return]` 5:1

```suz
fn f() -> u8 {
    fix a: Undef = 1
    return 0
}
return 1
fn main() -> u8 { return 0 }
```

### diag-023 局所型注釈とフィールドの型名を主位置で選ぶ
- 主根拠：`[diagnostic.selection]`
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
- 主根拠：`[diagnostic.selection]`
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

### diag-071 汎用数値型の使用場所を局所注釈とフィールドで同じ順序にする
- 主根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[num.places]` 1:26

```suz
fn first() -> void { fix value: int = 0 }
struct Later { value: int }
fn main() -> u8 { return 0 }
```

### diag-028 同位置の宣言名の綴りと重複では綴りを優先する
- 主根拠：`[diagnostic.priority]`
- 補助根拠：`[name.value]`
- 結果：コンパイルエラー `[name.value]` 2:4

Itemは構造体名として正しいが関数名としては不正で、同時にトップレベル名の重複でもある。同じ主位置では綴りの違反を報告する。

```suz
struct Item { value: u8 }
fn Item() -> void {}
fn main() -> u8 { return 0 }
```
