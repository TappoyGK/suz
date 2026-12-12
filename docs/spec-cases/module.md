# モジュール

[目次と書式](../spec-cases.md)

モジュールの例は、エントリの `.suz` のほかに、``**ファイル `パス`：**`` のラベルで、同じモジュールの `.sif` とほかのモジュールのファイルを置く。パスは、例のディレクトリ（ビルドの起点）からの相対パスである。

### module-001 モジュールの公開宣言を修飾名で使う
- 主根拠：`[module.files]`
- 補助根拠：`[module.qualified]`、`[module.sif-items]`
- 結果：正常終了 42

`use lib` は、起点のディレクトリの `lib.sif` と `lib.suz` からなるモジュールを指す。

```suz
use lib

fn main() -> u8 {
    fix c = lib.Counter { value: lib.START }
    return lib.bump(c).value as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Counter {
    value: i32,
}
fix START: i32 = 40
fn bump(c: Counter) -> Counter
```

**ファイル `lib.suz`：**

```suz
impl fn bump(c: Counter) -> Counter {
    return Counter { value: c.value + 2 }
}
```

### module-002 サブディレクトリのモジュールを使う
- 主根拠：`[module.files]`
- 補助根拠：`[module.name]`
- 結果：正常終了 7

`use audio/synth` は、`audio/synth.sif` と `audio/synth.suz` を指し、参照名はパスの末尾の `synth` になる。

```suz
use audio/synth

fn main() -> u8 {
    return synth.level()
}
```

**ファイル `audio/synth.sif`：**

```suz
fn level() -> u8
```

**ファイル `audio/synth.suz`：**

```suz
impl fn level() -> u8 {
    return 7
}
```

### module-003 ファイルのないモジュールを拒否する
- 主根拠：`[module.files]`
- 結果：コンパイルエラー `[module.files]` 1:5

`use` のパスに当たる `.sif` と `.suz` のどちらもないことはコンパイルエラーとなる。

```suz
use missing

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix X: i32 = 1
```

### module-004 閉じていない宣言で終わるsifを拒否する
- 主根拠：`[module.files]`
- 補助根拠：`[syntax.grammar]`
- 結果：コンパイルエラー `[syntax.grammar]` lib.sif:2:12

`.sif` と `.suz` は別のファイルであり、ファイルの中で宣言が閉じていなければならない。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
struct Pair {
    a: i32,
```

### module-005 suz・std以外の接頭辞を拒否する
- 主根拠：`[module.namespaces]`
- 結果：コンパイルエラー `[module.namespaces]` 1:5

`use` のパスの接頭辞は `suz:` と `std:` に限る。

```suz
use web:http

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix X: i32 = 1
```

### module-036 コンパイラの持たない接頭辞付きのモジュールを拒否する
- 主根拠：`[module.namespaces]`
- 結果：コンパイルエラー `[module.namespaces]` 1:5

接頭辞を付けたパスは、コンパイラの持つモジュールだけを指す。同じ綴りのプロジェクトのファイルからは探さない。

```suz
use std:my_app/config

fn main() -> u8 {
    return 0
}
```

**ファイル `std/my_app/config.sif`：**

```suz
fix LIMIT: i32 = 8
```

### module-006 キーワードになる参照名を拒否する
- 主根拠：`[module.name]`
- 結果：コンパイルエラー `[module.name]` 1:10

`as` を省いた参照名はパスの末尾であり、それがキーワードになる場合はコンパイルエラーとなる。

```suz
use util/log

fn main() -> u8 {
    return 0
}
```

**ファイル `util/log.sif`：**

```suz
fn level() -> u8
```

**ファイル `util/log.suz`：**

```suz
impl fn level() -> u8 {
    return 1
}
```

### module-007 キーワードと同じ綴りのパスにasで別名を付ける
- 主根拠：`[module.name]`
- 補助根拠：`[module.use-syntax]`
- 結果：正常終了 3

パスの部分にはキーワードと同じ綴りも書ける。参照名は `as` で付けた別名になる。

```suz
use util/log as logging

fn main() -> u8 {
    return logging.level()
}
```

**ファイル `util/log.sif`：**

```suz
fn level() -> u8
```

**ファイル `util/log.suz`：**

```suz
impl fn level() -> u8 {
    return 3
}
```

### module-008 エントリのsifの宣言をエントリのsuzで定義する
- 主根拠：`[module.entry]`
- 補助根拠：`[module.impl-fn]`
- 結果：正常終了 42

エントリと同じディレクトリの、拡張子だけが違う `.sif` は、エントリのモジュールの公開宣言となる。

```suz
impl fn twice(n: i32) -> i32 {
    return n * 2
}

fn main() -> u8 {
    return twice(21) as u8 or 0
}
```

**ファイル `module-008.sif`：**

```suz
fn twice(n: i32) -> i32
```

### module-009 エントリ以外のモジュールのmainを拒否する
- 主根拠：`[module.entry]`
- 結果：コンパイルエラー `[module.entry]` lib.suz:1:4

`fn main` は、エントリのモジュールの `.suz` にだけ宣言できる。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix X: i32 = 1
```

**ファイル `lib.suz`：**

```suz
fn main() -> u8 {
    return 1
}
```

### module-010 sifのトップレベルのvarを拒否する
- 主根拠：`[module.sif-items]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif:1:1

`.sif` には、トップレベルの `var` を書けない。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
var count: i32 = 0
```

### module-011 sifの関数の本体を拒否する
- 主根拠：`[module.sif-items]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif:1:16

`.sif` の関数の宣言は、仮引数リストと戻り値型までで終える。

```suz
use lib

fn main() -> u8 {
    return lib.one()
}
```

**ファイル `lib.sif`：**

```suz
fn one() -> u8 {
    return 1
}
```

### module-012 sifのfixからsuzだけの宣言を参照することを拒否する
- 主根拠：`[module.sif-items]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif:1:18

`.sif` の `fix` の初期値が参照できるのは、同じモジュールの `.sif` の宣言と、`use` したモジュールの公開宣言に限る。

```suz
use lib

fn main() -> u8 {
    return lib.LIMIT as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fix LIMIT: i32 = BASE * 2
```

**ファイル `lib.suz`：**

```suz
fix BASE: i32 = 4
```

### module-013 suzの非公開の宣言をimpl fnから使う
- 主根拠：`[module.suz-items]`
- 結果：正常終了 24

`.sif` に宣言していない `.suz` の宣言は、そのモジュールの中だけで使う非公開の宣言となる。

```suz
use lib

fn main() -> u8 {
    return lib.area(3, 4) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn area(w: i32, h: i32) -> i32
```

**ファイル `lib.suz`：**

```suz
fix SCALE: i32 = 2

fn scaled(n: i32) -> i32 {
    return n * SCALE
}

impl fn area(w: i32, h: i32) -> i32 {
    return scaled(w * h)
}
```

### module-014 sifの名前をsuzで宣言し直すことを拒否する
- 主根拠：`[module.suz-items]`
- 補助根拠：`[decl.duplicate]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.suz:1:5

`.sif` に宣言した名前を `.suz` で宣言し直すことは、[decl.duplicate] のコンパイルエラーとなる。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix LIMIT: i32 = 1
```

**ファイル `lib.suz`：**

```suz
fix LIMIT: i32 = 2
```

### module-015 use の参照名が違っても同じ型の宣言と定義は一致する
- 主根拠：`[module.impl-fn]`
- 補助根拠：`[module.qualified]`
- 結果：正常終了 10

宣言と定義の型の一致は、名前を解決した後の型の同一性で判定する。

```suz
use shape

fn main() -> u8 {
    return shape.area(shape.Box { w: 2, h: 5 }) as u8 or 0
}
```

**ファイル `geo.sif`：**

```suz
struct Rect {
    w: i32,
    h: i32,
}
```

**ファイル `shape.sif`：**

```suz
use geo as a

struct Box {
    w: i32,
    h: i32,
}
fn area(x: Box) -> i32
fn rect_area(r: a.Rect) -> i32
```

**ファイル `shape.suz`：**

```suz
use geo as b

impl fn area(x: Box) -> i32 {
    return x.w * x.h
}

impl fn rect_area(r: b.Rect) -> i32 {
    return r.w * r.h
}
```

### module-016 宣言と型の違う定義を拒否する
- 主根拠：`[module.impl-fn]`
- 結果：コンパイルエラー `[module.impl-fn]` lib.suz:1:9

定義の仮引数の型は、宣言と一致しなければならない。主位置は定義の名前となる。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fn half(n: i32) -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn half(n: i64) -> i32 {
    return 0
}
```

### module-017 定義のない宣言を拒否する
- 主根拠：`[module.impl-fn]`
- 結果：コンパイルエラー `[module.impl-fn]` lib.sif:1:4

`.sif` に宣言した関数には、同じモジュールの `.suz` に `impl fn` の定義が要る。主位置は宣言の名前となる。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fn half(n: i32) -> i32
```

**ファイル `lib.suz`：**

```suz
fix UNUSED: i32 = 0
```

### module-018 宣言の契約を定義に適用する
- 主根拠：`[module.impl-fn]`
- 補助根拠：`[contract.expects]`
- 結果：コンパイルエラー `[contract.expects]` 4:12

`.sif` の宣言に書いた `@expects` は定義に適用し、呼び出し側で証明する。

```suz
use lib

fn main() -> u8 {
    return lib.half(0) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
@expects(n > 0)
fn half(n: i32) -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn half(n: i32) -> i32 {
    return n / 2
}
```

### module-019 宣言の後のuseを拒否する
- 主根拠：`[module.use-syntax]`
- 結果：コンパイルエラー `[module.use-syntax]` 2:1

`use` は、ファイルのすべての宣言より前に書く。

```suz
fix A: i32 = 1
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix X: i32 = 1
```

### module-020 sifのuseをsuzに引き継がない
- 主根拠：`[module.use-scope]`
- 結果：コンパイルエラー `[decl.local-scope]` lib.suz:2:12

`use` は、それを書いたファイルにだけ効く。`lib.sif` の `use geo` は `lib.suz` に引き継がない。

```suz
use lib

fn main() -> u8 {
    return lib.width() as u8 or 0
}
```

**ファイル `geo.sif`：**

```suz
fix W: i32 = 3
```

**ファイル `lib.sif`：**

```suz
use geo

fix COPY: i32 = geo.W
fn width() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn width() -> i32 {
    return geo.W
}
```

### module-021 同じモジュールの2回目のuseを拒否する
- 主根拠：`[module.use-unique]`
- 結果：コンパイルエラー `[module.use-unique]` 2:5

別名が違っても、同じモジュールを2回 `use` することはコンパイルエラーとなる。

```suz
use lib
use lib as other

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix X: i32 = 1
```

### module-022 局所変数と同じ参照名を拒否する
- 主根拠：`[module.use-unique]`
- 結果：コンパイルエラー `[module.use-unique]` 1:5

参照名が、そのファイルの関数の中の局所変数と同じ名前であることはコンパイルエラーとなる。主位置は参照名となる。

```suz
use lib

fn main() -> u8 {
    fix lib = 1
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix X: i32 = 1
```

### module-023 sif同士のuseの循環を拒否する
- 主根拠：`[module.use-cycle]`
- 結果：コンパイルエラー `[module.use-cycle]` alpha.sif:1:5

`.sif` ファイル同士の `use` の循環はコンパイルエラーとなる。

```suz
use alpha

fn main() -> u8 {
    return 0
}
```

**ファイル `alpha.sif`：**

```suz
use beta

fix A: i32 = 1
```

**ファイル `beta.sif`：**

```suz
use alpha

fix B: i32 = 2
```

### module-024 suzからのuseを含む循環を認める
- 主根拠：`[module.use-cycle]`
- 補助根拠：`[module.qualified]`
- 結果：正常終了 13

`.suz` からの `use` を含む循環は認める。

```suz
use ping

fn main() -> u8 {
    return ping.start(3) as u8 or 0
}
```

**ファイル `ping.sif`：**

```suz
fn start(n: i32) -> i32
```

**ファイル `ping.suz`：**

```suz
use pong

impl fn start(n: i32) -> i32 {
    if n == 0 {
        return 10
    }
    return pong.back(n - 1) + 1
}
```

**ファイル `pong.sif`：**

```suz
fn back(n: i32) -> i32
```

**ファイル `pong.suz`：**

```suz
use ping

impl fn back(n: i32) -> i32 {
    return ping.start(n)
}
```

### module-025 非公開の宣言の修飾名を拒否する
- 主根拠：`[module.qualified]`
- 結果：コンパイルエラー `[module.qualified]` 4:16

修飾名で参照できるのは、そのモジュールの `.sif` の宣言だけである。主位置は `.` の後の名前となる。

```suz
use lib

fn main() -> u8 {
    return lib.HIDDEN as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fix SHOWN: i32 = 1
```

**ファイル `lib.suz`：**

```suz
fix HIDDEN: i32 = 2
```

### module-026 型・列挙子・関数値・汎用の構造体を修飾名で書く
- 主根拠：`[module.qualified]`
- 補助根拠：`[generic.struct]`、`[fn.value-from-name]`
- 結果：正常終了 16

修飾名は、宣言の名前を書ける位置に書ける。

```suz
use kit

fn main() -> u8 {
    fix op: static fn kit.Op = fn kit.twice
    fix b = kit.Box[i32] { v: op(3) }
    var n: i32 = b.v
    for w in kit.Wave {
        if w == kit.Wave.Saw {
            n += 10
        }
    }
    return n as u8 or 0
}
```

**ファイル `kit.sif`：**

```suz
enum Wave: u8 {
    Sine,
    Saw,
}
fnshape Op(i32) -> i32
struct Box[T] {
    v: T,
}
fn twice(x: i32) -> i32
```

**ファイル `kit.suz`：**

```suz
impl fn twice(x: i32) -> i32 {
    return x * 2
}
```

### module-027 修飾のない名前でほかのモジュールの宣言を参照できない
- 主根拠：`[module.qualified]`
- 補助根拠：`[decl.local-scope]`
- 結果：コンパイルエラー `[decl.local-scope]` 4:12

修飾のない名前は、そのファイルのモジュールの宣言と組み込みの名前だけを指す。

```suz
use lib

fn main() -> u8 {
    return SHOWN as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fix SHOWN: i32 = 1
```

### module-028 汎用関数の非依存名を宣言したモジュールで解決する
- 主根拠：`[module.whole-check]`
- 補助根拠：`[generic.lookup]`
- 結果：正常終了 1

型引数を持つ関数の本体の、型引数に依存しない名前は、その関数を宣言したモジュールで解決する。エントリの同じ名前の `offset` は使わない。

```suz
use lib

fn offset() -> i32 {
    return 100
}

fn main() -> u8 {
    return lib.pick[i32](5) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn pick[T](value: T) -> i32
```

**ファイル `lib.suz`：**

```suz
fn offset() -> i32 {
    return 1
}

impl fn pick[T](value: T) -> i32 {
    return offset()
}
```

### module-029 モジュールをまたぐ定数式
- 主根拠：`[module.whole-check]`
- 補助根拠：`[const.expression]`
- 結果：正常終了 21

ほかのモジュールの公開の `fix` は、定数式に書ける。

```suz
use lib

fix TOTAL: i32 = lib.BASE * 3

fn main() -> u8 {
    return TOTAL as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fix BASE: i32 = 7
```

### module-030 symbolからほかのモジュールの構造体へ変換する
- 主根拠：`[module.cast-struct-name]`
- 補助根拠：`[symbol.cast-struct-result]`
- 結果：正常終了 9

入力の文字列に書く型名と列挙子は、参照名を付けない宣言の名前とする。

```suz
use fx

fn main() -> u8 {
    fix v = "Voice { pitch: 9, wave: Wave.Saw }" as fx.Voice or fx.Voice { pitch: 0, wave: fx.Wave.Sine }
    return v.pitch as u8 or 0
}
```

**ファイル `fx.sif`：**

```suz
enum Wave: u8 {
    Sine,
    Saw,
}
struct Voice {
    pitch: i32,
    wave: Wave,
}
```

### module-037 型引数の中の型名にも参照名を付けない
- 主根拠：`[module.cast-struct-name]`
- 補助根拠：`[generic.struct]`、`[symbol.interpolation]`
- 結果：正常終了 7

型引数を持つ構造体では、型引数の中の型名も、参照名を付けない宣言の名前で書き、表示する。

```suz
use fx

fn main() -> u8 {
    fix none = fx.Box[fx.Voice] { value: fx.Voice { pitch: 0 } }
    fix b = "Box[Voice] { value: Voice { pitch: 7 } }" as fx.Box[fx.Voice] or none
    log info "${b}"
    return b.value.pitch as u8 or 0
}
```

**ファイル `fx.sif`：**

```suz
struct Voice {
    pitch: i32,
}

@needs T: ${}
struct Box[T] {
    value: T,
}
```

**標準エラー：**

```text
info module-037.suz:6: Box[Voice] { value: Voice { pitch: 7 } }
```

### module-031 同じ名前の宣言を持つ複数のモジュール
- 主根拠：`[module.codegen]`
- 結果：正常終了 121

モジュールが違えば、同じ名前の宣言があっても、生成Cの識別子は衝突しない。

```suz
use left
use right

fn value() -> i32 {
    return 100
}

fn main() -> u8 {
    return (left.value() + right.value() + value()) as u8 or 0
}
```

**ファイル `left.sif`：**

```suz
fn value() -> i32
```

**ファイル `left.suz`：**

```suz
impl fn value() -> i32 {
    return 1
}
```

**ファイル `right.sif`：**

```suz
fn value() -> i32
```

**ファイル `right.suz`：**

```suz
impl fn value() -> i32 {
    return 20
}
```

### module-032 ほかのモジュールのlogの位置
- 主根拠：`[module.diagnostics]`
- 補助根拠：`[log.output]`
- 結果：正常終了

`log` の位置は、エントリのファイルではファイル名、ほかのモジュールのファイルでは起点からの相対パスで表示する。

```suz
use audio/mix

fn main() -> u8 {
    log info "start"
    mix.run()
    return 0
}
```

**ファイル `audio/mix.sif`：**

```suz
fn run() -> void
```

**ファイル `audio/mix.suz`：**

```suz
impl fn run() -> void {
    log info "mixing"
}
```

**標準エラー：**

```text
info module-032.suz:4: start
info audio/mix.suz:2: mixing
```

### module-033 ほかのモジュールのファイルの位置でコンパイルエラーを報告する
- 主根拠：`[module.diagnostics]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` lib.suz:2:12

コンパイルエラーの位置は、該当するファイルのパスと、そのファイルの中の行・列で表示する。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fn get() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn get() -> i32 {
    return "x"
}
```

### module-034 複数のファイルの違反を論理パスの順で選ぶ
- 主根拠：`[module.diagnostics]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` alpha.suz:2:12

同じ段階の違反が複数のファイルにあれば、論理パスの辞書順で先のモジュール、エントリを最後とした順で最初のものを報告する。

```suz
use beta
use alpha

fn main() -> u8 {
    fix x: i32 = "e"
    return 0
}
```

**ファイル `alpha.sif`：**

```suz
fn get() -> i32
```

**ファイル `alpha.suz`：**

```suz
impl fn get() -> i32 {
    return "a"
}
```

**ファイル `beta.sif`：**

```suz
fn get() -> i32
```

**ファイル `beta.suz`：**

```suz
impl fn get() -> i32 {
    return "b"
}
```

### module-035 ほかのモジュールの演算子メソッド
- 主根拠：`[module.whole-check]`
- 補助根拠：`[operator.method]`
- 結果：正常終了 10

ほかのモジュールの `.sif` に宣言した演算子メソッドは、その型の値に使える。

```suz
use vec

fn main() -> u8 {
    fix s = vec.Pair { x: 1, y: 2 } + vec.Pair { x: 3, y: 4 }
    return (s.x + s.y) as u8 or 0
}
```

**ファイル `vec.sif`：**

```suz
struct Pair {
    x: i32,
    y: i32,
}
fn Pair.+(other: Pair) -> Pair
```

**ファイル `vec.suz`：**

```suz
impl fn Pair.+(other: Pair) -> Pair {
    return Pair { x: self.x + other.x, y: self.y + other.y }
}
```

### module-038 sifの宣言の戻り値型に、仮引数のtypeofを書く
- 主根拠：`[module.sif-items]`
- 補助根拠：`[type.typeof]`
- 結果：正常終了 9

`.sif` の関数の宣言の戻り値型には、`typeof(式)` を書ける。式は、その宣言の型引数・仮引数を参照できる。

```suz
use lib
fn main() -> u8 {
    fix a: u8 = 9
    return lib.identity(a)
}
```

**ファイル `lib.sif`：**

```suz
fn identity[T](x: T) -> typeof(x)
```

**ファイル `lib.suz`：**

```suz
impl fn identity[T](x: T) -> typeof(x) { return x }
```

### module-039 typeofの宣言と型を書いた定義を、式の型を決めた後で比べる
- 主根拠：`[module.impl-fn]`
- 補助根拠：`[type.typeof]`
- 結果：正常終了 5

宣言の戻り値型が `typeof(式)` のときは、式の型を決めた後の型で定義と比べる。

```suz
use lib
fn main() -> u8 {
    return lib.f(5) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn f(x: i32) -> typeof(x)
```

**ファイル `lib.suz`：**

```suz
impl fn f(x: i32) -> i32 { return x }
```

### module-040 sifのtypeofからsuzだけの関数を参照すると拒否する
- 主根拠：`[module.sif-items]`
- 補助根拠：`[type.typeof]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif:1:24

`.sif` の `typeof` の式は、同じモジュールの `.suz` だけにある関数を参照できない。主位置はその名前である。

```suz
use lib
fn main() -> u8 {
    return lib.f(8) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn f(x: i32) -> typeof(hidden())
```

**ファイル `lib.suz`：**

```suz
fn hidden() -> i32 { return 1 }
impl fn f(x: i32) -> typeof(hidden()) { return x }
```

### module-041 typeofの宣言と型の違う定義を拒否する
- 主根拠：`[module.impl-fn]`
- 補助根拠：`[type.typeof]`
- 結果：コンパイルエラー `[module.impl-fn]` lib.suz:1:9

式の型を決めた後の型が定義の戻り値型と違えば、`impl fn` の名前を主位置とするコンパイルエラーである。

```suz
use lib
fn main() -> u8 {
    return lib.f(8) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn f(x: i32) -> typeof(x)
```

**ファイル `lib.suz`：**

```suz
impl fn f(x: i32) -> i64 { return x as i64 }
```

### module-042 externの関数の名前は、ほかのモジュールの同じ名前と衝突しない
- 主根拠：`[module.codegen]`
- 補助根拠：`[ffi.decl]`、`[module.qualified]`
- 結果：正常終了 7

`extern` の関数のSuz名は、宣言したファイルのモジュールの名前である。エントリの同じ名前の関数とは別の宣言である。

```suz
use p
fn abs(x: i32) -> i32 { return x }
fn main() -> u8 { return (p.wrap(-3) + abs(4)) as u8 or 0 }
```

**ファイル `p.sif`：**

```suz
fn wrap(x: i32) -> i32
```

**ファイル `p.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
impl fn wrap(x: i32) -> i32 { trusted { return abs(x as _int or 0) as i32 or 0 } }
```

### module-043 同じC関数を2つのモジュールで宣言する
- 主根拠：`[module.codegen]`
- 補助根拠：`[ffi.duplicate]`
- 結果：正常終了 7

同じC関数名を別のファイルで宣言できる。生成Cは、宣言ごとにヘッダーとの照合と呼び出しの包みを作る。

```suz
use p
use q
fn main() -> u8 { return (p.wrap(-3) + q.wrap2(-4)) as u8 or 0 }
```

**ファイル `p.sif`：**

```suz
fn wrap(x: i32) -> i32
```

**ファイル `p.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
impl fn wrap(x: i32) -> i32 { trusted { return abs(x as _int or 0) as i32 or 0 } }
```

**ファイル `q.sif`：**

```suz
fn wrap2(x: i32) -> i32
```

**ファイル `q.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
impl fn wrap2(x: i32) -> i32 { trusted { return abs(x as _int or 0) as i32 or 0 } }
```

### module-044 同じC構造体を2つのモジュールで宣言する
- 主根拠：`[module.codegen]`
- 補助根拠：`[ffi.duplicate]`、`[ffi.struct]`
- 結果：正常終了 11

同じC構造体タグを別のファイルで宣言できる。それぞれのSuzの型は、宣言したモジュールの別の型である。

```suz
use p
use q
fn main() -> u8 { return (p.secs() + q.secs2()) as u8 or 0 }
```

**ファイル `p.sif`：**

```suz
fn secs() -> i64
```

**ファイル `p.suz`：**

```suz
extern "time.h" { struct timespec as Timespec { tv_sec: _long, tv_nsec: _long } }
impl fn secs() -> i64 { fix t = Timespec { tv_sec: 5, tv_nsec: 0 }
    return t.tv_sec as i64 or 0 }
```

**ファイル `q.sif`：**

```suz
fn secs2() -> i64
```

**ファイル `q.suz`：**

```suz
extern "time.h" { struct timespec as Timespec { tv_sec: _long, tv_nsec: _long } }
impl fn secs2() -> i64 { fix t = Timespec { tv_sec: 6, tv_nsec: 0 }
    return t.tv_sec as i64 or 0 }
```

### module-045 externの別名と同じC名の関数をエントリで宣言する
- 主根拠：`[ffi.duplicate]`
- 補助根拠：`[module.codegen]`
- 結果：正常終了 7

C関数名の重複はファイルごとに調べる。別のファイルが同じ名前のSuzの関数を宣言しても、重複ではない。

```suz
use p
fn abs(x: i32) -> i32 { return x }
fn main() -> u8 { return (p.wrap(-3) + abs(4)) as u8 or 0 }
```

**ファイル `p.sif`：**

```suz
fn wrap(x: i32) -> i32
```

**ファイル `p.suz`：**

```suz
extern "stdlib.h" { fn abs as my_abs(value: _int) -> _int }
impl fn wrap(x: i32) -> i32 { trusted { return my_abs(x as _int or 0) as i32 or 0 } }
```

### module-046 ほかのモジュールのexternの関数を修飾名で参照すると拒否する
- 主根拠：`[module.qualified]`
- 補助根拠：`[ffi.decl]`
- 結果：コンパイルエラー `[module.qualified]` 2:38

`extern` の関数は、`.sif` の公開宣言ではないので、ほかのモジュールから修飾名でも参照できない。

```suz
use p
fn main() -> u8 { trusted { return p.abs(-3 as _int or 0) as u8 or 0 } }
```

**ファイル `p.sif`：**

```suz
fn wrap(x: i32) -> i32
```

**ファイル `p.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
impl fn wrap(x: i32) -> i32 { trusted { return abs(x as _int or 0) as i32 or 0 } }
```

### module-047 sifのuseの循環より、エントリの型の名前の誤りを先に報告する
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[module.use-cycle]`、`[type.name]`
- 結果：コンパイルエラー `[type.name]` 4:12

`.sif` の `use` の循環は段階4（埋め込み）の違反で、段階3（宣言）の違反より後に報告する。

```suz
use a
use c
fn main() -> u8 {
    fix q: Nope = 1
    return 0
}
```

**ファイル `a.sif`：**

```suz
use b
```

**ファイル `b.sif`：**

```suz
use a
```

**ファイル `c.sif`：**

```suz
fn c() -> i32
```

**ファイル `c.suz`：**

```suz
impl fn c() -> i32 { return 1 }
```

### module-048 sifのuseの循環より、impl fnの不一致を先に報告する
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[module.use-cycle]`、`[module.impl-fn]`
- 結果：コンパイルエラー `[module.impl-fn]` c.suz:1:9

読めたモジュールの宣言の段階の違反は、循環の違反より先に報告する。

```suz
use a
use c
fn main() -> u8 {
    return 0
}
```

**ファイル `a.sif`：**

```suz
use b
```

**ファイル `b.sif`：**

```suz
use a
```

**ファイル `c.sif`：**

```suz
fn c() -> i32
```

**ファイル `c.suz`：**

```suz
impl fn c() -> i64 { return 1 }
```

### module-049 ファイルのないモジュールより、型の名前の誤りを先に報告する
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[module.files]`、`[type.name]`
- 結果：コンパイルエラー `[type.name]` 3:12

モジュールのファイルの解決は段階4の違反で、同じファイルの段階3の違反より後に報告する。

```suz
use missing
fn main() -> u8 {
    fix q: Nope = 1
    return 0
}
```

### module-050 コンパイラの持たないモジュールより、型の名前の誤りを先に報告する
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[module.namespaces]`、`[type.name]`
- 結果：コンパイルエラー `[type.name]` 3:12

接頭辞付きのパスの解決も、段階4の違反である。

```suz
use std:nothere
fn main() -> u8 {
    fix q: Nope = 1
    return 0
}
```

### module-051 externの関数の別名と同じ参照名を拒否する
- 主根拠：`[module.use-unique]`
- 補助根拠：`[ffi.name]`
- 結果：コンパイルエラー `[module.use-unique]` 1:12

参照名は、モジュールの `extern` の関数のSuz名とも同じにできない。主位置は参照名である。

```suz
use lib as nm
extern "stdlib.h" {
    fn abs as nm(x: _int) -> _int
}
fn main() -> u8 { return nm.K as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fix K: i32 = 3
```

### module-052 ほかのモジュールの入れ子の構造体と型引数付きの構造体へ、定数式で変換する
- 主根拠：`[module.cast-struct-name]`
- 補助根拠：`[const.expression]`、`[generic.struct]`
- 結果：正常終了 148

定数式の変換でも、入力に書く型名と列挙子は、参照名を付けない宣言の名前とする。入れ子の構造体・列挙型のフィールド・型引数の中も同じである。

```suz
use lib
fn main() -> u8 {
    fix w = ifexpr lib.E.i.w == lib.Wave.Saw { 100 } else { 0 }
    return (w + lib.E.i.n + lib.E.b.v.n * 10 + lib.G.v.n) as u8 or 99
}
```

**ファイル `lib.sif`：**

```suz
enum Wave { Sine, Saw }
struct In { w: Wave, n: i32 }
struct Box[T] { v: T }
struct Out { i: In, b: Box[In] }
fix D: Out = Out { i: In { w: Wave.Sine, n: 0 }, b: Box[In] { v: In { w: Wave.Sine, n: 0 } } }
fix E: Out = "Out { i: In { w: Wave.Saw, n: 3 }, b: Box[In] { v: In { w: Wave.Saw, n: 4 } } }" as Out or D
fix G: Box[In] = "Box[In] { v: In { w: Wave.Saw, n: 5 } }" as Box[In] or Box[In] { v: In { w: Wave.Sine, n: 0 } }
```

### module-053 モジュールの仮引数は、エントリの同じ名前の関数を隠さない
- 主根拠：`[decl.shadowing]`
- 補助根拠：`[module.qualified]`
- 結果：正常終了 1

エントリの宣言は、ほかのモジュールから見えない。モジュールの関数の仮引数は、エントリの同じ名前の関数と重ならない。

```suz
use lib
fn f() -> i32 { return 1 }
fn main() -> u8 { return lib.g(f()) as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn g(f: i32) -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn g(f: i32) -> i32 { return f }
```

### module-054 モジュールの仮引数が同じモジュールの関数を隠すと拒否する
- 主根拠：`[decl.shadowing]`
- 補助根拠：`[module.qualified]`
- 結果：コンパイルエラー `[decl.shadowing]` lib.suz:1:11

同じモジュールの宣言とは、ファイルが違っても重なる。主位置は仮引数の名前である。

```suz
use lib
fn main() -> u8 { return lib.g(1) as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn g(f: i32) -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn g(f: i32) -> i32 { return f }
fn f() -> i32 { return 1 }
```

### module-055 ほかのモジュールの、.sifに宣言したメソッドを呼び、非公開のメソッドは宣言したモジュールの中で呼ぶ
- 主根拠：`[module.qualified]`
- 補助根拠：`[module.impl-fn]`
- 結果：正常終了 14

`.sif` に宣言したメソッドは、ほかのモジュールから呼べる。`.suz` だけにあるメソッド（`.`・`#`・演算子メソッド）は、宣言したモジュールの `.suz` の中で呼べる。

```suz
use lib
fn main() -> u8 {
    fix b = lib.Box { v: 3 }
    return (b.get() + lib.make().get()) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> i32
fn make() -> Box
```

**ファイル `lib.suz`：**

```suz
impl fn Box.get() -> i32 { return self.v + self.secret() }
fn Box.secret() -> i32 { return self.v + 1 }
fn Box#bump() -> void { self#v = self.v + 1 }
fn Box.+(other: Box) -> Box { return Box { v: self.v + other.v } }
impl fn make() -> Box {
    var b = Box { v: 1 }
    b#bump()
    return b + Box { v: 1 }
}
```

### module-056 ほかのモジュールの、.sifに宣言していないメソッドを呼ぶと拒否する
- 主根拠：`[module.qualified]`
- 結果：コンパイルエラー `[module.qualified]` 4:25

メソッドをほかのモジュールから呼べるのは、そのモジュールの `.sif` に宣言したものだけである。主位置はメソッドの名前である。

```suz
use lib
fn main() -> u8 {
    fix b = lib.Box { v: 3 }
    return (b.get() + b.secret()) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> i32
fn make() -> Box
```

**ファイル `lib.suz`：**

```suz
impl fn Box.get() -> i32 { return self.v + self.secret() }
fn Box.secret() -> i32 { return self.v + 1 }
fn Box#bump() -> void { self#v = self.v + 1 }
fn Box.+(other: Box) -> Box { return Box { v: self.v + other.v } }
impl fn make() -> Box {
    var b = Box { v: 1 }
    b#bump()
    return b + Box { v: 1 }
}
```

### module-057 ほかのモジュールの、.sifに宣言していない#メソッドを呼ぶと拒否する
- 主根拠：`[module.qualified]`
- 結果：コンパイルエラー `[module.qualified]` 4:7

`#` のメソッドも同じである。主位置はメソッドの名前である。

```suz
use lib
fn main() -> u8 {
    var b = lib.Box { v: 3 }
    b#bump()
    return b.get() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> i32
fn make() -> Box
```

**ファイル `lib.suz`：**

```suz
impl fn Box.get() -> i32 { return self.v + self.secret() }
fn Box.secret() -> i32 { return self.v + 1 }
fn Box#bump() -> void { self#v = self.v + 1 }
fn Box.+(other: Box) -> Box { return Box { v: self.v + other.v } }
impl fn make() -> Box {
    var b = Box { v: 1 }
    b#bump()
    return b + Box { v: 1 }
}
```

### module-058 ほかのモジュールの、.sifに宣言していない演算子メソッドを使うと拒否する
- 主根拠：`[module.qualified]`
- 結果：コンパイルエラー `[module.qualified]` 4:15

演算子メソッドも同じである。主位置は演算子である。

```suz
use lib
fn main() -> u8 {
    fix b = lib.Box { v: 3 }
    fix c = b + b
    return c.get() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> i32
fn make() -> Box
```

**ファイル `lib.suz`：**

```suz
impl fn Box.get() -> i32 { return self.v + self.secret() }
fn Box.secret() -> i32 { return self.v + 1 }
fn Box#bump() -> void { self#v = self.v + 1 }
fn Box.+(other: Box) -> Box { return Box { v: self.v + other.v } }
impl fn make() -> Box {
    var b = Box { v: 1 }
    b#bump()
    return b + Box { v: 1 }
}
```

### module-059 .sifのtypeofの式から、.suzだけにあるメソッドを参照すると拒否する
- 主根拠：`[module.sif-items]`
- 補助根拠：`[type.typeof]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif:2:29

`.sif` の戻り値型の `typeof(式)` は、同じモジュールの `.suz` だけにあるメソッドを参照できない。主位置はメソッドの名前である。

```suz
use lib
fn main() -> u8 {
    fix b = lib.Box { v: 3 }
    return b.get() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> typeof(self.hidden())
```

**ファイル `lib.suz`：**

```suz
impl fn Box.get() -> i32 { return self.hidden() }
fn Box.hidden() -> i32 { return self.v }
```

### module-060 typeofの戻り値型の比較は、本体の段階で位置の順に報告する
- 主根拠：`[module.impl-fn]`
- 補助根拠：`[diagnostic.stage]`、`[module.diagnostics]`
- 結果：コンパイルエラー `[type.expected]` aaa.suz:1:29

宣言の戻り値型が `typeof(式)` のときの比較は本体の段階に属する。論理パスの順で前の `aaa` の本体の違反を、`lib` の比較の違反より先に報告する。

```suz
use aaa
use lib
fn main() -> u8 { return lib.f(1) as u8 or 0 }
```

**ファイル `aaa.sif`：**

```suz
fn a() -> i32
```

**ファイル `aaa.suz`：**

```suz
impl fn a() -> i32 { return "x" }
```

**ファイル `lib.sif`：**

```suz
fn f(x: i32) -> typeof(x)
```

**ファイル `lib.suz`：**

```suz
impl fn f(x: i32) -> i64 { return x as i64 }
```

### module-061 参照名と同じ綴りになる論理パスの型を、./を付けて表示する
- 主根拠：`[module.diagnostics]`
- 補助根拠：`[module.qualified]`
- 結果：コンパイルエラー `[type.expected]` 4:19

`use b as a` のファイルでは、`a.Pt` はモジュール `b` の型を指す。`use` していないモジュール `a` の型は `./a.Pt` と表示する（`expected a.Pt, found ./a.Pt`）。

```suz
use c
use b as a
fn main() -> u8 {
    fix p: a.Pt = c.get()
    return 0
}
```

**ファイル `a.sif`：**

```suz
struct Pt { x: i32 }
fn mk() -> Pt
```

**ファイル `a.suz`：**

```suz
impl fn mk() -> Pt { return Pt { x: 1 } }
```

**ファイル `b.sif`：**

```suz
struct Pt { y: i32 }
fn mk() -> Pt
```

**ファイル `b.suz`：**

```suz
impl fn mk() -> Pt { return Pt { y: 1 } }
```

**ファイル `c.sif`：**

```suz
use a
fn get() -> a.Pt
```

**ファイル `c.suz`：**

```suz
use a
impl fn get() -> a.Pt { return a.mk() }
```

### module-062 汎用の本体の演算子が、エントリのモジュールの.suzだけのメソッドを呼ぶ
- 主根拠：`[module.qualified]`
- 補助根拠：`[generic.needs-check]`
- 結果：コンパイルエラー `[generic.needs-check]` 5:13

エントリのモジュールの `.suz` だけにある `Pr.+` は、ほかのモジュール `lib` の要求 `+` を満たさない。エントリのモジュールのメソッドも、ほかのモジュールのメソッドと同じく扱う。主位置は具体化の位置で、要求の宣言の [module.qualified] を関連診断で示す。

```suz
use lib
struct Pr { v: i32 }
fn Pr.+(other: Pr) -> Pr { return Pr { v: self.v + other.v } }
fn main() -> u8 {
    fix p = lib.dbl(Pr { v: 3 })
    return p.v as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
@needs T: +(T) -> T
fn dbl[T](x: T) -> T
```

**ファイル `lib.suz`：**

```suz
impl fn dbl[T](x: T) -> T { return x + x }
```

### module-063 汎用の本体の演算子が、同じモジュールの.suzだけのメソッドを呼ぶ
- 主根拠：`[module.qualified]`
- 補助根拠：`[generic.needs-check]`
- 結果：正常終了 2

`lib.sif` の要求 `+` は、同じモジュールの `.suz` だけにある `Box.+` で満たせ、`lib.suz` の `x + x` から呼べる。

```suz
use lib
fn main() -> u8 {
    fix b = lib.dbl(lib.Box { v: 1 })
    return b.get() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> i32
@needs T: +(T) -> T
fn dbl[T](x: T) -> T
```

**ファイル `lib.suz`：**

```suz
impl fn Box.get() -> i32 { return self.v }
impl fn dbl[T](x: T) -> T { return x + x }
fn Box.+(other: Box) -> Box { return Box { v: self.v + other.v } }
```

### module-064 汎用の本体の演算子が、ほかのモジュールの.suzだけのメソッドを呼ぶ
- 主根拠：`[module.qualified]`
- 補助根拠：`[generic.needs-check]`
- 結果：コンパイルエラー `[generic.needs-check]` 4:13

モジュール `m2` の `.suz` だけにある `Mb.+` は、`lib` の要求 `+` を満たさない。主位置は具体化の位置で、要求の宣言の [module.qualified] を関連診断で示す。

```suz
use lib
use m2
fn main() -> u8 {
    fix b = lib.dbl(m2.mk())
    return 0
}
```

**ファイル `lib.sif`：**

```suz
@needs T: +(T) -> T
fn dbl[T](x: T) -> T
```

**ファイル `lib.suz`：**

```suz
impl fn dbl[T](x: T) -> T { return x + x }
```

**ファイル `m2.sif`：**

```suz
struct Mb { v: i32 }
fn mk() -> Mb
```

**ファイル `m2.suz`：**

```suz
impl fn mk() -> Mb { return Mb { v: 2 } }
fn Mb.+(other: Mb) -> Mb { return Mb { v: self.v + other.v } }
```

### module-065 .sifのtypeofの式の型の違反を、論理パスの順で本体の違反と比べる
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[module.diagnostics]`、`[type.typeof]`
- 結果：コンパイルエラー `[type.expected]` aaa.suz:1:29

`lib.sif` の `typeof(b.nope())` の [method.call] は、式の型を決める本体の段階に属する。論理パスが前の `aaa.suz` の本体の違反を先に報告する。

```suz
use aaa
use lib
fn main() -> u8 { return 0 }
```

**ファイル `aaa.sif`：**

```suz
fn a() -> i32
```

**ファイル `aaa.suz`：**

```suz
impl fn a() -> i32 { return "x" }
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn plus(b: Box) -> typeof(b.nope())
```

**ファイル `lib.suz`：**

```suz
impl fn plus(b: Box) -> typeof(b.nope()) { return 0 }
```

### module-066 エントリのモジュールの.sifに宣言したメソッドは、ほかのモジュールの要求を満たす
- 主根拠：`[module.qualified]`
- 補助根拠：`[generic.needs-check]`
- 結果：正常終了 6

エントリの `.sif` に宣言した `Pr.+` は公開のメソッドなので、`lib` の要求 `+` を満たし、`lib.suz` の `x + x` から呼べる。

```suz
use lib
impl fn Pr.+(other: Pr) -> Pr { return Pr { v: self.v + other.v } }
fn main() -> u8 {
    fix p = lib.dbl(Pr { v: 3 })
    return p.v as u8 or 0
}
```

**ファイル `module-066.sif`：**

```suz
struct Pr { v: i32 }
fn Pr.+(other: Pr) -> Pr
```

**ファイル `lib.sif`：**

```suz
@needs T: +(T) -> T
fn dbl[T](x: T) -> T
```

**ファイル `lib.suz`：**

```suz
impl fn dbl[T](x: T) -> T { return x + x }
```

### module-067 エントリの.sifのtypeofの式から、.suzだけのメソッドを呼ぶと拒否する
- 主根拠：`[module.sif-items]`
- 補助根拠：`[module.entry]`、`[type.typeof]`
- 結果：コンパイルエラー `[module.sif-items]` module-067.sif:3:29

エントリの `.sif` も、エントリのモジュールの公開宣言である。その `typeof` の式から、`.suz` だけにあるメソッドは呼べない。

```suz
fn Box.hidden() -> i32 { return self.v }
impl fn Box.get() -> i32 { return self.v }
impl fn plus(b: Box) -> i32 { return 1 }
fn main() -> u8 { return 0 }
```

**ファイル `module-067.sif`：**

```suz
struct Box { v: i32 }
fn Box.get() -> i32
fn plus(b: Box) -> typeof(b.hidden())
```

### module-068 要求を本体で使わなくても、ほかのモジュールの.suzだけの演算子メソッドでは満たさない
- 主根拠：`[generic.needs-check]`
- 補助根拠：`[module.qualified]`
- 結果：コンパイルエラー `[generic.needs-check]` 5:12

要求を満たすかは、要求を書いた汎用の宣言のモジュールから呼べるメソッドで判定する。本体で `+` を使わなくても、モジュール `m2` の `.suz` だけにある `Qx.+` は要求を満たさない。

```suz
use m2
@needs T: +(T) -> T
fn loc[T](x: T) -> T { return x }
fn main() -> u8 {
    return loc(m2.mk()).v as u8 or 0
}
```

**ファイル `m2.sif`：**

```suz
struct Qx { v: i32 }
fn mk() -> Qx
```

**ファイル `m2.suz`：**

```suz
fn Qx.+(o: Qx) -> Qx { return Qx { v: self.v + o.v } }
impl fn mk() -> Qx { return Qx { v: 2 } }
```

### module-069 演算の中のtypeofの循環を、宣言の段階で拒否する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[type.typeof]` 4:24

`p` の戻り値型の `typeof` は、演算の被演算子として、まだ決まっていない `q` の戻り値型を使う。`q` の戻り値型は `p` の戻り値型を必要とするので、循環である。循環は宣言の段階なので、1 行目の本体の違反より先に報告する。主位置は `typeof` の式の先頭である。

```suz
fn z() -> void { fix s: i32 = "x" }
struct Sv { v: i32 }
fn Sv.get() -> i32 { return 1 }
fn p(b: i32) -> typeof(q(b) + 1) { return q(b) }
fn q(b: i32) -> typeof(p(b)) { return Sv { v: 1 } }
fn main() -> u8 { return 0 }
```

### module-070 戻り値型を決められなかった関数の関数値は、元の違反を報告する
- 主根拠：`[module.sif-items]`
- 補助根拠：`[fn.value-from-name]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif:3:29

`lib.plus` の戻り値型の `typeof` は、`.suz` だけにあるメソッドを呼ぶので決まらない。その関数を関数値として取り出す形も、呼び出しと同じく元の違反を報告する。

```suz
use lib
fn main() -> u8 {
    fix f = fn lib.plus
    return f(lib.make()) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Box { v: i32 }
fn make() -> Box
fn plus(b: Box) -> typeof(b.hidden())
```

**ファイル `lib.suz`：**

```suz
fn Box.hidden() -> i32 { return self.v }
impl fn make() -> Box { return Box { v: 1 } }
impl fn plus(b: Box) -> i32 { return 1 }
```

### module-071 戻り値型のtypeofの循環を、トップレベルの初期値の違反より先に報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[type.typeof]` 2:24

1 行目の `fix` の初期値の型の違反は本体の段階である。`p` と `q` の戻り値型の `typeof` は互いを必要とするので循環で、循環は宣言の段階なので先に報告する。主位置は、循環に入っている `typeof` のうち、ソースの順で最初のものの式の先頭である。

```suz
fix S: i32 = "x"
fn p(b: i32) -> typeof(q(b)) { return 1 }
fn q(b: i32) -> typeof(p(b)) { return 1 }
fn main() -> u8 { return 0 }
```

### module-072 後ろの関数の戻り値型のtypeofに依存する鎖を受理する
- 主根拠：`[type.typeof]`
- 結果：正常終了 3

各関数の戻り値型の `typeof` は、後ろに宣言した関数の戻り値型を演算の被演算子に使う。宣言の順によらず、依存先から順に決まる。

```suz
fn g0(x: i32) -> typeof(g1(x) + 1) { return x }
fn g1(x: i32) -> typeof(g2(x) + 1) { return x }
fn g2(x: i32) -> typeof(g3(x) + 1) { return x }
fn g3(x: i32) -> typeof(g4(x)) { return x }
fn g4(x: i32) -> i32 { return x }
fn main() -> u8 { return g0(3) as u8 or 0 }
```

### module-073 書けない位置のtypeofは構文の段階で、戻り値型のtypeofの循環より先に報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.stage]`
- 結果：コンパイルエラー `[type.typeof]` 3:9

`p` と `q` の戻り値型の `typeof` は互いを必要とするので循環である。3 行目の仮引数の型は `typeof` を書けない位置である。書けない位置の違反は構文の段階なので、宣言の段階の循環より先に報告する。

```suz
fn p(b: i32) -> typeof(q(b)) { return 1 }
fn q(b: i32) -> typeof(p(b)) { return 1 }
fn f(x: typeof(1)) -> i32 { return 1 }
fn main() -> u8 { return 0 }
```

### module-074 戻り値型のtypeofの循環は、宣言の段階のほかの違反がないときに判定する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.stage]`、`[type.name]`
- 結果：コンパイルエラー `[type.name]` 3:9

`p` と `q` の戻り値型の `typeof` は互いを必要とするので循環である。循環は、宣言の段階のほかの違反がないときに判定するので、3 行目の仮引数の型名の違反を報告する。

```suz
fn p(b: i32) -> typeof(q(b)) { return 1 }
fn q(b: i32) -> typeof(p(b)) { return 1 }
fn h(x: Nope) -> i32 { return 1 }
fn main() -> u8 { return 0 }
```

### module-075 汎用の関数の呼び出しを通して、後ろの関数の戻り値型のtypeofに依存する形を受理する
- 主根拠：`[type.typeof]`
- 補助根拠：`[generic.inference]`
- 結果：正常終了 6

`a` の戻り値型の `typeof` の式の型は、後ろに宣言した `e` の戻り値型が決まった後に、`mk` の型引数を `i32` として決める。`typeof` の中の呼び出しの具体化は生成しない。`mk` の具体化は、本体の `return mk(e(x))` から作る。

```suz
struct Box[T] { v: T }
fn mk[T](x: T) -> Box[T] { return Box[T] { v: x } }
fn a(x: i32) -> typeof(mk(e(x))) { return mk(e(x)) }
fn e(x: i32) -> typeof(x * 2) { return x * 2 }
fn main() -> u8 { return a(3).v as u8 or 0 }
```

### module-076 typeofの循環より、埋め込みの段階の違反を先に報告する
- 主根拠：`[diagnostic.stage]`
- 補助根拠：`[type.typeof]`、`[embed.file]`
- 結果：コンパイルエラー `[embed.file]` 3:27

戻り値型の `typeof` の循環は宣言の段階だが、ほかの宣言の段階と埋め込みの段階の違反がないときに判定する。埋め込むファイルがない違反を先に報告する。

```suz
fn p(b: i32) -> typeof(q(b)) { return 1 }
fn q(b: i32) -> typeof(p(b)) { return 1 }
fn main() -> u8 { fix t = embed_text "nofile.txt"
 return 0 }
```

### module-077 戻り値型を決められなかった関数の呼び出しを汎用の関数に渡すと、元の違反を報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[generic.type-arguments]`、`[expr.operator-types]`
- 結果：コンパイルエラー `[expr.operator-types]` 4:26

`e` の戻り値型の `typeof` の式は違反なので、`e` の戻り値型は決まらない。`a` の `mk(e(x))` の型引数の推論は、決まらない型を必要とするので候補にせず、`e` の元の違反を報告する。

```suz
struct Box[T] { v: T }
fn mk[T](x: T) -> Box[T] { return Box[T] { v: x } }
fn a(x: i32) -> typeof(mk(e(x))) { return mk(e(x)) }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-078 戻り値型の決まらない呼び出しによらず成り立つ、前の位置の違反を報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`
- 結果：コンパイルエラー `[type.expected]` 2:33

`a` の戻り値型の `typeof` は、後ろの `e` の戻り値型（違反で決まらない）を `pr` の実引数に使う。`T` の推論は `e` の型を必要とするので候補にしないが、`true` を `i32` の仮引数に渡す違反は `e` の型によらず成り立つ。主位置が `e` の違反より前なので、それを報告する。

```suz
fn pr[T](x: T, y: i32) -> T { return x }
fn a(x: i32) -> typeof(pr(e(x), true)) { return 1 }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-079 戻り値型の決まらない呼び出しを、入れ子の汎用の呼び出しに渡すと、その関数の元の違反を報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[expr.operator-types]` 4:26

`a` の本体の `id(id(e(x)))` は、内側と外側の `T` の推論が、どちらも `e` の決まらない戻り値型を必要とする。どちらも候補にせず、`e` の元の違反を報告する。

```suz
fn id[T](x: T) -> T { return x }
fn a(x: i32) -> i32 { fix k = id(id(e(x)))
 return 1 }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-080 循環の関数を必要とするだけの関数には、循環を報告しない
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[type.typeof]` 3:24

`e` と `f` の戻り値型の `typeof` は互いを必要とするので循環である。`a` は `e` の戻り値型を必要とするだけで、循環に入っていない。主位置は、循環に入っている `typeof` のうち、ソースの順で最初の `e` の式の先頭である。

```suz
fn id[T](x: T) -> T { return x }
fn a(x: i32) -> typeof(id(e(x))) { return 1 }
fn e(x: i32) -> typeof(f(x)) { return 1 }
fn f(x: i32) -> typeof(e(x)) { return 1 }
fn main() -> u8 { return 0 }
```

### module-081 戻り値型の決まらない呼び出しによらない被演算子の違反を報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:16

`e` の戻り値型は違反で決まらない。`(1 + true) + e(x)` の外側の `+` は `e` の型を必要とするので候補にしないが、被演算子の `1 + true` の違反は `e` の型によらず成り立つ。主位置が `e` の違反より前なので、それを報告する。

```suz
fn a(x: i32) -> i32 {
    fix k = (1 + true) + e(x)
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-082 型引数を含む仮引数への、決まらない呼び出しによらない実引数の違反を報告する
- 主根拠：`[type.typeof]`
- 補助根拠：`[generic.inference]`、`[diagnostic.dependent]`、`[diagnostic.selection]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:34

`pr2` の `T` の推論は、`e(x)` の決まらない型を必要とするので候補にしない。同じ `T` の仮引数への実引数 `nope` は、宣言のない名前の違反で、`e` の型によらず成り立つ。主位置が `e` の違反より前なので、それを報告する。

```suz
fn pr2[T](x: T, y: T) -> i32 { return 1 }
fn a(x: i32) -> typeof(pr2(e(x), nope)) { return 1 }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-083 未決定の依存先が複数あっても、自身に戻る関数を循環とする
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[type.typeof]` 1:24

`a` は `e` と `b` の両方の戻り値型を必要とし、`b` を経由して自身の戻り値型を必要とする。`e` と `f` も互いに必要とする。循環に入っている `typeof` のうち、ソースの順で最初の `a` の式の先頭を主位置とする。

```suz
fn a(x: i32) -> typeof(e(x) + b(x)) { return 1 }
fn b(x: i32) -> typeof(a(x)) { return 1 }
fn e(x: i32) -> typeof(f(x)) { return 1 }
fn f(x: i32) -> typeof(e(x)) { return 1 }
fn main() -> u8 { return 0 }
```

### module-084 `fn` 型の仮引数へのクロージャを、決まらない呼び出しの違反の代わりにしない
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[closure.place]`
- 結果：コンパイルエラー `[expr.operator-types]` 7:26

`ap` は汎用でないので、実引数を仮引数の型を要求される型として検査する。クロージャは `fn Calc` の仮引数へ渡すので違反ではない。`e(x)` の型は決まらないので、`e` の元の違反を報告する。

```suz
fnshape Calc(i32) -> i32
fn ap(f: fn Calc, y: i32) -> i32 { return y }
fn a(x: i32) -> i32 {
    fix k = ap(fn [](n: i32) -> i32 { return n }, e(x))
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-085 型引数を含む仮引数への、要求される型で決まる実引数を単独で検査しない
- 主根拠：`[type.typeof]`
- 補助根拠：`[generic.inference]`、`[diagnostic.dependent]`、`[arena.nil]`
- 結果：コンパイルエラー `[expr.operator-types]` 6:26

腕が `nil` の `ifexpr` の型は、要求される型で決まる。`pr2` の `T` は `e(x)` の決まらない型を必要とするので、この実引数を要求される型なしで検査した違反は候補にしない。`e` の元の違反を報告する。

```suz
fn pr2[T](x: T, y: T) -> i32 { return 1 }
fn a(x: i32) -> i32 {
    fix k = pr2(ifexpr x < 0 { nil } else { nil }, e(x))
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-086 比較の、要求される型で決まる被演算子を単独で検査しない
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[arena.nil]`
- 結果：コンパイルエラー `[expr.operator-types]` 5:26

腕が `nil` の `ifexpr` の型は、比較の相手の `e(x)` の型で決まる。その型は決まらないので、`nil` の違反は候補にせず、`e` の元の違反を報告する。

```suz
fn a(x: i32) -> i32 {
    fix k = (ifexpr x < 0 { nil } else { nil }) == e(x)
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-087 汎用でない関数の実引数を、仮引数の型で検査する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 3:22

`i2` の仮引数の型は `e` によらず `i32` に決まっている。実引数 `"a"` はその型に合わず、この違反は `e` の型によらず成り立つ。主位置が `e` の違反より前なので、それを報告する。

```suz
fn i2(x: i32, y: i32) -> i32 { return x }
fn a(x: i32) -> i32 {
    fix y = i2(e(x), "a")
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-088 要求される型で決まる実引数も、arena.newは候補に残す
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[arena.new]`
- 結果：コンパイルエラー `[arena.new]` 2:36

要素のない `new #[]` の要素の型は、`e(x)` の型で決まるので検査しない。`a` には `arena` がないので、`new` を書けないことは要素の型によらず成り立つ。主位置が `e` の違反より前なので、それを報告する。

```suz
fn first[T](x: T, y: .[T]) -> T { return x }
fn a(x: i32) -> typeof(first(e(x), new #[])) { return 1 }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-089 受け手のあるメソッド呼び出しの実引数を、仮引数の型で検査する
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 4:23

`Vec.m` の仮引数の型は `e` によらず `i32` に決まっている。実引数 `"a"` はその型に合わず、この違反は `e` の型によらず成り立つ。主位置が `e` の違反より前なので、それを報告する。

```suz
struct Vec { n: i32 }
fn Vec.m(x: i32, y: i32) -> i32 { return x }
fn a(x: i32, v: Vec) -> i32 {
    fix k = v.m(e(x), "a")
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-090 腕の一方が要求される型で決まるifexprも、ほかの腕の違反は候補に残す
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[expr.operator-types]`
- 結果：コンパイルエラー `[expr.operator-types]` 2:58

`nil` の腕の型は要求される型で決まるので検査しない。`1 + true` の腕の違反は要求される型によらず成り立ち、主位置が `e` の違反より前なので、それを報告する。

```suz
fn pr2[T](x: T, y: T) -> i32 { return 1 }
fn a(x: i32) -> typeof(pr2(ifexpr x < 0 { nil } else { 1 + true }, e(x))) { return 1 }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-091 受け手の型が決まっていてメソッドがないときは、method.callを候補に残す
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[method.call]`
- 結果：コンパイルエラー `[method.call]` 5:15

`v` の型は `Vec` に決まっていて、`Vec` に `zz` はない。この違反は `e` の型によらず成り立ち、主位置が `e` の違反より前なので、それを報告する。

```suz
struct Vec { a: i32 }
fn Vec.m(x: i32, y: i32) -> i32 { return x }
fn a(x: i32) -> i32 {
    fix v = Vec { a: 1 }
    fix y = v.zz(e(x), "a")
    return 1
}
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-092 実行時テンプレートの実引数は、埋め込みを含めて検査しない
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`
- 結果：コンパイルエラー `[expr.operator-types]` 3:26

実行時テンプレートの型は要求される型で決まるので、埋め込みの `nope` を含めて全体を検査しない。報告するのは `e` の違反である。

```suz
fn pr2[T](x: T, y: T) -> T { return x }
fn a(x: i32) -> typeof(pr2("a${nope}", e(x))) { return 1 }
fn e(x: i32) -> typeof(x + true) { return x * 2 }
fn main() -> u8 { return 0 }
```

### module-093 受け手が戻り値型の決まらない呼び出しのときは、method.callを候補にしない
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[method.call]`
- 結果：コンパイルエラー `[decl.local-scope]` 8:33

受け手 `e(x)` の型は `e` の戻り値型で、決まっていない。メソッドの有無は受け手の型で決まるので、[method.call] は候補にせず、`e` の違反を報告する。`e` を `-> Vec` にすると受理される。

```suz
struct Vec { a: i32 }
fn Vec.m(x: i32, y: i32) -> i32 { return x }
fn main() -> u8 { return 0 }
fn a(x: i32) -> i32 {
    fix y = e(x).m(1, 2)
    return 1
}
fn e(x: i32) -> typeof(Vec { a: nope }) { return Vec { a: x } }
```

### module-094 受け手の型が決まらない呼び出しによらず決まるときは、添字にその呼び出しがあってもmethod.callを候補に残す
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[method.call]`
- 結果：コンパイルエラー `[method.call]` 5:24

受け手 `arr.[e(x)]` の型は、添字の `e(x)` によらず `Vec` に決まっていて、`Vec` に `zz` はない。この違反は `e` の型によらず成り立ち、主位置が `e` の違反より前なので、それを報告する（受け手が `e(x)` 自身の module-093 とは異なる）。

```suz
struct Vec { a: i32 }
fn main() -> u8 { return 0 }
fn a(x: i32) -> i32 {
    fix arr = new #[Vec { a: 1 }, Vec { a: 2 }]
    fix y = arr.[e(x)].zz(1)
    return 1
}
fn e(x: i32) -> typeof(x + true) { return 0 }
```

### module-095 汎用でない呼び出しの実引数にだけ決まらない呼び出しがある受け手は、型が決まっている
- 主根拠：`[type.typeof]`
- 補助根拠：`[diagnostic.dependent]`、`[diagnostic.selection]`、`[method.call]`
- 結果：コンパイルエラー `[method.call]` 5:22

`v2` は汎用でないので、`v2(e(x))` の型は `e` によらず `Vec` に決まる。`Vec` に `zz` はないので、[method.call] を報告する。

```suz
struct Vec { a: i32 }
fn v2(n: i32) -> Vec { return Vec { a: n } }
fn main() -> u8 { return 0 }
fn a(x: i32) -> i32 {
    fix y = v2(e(x)).zz(1)
    return 1
}
fn e(x: i32) -> typeof(x + true) { return 0 }
```

### module-096 .sifを分割フォルダにし、.suzをファイルにする
- 主根拠：`[module.dir]`
- 補助根拠：`[module.files]`
- 結果：正常終了 10

`lib.sif` の代わりに `lib.sif/` フォルダを置ける。フォルダの中の構成ファイルは、合わせて1つの `.sif` になる。`api.sif` は、`types.sif` の型を `use` なしで参照する。

```suz
use lib
fn main() -> u8 {
    fix v = lib.make(4)
    return v.twice() as u8 or 0
}
```

**ファイル `lib.sif/api.sif`：**

```suz
fn make(p: i32) -> Voice
fn Voice.twice() -> i32
```

**ファイル `lib.sif/types.sif`：**

```suz
struct Voice { pitch: i32 }
```

**ファイル `lib.suz`：**

```suz
impl fn make(p: i32) -> Voice { return Voice { pitch: p + 1 } }
impl fn Voice.twice() -> i32 { return self.pitch * 2 }
```

### module-097 .sifをファイルにし、.suzを分割フォルダにする
- 主根拠：`[module.dir]`
- 補助根拠：`[module.dir-scope]`
- 結果：正常終了 10

`lib.suz/` フォルダの構成ファイルは、ほかの構成ファイルの非公開の関数 `helper` を参照できる。

```suz
use lib
fn main() -> u8 {
    fix v = lib.make(4)
    return v.twice() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
struct Voice { pitch: i32 }
fn make(p: i32) -> Voice
fn Voice.twice() -> i32
```

**ファイル `lib.suz/make.suz`：**

```suz
impl fn make(p: i32) -> Voice { return Voice { pitch: helper(p) } }
```

**ファイル `lib.suz/twice.suz`：**

```suz
fn helper(p: i32) -> i32 { return p + 1 }
impl fn Voice.twice() -> i32 { return self.pitch * 2 }
```

### module-098 .sifと.suzの両方を分割フォルダにする
- 主根拠：`[module.dir]`
- 結果：正常終了 10

```suz
use lib
fn main() -> u8 {
    fix v = lib.make(4)
    return v.twice() as u8 or 0
}
```

**ファイル `lib.sif/make.sif`：**

```suz
fn make(p: i32) -> Voice
```

**ファイル `lib.sif/voice.sif`：**

```suz
struct Voice { pitch: i32 }
fn Voice.twice() -> i32
```

**ファイル `lib.suz/make.suz`：**

```suz
impl fn make(p: i32) -> Voice { return Voice { pitch: p + 1 } }
```

**ファイル `lib.suz/voice.suz`：**

```suz
impl fn Voice.twice() -> i32 { return self.pitch * 2 }
```

### module-099 .sifの分割フォルダだけで、実装を省略する
- 主根拠：`[module.dir]`
- 補助根拠：`[module.files]`
- 結果：正常終了 6

実装の省略（`.sif` だけのモジュール）にも分割フォルダを使える。`b.sif` の定数は、`a.sif` の定数を参照する。

```suz
use lib
fn main() -> u8 { return lib.TWICE as u8 or 0 }
```

**ファイル `lib.sif/a.sif`：**

```suz
fix BASE: i32 = 3
```

**ファイル `lib.sif/b.sif`：**

```suz
fix TWICE: i32 = BASE * 2
```

### module-100 キーワードと同じ綴りの構成ファイルを読み、サブフォルダを読まない
- 主根拠：`[module.dir-filename]`
- 補助根拠：`[module.dir]`
- 結果：正常終了 5

`loop.suz`・`text.suz` は、キーワードと組み込み型名と同じ綴りでも構成ファイルになる。分割フォルダの中のサブフォルダ `sub` は読まないので、その中の構文の誤りは報告しない。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/loop.suz`：**

```suz
impl fn value() -> i32 { return base() + 1 }
```

**ファイル `lib.suz/text.suz`：**

```suz
fn base() -> i32 { return 4 }
```

**ファイル `lib.suz/sub/broken.suz`：**

```suz
fn (
```

### module-101 大文字で始まる構成ファイルの名前を拒否する
- 主根拠：`[module.dir-filename]`
- 補助根拠：`[module.dir-order-diagnostics]`
- 結果：コンパイルエラー `[module.dir-filename]` 1:5

構成ファイルの名前から拡張子を除いた部分は、モジュールのパスの部分の綴りに従う。`use` したモジュールの分割フォルダの違反は、その `use` のパスの先頭を主位置とする。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/Voice.suz`：**

```suz
impl fn value() -> i32 { return 1 }
```

### module-102 ハイフンを含む構成ファイルの名前を拒否する
- 主根拠：`[module.dir-filename]`
- 結果：コンパイルエラー `[module.dir-filename]` 1:5

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/voice-mix.suz`：**

```suz
impl fn value() -> i32 { return 1 }
```

### module-103 サブフォルダだけを持つ分割フォルダを拒否する
- 主根拠：`[module.dir-empty]`
- 補助根拠：`[module.dir-filename]`
- 結果：コンパイルエラー `[module.dir-empty]` 1:5

サブフォルダは構成ファイルにならないので、`lib.suz/` には読む構成ファイルが1つもない。

```suz
use lib
fn main() -> u8 { return lib.ONE as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fix ONE: i32 = 1
```

**ファイル `lib.suz/sub/a.suz`：**

```suz
fn f() -> i32 { return 1 }
```

### module-104 構成ファイルの間で関数を相互再帰させる
- 主根拠：`[module.dir-scope]`
- 補助根拠：`[module.dir-cycle]`
- 結果：正常終了 7

同じ分割フォルダの構成ファイルは、宣言の順やファイルの順によらず、互いの公開・非公開の宣言を参照できる。

```suz
use lib
fn main() -> u8 {
    if lib.even(10) { return 7 }
    return 1
}
```

**ファイル `lib.sif`：**

```suz
fn even(n: i32) -> bool
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn even(n: i32) -> bool {
    if n == 0 { return true }
    return odd(n - 1)
}
```

**ファイル `lib.suz/b.suz`：**

```suz
fn odd(n: i32) -> bool {
    if n == 0 { return false }
    return even(n - 1)
}
```

### module-105 閉じていない文字列で終わる構成ファイルを拒否する
- 主根拠：`[module.dir-scope]`
- 結果：コンパイルエラー `[symbol.template-line]` lib.suz/a.suz:1:32

構成ファイルは、それぞれが独立した終わりを持つ。`a.suz` の閉じていない文字列は、次の構成ファイルの `"` と組にならず、`a.suz` の中の誤りとする。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
fn name() -> text { return "abc
```

**ファイル `lib.suz/b.suz`：**

```suz
"
impl fn value() -> i32 { return 1 }
```

### module-106 契約で終わる構成ファイルを拒否する
- 主根拠：`[module.dir-scope]`
- 補助根拠：`[contract.decl]`
- 結果：コンパイルエラー `[contract.decl]` lib.suz/a.suz:2:16

宣言の前に書く `@expects` は、次の構成ファイルの宣言に付かない。`@expects` で終わる構成ファイルはコンパイルエラーとし、主位置はそのファイルの最後のトークンの直後とする。

```suz
use lib
fn main() -> u8 { return lib.value(1) as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value(n: i32) -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
fn helper() -> i32 { return 1 }
@expects(n > 0)
```

**ファイル `lib.suz/b.suz`：**

```suz
impl fn value(n: i32) -> i32 { return n }
```

### module-107 構成ファイルの間のトップレベルの宣言の重複を拒否する
- 主根拠：`[module.dir-scope]`
- 補助根拠：`[decl.duplicate]`・`[module.dir-order-diagnostics]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.suz/b.suz:1:4

構成ファイル名の順で後の `b.suz` の宣言を主位置とし、先の `lib.suz/a.suz:1:4` の宣言を関連位置とする。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
fn helper() -> i32 { return 1 }
impl fn value() -> i32 { return helper() }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn helper() -> i32 { return 2 }
```

### module-108 ほかの構成ファイルのuseを使えない
- 主根拠：`[module.dir-file-local]`
- 結果：コンパイルエラー `[decl.local-scope]` lib.suz/b.suz:1:28

`use` は、それを書いた構成ファイルの中だけで有効とする。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `dep.sif`：**

```suz
fix X: i32 = 3
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
use dep
impl fn value() -> i32 { return other() + dep.X }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn other() -> i32 { return dep.X }
```

### module-109 ほかの構成ファイルのexternの関数を使えない
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[ffi.decl]`
- 結果：コンパイルエラー `[fn.call]` lib.suz/b.suz:1:38

`extern` ブロックの宣言は、それを書いた構成ファイルの中だけで参照できる。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
extern "stdlib.h" { fn abs(v: _int) -> _int }
impl fn value() -> i32 { return other() }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn other() -> i32 { trusted { return abs(-3) as i32 or 0 } }
```

### module-110 useの参照名と、ほかの構成ファイルの共有の宣言の衝突を拒否する
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[module.use-unique]`
- 結果：コンパイルエラー `[module.use-unique]` lib.suz/a.suz:1:12

`use` は構成ファイルの中だけで有効だが、トップレベルの宣言は同じモジュールのすべての構成ファイルから見える。参照名 `d` は、`b.suz` の関数 `d` と重なる。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `dep.sif`：**

```suz
fix X: i32 = 3
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
use dep as d
impl fn value() -> i32 { return d.X }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn d() -> i32 { return 1 }
```

### module-111 ほかの構成ファイルのexternと同じ名前を、仮引数と局所の束縛に使う
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[ffi.duplicate]`・`[decl.shadowing]`
- 結果：正常終了 9

`a.suz` の `extern` の関数 `abs` と `use` の参照名 `d` は、`b.suz` から見えない。`b.suz` の仮引数と局所の束縛は、それらを隠さない。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `dep.sif`：**

```suz
fix X: i32 = 3
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
use dep as d
extern "stdlib.h" { fn abs(v: _int) -> _int }
impl fn value() -> i32 { trusted { return (abs(-3) as i32 or 0) + d.X + g(2) + h() } }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn g(abs: i32) -> i32 { return abs - 1 }
fn h() -> i32 {
    fix d: i32 = 2
    return d
}
```

### module-112 externの関数と、ほかの構成ファイルの共有の関数の重複を拒否する
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[ffi.duplicate]`・`[decl.duplicate]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.suz/b.suz:1:4

`extern` の関数のSuz名は、書いたファイルから見える宣言と比べる。`b.suz` の関数 `abs` は同じモジュールのすべての構成ファイルから見えるので、`a.suz` の `extern` の `abs` と重なる。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
extern "stdlib.h" { fn abs(v: _int) -> _int }
impl fn value() -> i32 { trusted { return abs(-3) as i32 or 0 } }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn abs(x: i32) -> i32 { return x }
```

### module-113 別の構成ファイルで同じC構造体タグを宣言する
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[ffi.duplicate]`・`[module.codegen]`
- 結果：正常終了 3

別のファイルの `extern` 構造体は、同じC構造体タグ・同じSuz名でも重ならない。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
extern "time.h" { struct timespec as Ts { tv_sec: _long, tv_nsec: _long } }
impl fn value() -> i32 { return sec(Ts { tv_sec: 1, tv_nsec: 0 }) + other() }
fn sec(t: Ts) -> i32 { return t.tv_sec as i32 or 0 }
```

**ファイル `lib.suz/b.suz`：**

```suz
extern "time.h" { struct timespec as Ts { tv_sec: _long, tv_nsec: _long } }
fn other() -> i32 { return nsec(Ts { tv_sec: 0, tv_nsec: 2 }) }
fn nsec(t: Ts) -> i32 { return t.tv_nsec as i32 or 0 }
```

### module-114 契約の名前を、宣言を書いた構成ファイルのuseで解決する
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[contract.decl]`
- 結果：正常終了 6

`@expects` の `dep.MAX` は、`fn f` を宣言した `a.sif` の `use` で解決する。`b.sif` と `lib.suz` には `use dep` がない。

```suz
use lib
fn main() -> u8 { return (lib.f(3) + lib.g()) as u8 or 0 }
```

**ファイル `dep.sif`：**

```suz
fix MAX: i32 = 10
```

**ファイル `lib.sif/a.sif`：**

```suz
use dep
@expects(n < dep.MAX)
fn f(n: i32) -> i32
```

**ファイル `lib.sif/b.sif`：**

```suz
fn g() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn f(n: i32) -> i32 { return n + 2 }
impl fn g() -> i32 { return 1 }
```

### module-115 useのない構成ファイルの契約の名前を拒否する
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[contract.decl]`
- 結果：コンパイルエラー `[decl.local-scope]` lib.sif/a.sif:1:14

`use dep` は `b.sif` だけにあるので、`a.sif` の契約から `dep` を参照できない。

```suz
use lib
fn main() -> u8 { return (lib.f(3) + lib.g()) as u8 or 0 }
```

**ファイル `dep.sif`：**

```suz
fix MAX: i32 = 10
```

**ファイル `lib.sif/a.sif`：**

```suz
@expects(n < dep.MAX)
fn f(n: i32) -> i32
```

**ファイル `lib.sif/b.sif`：**

```suz
use dep
fn g() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn f(n: i32) -> i32 { return n + 2 }
impl fn g() -> i32 { return 1 }
```

### module-116 汎用関数の型引数に依存しない名前を、impl fnを書いた構成ファイルで解決する
- 主根拠：`[module.dir-file-local]`
- 補助根拠：`[generic.lookup]`
- 結果：正常終了 4

汎用関数の本体の `dep.K` は、`impl fn` を書いた `a.suz` の `use` で解決する。呼び出す側のエントリと、`b.suz` には `use dep` がない。

```suz
use lib
fn main() -> u8 { return lib.pick(1) as u8 or 0 }
```

**ファイル `dep.sif`：**

```suz
fix K: i32 = 3
```

**ファイル `lib.sif`：**

```suz
fn pick[T](value: T) -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
use dep
impl fn pick[T](value: T) -> i32 { return dep.K + one() }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn one() -> i32 { return 1 }
```

### module-117 .sifの分割フォルダを含むuseの循環を拒否する
- 主根拠：`[module.dir-cycle]`
- 補助根拠：`[module.use-cycle]`
- 結果：コンパイルエラー `[module.use-cycle]` a.sif/one.sif:1:5

`.sif` 同士の `use` の循環は、分割フォルダのすべての `.sif` の構成ファイルの `use` を合わせて、モジュールの単位で判定する。

```suz
use a
fn main() -> u8 { return a.A as u8 or 0 }
```

**ファイル `a.sif/one.sif`：**

```suz
use b
fix A: i32 = 1
```

**ファイル `a.sif/two.sif`：**

```suz
fix A2: i32 = 2
```

**ファイル `b.sif`：**

```suz
use a
fix B: i32 = 2
```

### module-118 .sifの構成ファイルの間で型を互いに参照する
- 主根拠：`[module.dir-cycle]`
- 補助根拠：`[module.dir-scope]`
- 結果：正常終了 5

同じ分割フォルダの構成ファイルの間には、`use` の依存を作らない。`one.sif` と `two.sif` は互いの宣言を参照できる。

```suz
use lib
fn main() -> u8 { return lib.total(lib.Pair { a: lib.One { n: 2 }, b: lib.Two { n: 3 } }) as u8 or 0 }
```

**ファイル `lib.sif/one.sif`：**

```suz
struct One { n: i32 }
fn total(p: Pair) -> i32
```

**ファイル `lib.sif/two.sif`：**

```suz
struct Two { n: i32 }
struct Pair { a: One, b: Two }
```

**ファイル `lib.suz`：**

```suz
impl fn total(p: Pair) -> i32 { return p.a.n + p.b.n }
```

### module-119 構成ファイルをまたぐ定数の循環を拒否する
- 主根拠：`[module.dir-cycle]`
- 補助根拠：`[const.initializer]`
- 結果：コンパイルエラー `[const.initializer]` lib.suz/b.suz:1:14

定数の宣言の循環は、構成ファイルをまたいでも拒否する。

```suz
use lib
fn main() -> u8 { return lib.value() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn value() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
fix A: i32 = B + 1
impl fn value() -> i32 { return A }
```

**ファイル `lib.suz/b.suz`：**

```suz
fix B: i32 = A + 1
```

### module-120 .sifの分割フォルダで宣言した関数のimpl fnの欠落を拒否する
- 主根拠：`[module.dir-impl]`
- 補助根拠：`[module.impl-fn]`
- 結果：コンパイルエラー `[module.impl-fn]` lib.sif/b.sif:1:4

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif/a.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.sif/b.sif`：**

```suz
fn g() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn f() -> i32 { return 1 }
```

### module-121 .suzの構成ファイルの間のimpl fnの重複を拒否する
- 主根拠：`[module.dir-impl]`
- 補助根拠：`[module.impl-fn]`
- 結果：コンパイルエラー `[module.impl-fn]` lib.suz/b.suz:1:1

`.sif` 全体で宣言した関数には、`.suz/` 全体でちょうど1つの `impl fn` が要る。構成ファイル名の順で後の `b.suz` の `impl fn` を報告する。

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn f() -> i32 { return 1 }
```

**ファイル `lib.suz/b.suz`：**

```suz
impl fn f() -> i32 { return 2 }
```

### module-122 .sifの構成ファイルのimpl fnを拒否する
- 主根拠：`[module.dir-impl]`
- 補助根拠：`[module.sif-items]`
- 結果：コンパイルエラー `[module.sif-items]` lib.sif/b.sif:1:1

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif/a.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.sif/b.sif`：**

```suz
impl fn f() -> i32 { return 1 }
```

### module-123 .suzの構成ファイルのトップレベルのvarを拒否する
- 主根拠：`[module.dir-scope]`
- 補助根拠：`[decl.top-level]`
- 結果：コンパイルエラー `[decl.top-level]` lib.suz/b.suz:1:1

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn f() -> i32 { return 1 }
```

**ファイル `lib.suz/b.suz`：**

```suz
var count: i32 = 0
```

### module-124 .sifの構成ファイルの間の関数の重複は、後のファイルを主位置とする
- 主根拠：`[module.dir-order-diagnostics]`
- 補助根拠：`[decl.duplicate]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.sif/b.sif:1:4

構成ファイル名の順で後の `b.sif` を主位置とし、先の `lib.sif/a.sif:1:4` を関連位置とする。対応する `impl fn` があっても同じである。

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif/a.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.sif/b.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn f() -> i32 { return 1 }
```

### module-125 構成ファイルの違反を、ファイル名のバイト列の順で報告する
- 主根拠：`[module.dir-order-diagnostics]`
- 補助根拠：`[module.diagnostics]`
- 結果：コンパイルエラー `[type.expected]` lib.suz/a10.suz:1:24

ファイル名のバイト列の辞書順では、`a10.suz` が `a9.suz` より先である。同じ段階の違反は、先のファイルのものを報告する。

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.suz/a9.suz`：**

```suz
impl fn f() -> i32 { return true }
```

**ファイル `lib.suz/a10.suz`：**

```suz
fn g() -> i32 { return true }
```

### module-126 ファイル名の順より、診断の段階を先に比べる
- 主根拠：`[module.dir-order-diagnostics]`
- 補助根拠：`[module.diagnostics]`・`[diagnostic.stage]`
- 結果：コンパイルエラー `[src.ident]` lib.suz/b.suz:1:4

`a.suz` の型の誤りより、段階の早い `b.suz` の構文の誤りを先に報告する。

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn f() -> i32 { return true }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn ) -> i32 { return 1 }
```

### module-127 異なるモジュールの分割フォルダの違反を、論理パスの順で報告する
- 主根拠：`[module.dir-order-diagnostics]`
- 補助根拠：`[module.diagnostics]`
- 結果：コンパイルエラー `[type.expected]` alpha.suz/b.suz:1:24

エントリ以外のモジュールを論理パスの順に並べ、エントリを最後に置く。`use` の順やファイル名の順によらず、`alpha` の違反を先に報告する。

```suz
use zeta
use alpha
fn main() -> u8 { return true }
```

**ファイル `alpha.sif`：**

```suz
fix A: i32 = 1
```

**ファイル `alpha.suz/b.suz`：**

```suz
fn g() -> i32 { return true }
```

**ファイル `zeta.sif`：**

```suz
fix Z: i32 = 1
```

**ファイル `zeta.suz/a.suz`：**

```suz
fn g() -> i32 { return true }
```

### module-128 .sifの分割フォルダの違反を、.suzの分割フォルダより先に報告する
- 主根拠：`[module.dir-order-diagnostics]`
- 補助根拠：`[module.diagnostics]`
- 結果：コンパイルエラー `[type.expected]` lib.sif/b.sif:1:15

同じモジュールの中では、`.sif` を先、`.suz` を後に置く。分割フォルダでも同じであり、構成ファイル名の順で先の `lib.suz/a.suz` の違反より、`lib.sif/b.sif` の違反を先に報告する。

```suz
use lib
fn main() -> u8 { return lib.f() as u8 or 0 }
```

**ファイル `lib.sif/a.sif`：**

```suz
fn f() -> i32
```

**ファイル `lib.sif/b.sif`：**

```suz
fix B: bool = 1
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn f() -> i32 { return true }
```

### module-129 構成ファイルの位置で警告と実行時のlog・パニックを表示する
- 主根拠：`[module.dir-codegen]`
- 補助根拠：`[module.dir-order-diagnostics]`・`[module.diagnostics]`
- 結果：パニック `[rt.div-zero]` lib.suz/b.suz:2:16 / 警告：`[diagnostic.constant-comparison]` lib.suz/a.suz:6:48

分割フォルダは、1つのCの出力を変えない。警告、`log`、実行時のパニックの位置には、構成ファイルのパスを表示する。

```suz
use lib
fn main() -> u8 { return lib.check(0) as u8 or 0 }
```

**ファイル `lib.sif`：**

```suz
fn check(n: i32) -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn check(n: i32) -> i32 {
    log info "checking ${n}"
    if small(7) { return divide(n) }
    return 0
}
fn small(value: u8) -> bool { return value + 1 < 1000 }
```

**ファイル `lib.suz/b.suz`：**

```suz
fn divide(n: i32) -> i32 {
    return 100 / n
}
```

**パニック前の標準エラー：**

```text
info lib.suz/a.suz:2: checking 0
```

### module-130 共有の宣言と同じ名前のexternが2つのファイルにあるとき、externどうしを重複にしない
- 主根拠：`[ffi.duplicate]`
- 補助根拠：`[decl.duplicate]`、`[module.dir-order-diagnostics]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.suz/c.suz:1:4

`lib.suz/` の `a.suz` と `b.suz` が同じ `extern` の `abs` を宣言し、`c.suz` が同じ名前の関数を宣言する。`extern` どうしは重複とせず、最初の `extern` と `c.suz` の関数の組を報告する。主位置は後の宣言である。

```suz
use lib
fn main() -> u8 {
    return lib.one() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn one() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
impl fn one() -> i32 { return 1 }
```

**ファイル `lib.suz/b.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
```

**ファイル `lib.suz/c.suz`：**

```suz
fn abs(v: i32) -> i32 { return 7 }
```

### module-131 共有の宣言と同じ名前のextern構造体が2つのファイルにあるとき、externどうしを重複にしない
- 主根拠：`[ffi.duplicate]`
- 補助根拠：`[decl.duplicate]`、`[module.dir-order-diagnostics]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.suz/c.suz:1:8

`extern` の構造体の別名も、関数と同じく、最初の `extern` と共有の宣言の組を報告する。

```suz
use lib
fn main() -> u8 {
    return lib.one() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn one() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
extern "time.h" { struct timespec as Ts { tv_sec: _long, tv_nsec: _long } }
impl fn one() -> i32 { return 1 }
```

**ファイル `lib.suz/b.suz`：**

```suz
extern "time.h" { struct timespec as Ts { tv_sec: _long, tv_nsec: _long } }
```

**ファイル `lib.suz/c.suz`：**

```suz
struct Ts { v: i32 }
```

### module-132 共有の宣言があっても、同じファイルの中のexternの重複を報告する
- 主根拠：`[ffi.duplicate]`
- 補助根拠：`[decl.duplicate]`、`[module.dir-order-diagnostics]`
- 結果：コンパイルエラー `[decl.duplicate]` lib.suz/b.suz:2:24

最初の `extern` があるファイルで同じSuz名の `extern` を2回書くと、共有の宣言があっても、そのファイルの中の重複とする。`lib.suz/c.suz` の宣言との組より、主位置が前にある。

```suz
use lib
fn main() -> u8 {
    return lib.one() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fn one() -> i32
```

**ファイル `lib.suz/a.suz`：**

```suz
impl fn one() -> i32 { return 1 }
```

**ファイル `lib.suz/b.suz`：**

```suz
extern "stdlib.h" { fn abs(value: _int) -> _int }
extern "stdlib.h" { fn abs(value: _int) -> _int }
```

**ファイル `lib.suz/c.suz`：**

```suz
fn abs(v: i32) -> i32 { return 7 }
```
