# 汎用

[目次と書式](../spec-cases.md)

### flow-068 戻り値だけに汎用型を持つ関数を呼ぶ
- 主根拠：`[num.fn]`
- 結果：正常終了

仮引数がなくても、戻り値に `int` を持つ関数は汎用関数である。受け取り先から具体型を決める。

```suz
fn one() -> int {
    return 1
}
fn main() -> u8 {
    fix small: u8 = one()
    fix large: u64 = one()
    return ifexpr small == 1 && large == 1 { 0 } else { 1 }
}
```

### flow-069 引数・戻り値・ローカル変数を同じ具体型にする
- 主根拠：`[num.fn-same]`
- 補助根拠：`[num.fn-body-type]`、`[num.fn-recursion]`
- 結果：正常終了

`count` の引数・戻り値・`previous` は、最初の呼び出しでは `u8`、次の呼び出しでは `u16` になる。再帰呼び出しでも、それぞれ同じ具体型を使う。

```suz
fn count(n: int) -> int {
    if n == 0 { return 0 }
    fix previous: int = count(n - 1)
    return previous + 1
}
fn main() -> u8 {
    fix small: u8 = 3
    fix large: u16 = 300
    fix a = count(small)
    fix b = count(large)
    return ifexpr a == 3 && b == 300 { 0 } else { 1 }
}
```

### flow-070 独立したintとfloat、候補のない呼び出し
- 主根拠：`[num.fn-resolve]`
- 結果：正常終了

`first` の `int` は `u8`、`float` は `f32` になる。`zero()` は受け取り先の要求型がなければ `i64`、`narrow` の初期値では `u8` になる。`half(4.0)` では受け取り先の `f32` を使う。

```suz
fn first(value: int, factor: float) -> int {
    return value
}
fn zero() -> int {
    return 0
}
fn half(value: float) -> float {
    return value * 0.5
}
fn main() -> u8 {
    fix value: u8 = 12
    fix factor: f32 = 0.5
    fix picked = first(value, factor)
    fix plain = zero()
    fix narrow: u8 = zero()
    fix scaled: f32 = half(4.0)
    return ifexpr picked == 12 && plain == 0 && narrow == 0 && scaled == 2.0 { 0 } else { 1 }
}
```

### flow-071 intの結果を浮動小数点型で受け取る
- 主根拠：`[num.fn-convert]`
- 補助根拠：`[num.fn-resolve]`
- 結果：正常終了

`f64` は `int` の型候補に入らない。`identity(input)` は `u8` を返し、その結果を損失なく `f64` に広げる。算術式を渡した呼び出しでは、要求型なしで決まる `u8` を使う。

```suz
fn identity(value: int) -> int {
    return value
}
fn main() -> u8 {
    fix input: u8 = 3
    fix result: f64 = identity(input)
    fix sum: u8 = identity(input + input)
    return ifexpr result == 3.0 && sum == 6 { 0 } else { 1 }
}
```

### flow-072 floatを返す内側の呼び出しをintの引数に渡す
- 主根拠：`[num.fn-convert]`
- 補助根拠：`[num.fn-nested]`
- 結果：コンパイルエラー `[num.fn-convert]` 9:27

`half` の戻り値は `f32` であり、`int` の引数には渡せない。種類が異なる呼び出し間では具体型をそろえない。

```suz
fn half(value: float) -> float {
    return value * 0.5
}
fn identity(value: int) -> int {
    return value
}
fn main() -> u8 {
    fix input: f32 = 4.0
    fix result = identity(half(input))
    return 0
}
```

### flow-073 入れ子の呼び出し全体で具体型を決める
- 主根拠：`[num.fn-nested]`
- 結果：正常終了

`input` の `u8` と受け取り先の `u16` をそろえ、`square` と `clamp` の `int` をともに `u16` にする。二乗はオーバーフローせず、40000を返す。

```suz
fn square(value: int) -> int {
    return value * value
}
fn clamp(value: int, lo: int, hi: int) -> int {
    return ifexpr value < lo { lo } elif value > hi { hi } else { value }
}
fn main() -> u8 {
    fix input: u8 = 200
    fix result: u16 = clamp((square(input)), 0, 50_000)
    return ifexpr result == 40_000 { 0 } else { 1 }
}
```

### flow-074 汎用検査の診断にはintを使う
- 主根拠：`[num.fn-check]`
- 結果：コンパイルエラー `[type.expected]` 2:12

呼び出しで型を決める前に、戻り値のboolがintと一致しないことを検出する。診断の型名はintとなる。

```suz
fn identity(value: int) -> int {
    return true
}
fn main() -> u8 {
    return 0
}
```

### flow-075 型に依存する判定を保留して外側の演算を検査する
- 主根拠：`[num.fn-check-judge]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:33

300が収まるかは具体型に依存するため保留する。その式とboolの加算はどの具体型でもできないため、本体で診断する。

```suz
fn add(value: int) -> int {
    fix result = (value +% 300) + true
    return result
}
fn main() -> u8 {
    return 0
}
```

### flow-076 呼び出しで決まった型が本体の戻り値型に収まらない
- 主根拠：`[num.fn-body]`
- 結果：コンパイルエラー `[num.fn-body]` 6:12

`small` の `int` は `u16` になる。本体の `return value` は `u8` へ暗黙に縮小できないため、呼び出し位置に診断し、本体の違反位置も示す。

```suz
fn small(value: int) -> u8 {
    return value
}
fn main() -> u8 {
    fix value: u16 = 300
    return small(value)
}
```

### flow-077 汎用検査を打ち切るまでに保留した判定を呼び出しで行う
- 主根拠：`[num.fn-body]`
- 補助根拠：`[num.fn-check]`
- 結果：コンパイルエラー `[num.fn-body]` 3:13

300がintに収まるかを保留した後で、boolへの整数の代入を検出する。呼び出しでは先に保留した判定を行い、u8に300が収まらないことを報告する。関連診断は7行18列の `[lit.range]` となる。

```suz
fn main() -> u8 {
    fix a: u8 = 1
    fix k = f(a)
    return 0
}
fn f(n: int) -> int {
    fix y = n +% 300
    fix z: bool = 1
    return n
}
```

### flow-078 汎用検査を打ち切った後の判定は呼び出しで行わない
- 主根拠：`[num.fn-body]`
- 補助根拠：`[num.fn-check]`
- 結果：コンパイルエラー `[type.expected]` 7:19

boolへの整数の代入で汎用検査を打ち切るため、その後の300については判定を保留していない。呼び出し位置ではエラーを出さず、本体の違反を宣言順に報告する。

```suz
fn main() -> u8 {
    fix a: u8 = 1
    fix k = f(a)
    return 0
}
fn f(n: int) -> int {
    fix z: bool = 1
    fix y = n +% 300
    return n
}
```

### flow-079 未使用の汎用関数から未宣言の名前を参照する
- 主根拠：`[num.fn-unused]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:12

`unused` を呼び出さなくても、`missing` が未宣言であることは検出する。

```suz
fn unused(value: int) -> int {
    return missing
}
fn main() -> u8 {
    return 0
}
```

### flow-080 未使用関数の型に依存しない誤りを検出する
- 主根拠：`[num.fn-unused]`
- 結果：コンパイルエラー `[type.expected]` 3:25

`narrowed` の初期化は具体型によって成否が変わるが、整数リテラルを `text` にする初期化は具体型によらず誤りである。前の文の型検査に失敗する組み合わせがあっても、後の誤りを見逃さない。

```suz
fn unused(value: int) -> u8 {
    fix narrowed: u8 = value
    fix message: text = 5
    return narrowed
}
fn main() -> u8 {
    return 0
}
```

### flow-081 未使用関数の整数演算にもallowを適用する
- 主根拠：`[num.fn-unused]`
- 補助根拠：`[allow.unused]`
- 結果（通常）：正常終了
- 結果（警告）：正常終了
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 2:18

関数を呼び出さなくても整数演算の警告対象を集計する。警告設定を省略した場合も、対象があるためallowを受理する。強制設定のエラーは抑制しない。

```suz
fn next(value: int) -> int {
    return value + 1 allow [diagnostic.arithmetic: bounded by the caller]
}
fn main() -> u8 {
    return 0
}
```

### flow-082 未使用関数でもすべての具体型で一定の比較を警告する
- 主根拠：`[num.fn-warning]`
- 結果：正常終了 / 警告：`[diagnostic.constant-comparison]` 6:18

`value >= 0` は符号付き整数型では一定にならず、警告しない。`small >= 0` はどの具体型でも常に真になるため、関数を呼ばなくても1回警告する。

```suz
fn nonnegative(value: int) -> bool {
    return value >= 0
}
fn always(value: int) -> bool {
    fix small: u8 = 5
    return small >= 0
}
fn main() -> u8 {
    return 0
}
```

### flow-083 宣言していないfloatを変換先に使う
- 主根拠：`[num.fn-undeclared]`
- 結果：コンパイルエラー `[num.fn-undeclared]` 2:27

関数の引数型と戻り値型に現れる汎用型は `int` だけである。`float` は関数本体の変換先にも使えない。

```suz
fn convert(value: int) -> int {
    fix converted = value as float
    return value
}
fn main() -> u8 {
    return 0
}
```

### flow-084 本体のint注釈と注釈なしの型推論を区別する
- 主根拠：`[num.fn-body-type]`
- 結果：正常終了

`typed` は呼び出しごとに `u8`・`u64` となり、255に1を加えるラップ演算の結果は0・256となる。注釈のない `inferred` はどちらも `i64` となり、結果は256となる。

```suz
fn values(input: int) -> int {
    fix typed: int = 255
    fix inferred = 255
    if inferred +% 1 != 256 { return 99 }
    return typed +% 1
}
fn main() -> u8 {
    fix small: u8 = 1
    fix large: u64 = 1
    return ifexpr values(small) == 0 && values(large) == 256 { 0 } else { 1 }
}
```

### flow-085 安全な具体型で呼び出してもキャストのorを省略できない
- 主根拠：`[num.fn-cast]`
- 結果：コンパイルエラー `[num.fn-cast]` 2:18

この呼び出しでは `int` が `u8` になるが、他の具体型では変換が失敗しうる。関数本体の `as u8` には `or` が必要である。

```suz
fn narrow(value: int) -> u8 {
    return value as u8
}
fn main() -> u8 {
    fix value: u8 = 1
    return narrow(value)
}
```

### flow-086 具体型を経由した定数のキャストを受理する
- 主根拠：`[num.fn-cast]`
- 結果：正常終了

中間の `u16` への変換後も、内側の `as% int` による値の違いを判定する。1はすべての具体型で最終的に `u8` に収まる。

```suz
fn narrow(input: int) -> u8 {
    return ((1 as% int) as u16 or 0) as u8
}
fn main() -> u8 {
    fix input: u8 = 0
    return ifexpr narrow(input) == 1 { 0 } else { 1 }
}
```

### flow-087 具体型を経由した定数のキャストにもorを要求する
- 主根拠：`[num.fn-cast]`
- 結果：コンパイルエラー `[num.fn-cast]` 2:40

中間の `u16` への変換後も、内側の `as% int` による値の違いを判定する。300は `int` が `u16` などの場合に `u8` に収まらない。呼び出しで `u8` を選んでも、末尾の `as u8` に `or` が必要である。

```suz
fn narrow(input: int) -> u8 {
    return ((300 as% int) as u16 or 0) as u8
}
fn main() -> u8 {
    fix input: u8 = 0
    return ifexpr narrow(input) == 1 { 0 } else { 1 }
}
```

### flow-088 汎用関数同士を相互再帰で呼ぶ
- 主根拠：`[num.fn-recursion]`
- 結果：正常終了

`even` と `odd` を行き来しても、各呼び出しで決まった `u8`・`u16` を引き継ぐ。

```suz
fn even(value: int) -> bool {
    if value == 0 { return true }
    return odd(value - 1)
}
fn odd(value: int) -> bool {
    if value == 0 { return false }
    return even(value - 1)
}
fn main() -> u8 {
    fix small: u8 = 4
    fix large: u16 = 301
    return ifexpr even(small) && odd(large) { 0 } else { 1 }
}
```

### flow-089 mainの戻り値をintにする
- 主根拠：`[num.fn-main]`
- 結果：コンパイルエラー `[prog.main]` 1:4

`main` の戻り値は `u8` であり、汎用型の `int` にはできない。

```suz
fn main() -> int {
    return 0
}
```

### generic-001 型引数を指定して構造体を作る
- 主根拠：`[generic.parameters]`
- 結果：正常終了

```suz
struct Box[T] { value: T }
fn wrap[T](value: T) -> Box[T] { return Box[T] { value: value } }
fn main() -> u8 {
    fix b = wrap[i32](10)
    if b.value != 10 { return 1 }
    return 0
}
```

### generic-002 列挙型に型引数を宣言できない
- 主根拠：`[generic.parameters]`
- 結果：コンパイルエラー `[generic.parameters]` 1:10

```suz
enum Kind[T]: u8 { A }
fn main() -> u8 {

    return 0
}
```

### generic-003 型引数名を重複できない
- 主根拠：`[generic.parameters]`
- 結果：コンパイルエラー `[generic.parameters]` 1:12

```suz
fn same[T, T](x: T) -> T { return x }
fn main() -> u8 {

    return 0
}
```

### generic-004 voidを型引数に使えない
- 主根拠：`[generic.type-arguments]`
- 結果：コンパイルエラー `[generic.type-arguments]` 3:14

```suz
fn identity[T](value: T) -> T { return value }
fn main() -> u8 {
    identity[void]()
    return 0
}
```

### generic-005 型引数の個数を合わせる
- 主根拠：`[generic.type-arguments]`
- 結果：コンパイルエラー `[generic.type-arguments]` 3:17

```suz
fn identity[T](value: T) -> T { return value }
fn main() -> u8 {
    fix value = identity[i32, i32](1)
    return 0
}
```

### generic-006 構造体リテラルの型引数を省略できない
- 主根拠：`[generic.struct]`
- 結果：コンパイルエラー `[generic.type-arguments]` 3:17

```suz
struct Box[T] { value: T }
fn main() -> u8 {
    fix b = Box { value: 10 }
    return 0
}
```

### generic-007 具体的な実引数から型を推論する
- 主根拠：`[generic.inference]`
- 結果：正常終了

```suz
fn first[T](a: T, b: T) -> T { return a }
fn main() -> u8 {
    fix small: i8 = 2
    fix value = first(1, small)
    fix same: i8 = value
    if same != 1 { return 1 }
    return 0
}
```

### generic-008 異なる具体型を1つの型引数へまとめない
- 主根拠：`[generic.inference]`
- 結果：コンパイルエラー `[generic.inference]` 5:30

```suz
fn first[T](a: T, b: T) -> T { return a }
fn main() -> u8 {
    fix small: i8 = 1
    fix wide: i64 = 2
    fix value = first(small, wide)
    return 0
}
```

### generic-009 戻り値の要求型で実引数の推論を変えない
- 主根拠：`[generic.inference]`
- 結果：コンパイルエラー `[type.expected]` 3:21

```suz
fn first[T](a: T, b: T) -> T { return a }
fn main() -> u8 {
    fix value: i8 = first(1, 2)
    return 0
}
```

### generic-010 要求なしで型引数の加算を使えない
- 主根拠：`[generic.operations]`
- 結果：コンパイルエラー `[generic.operations]` 1:39

```suz
fn sum[T](a: T, b: T) -> T { return a + b }
fn main() -> u8 {

    return 0
}
```

### generic-011 加算の要求を満たす型で呼ぶ
- 主根拠：`[generic.operations]`
- 結果：正常終了

```suz
@needs T: +(T) -> T
fn sum[T](a: T, b: T) -> T { return a + b }
fn main() -> u8 {
    if sum[i32](2, 3) != 5 { return 1 }
    return 0
}
```

### generic-012 型引数のない関数に要求を付けない
- 主根拠：`[generic.needs]`
- 結果：コンパイルエラー `[generic.needs]` 1:8

```suz
@needs T: +(T) -> T
fn sum(a: i32) -> i32 { return a }
fn main() -> u8 {

    return 0
}
```

### generic-023 @needs で飽和演算子を要求する
- 主根拠：`[generic.needs]`
- 補助根拠：`[expr.sat]`、`[operator.method]`
- 結果：正常終了

```suz
struct Sample { v: i16 }
fn Sample.+|(other: Sample) -> Sample { return Sample { v: self.v +| other.v } }
fn Sample.-|() -> Sample { return Sample { v: -| self.v } }

@needs T: +|(T) -> T
@needs T: -|() -> T
fn add_and_neg[T](a: T, b: T) -> T {
    return -| (a +| b)
}

fn main() -> u8 {
    fix s = add_and_neg(Sample { v: -30000 }, Sample { v: -10000 })
    fix n: i8 = add_and_neg(-100 as i8, -50 as i8)
    if s.v != 32767 || n != 127 { return 1 }
    return 0
}
```

### generic-025 失敗する演算子の要求にorを付けて呼ぶ
- 主根拠：`[generic.needs-shape]`
- 補助根拠：`[operator.fallible]`・`[generic.needs-check]`
- 結果：正常終了

要求にエラー指定を書くと、汎用関数の中でその演算子の呼び出しに`or`を付けられる。エラー指定まで一致する演算子メソッドが要求を満たす。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
@needs T: +(i32) -> T or Off
fn step[T](value: T, fallback: T) -> T { return value + 1 or fallback }
fn main() -> u8 {
    fix a = step(Pt { x: 1 }, Pt { x: 0 })
    fix b = step(Pt { x: 10 }, Pt { x: 0 })
    if a.x != 2 || b.x != 0 { return 1 }
    return 0
}
```

### generic-026 失敗しない演算子は失敗する演算子の要求を満たさない
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[generic.needs-shape]`・`[operator.fallible]`
- 結果：コンパイルエラー `[generic.needs-check]` 7:13

generic-025と同じ要求に、エラー指定を持たない演算子メソッドを渡す。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt { return Pt { x: self.x + d } }
@needs T: +(i32) -> T or Off
fn step[T](value: T, fallback: T) -> T { return value + 1 or fallback }
fn main() -> u8 {
    fix a = step(Pt { x: 1 }, Pt { x: 0 })
    return 0
}
```

### generic-013 要求と宣言の間を空行で離さない
- 主根拠：`[generic.needs-adjacent]`
- 結果：コンパイルエラー `[generic.needs]` 2:1

```suz
@needs T: +(T) -> T

fn sum[T](a: T) -> T { return a }
fn main() -> u8 {

    return 0
}
```

### generic-014 加算のない構造体は要求を満たさない
- 主根拠：`[generic.needs-check]`
- 結果：コンパイルエラー `[generic.needs-check]` 6:13

```suz
struct Value { n: i32 }
@needs T: +(T) -> T
fn sum[T](a: T, b: T) -> T { return a + b }
fn main() -> u8 {
    fix a = Value { n: 1 }
    fix b = sum[Value](a, a)
    return 0
}
```

### generic-015 汎用の整数式も中間値を切り詰めない
- 主根拠：`[generic.arithmetic]`
- 結果：正常終了

```suz
@needs T: *(T) -> T
@needs T: +(T) -> T
fn multiply_add[T](a: T, b: T, c: T) -> T { return a * b + c }
fn main() -> u8 {
    if multiply_add[i8](100, 2, -100) != 100 { return 1 }
    return 0
}
```

### generic-024 配列の要素型に書いた汎用構造体の具体化でも要求を検査する
- 主根拠：`[generic.needs-owner]`
- 補助根拠：`[generic.needs-check]`
- 結果：コンパイルエラー `[generic.needs-check]` 4:13

```suz
struct Blob { v: i32 }
@needs T: +(T) -> T
struct Acc[T] { value: T }
fn in_array(p: .[Acc[Blob]]) -> len_t { return len p }
fn main() -> u8 { return 0 }
```

### generic-016 名前付きの要求一覧を使う
- 主根拠：`[generic.needs-group]`
- 結果：正常終了

```suz
needs Ordered[T] {
    T: <(T) -> bool
    T: <=(T) -> bool
}
@needs Ordered[T]
fn in_range[T](value: T, low: T, high: T) -> bool { return low <= value && value < high }
fn main() -> u8 {
    if not in_range(2, 1, 3) || in_range(3, 1, 3) { return 1 }
    return 0
}
```

### generic-017 要求一覧を循環させない
- 主根拠：`[generic.needs-expand]`
- 結果：コンパイルエラー `[generic.needs-expand]` 1:7

```suz
needs Cycle[T] {
    Cycle[T]
}
fn main() -> u8 {

    return 0
}
```

### generic-018 型引数の内側のnilableを暗黙変換しない
- 主根拠：`[generic.invariance]`
- 結果：コンパイルエラー `[type.expected]` 6:9

```suz
struct Box[T] { value: T }
fn put(b: Box[mut? i32]) -> void {}
fn main() -> u8 {
    fix p = new (1 as i32)
    fix b = Box[mut i32] { value: p }
    put(b)
    return 0
}
```

### generic-019 名前付き型引数の関数値には具体型を書く
- 主根拠：`[generic.function-value]`
- 結果：コンパイルエラー `[generic.type-arguments]` 3:13

```suz
fn identity[T](value: T) -> T { return value }
fn main() -> u8 {
    fix f = fn identity
    return 0
}
```

### generic-020 型引数を持つfnshapeで関数を受け取る
- 主根拠：`[generic.fnshape]`
- 結果：正常終了

```suz
fn identity[T](value: T) -> T { return value }
fnshape Identity[T](T) -> T
fn apply[T](f: fn Identity[T], value: T) -> T { return f(value) }
fn main() -> u8 {
    if apply[i32](fn identity[i32], 4) != 4 { return 1 }
    return 0
}
```

### generic-021 名前付き型引数と匿名汎用を混ぜない
- 主根拠：`[generic.numeric-existing]`
- 結果：コンパイルエラー `[generic.numeric-existing]` 1:29

```suz
fn mix[T](value: T, number: int) -> T { return value }
fn main() -> u8 {

    return 0
}
```

### generic-022 型引数が増え続ける再帰を拒否する
- 主根拠：`[generic.recursion]`
- 結果：コンパイルエラー `[generic.check]` 4:5

```suz
struct Box[T] { value: T }
fn repeat[T](value: T) -> void { repeat[Box[T]](Box[T] { value: value }) }
fn main() -> u8 {
    repeat[i32](1)
    return 0
}
```

### generic-027 表示可能性を要求した型引数を埋め込む
- 主根拠：`[generic.needs-shape]`
- 補助根拠：`[symbol.interpolation]`・`[symbol.value-format]`・`[generic.operations]`
- 結果：正常終了

`@needs T: ${}` を持つ型引数の値は、そのまま埋め込めるほか、`Box[T]`や`Box[Box[T]]`のフィールドとしても埋め込める。同じ要求を持つ別の汎用関数へ渡せる。最上位の`T = text`は引用符を付けず、フィールドの中では入れ子の表示にする。

```suz
struct Box[T] { value: T }
@needs T: ${}
fn show[T](x: T) -> void {
    fix b = Box[T] { value: x }
    fix bb = Box[Box[T]] { value: b }
    log info "${x} ${b} ${bb}"
}
@needs T: ${}
fn pass[T](x: T) -> void { show(x) }
fn main() -> u8 {
    show[text]("hi")
    pass[i32](7)
    return 0
}
```

**標準エラー：**

```text
info generic-027.suz:6: hi Box[text] { value: "hi" } Box[Box[text]] { value: Box[text] { value: "hi" } }
info generic-027.suz:6: 7 Box[i32] { value: 7 } Box[Box[i32]] { value: Box[i32] { value: 7 } }
```

### generic-028 要求一覧で表示可能性を要求し配列を埋め込む
- 主根拠：`[generic.needs-shape]`
- 補助根拠：`[generic.needs-group]`・`[symbol.interpolation]`
- 結果：正常終了

要求一覧にも`T: ${}`を書ける。`.[T]`・`nil`許容の`#[T]?`も埋め込める。

```suz
needs Show[T] {
    T: ${}
}
@needs Show[T]
fn show[T](xs: .[T], ys: #[T]?) -> void { log info "${xs} ${ys}" }
fn main() -> u8 {
    arena {
        fix xs: .[text] = new .["p", "q"]
        fix ys: #[text]? = nil
        show(xs, ys)
    }
    return 0
}
```

**標準エラー：**

```text
info generic-028.suz:5: .["p", "q"] nil
```

### generic-029 表示可能性の要求なしに型引数を埋め込まない
- 主根拠：`[generic.operations]`
- 補助根拠：`[symbol.interpolation]`
- 結果：コンパイルエラー `[generic.operations]` 2:21

呼び出していない関数でも、定義の時点で検査する。

```suz
fn show[T](x: T) -> void {
    log info "x = ${x}"
}
fn main() -> u8 { return 0 }
```

### generic-030 表示可能性の要求があっても循環する構造体は埋め込めない
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[generic.needs-shape]`
- 結果：コンパイルエラー `[symbol.interpolation]` 3:46

構造体の宣言そのものは有効で、埋め込みだけを拒否する。

```suz
struct Node[T] { value: T, kids: #[Node[T]]? }
@needs T: ${}
fn show[T](n: Node[T]) -> void { log info "${n}" }
fn main() -> u8 {
    fix n = Node[i32] { value: 1, kids: nil }
    return 0
}
```

### generic-031 表示できないフィールドを持つ汎用構造体は埋め込めない
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[generic.needs-shape]`
- 結果：コンパイルエラー `[symbol.interpolation]` 4:46

```suz
fnshape Act() -> void
struct Task[T] { value: T, run: static fn Act }
@needs T: ${}
fn show[T](t: Task[T]) -> void { log info "${t}" }
fn main() -> u8 { return 0 }
```

### generic-032 表示可能性の要求はlenを認めない
- 主根拠：`[generic.operations]`
- 結果：コンパイルエラー `[generic.operations]` 2:36

```suz
@needs T: ${}
fn size[T](x: T) -> len_t { return len x }
fn main() -> u8 { return 0 }
```

### generic-033 表示できない型で表示可能性の要求を具体化しない
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[generic.needs-shape]`・`[symbol.interpolation]`
- 結果：コンパイルエラー `[generic.needs-check]` 7:5

```suz
fnshape Act() -> void
struct Hook { run: static fn Act }
@needs T: ${}
fn show[T](x: T) -> void { log info "${x}" }
fn nop() -> void {}
fn main() -> u8 {
    show(Hook { run: fn nop })
    return 0
}
```

### generic-034 呼び出さない関数値の作成でも表示可能性を検査する
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[generic.function-value]`
- 結果：コンパイルエラー `[generic.needs-check]` 5:13

本体で埋め込みを使わない要求も検査する。

```suz
fnshape Act() -> void
@needs T: ${}
fn keep[T](x: T) -> void {}
fn main() -> u8 {
    fix f = fn keep[static fn Act]
    return 0
}
```

### generic-035 表示可能性を要求する構造体を表示できない型で具体化しない
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[generic.needs-owner]`
- 結果：コンパイルエラー `[generic.needs-check]` 6:13

```suz
fnshape Act() -> void
@needs T: ${}
struct Shown[T] { value: T }
fn nop() -> void {}
fn main() -> u8 {
    fix s = Shown[static fn Act] { value: fn nop }
    return 0
}
```

### generic-036 メソッド固有の表示可能性の要求はそのメソッドの呼び出しで検査する
- 主根拠：`[generic.needs-owner]`
- 補助根拠：`[generic.needs-check]`
- 結果：コンパイルエラー `[generic.needs-check]` 10:7

`get`だけを使う間は、`show`の要求を検査しない。

```suz
fnshape Act() -> void
struct Holder[T] { value: T }
@needs T: ${}
fn Holder[T].show() -> void { log info "${self.value}" }
fn Holder[T].get() -> T { return self.value }
fn nop() -> void {}
fn main() -> u8 {
    fix h = Holder[static fn Act] { value: fn nop }
    fix f = h.get()
    h.show()
    return 0
}
```

### generic-037 表示可能性の要求に結果型を書かない
- 主根拠：`[generic.needs-shape]`
- 結果：コンパイルエラー `[generic.needs]` 1:15

```suz
@needs T: ${} -> text
fn show[T](x: T) -> void { log info "${x}" }
fn main() -> u8 { return 0 }
```

### generic-038 要求のない型引数をフィールドに含む構造体を埋め込まない
- 主根拠：`[generic.operations]`
- 補助根拠：`[symbol.interpolation]`
- 結果：コンパイルエラー `[generic.operations]` 2:45

`Box[T]` の値の表示には `T` の表示が要る。関連診断は、表示できないフィールドと型引数の宣言を示す。

```suz
struct Box[T] { value: T }
fn show[T](b: Box[T]) -> void { log info "${b}" }
fn main() -> u8 { return 0 }
```
### generic-039 メソッド固有の型引数を呼び出しごとに決める
- 主根拠：`[generic.receiver-parameters]`
- 補助根拠：`[generic.inference]`・`[method.call]`
- 結果：正常終了

受け手の型引数は受け手の型から決まり、メソッド固有の型引数は呼び出しごとに実引数から決めるか明示する。同じ受け手への呼び出しでも、前の呼び出しの型に固定しない。

```suz
struct Query { count: i32 }
fn Query#val[T](v: T) -> void { self#count += 1 }
struct Box[U] { value: U, hits: i32 }
fn Box[U]#put[T](v: T) -> U {
    self#hits += 1
    return self.value
}
fn Box[U].pair[T](v: T) -> T { return v }
fn main() -> u8 {
    var q = Query { count: 0 }
    q#val(1)
    q#val("x")
    q#val[bool](true)
    var b = Box[text] { value: "a", hits: 0 }
    fix got: text = b#put(2.5)
    fix p: bool = b.pair[bool](true)
    if q.count != 3 || b.hits != 1 || got != "a" || not p { return 1 }
    return 0
}
```

### generic-040 メソッド固有の型引数に受け手の型引数の名前を使わない
- 主根拠：`[generic.receiver-parameters]`
- 結果：コンパイルエラー `[generic.receiver-parameters]` 2:16

```suz
struct Box[T] { value: T }
fn Box[T].pair[T](v: T) -> T { return v }
fn main() -> u8 { return 0 }
```

### generic-041 演算子メソッドはメソッド固有の型引数を持てない
- 主根拠：`[generic.receiver-parameters]`
- 補助根拠：`[operator.method]`
- 結果：コンパイルエラー `[generic.receiver-parameters]` 2:8

```suz
struct Pt { x: i32 }
fn Pt.+[T](d: T) -> Pt { return self }
fn main() -> u8 { return 0 }
```

### generic-042 明示する型引数はメソッド固有の型引数の個数に合わせる
- 主根拠：`[generic.receiver-parameters]`
- 補助根拠：`[generic.type-arguments]`
- 結果：コンパイルエラー `[generic.type-arguments]` 5:15

受け手の型引数は明示しない。

```suz
struct Box[U] { value: U }
fn Box[U].pair[T](v: T) -> T { return v }
fn main() -> u8 {
    fix b = Box[i32] { value: 1 }
    fix p = b.pair[i32, bool](true)
    return 0
}
```

### generic-043 メソッド固有の型引数の要求はその呼び出しで検査する
- 主根拠：`[generic.needs-owner]`
- 補助根拠：`[generic.receiver-parameters]`・`[generic.needs-check]`
- 結果：コンパイルエラー `[generic.needs-check]` 9:7

```suz
fnshape Act() -> void
struct Query { count: i32 }
@needs T: ${}
fn Query#val[T](v: T) -> void { log info "${v}" }
fn nop() -> void {}
fn main() -> u8 {
    var q = Query { count: 0 }
    q#val(1)
    q#val(fn nop)
    return 0
}
```

### generic-044 型引数の名前は大文字1文字と数字にする
- 主根拠：`[name.type-parameter]`
- 結果：コンパイルエラー `[name.type-parameter]` 1:9

小文字を含む名前は型の名前（[name.type]）と区別できないため、型引数には使えない。`T`・`K`・`T2`のように書く。

```suz
fn keep[Item](x: Item) -> Item { return x }
fn main() -> u8 { return 0 }
```

### generic-045 型引数の名前に数字を続ける
- 主根拠：`[name.type-parameter]`
- 結果：正常終了

```suz
fn second[T1, T2](a: T1, b: T2) -> T2 { return b }
fn main() -> u8 {
    if second(1, true) { return 0 }
    return 1
}
```

### generic-046 型引数で分岐し、一致した腕だけを実行する
- 主根拠：`[match.type]`
- 補助根拠：`[generic.needs-in]`
- 結果：正常終了

`in(...)` のない型引数には最後の `_` が要る。`in(...)` があれば、一覧の型の腕だけで網羅できる。腕の中では `v` を腕の型として検査する。

```suz
fn is_i64[T](v: T) -> bool {
    match type T {
        i64 => { return v == 5 }
        _ => { return false }
    }
}
@needs T: in(i64, f64, bool)
fn describe[T](v: T) -> i32 {
    match type T {
        i64 => { return (v + 1) as| i32 }
        f64 => { return 20 }
        bool => {
            if v { return 30 }
            return 31
        }
    }
}
fn width[T](v: T) -> i32 {
    fix w: i32 = matchexpr type T {
        i32 => 4
        i64 => 8
        _ => 0
    }
    return w
}
fn main() -> u8 {
    fix a: i64 = 5
    fix b: i32 = 5
    if not is_i64(a) || is_i64(b) { return 1 }
    if describe(a) != 6 || describe(1.5) != 20 || describe(false) != 31 { return 2 }
    if width(b) != 4 || width(a) != 8 || width(true) != 0 { return 3 }
    return 0
}
```

### generic-047 配列のパターンで要素型を束縛し、集合を引き継ぐ
- 主根拠：`[match.type-pattern]`
- 補助根拠：`[match.type-check]`
- 結果：正常終了

`in(.[i64], .[f64])` の型を `.[E]` で照合した腕では、`E` は `in(i64, f64)` を持つ。`U` の腕の `T` は外側の型引数との同一性で照合する。メソッド固有の型引数は呼び出しごとに具体化する。

```suz
@needs T: in(.[i64], .[f64])
fn total[T](xs: T) -> i32 {
    match type T {
        .[E] => {
            match type E {
                i64 => { return (len xs) as| i32 }
                f64 => { return 100 }
            }
        }
    }
}
fn same[T, U](a: T, b: U) -> bool {
    match type U {
        T => { return true }
        _ => { return false }
    }
}
fn elements[T](xs: T) -> i32 {
    match type T {
        .[E] => { return 1 }
        #[E] => { return 2 }
        .[E]? => { return 3 }
        _ => { return 0 }
    }
}
struct Query { count: i32 }
fn Query#val[T](v: T) -> void {
    match type T {
        i64 => { self#count += 1 }
        bool => { self#count += 10 }
        _ => { self#count += 100 }
    }
}
fn main() -> u8 {
    arena {
        fix ints: .[i64] = .[1, 2, 3]
        fix floats: .[f64] = .[1.0]
        if total(ints) != 3 || total(floats) != 100 { return 1 }
        fix a: i64 = 1
        fix b: i64 = 2
        fix c: i32 = 3
        if not same(a, b) || same(a, c) { return 2 }
        fix m: #[i64] = new #[0, 0]
        if elements(ints) != 1 || elements(m) != 2 || elements(a) != 0 { return 3 }
        var q = Query { count: 0 }
        q#val(a)
        q#val(true)
        q#val(c)
        if q.count != 111 { return 4 }
        fix s = matchexpr type typeof(c) {
            i32 => 5
            _ => 6
        }
        if s != 5 { return 5 }
    }
    return 0
}
```

### generic-048 in(...)にない型では呼び出せない
- 主根拠：`[generic.needs-in]`
- 結果：コンパイルエラー `[generic.needs-check]` 10:13

```suz
@needs T: in(i64, f64)
fn f[T](v: T) -> i32 {
    match type T {
        i64 => { return 1 }
        f64 => { return 2 }
    }
}
fn main() -> u8 {
    fix x: i32 = 1
    fix r = f(x)
    return 0
}
```

### generic-049 in(...)の型に腕がない
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[generic.needs-in]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 3:5

```suz
@needs T: in(i64, f64)
fn f[T](v: T) -> i32 {
    match type T {
        i64 => { return 1 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-050 in(...)にない型の腕を書かない
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[generic.needs-in]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 6:9

```suz
@needs T: in(i64, f64)
fn f[T](v: T) -> i32 {
    match type T {
        i64 => { return 1 }
        f64 => { return 2 }
        bool => { return 3 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-051 in(...)のない型引数には最後の_が要る
- 主根拠：`[match.type-exhaustive]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 2:5

```suz
fn f[T](v: T) -> i32 {
    match type T {
        i64 => { return 1 }
        f64 => { return 2 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-052 使われない腕も定義時に検査する
- 主根拠：`[match.type-check]`
- 補助根拠：`[generic.check]`
- 結果：コンパイルエラー `[struct.access]` 3:27

`f` は呼ばれないが、`i64` の腕では `v` を `i64` として検査する。

```suz
fn f[T](v: T) -> i32 {
    match type T {
        i64 => { return v.count }
        _ => { return 2 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-053 要素型の束縛と宣言された型の配列は重なる
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 5:9

```suz
struct Item { v: i32 }
fn f[T](v: T) -> i32 {
    match type T {
        .[E] => { return 1 }
        .[Item] => { return 2 }
        _ => { return 3 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-054 in(...)のない型引数の配列は具体型の配列と重なる
- 主根拠：`[match.type-exhaustive]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 4:9

```suz
fn f[T, U](v: T, w: U) -> i32 {
    match type U {
        .[T] => { return 1 }
        .[i64] => { return 2 }
        _ => { return 3 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-055 in(...)で重ならないことを示せる
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[generic.needs-in]`
- 結果：正常終了

`T` は `i32` か `bool` なので、`.[T]` は `.[i64]` と重ならない。

```suz
@needs T: in(i32, bool)
fn f[T, U](v: T, w: U) -> i32 {
    match type U {
        .[T] => { return 1 }
        .[i64] => { return 2 }
        _ => { return 3 }
    }
}
fn main() -> u8 {
    arena {
        fix n: i32 = 1
        fix xs: .[i32] = .[1]
        fix ys: .[i64] = .[1]
        if f(n, xs) != 1 || f(n, ys) != 2 || f(n, n) != 3 { return 1 }
    }
    return 0
}
```

### generic-056 パターンの最上位に有効でない型引数名だけを書かない
- 主根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-pattern]` 3:9

```suz
fn f[T](v: T) -> i32 {
    match type T {
        E => { return 1 }
        _ => { return 3 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-057 _は最後の腕に書く
- 主根拠：`[match.type-exhaustive]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 3:9

```suz
fn f[T](v: T) -> i32 {
    match type T {
        _ => { return 3 }
        i64 => { return 1 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-058 matchexpr typeの腕ではreturnしない
- 主根拠：`[match.type]`
- 補助根拠：`[expr.jump-prohibited]`
- 結果：コンパイルエラー `[expr.jump-prohibited]` 3:16

```suz
fn f[T](v: T) -> i32 {
    fix w: i32 = matchexpr type T {
        i64 => return 1
        _ => 0
    }
    return w
}
fn main() -> u8 { return 0 }
```

### generic-059 要求される型がなければmatchexpr typeの腕の型をそろえる
- 主根拠：`[match.type-check]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[match.type-check]` 4:14

```suz
fn f[T](v: T) -> i32 {
    fix w = matchexpr type T {
        i64 => true
        _ => 0
    }
    return 1
}
fn main() -> u8 { return 0 }
```

### generic-060 多次元配列のパターンでは要素型を束縛しない
- 主根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-pattern]` 3:9

```suz
fn f[T](v: T) -> i32 {
    match type T {
        .[E; _, _] => { return 1 }
        _ => { return 0 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-061 配列の要素型以外の位置では束縛しない
- 主根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-pattern]` 4:9

```suz
struct Box[T] { v: T }
fn f[T](v: T) -> i32 {
    match type T {
        Box[E] => { return 1 }
        _ => { return 0 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-062 in(...)を渡す先の一覧は使用元の一覧を含む
- 主根拠：`[generic.needs-in]`
- 補助根拠：`[generic.forward-needs]`
- 結果：コンパイルエラー `[generic.needs-check]` 4:31

```suz
@needs T: in(i64)
fn g[T](v: T) -> i32 { return 1 }
@needs T: in(i64, f64)
fn f[T](v: T) -> i32 { return g(v) }
fn main() -> u8 { return 0 }
```

### generic-072 添字の型の次元に型引数を書いた関数を列挙型と値域制限型で呼ぶ
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[array.enum-len]`、`[array.enum-iteration]`、`[array.enum-index]`、`[generic.inference]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }
range Step: i32 = 3..=5

@needs K: index
fn weigh[K](xs: .[i32; K]) -> i32 {
    var total: i32 = 0
    for k, v in xs {
        total = total + v * xs.[k]
    }
    return total
}

@needs K: index
fn count[K](xs: .[i32; K]) -> len_t {
    return len xs
}

fn main() -> u8 {
    fix notes: #[i32; Note] = new #[2; Note]
    fix steps: .[i32; Step] = .[1, 2, 3]
    if weigh(notes) != 12 || weigh(steps) != 14 { return 1 }
    if count(notes) != 3 || count(steps) != 3 { return 2 }
    return 0
}
```

### generic-073 index の要求のない型引数を次元に書かない
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[generic.check]`
- 結果：コンパイルエラー `[generic.needs-index]` 1:24

```suz
fn first[K](xs: .[i32; K]) -> u8 {
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-074 負の下限と基底型の端の小さな区間で具体化する
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[array.enum-type]`、`[array.enum-iteration]`
- 結果：正常終了

```suz
range Below: i32 = -3..=-1
range Top: i64 = 9223372036854775805..=9223372036854775807

@needs K: index
fn first_key[K](xs: .[i64; K]) -> K {
    for k, v in xs {
        return k
    }
    return first_key(xs)
}

@needs K: index
fn last_key[K](xs: .[i64; K]) -> K {
    rev k, v in xs {
        return k
    }
    return last_key(xs)
}

fn main() -> u8 {
    fix below: #[i64; Below] = new #[0; Below]
    fix top: #[i64; Top] = new #[0; Top]
    if first_key(below) != -3 || last_key(below) != -1 { return 1 }
    if first_key(top) != 9223372036854775805 { return 2 }
    if last_key(top) != 9223372036854775807 { return 3 }
    return 0
}
```

### generic-075 長さ0の次元があっても要素数が上限を超える値域制限型では具体化しない
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[generic.needs-check]`、`[array.layout]`
- 結果：コンパイルエラー `[generic.needs-check]` 10:13

```suz
range Huge: i64 = 0..=3000000000

@needs K: index
fn rows[K]() -> len_t {
    fix grid: .[u8; K, _] = new .[0; K, 0]
    return len grid
}

fn main() -> u8 {
    fix n = rows[Huge]()
    return 0
}
```

### generic-076 添字の型でない型では index の要求を満たさない
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[generic.needs-index]`
- 結果：コンパイルエラー `[generic.needs-check]` 6:13

```suz
@needs K: index
fn count[K](xs: .[i32; K]) -> len_t {
    return len xs
}
fn main() -> u8 {
    fix n = count[i32](new .[0; 3])
    return 0
}
```

### generic-077 同じ型引数の次元に別々の添字の型を渡さない
- 主根拠：`[generic.inference]`
- 補助根拠：`[generic.needs-index]`、`[array.enum-type]`
- 結果：コンパイルエラー `[generic.inference]` 12:21

```suz
range Left: i32 = 0..=2
range Right: i32 = 0..=2

@needs K: index
fn pair[K](a: .[i32; K], b: .[i32; K]) -> len_t {
    return len a + len b
}

fn main() -> u8 {
    fix a: .[i32; Left] = .[1, 2, 3]
    fix b: .[i32; Right] = .[1, 2, 3]
    fix n = pair(a, b)
    return 0
}
```

### generic-078 長さの次元の配列からは添字の型を推論しない
- 主根拠：`[generic.inference]`
- 補助根拠：`[generic.needs-index]`
- 結果：コンパイルエラー `[generic.inference]` 7:13

```suz
@needs K: index
fn count[K](xs: .[i32; K]) -> len_t {
    return len xs
}
fn main() -> u8 {
    fix xs: .[i32] = .[1, 2, 3]
    fix n = count(xs)
    return 0
}
```

### generic-079 型引数の次元で生成・一括書き込み・リダクションを使う
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[array.enum-init]`、`[array.bulk-new]`、`[array.bulk-axes]`、`[array.reduction]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }

@needs K: index
fn scaled[K](xs: .[i32; K]) -> #[i32; K] {
    fix out: #[i32; K] = new #[1; K]
    fix doubled: .[i32; K] = new .[k: K => xs.[k] * 2]
    out#[] = doubled + out
    return out
}

@needs K: index
fn spread[K](xs: .[i32; K]) -> i32 {
    return max[k => xs.[k]] - min[=> xs] + sum[k: K => xs.[k]]
}

@needs K: index
fn shift[K](grid: #[i32; K, _], xs: .[i32; K]) -> void {
    grid#[k, i] = grid.[k, i] + xs.[k]
}

fn main() -> u8 {
    fix xs: #[i32; Note] = new #[3; Note]
    xs#[Note.Re] = 4
    fix ys = scaled(xs)
    if ys.[Note.Re] != 9 || ys.[Note.Mi] != 7 { return 1 }
    if spread(ys) != 25 { return 2 }
    fix grid: #[i32; Note, _] = new #[1; Note, 2]
    shift(grid, xs)
    if grid.[Note.Re].[1] != 5 { return 3 }
    return 0
}
```

### generic-080 長さの次元を併せ持つ配列のminにはorが要る
- 主根拠：`[array.reduction]`
- 補助根拠：`[generic.needs-index]`、`[array.access-handler]`
- 結果：コンパイルエラー `[array.access-handler]` 3:12

```suz
@needs K: index
fn least[K](grid: .[i32; K, _]) -> i32 {
    return min[k, i => grid.[k, i]]
}
fn main() -> u8 { return 0 }
```

### generic-081 型引数の次元に整数の添字を使わない
- 主根拠：`[array.enum-index]`
- 補助根拠：`[generic.needs-index]`
- 結果：コンパイルエラー `[array.enum-index]` 3:16

```suz
@needs K: index
fn first[K](xs: .[i32; K]) -> i32 {
    return xs.[0]
}
fn main() -> u8 { return 0 }
```

### generic-082 型引数の次元には位置列挙で初期化しない
- 主根拠：`[array.enum-init]`
- 補助根拠：`[generic.needs-index]`
- 結果：コンパイルエラー `[array.enum-init]` 3:26

```suz
@needs K: index
fn make[K]() -> len_t {
    fix xs: .[i32; K] = .[1, 2, 3]
    return len xs
}
fn main() -> u8 { return 0 }
```

### generic-083 内側の match type で具体型になった腕では列挙子キーで初期化する
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[match.type-check]`、`[array.enum-init]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }
range Step: i32 = 3..=5

@needs K: index
fn pick[K](xs: .[i32; K]) -> i32 {
    match type K {
        Note => {
            fix weights: .[i32; K] = .[Note.Do: 1, Note.Re: 2, Note.Mi: 3]
            return weights.[Note.Re] * xs.[Note.Mi]
        }
        _ => {}
    }
    return 0
}

fn main() -> u8 {
    fix notes: #[i32; Note] = new #[5; Note]
    fix steps: #[i32; Step] = new #[5; Step]
    if pick(notes) != 10 || pick(steps) != 0 { return 1 }
    return 0
}
```

### generic-084 index の要求は添字の値の算術を認めない
- 主根拠：`[generic.operations]`
- 補助根拠：`[generic.needs-index]`
- 結果：コンパイルエラー `[generic.operations]` 4:19

```suz
@needs K: index
fn next[K](xs: .[i32; K]) -> u8 {
    for k, v in xs {
        fix j = k + 1
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-085 in(...) の候補がすべて添字の型なら index の要求へ渡せる
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[generic.forward-needs]`、`[generic.needs-in]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }
range Step: i32 = 3..=6

@needs K: index
fn size[K]() -> len_t {
    fix xs: .[u8; K] = new .[0; K]
    return len xs
}

@needs K: in(Note, Step)
fn size_of[K](key: K) -> len_t {
    return size[K]()
}

fn main() -> u8 {
    if size_of(Note.Re) != 3 { return 1 }
    fix step: Step = 4
    if size_of(step) != 4 { return 2 }
    return 0
}
```

### generic-086 in(...) に添字の型でない候補があれば index の要求へ渡せない
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[generic.needs-index]`、`[generic.forward-needs]`
- 結果：コンパイルエラー `[generic.needs-check]` 11:12

```suz
enum Note: u8 { Do, Re, Mi }

@needs K: index
fn size[K]() -> len_t {
    fix xs: .[u8; K] = new .[0; K]
    return len xs
}

@needs K: in(Note, i32)
fn size_of[K](key: K) -> len_t {
    return size[K]()
}

fn main() -> u8 { return 0 }
```

### generic-087 構造体の型引数を次元に書き、メソッドへ要求を引き継ぐ
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[generic.needs-owner]`、`[generic.struct]`
- 結果：正常終了

```suz
enum Band: u8 { Low, Mid, High }

@needs K: index
struct Mixer[K] {
    gains: .[f32; K],
}

fn Mixer[K].total() -> f32 {
    return sum[=> self.gains]
}

fn main() -> u8 {
    fix mixer = Mixer[Band] { gains: new .[0.5; Band] }
    return ifexpr mixer.total() == 1.5 { 0 } else { 1 }
}
```

### generic-088 nil許容の参照は確認してからlenを使う
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[array.enum-len]`、`[len.targets]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }

@needs K: index
fn size[K](xs: .[i32; K]?) -> len_t {
    let ys = xs {
        return len ys
    }
    return 0
}

fn main() -> u8 {
    fix none: #[i32; Note]? = nil
    fix some: #[i32; Note]? = new #[0; Note]
    if size[Note](none) != 0 || size(some) != 3 { return 1 }
    return 0
}
```

### generic-089 lenの対象式は型から長さが決まっても評価する
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[array.enum-len]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }

@needs K: index
fn count_after[K](xs: .[i32; K], calls: mut i32) -> len_t {
    return len touch(xs, calls)
}

@needs K: index
fn touch[K](xs: .[i32; K], calls: mut i32) -> .[i32; K] {
    #calls = .calls + 1
    return xs
}

fn main() -> u8 {
    fix xs: #[i32; Note] = new #[0; Note]
    fix calls: mut i32 = new 0
    if count_after(xs, calls) != 3 || .calls != 1 { return 1 }
    return 0
}
```

### generic-090 SoA配列の添字の型の次元に型引数を書き、列と要素を読む
- 主根拠：`[generic.needs-index]`
- 補助根拠：`[array.soa-type]`、`[array.enum-iteration]`、`[array.bulk-new]`
- 結果：正常終了

```suz
enum Voice: u8 { Low, Mid, High }

struct Sample {
    gain: i32,
    pan: i32,
}

@needs K: index
fn mix[K](samples: soa .[Sample; K]) -> i32 {
    fix gains: .[i32; K] = samples.gain
    var total: i32 = 0
    for k, s in samples {
        total = total + s.pan + gains.[k]
    }
    return total
}

@needs K: index
fn reset[K](samples: soa .[Sample; K]) -> soa #[Sample; K] {
    return new soa #[k: K => Sample { gain: samples.[k].gain * 2, pan: 0 }]
}

fn main() -> u8 {
    fix samples: soa #[Sample; Voice] = new soa #[Sample { gain: 2, pan: 1 }; Voice]
    if mix(samples) != 9 { return 1 }
    if mix(reset(samples)) != 12 { return 2 }
    return 0
}
```

### generic-091 SoA配列の要素の型引数が構造体でなければ具体化しない
- 主根拠：`[array.soa-type]`
- 補助根拠：`[generic.needs-index]`
- 結果：コンパイルエラー `[array.soa-type]` 9:13

```suz
enum Voice: u8 { Low, Mid, High }

@needs K: index
fn columns[K, T](items: soa .[T; K]) -> len_t {
    return len items
}

fn main() -> u8 {
    fix n = columns[Voice, i32](new .[0; Voice])
    return 0
}
```

### generic-063 型の同一性で照合する
- 主根拠：`[match.type-pattern]`
- 結果：正常終了

`i32` は `i64` の腕に、`symbol` は `text` の腕に一致しない。型引数を含まない多次元配列型とSoA配列型は同一性で照合できる。

```suz
fn f[T](v: T) -> i32 {
    match type T {
        i64 => { return 1 }
        _ => { return 0 }
    }
}
fn s[T](v: T) -> i32 {
    match type T {
        text => { return 1 }
        _ => { return 0 }
    }
}
fn d[T](v: T) -> i32 {
    match type T {
        .[i32; _, _] => { return 1 }
        soa #[E] => { return 2 }
        _ => { return 0 }
    }
}
struct Pt { x: i32 }
fn main() -> u8 {
    fix n: i32 = 1
    fix y: symbol = "a"
    if f(n) != 0 || s(y) != 0 { return 1 }
    arena {
        fix grid: .[i32; _, _] = .[[1, 2], [3, 4]]
        fix ps = new soa #[Pt { x: 1 }; 2]
        if d(grid) != 1 || d(ps) != 2 || d(n) != 0 { return 2 }
    }
    return 0
}
```

### generic-064 in(...)のない型引数の要素型には最後の_が要る
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type-check]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 4:13

generic-047 の `total` と異なり、`T` に `in(...)` がないので `E` は任意の型である。

```suz
fn f[T](xs: T) -> i32 {
    match type T {
        .[E] => {
            match type E {
                i64 => { return 1 }
                f64 => { return 2 }
            }
        }
        _ => { return 0 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-065 対象に一致しえない腕を書かない
- 主根拠：`[match.type-exhaustive]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 3:9

```suz
fn f[T](v: T) -> i32 {
    match type T {
        .[T] => { return 1 }
        _ => { return 3 }
    }
}
fn main() -> u8 { return 0 }
```

### generic-066 型引数を含まない対象では一致しない腕を検査しない
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type]`
- 結果：正常終了

対象の型 `i64` は型引数を含まないので、一致する `i64` の腕だけを検査し、生成する。一致しない `f64` の腕は、本体に型の誤りがあってもエラーにせず、検査もしない。

```suz
fn main() -> u8 {
    match type i64 {
        i64 => { return 0 }
        f64 => { return "x" + 1 }
    }
}
```

### generic-067 書き込み可能な配列は読み取り専用の配列のパターンに一致しない
- 主根拠：`[match.type-pattern]`
- 補助根拠：`[match.type-exhaustive]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 4:9

対象の型は型引数を含まないので、一致する腕がなければコンパイルエラーとする。

```suz
fn main() -> u8 {
    arena {
        fix m: #[i64] = new #[0]
        match type typeof(m) {
            .[E] => { return 1 }
        }
    }
    return 0
}
```

### generic-092 match type でSoA配列の添字の型を束縛する
- 主根拠：`[match.type-pattern]`
- 補助根拠：`[generic.needs-index]`、`[array.soa-type]`
- 結果：正常終了

```suz
enum Voice: u8 { Low, Mid, High }

struct Sample {
    gain: i32,
}

@needs T: ${}
fn count[T](xs: T) -> len_t {
    match type T {
        soa .[Sample; K] => {
            fix copy: soa #[Sample; K] = new soa #[Sample { gain: 0 }; K]
            return len copy
        }
        _ => { return 0 }
    }
    return 0
}

fn main() -> u8 {
    fix samples: soa .[Sample; Voice] = new soa .[Sample { gain: 1 }; Voice]
    fix plain: .[Sample; Voice] = new .[Sample { gain: 1 }; Voice]
    if count(samples) != 3 || count(plain) != 0 { return 1 }
    return 0
}
```

### generic-093 配列のパターンで要素型と添字の型を束縛し、組を保って内側で分岐する
- 主根拠：`[match.type-check]`
- 補助根拠：`[match.type-pattern]`、`[match.type-exhaustive]`、`[generic.needs-index]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }
enum Key: u8 { Low, High }

@needs T: in(.[i32; Note], .[f32; Key])
fn weight[T](xs: T) -> i32 {
    match type T {
        .[E; K] => {
            var n: i32 = 0
            for k, v in xs {
                fix again = xs.[k]
                n = n + 1
            }
            match type E {
                i32 => {
                    match type K {
                        Note => { return n * 10 }
                    }
                }
                f32 => {
                    match type K {
                        Key => { return n * 100 }
                    }
                }
            }
        }
    }
    return 0
}

fn main() -> u8 {
    fix notes: .[i32; Note] = new .[0; Note]
    fix keys: .[f32; Key] = new .[0.0; Key]
    if weight(notes) != 30 || weight(keys) != 200 { return 1 }
    return 0
}
```

### generic-094 組にない添字の型の腕は一致しえない
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type-check]`、`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 12:25

```suz
enum Note: u8 { Do, Re, Mi }
enum Key: u8 { Low, High }

@needs T: in(.[i32; Note], .[f32; Key])
fn weight[T](xs: T) -> i32 {
    match type T {
        .[E; K] => {
            match type E {
                i32 => {
                    match type K {
                        Note => { return 1 }
                        Key => { return 2 }
                    }
                }
                f32 => { return 3 }
            }
        }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-095 添字の型の束縛は長さの次元の配列に一致しない
- 主根拠：`[match.type-pattern]`
- 補助根拠：`[match.type-exhaustive]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }

@needs T: ${}
fn kind[T](x: T) -> i32 {
    match type T {
        .[E; K] => { return 1 }
        .[E] => { return 2 }
        _ => { return 3 }
    }
    return 0
}

fn main() -> u8 {
    fix notes: .[i32; Note] = new .[0; Note]
    fix plain: .[i32] = .[1, 2]
    if kind(notes) != 1 || kind(plain) != 2 || kind(5) != 3 { return 1 }
    return 0
}
```

### generic-096 in(...) の長さの次元の配列には添字の型の束縛の腕が一致しない
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 5:5

```suz
enum Note: u8 { Do, Re, Mi }

@needs T: in(.[i32; Note], .[i32])
fn kind[T](xs: T) -> i32 {
    match type T {
        .[E; K] => { return 1 }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-097 多次元配列のパターンでは添字の型を束縛しない
- 主根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-pattern]` 4:9

```suz
@needs T: ${}
fn kind[T](xs: T) -> i32 {
    match type T {
        .[E; K, _] => { return 1 }
        _ => { return 0 }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-098 添字の型の束縛と具体的な添字の型の配列は重なる
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type-pattern]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 7:9

```suz
enum Note: u8 { Do, Re, Mi }

@needs T: ${}
fn kind[T](xs: T) -> i32 {
    match type T {
        .[E; K] => { return 1 }
        .[i32; Note] => { return 2 }
        _ => { return 0 }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-099 束縛した添字の型で配列を作り、反復する
- 主根拠：`[match.type-check]`
- 補助根拠：`[generic.needs-index]`、`[array.bulk-new]`、`[array.enum-init]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }

@needs T: ${}
fn total[T](xs: T) -> len_t {
    match type T {
        .[E; K] => {
            fix copy: #[E; K] = new #[k: K => xs.[k]]
            fix ones: .[i32; K] = new .[1; K]
            return len copy + len ones
        }
        _ => { return 0 }
    }
    return 0
}

fn main() -> u8 {
    fix notes: .[u8; Note] = new .[0; Note]
    if total(notes) != 6 || total(3) != 0 { return 1 }
    return 0
}
```

### generic-100 in(...) のない束縛した添字の型の分岐には最後の_が要る
- 主根拠：`[match.type-exhaustive]`
- 補助根拠：`[match.type-check]`
- 結果：コンパイルエラー `[match.type-exhaustive]` 7:13

```suz
enum Note: u8 { Do, Re, Mi }

@needs T: ${}
fn kind[T](xs: T) -> i32 {
    match type T {
        .[E; K] => {
            match type K {
                Note => { return 1 }
            }
        }
        _ => { return 0 }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-101 有効な型引数を添字の型に書いたパターンは同一性で照合する
- 主根拠：`[match.type-pattern]`
- 補助根拠：`[generic.needs-index]`
- 結果：正常終了

```suz
enum Note: u8 { Do, Re, Mi }
enum Key: u8 { Low, High }

@needs K: index
@needs T: ${}
fn pick[K, T](key: K, xs: T) -> i32 {
    match type T {
        .[i32; K] => { return xs.[key] }
        _ => { return -1 }
    }
    return 0
}

fn main() -> u8 {
    fix notes: .[i32; Note] = new .[4; Note]
    if pick(Note.Re, notes) != 4 || pick(Key.Low, notes) != -1 { return 1 }
    return 0
}
```

### generic-102 束縛した添字の型の値も算術には要求が要る
- 主根拠：`[generic.operations]`
- 補助根拠：`[match.type-check]`
- 結果：コンパイルエラー `[generic.operations]` 6:27

```suz
@needs T: ${}
fn kind[T](xs: T) -> i32 {
    match type T {
        .[E; K] => {
            for k, v in xs {
                fix j = k + 1
            }
            return 0
        }
        _ => { return 0 }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-068 比較の要求にエラー指定を書けない
- 主根拠：`[generic.needs]`
- 補助根拠：`[generic.needs-shape]`
- 結果：コンパイルエラー `[generic.needs]` 2:8

```suz
error Off { Out }
@needs T: <(T) -> bool or Off
fn less[T](a: T, b: T) -> bool { return true }
fn main() -> u8 { return 0 }
```

### generic-069 型引数の値に添字を使えない
- 主根拠：`[array.index]`
- 補助根拠：`[generic.operations]`
- 結果：コンパイルエラー `[array.index]` 2:13

```suz
fn first[T](x: T) -> u8 {
    fix y = x.[0]
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-070 型引数の値を `as` で変換できない
- 主根拠：`[expr.as]`
- 補助根拠：`[generic.operations]`
- 結果：コンパイルエラー `[expr.as]` 2:15

```suz
fn show[T](x: T) -> u8 {
    fix y = x as text
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-071 `${}` の要求があっても型引数の値を `as` で `text` へ変換できない
- 主根拠：`[expr.as]`
- 補助根拠：`[generic.operations]`
- 結果：コンパイルエラー `[expr.as]` 3:15

```suz
@needs T: ${}
fn show[T](x: T) -> u8 {
    fix y = x as text
    return 0
}
fn main() -> u8 { return 0 }
```

### generic-103 実引数の違反で型を決められないときは、その違反を報告する
- 主根拠：`[generic.inference]`
- 補助根拠：`[diagnostic.dependent]`、`[decl.local-scope]`
- 結果：コンパイルエラー `[decl.local-scope]` 3:16

`mk` の `T` は実引数 `nope` から決めるが、`nope` は宣言のない名前なので型を決められない。推論の判定は候補にせず、`nope` の違反を報告する。

```suz
fn mk[T](x: T) -> T { return x }
fn main() -> u8 {
    fix k = mk(nope)
    return 0
}
```

### generic-104 要求される型で決まる実引数だけからは推論できない
- 主根拠：`[generic.inference]`
- 結果：コンパイルエラー `[generic.inference]` 3:13

要素のない `new #[]` の型は要求される型で決まる。`mk` の `T` からは要求されないので、この実引数を要求される型なしで検査した違反は報告せず、推論できないことの違反を報告する。

```suz
fn mk[T](x: T) -> T { return x }
fn main() -> u8 {
    fix k = mk(new #[])
    return 0
}
```

### generic-105 要求される型で決まる実引数でも、要求される型によらない腕の違反を報告する
- 主根拠：`[generic.inference]`
- 補助根拠：`[diagnostic.dependent]`、`[expr.operator-types]`
- 結果：コンパイルエラー `[expr.operator-types]` 4:78

2 つ目の実引数は `ifexpr` で、`nil` の腕の型は要求される型で決まる。内側の `ifexpr` の `1 + true` の腕は要求される型によらず違反なので、`T` を決められないことの違反より、この違反を報告する。

```suz
fn pr2[T](x: T, y: T) -> T { return x }
fn g() -> i32 { return 1 }
fn main() -> u8 {
    fix y = pr2(g(), ifexpr true { nil } else { ifexpr true { nil } else { 1 + true } })
    return 0
}
```
