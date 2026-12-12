# C FFI

[目次と書式](../spec-cases.md)

### ffi-001 標準C関数をtrustedから呼ぶ
- 主根拠：`[ffi.decl]`
- 結果：正常終了

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
fn main() -> u8 {
    trusted { if abs(-7) != 7 { return 1 } }
    return 0
}
```

### ffi-002 trustedの外でC関数を呼べない
- 主根拠：`[ffi.trusted]`
- 結果：コンパイルエラー `[ffi.trusted]` 3:17

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
fn main() -> u8 {
    fix value = abs(-7)
    return 0
}
```

### ffi-003 C関数にSuzで使う別名を付ける
- 主根拠：`[ffi.name]`
- 結果：正常終了

```suz
extern "stdlib.h" { fn labs as long_abs(value: _long) -> _long }
fn main() -> u8 {
    trusted { if long_abs(-7) != 7 { return 1 } }
    return 0
}
```

### ffi-004 ランタイム用のC名を宣言しない
- 主根拠：`[ffi.name]`
- 結果：コンパイルエラー `[ffi.name]` 1:24

```suz
extern "stdlib.h" { fn suz_test() -> void }
fn main() -> u8 {

    return 0
}
```

### ffi-005 ヘッダー名に/usr/include/stdlib.hを使えない
- 主根拠：`[ffi.header]`
- 結果：コンパイルエラー `[ffi.header]` 1:8

```suz
extern "/usr/include/stdlib.h" { fn abs(value: _int) -> _int }
fn main() -> u8 {

    return 0
}
```

### ffi-006 ヘッダー名に../stdlib.hを使えない
- 主根拠：`[ffi.header]`
- 結果：コンパイルエラー `[ffi.header]` 1:8

```suz
extern "../stdlib.h" { fn abs(value: _int) -> _int }
fn main() -> u8 {

    return 0
}
```

### ffi-007 別名を変えてもC名を重複できない
- 主根拠：`[ffi.duplicate]`
- 結果：コンパイルエラー `[ffi.duplicate]` 2:24

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
extern "stdlib.h" { fn abs as other(value: _int) -> _int }
fn main() -> u8 {

    return 0
}
```

### ffi-008 Cの引数にsymbolを渡せない
- 主根拠：`[ffi.type]`
- 結果：コンパイルエラー `[ffi.type]` 2:25

```suz
struct Value { n: i32 }
extern "example.h" { fn consume(value: symbol) -> void }
fn main() -> u8 {

    return 0
}
```

### ffi-011 C構造体のフィールドを読む
- 主根拠：`[ffi.struct]`
- 結果：正常終了

```suz
extern "time.h" { struct timespec as Timespec { tv_sec: _long, tv_nsec: _long } }
fn main() -> u8 {
    fix t = Timespec { tv_sec: 2, tv_nsec: 3 }
    if t.tv_sec != 2 || t.tv_nsec != 3 { return 1 }
    return 0
}
```

### ffi-012 C整数同士を比較する
- 主根拠：`[ffi.c-integer]`
- 結果：正常終了

```suz
fn main() -> u8 {
    fix a: _int = 1
    fix b: _int = 2
    if not (a < b) || a == b { return 1 }
    return 0
}
```

### ffi-013 C整数同士の算術は使えない
- 主根拠：`[ffi.c-integer]`
- 結果：コンパイルエラー `[expr.operator-types]` 3:15

```suz
fn main() -> u8 {
    fix a: _int = 1
    fix b = a + a
    return 0
}
```

### ffi-014 C整数から固定幅整数への変換にはorが必要
- 主根拠：`[ffi.cast]`
- 結果：コンパイルエラー `[expr.cast-handler]` 3:15

```suz
fn main() -> u8 {
    fix a: _int = 1
    fix b = a as i32
    return 0
}
```

### ffi-015 C整数から浮動小数点数へ変換する
- 主根拠：`[ffi.cast]`
- 結果：正常終了

```suz
fn main() -> u8 {
    fix a: _int = 7
    fix b = a as f64
    if b != 7.0 { return 1 }
    return 0
}
```

### ffi-023 値域制限型とC整数型を明示変換する
- 主根拠：`[ffi.cast]`
- 補助根拠：`[range.cast]`
- 結果：正常終了

値域制限型もSuzの整数型として明示変換できる。C整数型から値域制限型への変換では、基底型ではなく宣言された値域を検査し、`as` は範囲外で代替値へ進み、`as|` は上下限へ飽和する。

```suz
range Delay: i32 = 1..=10
fn main() -> u8 {
    fix d: Delay = 5
    fix c = d as _uint or 0
    fix s = d as| _uint
    fix w = d as% _uint
    if c != 5 || s != 5 || w != 5 { return 1 }
    fix high: _int = 20
    fix low: _int = 0
    if (high as Delay or 3) != 3 { return 2 }
    if (high as| Delay) != 10 || (low as| Delay) != 1 { return 3 }
    if (c as Delay or 1) != 5 { return 4 }
    return 0
}
```

### ffi-024 C整数型から値域制限型へのラップ変換を拒否する
- 主根拠：`[ffi.cast]`
- 補助根拠：`[range.cast]`
- 結果：コンパイルエラー `[range.cast]` 4:15

変換元がC整数型でも、値域制限型を `as%` の変換先にはできない。

```suz
range Delay: i32 = 1..=10
fn main() -> u8 {
    fix c: _uint = 5
    fix d = c as% Delay
    return 0
}
```

### ffi-016 C関数を関数値にできない
- 主根拠：`[ffi.function-value]`
- 結果：コンパイルエラー `[ffi.function-value]` 3:20

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
fn main() -> u8 {
    fix callback = fn abs
    return 0
}
```

### ffi-017 c_bytesはtrusted内で使う
- 主根拠：`[ffi.bytes]`
- 結果：コンパイルエラー `[ffi.trusted]` 2:13

```suz
fn main() -> u8 {
    fix p = c_bytes "hello"
    return 0
}
```

### ffi-018 UTF-8のバイト長をtrustedの外で得る
- 主根拠：`[ffi.byte-len]`
- 結果：正常終了

```suz
fn main() -> u8 {
    if c_byte_len "こんにちは" != 15 { return 1 }
    return 0
}
```

### ffi-019 Cバイトポインタを比較できない
- 主根拠：`[ffi.pointer-operations]`
- 結果：コンパイルエラー `[ffi.pointer-operations]` 3:23

```suz
fn main() -> u8 {
    trusted { fix p = c_bytes "hello"
        fix equal = p == p }
    return 0
}
```

### ffi-020 通常の構造体をCの型付きポインタにしない
- 主根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.pointer-type]` 2:30

```suz
struct Value { n: i32 }
extern "example.h" { fn read(p: *const Value) -> void }
fn main() -> u8 {

    return 0
}
```

### ffi-021 値渡しにkeepを付けない
- 主根拠：`[ffi.keep]`
- 結果：コンパイルエラー `[ffi.keep]` 1:30

```suz
extern "example.h" { fn save(keep value: i32) -> void }
fn main() -> u8 {

    return 0
}
```

### ffi-022 書き込み可能なCポインタ仮引数にrefポインタを渡せない
- 主根拠：`[ffi.arena-pointer]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 5:29

```suz
extern "example.h" { fn set_value(p: *i32) -> void }
fn main() -> u8 {
    arena {
        fix r: ref i32 = new (1 as i32)
        trusted { set_value(r) }
    }
    return 0
}
```

### ffi-025 len_tを_size_tへ暗黙に拡大し、asはorなしで変換する
- 主根拠：`[len.type-widen]`
- 結果：正常終了

```suz
fn bytes(n: _size_t) -> _size_t {
    return n
}
fn main() -> u8 {
    fix items: .[u8] = .[1, 2, 3]
    fix n: _size_t = len items
    fix m = len items as _size_t
    if bytes(len items) != n || n != m { return 1 }
    return 0
}
```

### ffi-026 _size_tからlen_tへの変換にはorが必要
- 主根拠：`[ffi.cast]`
- 結果：コンパイルエラー `[expr.cast-handler]` 3:15

```suz
fn main() -> u8 {
    fix n: _size_t = 3
    fix m = n as len_t
    return 0
}
```

### ffi-027 多次元配列のc_byte_lenは全要素のバイト数
- 主根拠：`[ffi.byte-len]`
- 結果：正常終了

```suz
fn main() -> u8 {
    arena {
        fix grid = new #[0 as u16; 2, 3]
        if len grid != 2 { return 1 }
        if c_byte_len grid != 12 { return 2 }
        if c_byte_len grid.[1] != 6 { return 3 }
        fix empty = new #[0 as u32; 3, 0]
        if len empty != 3 || c_byte_len empty != 0 { return 4 }
    }
    return 0
}
```

### ffi-028 SoA配列自体のバイト列は取れない
- 主根拠：`[ffi.bytes-source]`
- 結果：コンパイルエラー `[ffi.bytes-source]` 5:17

```suz
struct Point { x: f32, y: f32 }
fn main() -> u8 {
    arena {
        fix ps = new soa #[Point { x: 0.0, y: 0.0 }; 4]
        fix n = c_byte_len ps
    }
    return 0
}
```

### ffi-029 bool配列のバイト列は取れない
- 主根拠：`[ffi.bytes-source]`
- 結果：コンパイルエラー `[ffi.bytes-source]` 3:13

```suz
fn main() -> u8 {
    fix flags: .[bool] = .[true, false]
    fix n = c_byte_len flags
    return 0
}
```

### ffi-030 読み取り専用の配列を*Tへ渡せない
- 主根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.arena-pointer]` 4:20

```suz
extern "example.h" { fn fill(p: *u8, n: _size_t) -> void }
fn main() -> u8 {
    fix data: .[u8] = .[1, 2, 3]
    trusted { fill(data, len data) }
    return 0
}
```

### ffi-031 *voidは書き込み可能な配列だけを受け取る
- 主根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.arena-pointer]` 4:19

```suz
extern "example.h" { fn raw(p: *void, n: _size_t) -> void }
fn main() -> u8 {
    fix data: .[u8] = .[1, 2, 3]
    trusted { raw(data, c_byte_len data) }
    return 0
}
```

### ffi-032 *voidへ読み取り専用の単一の実体を渡せない
- 主根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.arena-pointer]` 5:23

```suz
extern "example.h" { fn raw(p: *void, n: _size_t) -> void }
fn main() -> u8 {
    arena {
        fix p: ref i32 = new 0
        trusted { raw(p, 4) }
    }
    return 0
}
```

### ffi-033 要素型の異なる配列をCの型付きポインタへ渡せない
- 主根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.arena-pointer]` 4:27

```suz
extern "example.h" { fn sum(p: *const u32, n: _size_t) -> u32 }
fn main() -> u8 {
    fix data: .[i32] = .[1, 2, 3]
    trusted { fix s = sum(data, len data) }
    return 0
}
```

### ffi-034 nil許容の配列はletで確認してから渡す
- 主根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.arena-pointer]` 4:27

```suz
extern "example.h" { fn sum(p: *const u8, n: _size_t) -> u32 }
fn main() -> u8 {
    fix data: .[u8]? = .[1, 2, 3]
    trusted { fix s = sum(data, 3) }
    return 0
}
```

### ffi-035 内側の作業領域の配列から作ったバイト列を外へ持ち出せない
- 主根拠：`[ffi.pointer-type]`
- 結果：コンパイルエラー `[arena.store]` 7:13

```suz
fn main() -> u8 {
    fix base: .[u8] = .[1]
    trusted {
        var outer = c_bytes base
        arena {
            fix data = new #[0 as u8; 4]
            outer = c_bytes data
        }
    }
    return 0
}
```

### ffi-036 関数をまたいで内側の作業領域の配列のバイト列を持ち出せない
- 主根拠：`[ffi.pointer-type]`
- 補助根拠：`[arena.summary]`
- 結果：コンパイルエラー `[arena.store]` 10:13

```suz
fn bytes_of(a: .[u8]) -> *const void {
    trusted { return c_bytes a }
}
fn main() -> u8 {
    fix base: .[u8] = .[1]
    trusted {
        var outer = c_bytes base
        arena {
            fix data = new #[0 as u8; 4]
            outer = bytes_of(data)
        }
    }
    return 0
}
```

### ffi-037 `*void` で渡した配列の要素の条件を範囲の証明に使わない
- 主根拠：`[ffi.arena-pointer]`
- 補助根拠：`[array.bounds-proof]`
- 結果：コンパイルエラー `[array.access-handler]` 9:17

要素の値は範囲の証明の項にしないので、C が書き換えうる位置の条件から添字の範囲を導かない。

```suz
extern "example.h" {
    fn poke(p: *void, n: _size_t) -> void
}
fix T: .[u8] = .[10, 20, 30, 40]
fn main() -> u8 {
    fix buf = new #[0 as u8; 4]
    if buf.[0] < 4 {
        trusted { poke(buf, c_byte_len buf) }
        return T.[buf.[0]]
    }
    return 0
}
```

### ffi-038 `*T` で渡した配列の別名の要素の条件を範囲の証明に使わない
- 主根拠：`[ffi.arena-pointer]`
- 補助根拠：`[array.bounds-proof]`
- 結果：コンパイルエラー `[array.access-handler]` 10:17

```suz
extern "example.h" {
    fn poke(p: *u8, n: _size_t) -> void
}
fix T: .[u8] = .[10, 20, 30, 40]
fn main() -> u8 {
    fix buf = new #[0 as u8; 4]
    fix view = buf
    if buf.[0] < 4 {
        trusted { poke(buf, len buf) }
        return T.[view.[0]]
    }
    return 0
}
```

### ffi-039 C固有整数型の値とリテラルの比較を契約式に書く
- 主根拠：`[ffi.literal-range]`
- 補助根拠：`[contract.expr]`
- 結果：正常終了

```suz
@expects(v < 9)
fn f(v: _int) -> u8 { return 0 }
fn main() -> u8 {
    fix a: _int = 3
    if a < 9 { return f(a) }
    return 0
}
```

### ffi-040 リテラルとの比較で分かったことを契約の証明に使う
- 主根拠：`[ffi.literal-range]`
- 補助根拠：`[contract.expects]`
- 結果：正常終了

```suz
@expects(v < w)
fn f(v: _int, w: _int) -> u8 { return 0 }
fn main() -> u8 {
    fix a: _int = 3
    if a < 9 { return f(a, 9) }
    return 0
}
```

### ffi-041 C固有整数型のリテラルを整数として計算しない
- 主根拠：`[ffi.literal-range]`
- 補助根拠：`[contract.expects]`
- 結果：コンパイルエラー `[contract.expects]` 5:23

`a < 9` から `a < 8` は導けない。C固有型の値は整数として計算しない。

```suz
@expects(v < 8)
fn f(v: _int) -> u8 { return 0 }
fn main() -> u8 {
    fix a: _int = 3
    if a < 9 { return f(a) }
    return 0
}
```

### ffi-043 整数として計算すれば成り立つ条件も導かない
- 主根拠：`[ffi.literal-range]`
- 補助根拠：`[contract.expects]`
- 結果：コンパイルエラー `[contract.expects]` 5:23

`a < 8` から `a < 9` は、整数として計算すれば成り立つが導かない。

```suz
@expects(v < 9)
fn f(v: _int) -> u8 { return 0 }
fn main() -> u8 {
    fix a: _int = 3
    if a < 8 { return f(a) }
    return 0
}
```

### ffi-042 C固有整数型のトップレベルのfixの名前を契約式に書く
- 主根拠：`[const.expression]`
- 補助根拠：`[ffi.literal-range]`
- 結果：正常終了

```suz
fix LIMIT: _int = 9
@expects(v < LIMIT)
fn f(v: _int) -> u8 { return 0 }
fn main() -> u8 {
    fix a: _int = 3
    if a < LIMIT { return f(a) }
    return 0
}
```

### ffi-044 interrupt fnから確保しない処理と契約付きのextern関数を呼ぶ
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[interrupt.safe]`
- 結果：正常終了 5

定数配列の読み取り、仮引数の配列の更新、`fn` 型の値の呼び出し、`@interrupt_safe` の外部関数は書ける。Suzから `interrupt fn` を通常の関数として呼べる。

```suz
extern "math.h" {
    @interrupt_safe
    fn floor(x: f64) -> f64
}
fnshape Step(i32) -> i32
fn twice(f: fn Step, n: i32) -> i32 { return f(f(n)) }
fn add(n: i32) -> i32 { return n + 1 }
interrupt fn tick(x: f64, buf: #[i32]) -> f64 {
    fix t = .[1 as i32, 2 as i32]
    for i, v in buf {
        buf#[i] = v + t.[0]
    }
    fix k = twice(fn add, 1)
    trusted {
        return floor(x) + k as f64
    }
}
fn main() -> u8 {
    fix b = new #[1 as i32, 2 as i32]
    return tick(2.5, b) as u8 or 0
}
```

### ffi-045 interrupt fnの本体でnewする
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 2:1

```suz
struct Node { v: i32 }
interrupt fn tick(n: i32) -> i32 {
    fix p = new Node { v: n }
    return p.v
}
fn main() -> u8 { return 0 }
```

### ffi-046 呼び出し先の中で完結するarenaも拒否する
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 7:1

`helper` の `arena` は呼び出し先の中で回収されるが、割り込みの文脈では確保自体を禁止する。

```suz
fn helper(n: i32) -> i32 {
    arena {
        fix t = textbuf "x${n}"
    }
    return n
}
interrupt fn tick(n: i32) -> i32 {
    return helper(n)
}
fn main() -> u8 { return 0 }
```

### ffi-047 interrupt fnからlogを出す
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 1:1

```suz
interrupt fn tick(n: i32) -> i32 {
    log info "tick ${n}"
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-048 interrupt fnから再帰する関数を呼ぶ
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 5:1

```suz
fn fact(n: i32) -> i32 {
    if n <= 1 { return 1 }
    return n * fact(n - 1) or 0
}
interrupt fn tick(n: i32) -> i32 {
    return fact(n)
}
fn main() -> u8 { return 0 }
```

### ffi-049 作用契約のないextern関数を呼ぶ
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.effect]` 4:1

`trusted` だけでは、割り込みの文脈で外部関数を呼べない。

```suz
extern "math.h" {
    fn floor(x: f64) -> f64
}
interrupt fn tick(x: f64) -> f64 {
    trusted {
        return floor(x)
    }
}
fn main() -> u8 { return 0 }
```

### ffi-050 同じ関数型の値として取り出した関数を間接呼び出しの候補にする
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 8:1

`twice` の `f(...)` の候補には、`main` で値として取り出した `noisy` も含まれる。

```suz
fnshape Step(i32) -> i32
fn twice(f: fn Step, n: i32) -> i32 { return f(f(n)) }
fn noisy(n: i32) -> i32 {
    log info "n=${n}"
    return n
}
fn quiet(n: i32) -> i32 { return n }
interrupt fn tick(n: i32) -> i32 {
    return twice(fn quiet, n)
}
fn main() -> u8 {
    return twice(fn noisy, 1) as u8 or 0
}
```

### ffi-051 interrupt fnの中でparallelを使う
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 1:1

```suz
interrupt fn tick(n: i32) -> i32 {
    var a: i32 = 0
    parallel {
        spawn { a = n }
    }
    return a
}
fn main() -> u8 { return 0 }
```

### ffi-052 失敗するinterrupt fn
- 主根拠：`[interrupt.decl]`
- 結果：コンパイルエラー `[interrupt.decl]` 2:1

```suz
error Bad { X }
interrupt fn tick(n: i32) -> i32 or Bad {
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-053 panicの本文の埋め込み式で確保する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[panic.stmt]`
- 結果：コンパイルエラー `[interrupt.effect]` 1:1

```suz
interrupt fn tick(n: i32) -> i32 {
    fix z = n
    if n > 100 {
        panic "too big ${textbuf "n=${n}"}"
    }
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-054 interrupt fnからpanicする
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[panic.stmt]`
- 結果：正常終了

`panic` はプロセスを終える経路なので書ける。

```suz
interrupt fn tick(n: i32) -> i32 {
    fix z = n
    if n > 100 {
        panic "too big ${n}"
    }
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-055 @interrupt_safeと関数宣言を同じ行に書く
- 主根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.safe]` 2:21

```suz
extern "math.h" {
    @interrupt_safe fn floor(x: f64) -> f64
}
fn main() -> u8 { return 0 }
```

### ffi-056 Cへinterrupt fnを関数ポインタとして渡す
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.trusted]`
- 結果：正常終了

`atexit` は `void (*)(void)` を受け取る。終了時にCから呼ばれる。

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
interrupt fn finish() -> void {
    fix done = 1
}
fn main() -> u8 {
    trusted { if atexit(fn finish) != 0 { return 1 } }
    return 0
}
```

### ffi-057 通常の関数をinterrupt fn型へ渡せない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 5:30

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
fn finish() -> void { }
fn main() -> u8 {
    trusted { fix r = atexit(fn finish) }
    return 0
}
```

### ffi-058 署名の違うinterrupt fnを渡せない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 5:30

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
interrupt fn finish(code: i32) -> void { }
fn main() -> u8 {
    trusted { fix r = atexit(fn finish) }
    return 0
}
```

### ffi-059 interrupt fn型のfnshapeにtextを使えない
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.type]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:31

主位置は仮引数の名前である。

```suz
fnshape Report(text) -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Report) -> _int }
fn main() -> u8 { return 0 }
```

### ffi-060 interrupt fn型のfnshapeは失敗を返せない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 3:31

```suz
error Stop { Now }
fnshape Exit() -> void or Stop
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
fn main() -> u8 { return 0 }
```

### ffi-061 nil許容でないinterrupt fn型にnilを渡せない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 4:30

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
fn main() -> u8 {
    trusted { fix r = atexit(nil) }
    return 0
}
```

### ffi-062 interrupt fn型にクロージャを渡せない
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[closure.place]`
- 結果：コンパイルエラー `[interrupt.pass]` 4:30

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
fn main() -> u8 {
    trusted { fix r = atexit(fn [] () -> void { }) }
    return 0
}
```

### ffi-063 interrupt fn型に関数型の束縛を渡せない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 6:30

`fn 名前` で直接取り出した値だけを渡せる。

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
interrupt fn finish() -> void { }
fn main() -> u8 {
    fix f: static fn Exit = fn finish
    trusted { fix r = atexit(f) }
    return 0
}
```

### ffi-064 Suzの関数の仮引数にinterrupt fn型を書けない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:19

```suz
fnshape Exit() -> void
fn later(handler: interrupt fn Exit) -> void { }
fn main() -> u8 { return 0 }
```

### ffi-065 構造体のフィールドにinterrupt fn型を書けない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:22

```suz
fnshape Exit() -> void
struct Hooks { exit: interrupt fn Exit? }
fn main() -> u8 { return 0 }
```

### ffi-066 Cへ渡すinterrupt fnの確保を拒否する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.effect]` 3:1

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
interrupt fn finish() -> void {
    fix name = textbuf "done"
}
fn main() -> u8 {
    trusted { fix r = atexit(fn finish) }
    return 0
}
```

### ffi-067 interrupt fn型のfnを省略できない
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:50

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt Exit) -> _int }
fn main() -> u8 { return 0 }
```

### ffi-100 interrupt fn型のnil許容の仮引数にfn 名前とnilを渡す
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[arena.nil]`
- 結果：正常終了

`finish` はCへ渡し、Suzからも名前で呼ぶ。

```suz
fnshape Exit() -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit?) -> _int }
fn reset() -> _int {
    trusted { return atexit(nil) }
}
interrupt fn finish() -> void { }
fn main() -> u8 {
    trusted { fix r = atexit(fn finish) }
    finish()
    if false { fix z = reset() }
    return 0
}
```

### ffi-101 extern関数の戻り値にinterrupt fn型を書く
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 3:28

```suz
fnshape Hand(i32) -> i32
extern "stdlib.h" { fn reg(cb: interrupt fn Hand) -> void }
extern "x.h" { fn ret() -> interrupt fn Hand }
fn main() -> u8 { return 0 }
```

### ffi-102 書けない位置のinterrupt fn型は構文の段階で選ぶ
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[interrupt.pass]` 3:13

2 行目の [name.value] は宣言の段階なので、構文の段階の違反を先に選ぶ。

```suz
fnshape Exit() -> void
fn bad_Name() -> void { }
fn later(h: interrupt fn Exit) -> void { }
fn main() -> u8 { return 0 }
```

### ffi-103 fnshapeの制約の違反とほかの宣言の違反を位置で選ぶ
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[diagnostic.selection]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:31

```suz
fnshape Exit(text) -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Exit) -> _int }
fn main() -> u8 { return 0 }
fn other(x: Nope) -> void { }
```

### ffi-104 型引数を持つfnshapeをinterrupt fn型に書く
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:53

```suz
fnshape Gen[T](T) -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Gen) -> _int }
fn main() -> u8 { return 0 }
```

### ffi-105 型引数を書いたfnshapeをinterrupt fn型に書く
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 2:53

```suz
fnshape Gen[T](T) -> void
extern "stdlib.h" { fn atexit(handler: interrupt fn Gen[i32]) -> _int }
fn main() -> u8 { return 0 }
```

### ffi-106 fnshapeでない名前をinterrupt fn型に書く
- 主根拠：`[fn.type-mark]`
- 補助根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[fn.type-mark]` 2:53

```suz
struct Pt { x: i32 }
extern "stdlib.h" { fn atexit(handler: interrupt fn Pt) -> _int }
fn main() -> u8 { return 0 }
```

### ffi-107 丸括弧で包んだfn 名前を渡す
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 8:30

```suz
fnshape Exit() -> void
extern "stdlib.h" {
    fn atexit(handler: interrupt fn Exit?) -> _int
    fn abort() -> void
}
interrupt fn finish() -> void { }
fn main() -> u8 {
    trusted { fix r = atexit((fn finish)) }
    return 0
}
```

### ffi-108 extern関数の値を渡す
- 主根拠：`[ffi.function-value]`
- 補助根拠：`[interrupt.pass]`・`[diagnostic.priority]`
- 結果：コンパイルエラー `[ffi.function-value]` 8:30

```suz
fnshape Exit() -> void
extern "stdlib.h" {
    fn atexit(handler: interrupt fn Exit?) -> _int
    fn abort() -> void
}
interrupt fn finish() -> void { }
fn main() -> u8 {
    trusted { fix r = atexit(fn abort) }
    return 0
}
```

### ffi-109 mainの値を渡す
- 主根拠：`[fn.value-from-name]`
- 補助根拠：`[interrupt.pass]`・`[diagnostic.priority]`
- 結果：コンパイルエラー `[fn.value-from-name]` 8:30

```suz
fnshape Exit() -> void
extern "stdlib.h" {
    fn atexit(handler: interrupt fn Exit?) -> _int
    fn abort() -> void
}
interrupt fn finish() -> void { }
fn main() -> u8 {
    trusted { fix r = atexit(fn main) }
    return 0
}
```

### ffi-081 interrupt fnをmainにする
- 主根拠：`[interrupt.decl]`
- 結果：コンパイルエラー `[interrupt.decl]` 1:1

```suz
interrupt fn main() -> u8 { return 0 }
```

### ffi-082 署名の違うmainをinterrupt fnにする
- 主根拠：`[interrupt.decl]`
- 補助根拠：`[prog.main]`
- 結果：コンパイルエラー `[interrupt.decl]` 1:1

`main` の署名の違反より先に、`interrupt` の位置の [interrupt.decl] を報告する。

```suz
interrupt fn main(x: i32) -> u8 { return 0 }
```

### ffi-083 interrupt fnをメソッドにする
- 主根拠：`[interrupt.decl]`
- 結果：コンパイルエラー `[interrupt.decl]` 2:1

```suz
struct Counter { n: i32 }
interrupt fn Counter.tick(n: i32) -> i32 {
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-084 型引数を持つinterrupt fn
- 主根拠：`[interrupt.decl]`
- 結果：コンパイルエラー `[interrupt.decl]` 1:1

```suz
interrupt fn tick[T](v: T) -> T {
    return v
}
fn main() -> u8 { return 0 }
```

### ffi-085 interruptの後にfnがない
- 主根拠：`[interrupt.decl]`
- 結果：コンパイルエラー `[interrupt.decl]` 1:1

```suz
interrupt tick(n: i32) -> i32 { return n }
fn main() -> u8 { return 0 }
```

### ffi-086 @の後にほかの名前を書く
- 主根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.safe]` 2:6

```suz
extern "stdlib.h" {
    @inline
    fn abs(x: _int) -> _int
}
fn main() -> u8 { return 0 }
```

### ffi-087 extern構造体の前に@interrupt_safeを書く
- 主根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.safe]` 3:5

```suz
extern "time.h" {
    @interrupt_safe
    struct timespec as Ts { tv_sec: _long }
}
fn main() -> u8 { return 0 }
```

### ffi-088 @interrupt_safeを重ねて書く
- 主根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.safe]` 3:5

```suz
extern "stdlib.h" {
    @interrupt_safe
    @interrupt_safe
    fn abs(x: _int) -> _int
}
fn main() -> u8 { return 0 }
```

### ffi-089 externブロックの外に@interrupt_safeを書く
- 主根拠：`[interrupt.safe]`
- 補助根拠：`[src.longest-match]`
- 結果：コンパイルエラー `[interrupt.safe]` 1:2

```suz
@interrupt_safe
fn f() -> void { }
fn main() -> u8 { return 0 }
```

### ffi-090 interrupt fnでsymbolを作る
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 1:1

```suz
interrupt fn tick(s: text) -> i32 {
    fix name = s as symbol
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-091 呼び出しのor ignoreで記録する
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 3:1

```suz
error Off { Down }
fn work() -> void or Off { fail Off.Down }
interrupt fn tick(n: i32) -> i32 {
    work() or ignore [x]
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-092 interrupt fnでtextへ追記する
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 1:1

```suz
interrupt fn tick(n: i32) -> i32 {
    var buffer = "static"
    buffer <- "x"
    return n
}
fn main() -> u8 { return 0 }
```

### ffi-093 同じ関数型のクロージャを間接呼び出しの候補にする
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 3:1

`apply` の `f(n)` の候補には、`main` で作った `log` を書くクロージャも含まれる。関連診断は 8:9 の `log` を示す。

```suz
fnshape Step(i32) -> i32
fn apply(f: fn Step, n: i32) -> i32 { return f(n) }
interrupt fn tick(n: i32) -> i32 {
    return apply(fn [](x: i32) -> i32 { return x + 1 }, n)
}
fn main() -> u8 {
    fix n = apply(fn [](x: i32) -> i32 {
        log info "x=${x}"
        return x
    }, 1)
    return n as u8 or 0
}
```

### ffi-094 interrupt fnの中でparallel forを使う
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 1:1

```suz
interrupt fn tick(a: #[i32]) -> i32 {
    parallel for i, x in a {
        a#[i] = x + 1
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-095 textとsymbolのフィールドを持たない構造体へ変換する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[symbol.cast-struct-result]`
- 結果：正常終了

```suz
struct Pt { x: i32, y: i32 }
interrupt fn tick(s: text) -> i32 {
    fix p = s as Pt or Pt { x: 0, y: 0 }
    return p.x + p.y
}
fn main() -> u8 { return 0 }
```

### ffi-096 symbolのフィールドを持つ構造体へ変換する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[symbol.cast-struct-result]`
- 結果：コンパイルエラー `[interrupt.effect]` 2:1

関連診断は、3:15 の変換を `symbol` の生成として示す。

```suz
struct Pt { x: i32, s: symbol }
interrupt fn tick(s: text) -> i32 {
    fix p = s as Pt or return 0
    return p.x
}
fn main() -> u8 { return 0 }
```

### ffi-097 textのフィールドを持つ構造体へ変換する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[symbol.cast-struct-result]`
- 結果：コンパイルエラー `[interrupt.effect]` 2:1

関連診断は、3:15 の変換を確保として示す。

```suz
struct Pt { x: i32, s: text }
interrupt fn tick(s: text) -> i32 {
    fix p = s as Pt or return 0
    return p.x
}
fn main() -> u8 { return 0 }
```

### ffi-098 違反が複数あれば位置の順に最初の違反を示す
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 5:1

6 行目の `h` の呼び出しが 7 行目の `new` より前なので、関連診断は `h` の中の 2:5 の `log` と、6:13 の呼び出しを示す。

```suz
fn h(n: i32) -> i32 {
    log info "h"
    return n
}
interrupt fn a(n: i32) -> i32 {
    fix m = h(n)
    fix p = new #[1 as i32]
    return m
}
fn main() -> u8 { return 0 }
```

### ffi-099 text引数の直接テンプレートで確保する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[text.argument-template]`
- 結果：コンパイルエラー `[interrupt.effect]` 4:1

```suz
fn take(t: text) -> i32 {
    return len t as i32 or 0
}
interrupt fn tick(n: i32) -> i32 {
    return take("n=${n}")
}
fn main() -> u8 { return 0 }
```

### ffi-068 Cのデータポインタを参照と配列に変換する
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[interrupt.pointer]`
- 結果：正常終了

`*void` は任意のC互換の型に、`*const u8` は読み取り専用の配列に変換できる。

```suz
extern "time.h" { struct timespec as Timespec { tv_sec: _long, tv_nsec: _long } }
fnshape Mix(*void?, *const u8?, *f32?, _int) -> void
interrupt fn mix(userdata: *void?, input: *const u8?, output: *f32?, frames: _int) -> void {
    trusted {
        fix result = userdata as mut Timespec or return
        fix bytes = c_array(input, frames) as .[f32] or return
        fix out = c_array(output, frames) as #[f32] or return
        for i, x in bytes {
            out#[i] = x * 0.5
        }
        result#tv_sec = result.tv_nsec
    }
}
fn main() -> u8 { return 0 }
```

### ffi-069 trustedの外でCのデータポインタを変換できない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[ffi.trusted]`
- 結果：コンパイルエラー `[ffi.trusted]` 3:41

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    fix data = c_array(samples, length) as #[i16] or return
}
fn main() -> u8 { return 0 }
```

### ffi-070 Cのデータポインタの変換にはorが要る
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:51

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    trusted { fix data = c_array(samples, length) as #[i16] }
}
fn main() -> u8 { return 0 }
```

### ffi-071 *constのポインタから書き込み可能な配列を作れない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:49

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    trusted { fix data = c_array(input, length) as #[u8] or return }
}
fn main() -> u8 { return 0 }
```

### ffi-072 型付きポインタは同じ要素型にだけ変換できる
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:51

`*i16` から `#[f32]` は作れない。任意の型にできるのは `*u8` と `*void` だけである。

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    trusted { fix data = c_array(samples, length) as #[f32] or return }
}
fn main() -> u8 { return 0 }
```

### ffi-073 c_arrayを変換の被演算子以外に書けない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:16

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    fix pair = c_array(samples, length)
}
fn main() -> u8 { return 0 }
```

### ffi-074 *constのポインタからmut参照を作れない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:33

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    trusted { fix value = input as mut u8 or return }
}
fn main() -> u8 { return 0 }
```

### ffi-075 Cのデータポインタをas%で変換できない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:51

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    trusted { fix data = c_array(samples, length) as% #[i16] }
}
fn main() -> u8 { return 0 }
```

### ffi-076 c_arrayから多次元配列を作れない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:51

```suz
fnshape Fill(*const u8?, *i16?, _int) -> void
interrupt fn fill(input: *const u8?, samples: *i16?, length: _int) -> void {
    trusted { fix data = c_array(samples, length) as #[i16; _, _] or return }
}
fn main() -> u8 { return 0 }
```

### ffi-077 c_arrayにSuzの配列を渡せない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:31

```suz
fn main() -> u8 {
    fix a = new #[1; 4]
    trusted { fix b = c_array(a, 4) as #[i32] or return 1 }
    return 0
}
```

### ffi-078 c_arrayを関数名にできない
- 主根拠：`[src.keywords]`
- 結果：コンパイルエラー `[src.ident]` 1:4

```suz
fn c_array(n: i32) -> i32 { return n }
fn main() -> u8 { return 0 }
```

### ffi-079 データポインタの先にtextを使えない
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 1:16

```suz
fnshape Report(*text?) -> void
fn main() -> u8 { return 0 }
```

### ffi-080 通常の関数の仮引数にデータポインタを書けない
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[ffi.pointer-type]`
- 結果：コンパイルエラー `[ffi.pointer-type]` 1:16

```suz
fn read(data: *u8?) -> void { }
fn main() -> u8 { return 0 }
```

### ffi-110 externの構造体のデータポインタのフィールドに配列と利用者データを入れる
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[ffi.struct]`・`[interrupt.convert]`
- 結果：正常終了 20

`iov_base` に配列・`nil`・Suzの構造体を入れ、利用者データを元の型へ戻す。

```suz
extern "sys/uio.h" {
    struct iovec as IoVec {
        iov_base: *void?,
        iov_len: _size_t,
    }
}
struct Synth { count: i32 }
fn count(v: IoVec) -> i32 {
    trusted {
        fix synth = v.iov_base as mut Synth or return -1
        return synth.count
    }
}
fn main() -> u8 {
    fix bytes = new #[1 as u8, 2 as u8, 3 as u8]
    fix data = IoVec { iov_base: bytes, iov_len: 3 }
    fix empty = IoVec { iov_base: nil, iov_len: 0 }
    fix synth = new Synth { count: 7 }
    fix user = IoVec { iov_base: synth, iov_len: 0 }
    return (count(user) + (count(empty) + 2) * 10 + (data.iov_len as i32 or 0)) as u8 or 0
}
```

### ffi-111 nil許容のポインタ仮引数にnilを渡し、*voidへ構造体を渡す
- 主根拠：`[ffi.nil-pointer]`
- 補助根拠：`[ffi.arena-pointer]`
- 結果：正常終了 2

```suz
fnshape Compare(*const void?, *const void?) -> _int
extern "time.h" { fn time(t: *_long?) -> _long }
extern "stdlib.h" {
    fn qsort(base: *void, count: _size_t, size: _size_t, order: interrupt fn Compare) -> void
}
struct Synth { count: i32 }
interrupt fn compare(a: *const void?, b: *const void?) -> _int {
    return 0
}
fn main() -> u8 {
    fix stamp: #[_long] = new #[0]
    fix synth = new Synth { count: 1 }
    var ok: u8 = 0
    trusted {
        fix now = time(nil)
        fix same = time(stamp)
        if now > 0 {
            if same >= now {
                if stamp.[0] == same { ok = 1 }
            }
        }
        qsort(synth, 0, 1, fn compare)
    }
    return ok + synth.count as u8 or 0
}
```

### ffi-112 内側の作業領域の配列をフィールドへ保存する
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 11:9

```suz
extern "sys/uio.h" {
    struct iovec as IoVec {
        iov_base: *void?,
        iov_len: _size_t,
    }
}
fn main() -> u8 {
    var data = IoVec { iov_base: nil, iov_len: 0 }
    arena {
        fix bytes = new #[1 as u8, 2 as u8]
        data = IoVec { iov_base: bytes, iov_len: 2 }
    }
    return 0
}
```

### ffi-113 読み取り専用の配列を*voidのフィールドへ入れる
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[type.expected]` 9:34

```suz
extern "sys/uio.h" {
    struct iovec as IoVec {
        iov_base: *void?,
        iov_len: _size_t,
    }
}
fn main() -> u8 {
    fix bytes = .[1 as u8, 2 as u8]
    fix data = IoVec { iov_base: bytes, iov_len: 2 }
    return 0
}
```

### ffi-114 *const voidにnil許容を付ける
- 主根拠：`[ffi.nil-pointer]`
- 結果：コンパイルエラー `[ffi.nil-pointer]` 1:31

```suz
extern "string.h" { fn strlen(s: *const void?) -> _size_t }
fn main() -> u8 { return 0 }
```

### ffi-115 関数ポインタのフィールドをSuzから呼ぶ
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[fn.value-call]`
- 結果：コンパイルエラー `[fn.value-call]` 8:15

```suz
fnshape Tick(_int) -> void
extern "x.h" {
    struct hooks as Hooks { tick: interrupt fn Tick? }
}
interrupt fn tick(n: _int) -> void { }
fn main() -> u8 {
    fix hooks = Hooks { tick: fn tick }
    trusted { hooks.tick(1) }
    return 0
}
```

### ffi-116 関数ポインタのフィールドへ通常の関数を入れる
- 主根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[interrupt.pass]` 7:31

```suz
fnshape Tick(_int) -> void
extern "x.h" {
    struct hooks as Hooks { tick: interrupt fn Tick? }
}
fn tick(n: _int) -> void { }
fn main() -> u8 {
    fix hooks = Hooks { tick: fn tick }
    return 0
}
```

### ffi-205 interrupt fn型のフィールドの値の束縛と、構造体の全体のコピーを受理する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.struct]`
- 結果：正常終了 8

`interrupt fn` 型の値は、フィールドから読んで束縛できる。その値をフィールドに持つ `extern` 構造体は、全体を束縛・代入でコピーできる。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    fix b = a
    var c = SigVec { sv_handler: nil, sv_mask: 0, sv_flags: 1 }
    c = b
    return ((b.sv_flags as i32 or 0) + (c.sv_flags as i32 or 0)) as u8 or 0
}
```

### ffi-206 束縛したinterrupt fn型の値をフィールドへ渡すと拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.struct]`
- 結果：コンパイルエラー `[interrupt.pass]` 13:34

フィールドへ渡せる値は、`fn 名前` と `nil` だけである。フィールドから読んで束縛した値は、同じ型でも渡せない。主位置は渡した式である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    fix b = SigVec { sv_handler: f, sv_mask: 0, sv_flags: 0 }
    return 0
}
```

### ffi-207 フィールドから読んだinterrupt fn型の値をフィールドへ渡すと拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.struct]`
- 結果：コンパイルエラー `[interrupt.pass]` 12:34

構造体リテラルのフィールドの値に、別の構造体のフィールドから読んだ値は書けない。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix b = SigVec { sv_handler: a.sv_handler, sv_mask: 0, sv_flags: 0 }
    return 0
}
```

### ffi-208 フィールドから読んだinterrupt fn型の値をフィールドへ代入すると拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.struct]`
- 結果：コンパイルエラー `[interrupt.pass]` 13:20

フィールドへの代入の右辺にも、`fn 名前` と `nil` だけを書ける。構造体の全体のコピー（`var b = a`）は受理する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var b = a
    b#sv_handler = a.sv_handler
    return 0
}
```

### ffi-117 Suzの構造体のフィールドにデータポインタを書く
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[ffi.pointer-type]`
- 結果：コンパイルエラー `[ffi.pointer-type]` 1:24

```suz
struct Holder { data: *void? }
fn main() -> u8 { return 0 }
```

### ffi-118 変換した参照を返せない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 4:16

```suz
interrupt fn f(p: *i32?, d: mut i32) -> mut i32 {
    trusted {
        fix v = p as mut i32 or return d
        return v
    }
}
fn main() -> u8 { return 0 }
```

### ffi-119 変換した参照を仮引数の先の構造体へ保存できない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 4:9

```suz
struct Holder { r: mut? i32 }
interrupt fn f(h: mut Holder, p: *i32?) -> void {
    trusted {
        h#r = p as mut i32 or return
    }
}
fn main() -> u8 { return 0 }
```

### ffi-120 変換した配列を返せない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 4:16

```suz
interrupt fn f(p: *i32?, n: _int, d: #[i32]) -> #[i32] {
    trusted {
        fix a = c_array(p, n) as #[i32] or return d
        return a
    }
}
fn main() -> u8 { return 0 }
```

### ffi-121 変換した配列を同じ関数の中で束縛し関数へ渡せる
- 主根拠：`[interrupt.convert]`
- 結果：正常終了

```suz
fn first(a: #[i32]) -> i32 { return a.[0] or 0 }
interrupt fn f(p: *i32?, n: _int) -> i32 {
    trusted {
        fix a = c_array(p, n) as #[i32] or return 0
        var b: #[i32]? = nil
        if n > 0 { b = a }
        return first(a)
    }
}
fn main() -> u8 { return 0 }
```

### ffi-122 データポインタを比較できない
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 3:15

```suz
interrupt fn f(p: *i32?) -> void {
    fix q = p
    fix b = p == q
}
fn main() -> u8 { return 0 }
```

### ffi-123 多段のデータポインタを書けない
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 1:12

```suz
fnshape Sh(**i32) -> void
fn main() -> u8 { return 0 }
```

### ffi-124 データポインタをinterrupt fnとfn Shapeの値へ渡し、nilも渡せる
- 主根拠：`[interrupt.pointer]`
- 結果：正常終了

```suz
fnshape Hook(*i32?) -> void
interrupt fn g(p: *i32?) -> void {
    trusted {
        fix v = p as mut i32 or return
    }
}
interrupt fn f(p: *i32?) -> void { g(p) }
fn call(h: fn Hook) -> void { h(nil) }
fn main() -> u8 {
    f(nil)
    call(fn g)
    return 0
}
```

### ffi-125 変換のorにpanicを書ける
- 主根拠：`[interrupt.convert]`
- 結果：正常終了 101

```suz
interrupt fn f(p: *i32?) -> void {
    trusted {
        fix v = p as mut i32 or panic "null"
    }
}
fn main() -> u8 {
    f(nil)
    return 0
}
```

**標準エラー：**

```text
panic ffi-125.suz:3:33: null
```

### ffi-126 変換のorの値の代替は確保に数えない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[interrupt.effect]`
- 結果：正常終了

```suz
interrupt fn two(a: *f64?, b: *f64?) -> void {
    trusted {
        fix y = b as mut f64 or return
        fix x = a as mut f64 or y
    }
}
fn main() -> u8 { return 0 }
```

### ffi-148 データポインタをnilと比較できない
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[arena.nil]`
- 結果：コンパイルエラー `[interrupt.pointer]` 2:10

```suz
interrupt fn f(p: *i32?) -> i32 {
    if p == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### ffi-149 c_arrayはc_bytesと同じくフィールドの名前にできない
- 主根拠：`[src.keywords]`
- 結果：コンパイルエラー `[struct.field]` 1:13

```suz
struct Sa { c_array: i32 }
fn main() -> u8 { return 0 }
```

### ffi-150 nil許容の参照とC互換のmut Tをポインタ仮引数へそのまま渡す
- 主根拠：`[ffi.nil-pointer]`
- 補助根拠：`[ffi.arena-pointer]`
- 結果：正常終了

```suz
extern "time.h" { fn time(t: *_long?) -> _long }
extern "stdlib.h" { fn arc4random_buf(buffer: *void, length: _size_t) -> void }
fn main() -> u8 {
    fix now: mut? _long = nil
    fix seed: mut _uint = new 0
    trusted {
        fix a = time(now)
        arc4random_buf(seed, 4)
    }
    return 0
}
```

### ffi-151 nil許容の配列をletで確認せずに渡せない
- 主根拠：`[ffi.nil-pointer]`
- 補助根拠：`[ffi.arena-pointer]`
- 結果：コンパイルエラー `[ffi.arena-pointer]` 4:20

```suz
extern "x.h" { fn take(p: *const u8?) -> void }
fn main() -> u8 {
    fix bytes: .[u8]? = nil
    trusted { take(bytes) }
    return 0
}
```

### ffi-152 型付きのポインタのフィールドへ同じ型の参照を入れる
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[ffi.struct]`
- 結果：正常終了

```suz
extern "sys/uio.h" {
    struct iovec as IoVec {
        iov_base: *void?,
        iov_len: _size_t,
    }
}
extern "sys/socket.h" {
    struct msghdr as MsgHdr {
        msg_name: *void?,
        msg_namelen: _uint,
        msg_iov: *IoVec?,
        msg_iovlen: _int,
        msg_control: *void?,
        msg_controllen: _uint,
        msg_flags: _int,
    }
}
fn count(m: MsgHdr) -> _int {
    return m.msg_iovlen
}
fn main() -> u8 {
    fix bytes = new #[1 as u8, 2 as u8]
    fix vector = new IoVec { iov_base: bytes, iov_len: 2 }
    fix message = MsgHdr {
        msg_name: nil,
        msg_namelen: 0,
        msg_iov: vector,
        msg_iovlen: 1,
        msg_control: nil,
        msg_controllen: 0,
        msg_flags: 0,
    }
    if count(message) != 1 { return 1 }
    return 0
}
```

### ffi-153 ポインタのフィールドの先にboolを使えない
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 2:32

```suz
extern "x.h" {
    struct flags as Flags { p: *bool }
}
fn main() -> u8 { return 0 }
```

### ffi-154 *const voidからSuzの構造体のmut Tを作れない
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 4:19

```suz
struct Synth { count: i32 }
interrupt fn f(p: *const void?) -> void {
    trusted {
        fix s = p as mut Synth or return
    }
}
fn main() -> u8 { return 0 }
```

### ffi-155 interrupt fn型のフィールドの値を比較できない
- 主根拠：`[fn.value-compare]`
- 補助根拠：`[interrupt.pass]`
- 結果：コンパイルエラー `[fn.value-compare]` 8:15

```suz
fnshape Tick(_int) -> void
extern "x.h" { struct hk as Hk { tick: interrupt fn Tick? } }
interrupt fn tick(n: _int) -> void { }
interrupt fn tock(n: _int) -> void { }
fn main() -> u8 {
    fix a = Hk { tick: fn tick }
    fix b = Hk { tick: fn tock }
    if a.tick == b.tick { return 2 }
    return 0
}
```

### ffi-156 interrupt fn型の値をテンプレートに埋め込めない
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[fn.value-compare]`
- 結果：コンパイルエラー `[symbol.interpolation]` 8:19

```suz
fnshape Tick(_int) -> void
extern "x.h" { struct hk as Hk { tick: interrupt fn Tick? } }
interrupt fn tick(n: _int) -> void { }
interrupt fn tock(n: _int) -> void { }
fn main() -> u8 {
    fix a = Hk { tick: fn tick }
    fix b = Hk { tick: fn tock }
    log info "${a.tick}"
    return 0
}
```

### ffi-164 ?のないデータポインタもnilと比較できない
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 2:10

```suz
interrupt fn f(q: *i32) -> i32 {
    if q == nil { return 0 }
    return 1
}
fn main() -> u8 { return 0 }
```

### ffi-165 c_arrayの実引数の数を間違える
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:17

```suz
interrupt fn f(p: *i32?) -> i32 {
    trusted {
        fix c = c_array(p) as #[i32] or return 0
        return 1
    }
}
fn main() -> u8 { return 0 }
```

### ffi-166 入れ子の構造体のtextのフィールドへ変換する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[symbol.cast-struct-result]`
- 結果：コンパイルエラー `[interrupt.effect]` 3:1

```suz
struct Inner { name: text }
struct Outer { inner: Inner, n: i32 }
interrupt fn tick(s: text) -> i32 {
    fix o = s as Outer or return 0
    return o.n + (len o.inner.name)
}
fn main() -> u8 {
    return tick("Outer { inner: Inner { name: \"abc\" }, n: 4 }") as u8 or 9
}
```

### ffi-167 入れ子の構造体のsymbolのフィールドへ変換する
- 主根拠：`[interrupt.effect]`
- 補助根拠：`[symbol.cast-struct-result]`
- 結果：コンパイルエラー `[interrupt.effect]` 3:1

```suz
struct Inner { name: symbol }
struct Outer { inner: Inner, n: i32 }
interrupt fn tick(s: text) -> i32 {
    fix o = s as Outer or return 0
    return o.n
}
fn main() -> u8 {
    return tick("Outer { inner: Inner { name: \"abc\" }, n: 4 }") as u8 or 9
}
```

### ffi-168 構造体の前にinterrupt_safeを書く
- 主根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.safe]` 1:2

```suz
@interrupt_safe
struct Pair { x: i32 }
fn main() -> u8 { return 0 }
```

### ffi-169 fnshapeの前にinterrupt_safeを書く
- 主根拠：`[interrupt.safe]`
- 結果：コンパイルエラー `[interrupt.safe]` 1:2

```suz
@interrupt_safe
fnshape Step(i32) -> i32
fn main() -> u8 { return 0 }
```

### ffi-170 間接呼び出しの候補は宣言の順にたどる
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 11:1

```suz
fnshape Step(i32) -> i32
fn b(x: i32) -> i32 {
    log info "b"
    return x
}
fn a(x: i32) -> i32 {
    fix p = new #[x]
    return p.[0]
}
fn run(f: fn Step) -> i32 { return f(1) }
interrupt fn tick(n: _int) -> void {
    fix r = run(fn a)
}
fn main() -> u8 {
    fix q = run(fn b)
    return 0
}
```

### ffi-171 借りた配列をvoidから戻した構造体へ保存する
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 13:9

```suz
fnshape Fill(*void?, *u8?, _int) -> void
extern "esc.h" {
    struct spec as Spec { callback: interrupt fn Fill?, userdata: *void? }
    fn run(s: *const Spec) -> void
    fn scribble() -> void
}
struct Synth { last: #[f32]?, n: i32 }
interrupt fn fill(userdata: *void?, stream: *u8?, length: _int) -> void {
    trusted {
        fix synth = userdata as mut Synth or return
        fix bytes = length as i32 or return
        fix out = c_array(stream, bytes / 4) as #[f32] or return
        synth#last = out
        synth#n = len out as i32 or 0
    }
}
fn main() -> u8 {
    fix synth = new Synth { last: nil, n: 0 }
    trusted {
        fix spec = new Spec { callback: fn fill, userdata: synth }
        run(spec)
        scribble()
    }
    let kept = synth.last {
        for i, x in kept {
            log info "${i} ${x}"
        }
    } else { return 1 }
    return synth.n as u8 or 0
}
```

### ffi-172 interrupt fnの値を配列の要素にする
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[array.type]`
- 結果：コンパイルエラー `[array.type]` 6:20

```suz
fnshape Tick(_int) -> void
extern "x.h" { struct hooks as Hooks { tick: interrupt fn Tick?, data: *void?, ro: *const void? } }
interrupt fn tick(n: _int) -> void { }
fn main() -> u8 {
    fix a = Hooks { tick: fn tick, data: nil, ro: nil }
    fix arr = new #[a.tick, a.tick]
    return 0
}
```

### ffi-173 データポインタを配列の要素にする
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[array.type]`
- 結果：コンパイルエラー `[array.type]` 6:19

```suz
fnshape Tick(_int) -> void
extern "x.h" { struct hooks as Hooks { tick: interrupt fn Tick?, data: *void?, ro: *const void? } }
interrupt fn tick(n: _int) -> void { }
fn main() -> u8 {
    fix a = Hooks { tick: fn tick, data: nil, ro: nil }
    fix ps = new #[a.data]
    return 0
}
```

### ffi-174 データポインタのフィールドを持つ構造体を比較する
- 主根拠：`[interrupt.pointer]`
- 結果：コンパイルエラー `[interrupt.pointer]` 5:10

```suz
extern "h.h" { struct cv as Cv { p: *const void?, q: *void?, r: *_int?, n: _size_t } }
fn main() -> u8 {
    fix a = Cv { p: nil, q: nil, r: nil, n: 0 }
    fix b = a
    if a == b { return 1 }
    return 0
}
```

### ffi-175 読み取り専用のvoidポインタから書き込み可能な配列を作る
- 主根拠：`[interrupt.convert]`
- 結果：コンパイルエラー `[interrupt.convert]` 3:31

```suz
interrupt fn f(p: *const void?) -> i32 {
    trusted {
        fix c = c_array(p, 4) as #[u8] or return 0
        return 1
    }
}
fn main() -> u8 { return 0 }
```

### ffi-180 型引数を持つ関数の中のクロージャも位置の順にたどる
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 11:1

```suz
fnshape Step(i32) -> i32
fn run(f: fn Step, n: i32) -> i32 { return f(n) }
fn gen[T](x: T) -> i32 {
    return run(fn [](n: i32) -> i32 { fix p = new #[1 as i32]
        return n }, 1)
}
fn later() -> i32 {
    return run(fn [](n: i32) -> i32 { log info "later"
        return n }, 1)
}
interrupt fn tick(n: i32) -> i32 { return run(fn [](n: i32) -> i32 { return n }, n) }
fn main() -> u8 { return gen(1) as u8 or 0 }
```

### ffi-196 voidポインタから戻した構造体の参照をフィールドへ持ち出せない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 6:9

```suz
struct Synth { count: i32, pad: i32 }
struct Holder { other: mut? Synth }
interrupt fn link(h: mut Holder, b: *void?) -> void {
    trusted {
        fix s = b as mut Synth or return
        h#other = s
    }
}
fn main() -> u8 {
    fix holder = new Holder { other: nil }
    arena {
        fix inner = new Synth { count: 42, pad: 0 }
        link(holder, inner)
    }
    return 0
}
```

### ffi-197 voidポインタから戻した構造体の参照をヘルパーを通しても持ち出せない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 3:47

```suz
struct Synth { count: i32, pad: i32 }
struct Holder { other: mut? Synth }
fn put(h: mut Holder, s: mut Synth) -> void { h#other = s }
interrupt fn link(a: *void?, b: *void?) -> void {
    trusted {
        fix h = a as mut Holder or return
        fix s = b as mut Synth or return
        put(h, s)
    }
}
fn main() -> u8 { return 0 }
```

### ffi-198 voidポインタから戻した構造体の参照を返せない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 5:16

```suz
struct Synth { count: i32, pad: i32 }
interrupt fn f(p: *void?, d: mut Synth) -> mut Synth {
    trusted {
        fix s = p as mut Synth or return d
        return s
    }
}
fn main() -> u8 { return 0 }
```

### ffi-199 データポインタと関数値の両方を持つ構造体の比較はポインタの規則で報告する
- 主根拠：`[interrupt.pointer]`
- 補助根拠：`[fn.value-compare]`
- 結果：コンパイルエラー `[interrupt.pointer]` 6:10

```suz
fnshape Tick(_int) -> void
extern "h4.h" { struct mx as Mx { q: *void?, tick: interrupt fn Tick? } }
fn main() -> u8 {
    fix a = Mx { q: nil, tick: nil }
    fix b = a
    if a == b { return 1 }
    return 0
}
```

### ffi-200 型引数を持つ関数の値も宣言の順にたどる
- 主根拠：`[interrupt.effect]`
- 結果：コンパイルエラー `[interrupt.effect]` 11:1

```suz
fnshape Step(i32) -> i32
fn run(f: fn Step, n: i32) -> i32 { return f(n) }
fn gen[T](n: T) -> T {
    fix p = new #[1 as i32]
    return n
}
fn later(n: i32) -> i32 {
    log info "later"
    return n
}
interrupt fn tick(n: i32) -> i32 { return run(fn later, n) }
fn main() -> u8 {
    fix a = 0
    return run(fn gen[i32], 1) as u8 or 0
}
```

### ffi-201 戻した構造体のフィールドへ仮引数の参照を保存できない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 5:9

```suz
struct Synth { count: i32, other: mut? Synth }
interrupt fn link(p: *void?, d: mut Synth) -> void {
    trusted {
        fix s = p as mut Synth or return
        s#other = d
    }
}
fn main() -> u8 { return 0 }
```

### ffi-202 戻した構造体のフィールドから読んだ参照は呼び出しの外へ返せない
- 主根拠：`[interrupt.convert]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 6:18

```suz
struct Inner { v: i32 }
struct Synth { count: i32, inner: mut Inner }
interrupt fn get(b: *void?) -> mut Inner {
    trusted {
        fix s = b as mut Synth or panic "x"
        return s.inner
    }
}
fn main() -> u8 { return 0 }
```

### ffi-203 戻した構造体のフィールドの参照は同じ構造体へ保存し、読み書きできる
- 主根拠：`[interrupt.convert]`
- 結果：正常終了

```suz
struct Synth { count: i32, other: mut? Synth }
fn bump(x: mut Synth) -> void { x#count = x.count + 1 }
interrupt fn touch(b: *void?) -> void {
    trusted {
        fix s = b as mut Synth or return
        let o = s.other { o#count = 9 }
        s#other = s.other
        bump(s)
        let o = s.other { bump(o) }
    }
}
fn main() -> u8 { return 0 }
```

### ffi-248 interrupt fn型の値を、局所変数への代入と分岐の結果に使う
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.struct]`
- 結果：正常終了 7

束縛した値とフィールドから読んだ値は、局所変数への代入と、`ifexpr`・`matchexpr`・`expr` ブロックの結果に使える。`fn 名前` と `nil` の腕は、腕の順によらず、ほかの腕の `interrupt fn` 型をとる。渡せないのは、`extern` 関数の仮引数と `extern` 構造体のフィールドだけである。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
interrupt fn on_other(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    fix n: i32 = 1
    var h = f
    h = a.sv_handler
    h = ifexpr n > 0 { f } else { nil }
    fix k = matchexpr n {
        1 => a.sv_handler
        _ => fn on_other
    }
    fix e = expr { k }
    h = e
    fix r = ifexpr n > 0 { fn on_other } else { f }
    fix m = matchexpr n {
        1 => fn on_other
        _ => a.sv_handler
    }
    fix z = ifexpr n > 0 { nil } else { m }
    h = r
    h = z
    fix b = SigVec { sv_handler: fn on_other, sv_mask: 0, sv_flags: 3 }
    return ((a.sv_flags as i32 or 0) + (b.sv_flags as i32 or 0)) as u8 or 0
}
```

### ffi-249 interrupt fn型の局所変数へ、fnshapeと合わないfn 名前を代入する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[ffi.struct]`
- 結果：コンパイルエラー `[interrupt.pass]` 15:9

`interrupt fn` 型が要求される位置は、仮引数とフィールドのほか、局所変数への代入と分岐の腕を含む。`fn 名前` の仮引数と戻り値の型が `fnshape` と一致しなければ、その位置の違反である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
interrupt fn on_wide(n: _long) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = nil
    h = fn on_wide
    return 0
}
```

### ffi-250 interrupt fn型の値を、汎用の関数の実引数にすると拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[generic.inference]`
- 結果：コンパイルエラー `[interrupt.pass]` 13:18

型引数が `interrupt fn` 型になると、Suzの関数の仮引数と戻り値がその型になる。主位置は、その型の値を渡した実引数の先頭である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn pick[T](x: T, y: T) -> T { return y }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix k = pick(a.sv_handler, a.sv_handler)
    return 0
}
```

### ffi-251 汎用の呼び出しで、前の実引数の型の違反を先に報告する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[diagnostic.selection]`、`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 13:17

型引数が `interrupt fn` 型になる呼び出しの違反は、実引数の型の検査の後に判定する。前の実引数の型の違反は、同じ本体の段階で主位置が先なので、そちらを報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn duo[T](x: i32, y: T) -> i32 { return 1 }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix k = duo(true, a.sv_handler)
    return 0
}
```

### ffi-252 interrupt fn型の値を捕らえるクロージャを拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[closure.capture-list]`
- 結果：コンパイルエラー `[interrupt.pass]` 15:21

クロージャが捕らえた値は、Suzの側の環境に保持する。`interrupt fn` 型の値は捕らえられない。主位置は捕らえた名前である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fnshape Ex2() -> i32
fn run(g: fn Ex2) -> i32 { return g() }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    fix r = run(fn [f]() -> i32 {
        fix z = f
        return 3
    })
    return r as u8 or 0
}
```

### ffi-253 spawnの本体が外のinterrupt fn型のvarに書くと拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[parallel.share]`、`[parallel.write]`
- 結果：コンパイルエラー `[interrupt.pass]` 16:13

`spawn` の本体から外側の `interrupt fn` 型の束縛を使うことは、読むことも書くことも、その束縛への参照を子の環境に持つので拒否する。主位置は、本体の中で最初にその名前を書いた位置（ここでは代入の左辺の `h`）である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = a.sv_handler
    parallel {
        spawn {
            h = nil
            fix z = h
        }
    }
    return 0
}
```

### ffi-254 spawnの本体のinterrupt fn型の束縛の使用は、位置の順に報告する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[diagnostic.selection]`、`[parallel.share]`
- 結果：コンパイルエラー `[interrupt.pass]` 16:21

同じ本体で複数の `interrupt fn` 型の束縛を使う場合は、名前の順ではなく、主位置が先のものを報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix gs = a.sv_handler
    fix f = a.sv_handler
    parallel {
        spawn {
            fix y = gs
            fix x = f
        }
    }
    return 0
}
```

### ffi-255 parallel forの本体から外のinterrupt fn型の束縛を読むと拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[parallel.for]`
- 結果：コンパイルエラー `[interrupt.pass]` 15:17

`parallel for` の本体も、`spawn` の本体と同じく、外側の `interrupt fn` 型の束縛を使えない。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn work(xs: #[i32]) -> void {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    parallel for i, x in xs {
        xs#[i] = x
        fix z = f
    }
}
fn main() -> u8 {
    return 0
}
```

### ffi-256 別のspawnの書き込みより、先のspawnのinterrupt fn型の束縛の使用を報告する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[parallel.write]`、`[diagnostic.selection]`
- 結果：コンパイルエラー `[interrupt.pass]` 16:21

1 つ目の `spawn` が読む `h` を、2 つ目の `spawn` が書く。[parallel.write] の主位置（2 つ目の `h`）より前にある、1 つ目の `h` の [interrupt.pass] を報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = a.sv_handler
    parallel {
        spawn {
            fix z = h
        }
        spawn {
            h = nil
        }
    }
    return 0
}
```

### ffi-257 interrupt fn型のvarを参照で捕らえるクロージャを拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[closure.capture-list]`
- 結果：コンパイルエラー `[interrupt.pass]` 17:25

参照のキャプチャー（`fn [var h]`）も、束縛への参照をクロージャの環境に持つので拒否する。主位置は `var` ではなく、捕らえた名前である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
interrupt fn on_other(n: _int) -> void { }
fnshape Ex2() -> i32
fn run(g: fn Ex2) -> i32 { return g() }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = a.sv_handler
    fix r = run(fn [var h]() -> i32 {
        h = fn on_other
        return 3
    })
    return r as u8 or 0
}
```

### ffi-258 spawnの本体のinterrupt fn型の使用を、後の段の共有入力の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[interrupt.pass]`、`[parallel.share]`
- 結果：コンパイルエラー `[interrupt.pass]` 15:25

[parallel.selection] の順では、子ごとの `interrupt fn` 型の束縛の使用（1 段目）を、共有入力（3 段目）より先に判定する。1 つ目の `spawn` の `pm` の [parallel.share] は位置が前でも、2 つ目の `spawn` の `f` の [interrupt.pass] を報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn t(pm: .[mut i32]) -> i32 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    parallel {
        spawn { fix z = pm }
        spawn { fix y = f }
    }
    return 0
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-259 spawnの本体のinterrupt fn型の使用を、前のspawnの本体の型の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[interrupt.pass]`、`[type.expected]`
- 結果：コンパイルエラー `[interrupt.pass]` 15:25

子の本体の検査（3 段目）は、すべての子の 1 段目の判定の後に行う。1 つ目の `spawn` の本体の [type.expected] は位置が前でも、2 つ目の `spawn` の [interrupt.pass] を報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    parallel {
        spawn { fix z: i32 = true }
        spawn { fix y = f }
    }
    return 0
}
```

### ffi-260 parallel forの本体でinterrupt fn型の外のvarに代入すると、同じ位置のparallel.for-writeより先に報告する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[parallel.for-write]`、`[parallel.selection]`
- 結果：コンパイルエラー `[interrupt.pass]` 15:9

`parallel for` の本体の `h = nil` は、外の `var` への代入（[parallel.for-write]）でもあり、主位置が同じである。[parallel.selection] の順で、`interrupt fn` 型の束縛の使用を外の `var` への代入より先に判定するので、[interrupt.pass] を報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn t(xs: #[i32]) -> void {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = a.sv_handler
    parallel for x in xs {
        h = nil
    }
}
fn main() -> u8 {
    fix xs = new #[1, 2, 3]
    t(xs)
    return 0
}
```

### ffi-261 parallel forのinterrupt fn型の束縛の使用を、前の行の外のvarへの代入より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[interrupt.pass]`、`[parallel.for-write]`
- 結果：コンパイルエラー `[interrupt.pass]` 18:9

[parallel.selection] の順では、`interrupt fn` 型の束縛の使用を、外の `var` への代入（[parallel.for-write]）より先に判定する。前の行の `k = 1` より、後ろの行の `h = nil` の [interrupt.pass] を報告する。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn t(xs: #[i32]) -> void {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = a.sv_handler
    var k: i32 = 0
    k = 2
    parallel for x in xs {
        k = 1
        h = nil
    }
}
fn main() -> u8 {
    fix xs = new #[1, 2, 3]
    t(xs)
    return 0
}
```

### ffi-262 spawnの本体のクロージャがinterrupt fn型のvarを参照で捕らえると、名前の位置で拒否する
- 主根拠：`[interrupt.pass]`
- 補助根拠：`[closure.capture-list]`
- 結果：コンパイルエラー `[interrupt.pass]` 17:37

`spawn` の本体の中のクロージャの捕捉も、本体からの使用である。主位置は `var` ではなく、捕らえた名前である。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fnshape Ex2() -> i32
fn run(g: fn Ex2) -> i32 { return g() }
fn main() -> u8 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    var h = a.sv_handler
    h = a.sv_handler
    parallel {
        spawn { fix r = run(fn [var h]() -> i32 { return 1 }) }
    }
    return 0
}
```

### ffi-263 後のspawnの脱出を、前のspawnの共有入力の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.escape]`、`[parallel.share]`、`[interrupt.pass]`
- 結果：コンパイルエラー `[parallel.escape]` 16:13

本体の `return`（[parallel.escape]）は子ごとの 1 段目で判定し、共有入力（3 段目）より先に報告する。位置が前の、1 つ目の `spawn` の [parallel.share] は報告しない。

```suz
fnshape Handler(_int) -> void
extern "signal.h" {
    struct sigvec as SigVec {
        sv_handler: interrupt fn Handler?,
        sv_mask: _int,
        sv_flags: _int,
    }
}
interrupt fn on_signal(n: _int) -> void { }
fn t(pm: .[mut i32]) -> i32 {
    fix a = SigVec { sv_handler: fn on_signal, sv_mask: 0, sv_flags: 4 }
    fix f = a.sv_handler
    parallel {
        spawn { fix z = pm }
        spawn { fix y = f
            return 1 }
    }
    return 0
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-264 後のspawnの脱出を、前のspawnの本体の型の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.escape]`、`[type.expected]`
- 結果：コンパイルエラー `[parallel.escape]` 4:17

子の本体の検査は、すべての子の本体の `return` を判定した後に行う。位置が前の [type.expected] は報告しない。

```suz
fn main() -> u8 {
    parallel {
        spawn { fix z: i32 = true }
        spawn { return 1 }
    }
    return 0
}
```

### ffi-265 parallel forの脱出を、前の行の共有入力の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.for-escape]`、`[parallel.share]`
- 結果：コンパイルエラー `[parallel.for-escape]` 5:9

`parallel for` でも、本体の `return`（[parallel.for-escape]）を共有入力より先に判定する。

```suz
fn t(pm: .[mut i32]) -> i32 {
    fix xs = new #[1, 2, 3]
    parallel for i, x in xs {
        fix z = pm
        return 1
    }
    return 0
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-266 parallel forの外のvarへの代入を、前の行の重なりの違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.for-write]`、`[parallel.for-disjoint]`
- 結果：コンパイルエラー `[parallel.for-write]` 8:13

外の `var` への代入（[parallel.for-write]）は本体の検査の前に判定し、重なり（[parallel.for-disjoint]）は本体の検査の後に判定する。位置が前の [parallel.for-disjoint] は報告しない。

```suz
fn main() -> u8 {
    var k: i32 = 0
    arena {
        fix xs = new #[1, 2, 3]
        fix a2 = xs
        parallel for x in xs {
            fix y = a2.[0] or 0
            k = 1
        }
    }
    k = 2
    return 0
}
```

### ffi-267 同じ行の脱出を、前の列の共有入力の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.escape]`、`[parallel.share]`
- 結果：コンパイルエラー `[parallel.escape]` 3:34

本体の `return` は、共有入力より先に判定する。同じ行の前の列の [parallel.share] は報告しない。

```suz
fn t(pm: .[mut i32]) -> i32 {
    parallel {
        spawn { if pm.[0] == 0 { return 1 } }
    }
    return 0
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-268 parallel forの本体の検査で見つかるbreakより、共有入力の違反を先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.share]`、`[parallel.for-escape]`
- 結果：コンパイルエラー `[parallel.share]` 4:35

`parallel for` 自身を抜ける `break` の [parallel.for-escape] は、本体の検査の中で見つかる。共有入力（6 段目）は本体の検査（7 段目）より先に判定するので、[parallel.share] を報告する。

```suz
fn t(pm: .[mut i32]) -> i32 {
    arena {
        fix xs = new #[1, 2, 3]
        parallel for x in xs { if pm.[0] == 0 { break } }
    }
    return 0
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-269 親の実体の書き換えを、前の列の共有入力の違反より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.write]`、`[parallel.share]`
- 結果：コンパイルエラー `[parallel.write]` 5:45

親の実体の書き換え（[parallel.write]）は子ごとの 1 段目で判定し、共有入力（3 段目）より先に報告する。同じ行の前の列の [parallel.share] は報告しない。

```suz
fn t(pm: .[mut i32]) -> i32 {
    arena {
        fix ws = new #[1, 2, 3]
        parallel {
            spawn { if pm.[0] == 0 { ws#[0] = 1 } }
        }
    }
    return 0
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-270 位置が前の共有入力の違反より、検査の順が先の子どうしの衝突を報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.write]`、`[parallel.share]`、`[diagnostic.selection]`
- 結果：コンパイルエラー `[parallel.write]` 6:25

1 つ目の `spawn` が読む書き換え可能な配列の参照 `pm` は [parallel.share] に当たり、位置は前である。しかし、[parallel.selection] の順では、子どうしの読み書きの衝突（2 段目）を共有入力（3 段目）より先に判定する。2 つ目の `spawn` が書く `k` を 3 つ目の `spawn` が読む [parallel.write] を報告する。

```suz
fn t(pm: .[mut i32]) -> i32 {
    var k: i32 = 0
    parallel {
        spawn { fix z = pm }
        spawn { k = 1 }
        spawn { fix y = k }
    }
    return k
}
fn main() -> u8 {
    var xs = new #[1, 2, 3]
    return t(.[xs]) as u8 or 0
}
```

### ffi-271 parallel forの対象がtextなら、本体の脱出より先に対象の形を報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.for]`、`[parallel.for-escape]`
- 結果：コンパイルエラー `[parallel.for]` 2:14

[parallel.selection] の `parallel for` の並びでは、対象の形（[parallel.for]）を 0 で判定する。対象の式の型が決まり、配列でない（`text`）ので、1 の本体の `return`（[parallel.for-escape]）より先に報告する。範囲の形と、nil を許す配列も同じ結果である。

```suz
fn f(s: text, n: #[i32]?) -> i32 {
    parallel for c in s {
        return 1
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-272 spawnの外のtextへの追記は、後の子の脱出より先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[text.append-arena]`、`[parallel.escape]`
- 結果：コンパイルエラー `[text.append-arena]` 5:20

[parallel.selection] の `parallel` の並びでは、子ごとに 1.1〜1.3 を判定する。外の `text` への追記（[text.append-arena]）は 1.2 で判定するので、1 つ目の子の追記を、2 つ目の子の `return`（[parallel.escape]）より先に報告する。

```suz
fn f() -> u8 {
    var tx = "a"
    tx = "b"
    parallel {
        spawn { tx <- "c" }
        spawn { return 0 }
    }
    return 0
}
fn main() -> u8 { return f() }
```

### ffi-273 parallel forの本体の値の仮引数への代入は、前の行の型の違反より先に報告しない
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.for-write]`、`[fn.parameter]`、`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 6:22

[parallel.for-write] は、外で宣言した `var` への代入だけを対象にする。値の仮引数 `n` への代入は [fn.parameter] の違反で、[parallel.selection] の 7 の本体の検査で見つかる。本体の検査は主位置の順なので、前の行の `true` の [type.expected] を報告する。

```suz
struct Pt { pitch: i32 }
fn t(pp: Pt, n: i32) -> i32 {
    fix xs = new #[1, 2, 3]
    fix u = Pt { pitch: 0 }
    parallel for x in xs {
        fix b: i32 = true
        n = x
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-274 parallel forの対象の呼び出しの実引数に違反があれば、対象の形より本体の脱出を先に報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[parallel.for]`、`[parallel.for-escape]`、`[type.expected]`
- 結果：コンパイルエラー `[parallel.for-escape]` 4:9

[parallel.selection] の `parallel for` の 0 の段は、対象の式の検査に違反がない形だけを判定する。`g(true)` は実引数に違反があるので、`g` が `text` を返しても 0 の段では判定しない。1 の段の `return` を報告する。

```suz
fn g(v: i32) -> text { return "a" }
fn f() -> i32 {
    parallel for c in g(true) {
        return 1
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-275 spawnの中の束縛を通した外のtextへの追記は、本体の検査で見つかる
- 主根拠：`[parallel.selection]`
- 補助根拠：`[text.append-arena]`、`[parallel.escape]`
- 結果：コンパイルエラー `[parallel.escape]` 9:17

[parallel.selection] の `parallel` の 1.2 は、外で宣言した `text` の束縛への追記を判定する。中で宣言した `l` を通した追記は 1.2 では判定せず、3.2 の本体の検査で見つかる。そのため、2 つ目の子の 1.1 の `return` を先に報告する。

```suz
fn f() -> u8 {
    var tx = "a"
    tx = "b"
    parallel {
        spawn {
            var l = tx
            l <- "c"
        }
        spawn { return 0 }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-276 parallel forの中のクロージャが値で捕捉した外のvarへの代入は、closure.capture-valueを報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[closure.capture-value]`、`[parallel.for-write]`
- 結果：コンパイルエラー `[closure.capture-value]` 8:13

クロージャが値で捕捉した `w` は、クロージャの中では外の `var` ではなく、クロージャが保持する値である。`w = 1` は外の束縛への代入ではないので、[parallel.selection] の `parallel for` の 5 では判定せず、7 の本体の検査で [closure.capture-value] になる。

```suz
fnshape Gen() -> i32
fn ap(f: fn Gen) -> i32 { return f() }
fn t() -> i32 {
    fix xs = new #[1, 2, 3]
    var w = 0
    parallel for x in xs {
        fix r = ap(fn [w]() -> i32 {
            w = 1
            return w
        })
    }
    return w
}
fn main() -> u8 { return 0 }
```

### ffi-277 spawnの中のクロージャが値で捕捉したtextへの追記は、後の子の脱出より先に報告しない
- 主根拠：`[parallel.selection]`
- 補助根拠：`[closure.capture-value]`、`[text.append-arena]`、`[parallel.escape]`
- 結果：コンパイルエラー `[parallel.escape]` 13:13

クロージャが値で捕捉した `tx` は、クロージャの中では外の `text` の束縛ではない。`tx <- "c"` は [parallel.selection] の `parallel` の 1.2 では判定せず、3.2 の本体の検査で [closure.capture-value] になる。そのため、2 つ目の子の 1.1 の `return` を先に報告する。

```suz
fnshape Gen() -> i32
fn ap(f: fn Gen) -> i32 { return f() }
fn t() -> i32 {
    var tx = "a"
    parallel {
        spawn {
            fix r = ap(fn [tx]() -> i32 {
                tx <- "c"
                return 0
            })
        }
        spawn {
            return 0
        }
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### ffi-278 parallel forの中のクロージャが宣言した外と同じ名前のvarへの代入を受理する
- 主根拠：`[parallel.for-write]`
- 補助根拠：`[parallel.selection]`
- 結果：正常終了 7

クロージャの中で外の束縛を指すのは、参照キャプチャーした名前だけである。クロージャの本体で宣言した `var w` は、外の `var w` と同じ名前でもクロージャの束縛なので、`w = 1` は [parallel.for-write] の対象ではない。

```suz
fnshape Gen() -> i32
fn ap(f: fn Gen) -> i32 { return f() }
fn t() -> i32 {
    fix xs = new #[1, 2, 3]
    var w: i32 = 5
    parallel for x in xs {
        fix r = ap(fn [x]() -> i32 {
            var w: i32 = 0
            w = 1
            return w + x
        })
    }
    w = 7
    return w
}
fn main() -> u8 {
    if t() == 7 {
        return 7
    }
    return 1
}
```

### ffi-279 parallel forの中のクロージャの仮引数への代入は、fn.parameterを報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[fn.parameter]`、`[parallel.for-write]`
- 結果：コンパイルエラー `[fn.parameter]` 9:13

クロージャの仮引数 `w` は、外の `var w` と同じ名前でもクロージャの束縛である。`w = 1` は外の束縛への代入ではないので、[parallel.selection] の `parallel for` の 5 では判定せず、7 の本体の検査で [fn.parameter] になる。

```suz
fnshape Gen(i32) -> i32
fn ap(f: fn Gen) -> i32 { return f(0) }
fn t() -> i32 {
    fix xs = new #[1, 2, 3]
    var w = 5
    parallel for x in xs {
        fix r = ap(fn [x](w: i32) -> i32 {
            fix q = 0
            w = 1
            return w + x
        })
    }
    w = 1
    return w
}
fn main() -> u8 { return 0 }
```

### ffi-280 parallel forの中のクロージャの参照キャプチャーは、捕捉の位置でparallel.for-writeを報告する
- 主根拠：`[parallel.for-write]`
- 補助根拠：`[parallel.selection]`、`[parallel.write]`
- 結果：コンパイルエラー `[parallel.for-write]` 7:28

クロージャの参照キャプチャー `var w` は、[parallel.write] と同じく外の `var` の書き換えとして数え、主位置は捕捉の名前の位置である。クロージャの中の代入 `w = 1`（9:13）より前になる。

```suz
fnshape Gen() -> i32
fn ap(f: fn Gen) -> i32 { return f() }
fn t() -> i32 {
    fix xs = new #[1, 2, 3]
    var w = 0
    parallel for x in xs {
        fix r = ap(fn [var w]() -> i32 {
            fix q = 0
            w = 1
            return 0
        })
    }
    return 0
}
fn main() -> u8 { return 0 }
```
