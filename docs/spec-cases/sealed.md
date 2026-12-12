# sealed struct

[目次と書式](../spec-cases.md)

`sealed struct` の例は、[モジュールの例](module.md)と同じく、``**ファイル `パス`：**`` のラベルで、モジュールのファイルを置く。

### sealed-001 宣言したモジュールの関数で作り、メソッドで読み書きする
- 主根拠：`[sealed.decl]`
- 補助根拠：`[sealed.self-module]`、`[sealed.allowed]`
- 結果：正常終了 88

`sealed struct` の値は、宣言したモジュールの公開の関数で作り、公開のメソッドで読み書きする。

```suz
use audio/synth

fn main() -> u8 {
    var v = synth.voice_from_hz(440.0) or return 1
    v#tune(880.0) or panic "tune"
    log info "${v}"
    return (v.hz() / 10.0) as u8 or 2
}
```

**ファイル `audio/synth.sif`：**

```suz
error VoiceError {
    InvalidPitch,
}

sealed struct Voice {
    pitch: f32,
}

fn voice_from_hz(pitch: f32) -> Voice or VoiceError
fn Voice.hz() -> f32
fn Voice#tune(pitch: f32) -> void or VoiceError
```

**ファイル `audio/synth.suz`：**

```suz
impl fn voice_from_hz(pitch: f32) -> Voice or VoiceError {
    if 0.0 < pitch < inf {
        return Voice { pitch: pitch }
    }
    fail VoiceError.InvalidPitch
}

impl fn Voice.hz() -> f32 {
    return self.pitch
}

impl fn Voice#tune(pitch: f32) -> void or VoiceError {
    if 0.0 < pitch < inf {
        self#pitch = pitch
        return
    }
    fail VoiceError.InvalidPitch
}
```

**標準エラー：**

```text
info sealed-001.suz:6: Voice { pitch: 880.0 }
```

### sealed-002 sifの定数式で構築し、フィールドを読む
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[sealed.allowed]`
- 結果：正常終了 10

宣言したモジュールの `.sif` の定数式では、構造体リテラル、`with`、フィールドの参照を書ける。ほかのモジュールは、公開の定数で値を受け取る。

```suz
use lib

fn main() -> u8 {
    if lib.LOW == lib.DEFAULT { return 1 }
    return (lib.LOW_PITCH - 100) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
fix LOW: Voice = DEFAULT with { pitch: 110 }
fix LOW_PITCH: i32 = LOW.pitch
```

### sealed-003 分割フォルダのどの構成ファイルからもフィールドを扱える
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[module.dir]`
- 結果：正常終了 30

権限の単位はモジュールである。`.sif/` と `.suz/` のどの構成ファイルも、同じモジュールの `sealed struct` のフィールドを扱える。

```suz
use bank

fn main() -> u8 {
    return bank.open(30).total() as u8 or 0
}
```

**ファイル `bank.sif/types.sif`：**

```suz
sealed struct Account {
    balance: i32,
}
```

**ファイル `bank.sif/api.sif`：**

```suz
fix EMPTY: Account = Account { balance: 0 }

fn open(amount: i32) -> Account
fn Account.total() -> i32
```

**ファイル `bank.suz/open.suz`：**

```suz
impl fn open(amount: i32) -> Account {
    return Account { balance: amount }
}
```

**ファイル `bank.suz/total.suz`：**

```suz
impl fn Account.total() -> i32 {
    return self.balance + EMPTY.balance
}
```

### sealed-004 宣言したモジュールの中のSoA配列の列とsymbolからの変換
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[array.soa-column]`、`[symbol.cast-struct]`
- 結果：正常終了 13

宣言したモジュールの中では、SoA配列の列の取り出しと、`symbol`・`text` からの `as` も書ける。

```suz
use lib

fn main() -> u8 {
    return (lib.column_sum() + lib.parse("Voice { pitch: 5 }").hz()) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn column_sum() -> i32
fn parse(source: text) -> Voice
fn Voice.hz() -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn column_sum() -> i32 {
    fix table = new soa #[Voice { pitch: 3 }; 2]
    table.[1]#pitch = 5
    fix column = table.pitch
    return column.[0] + column.[1]
}

impl fn parse(source: text) -> Voice {
    return source as Voice or Voice { pitch: 0 }
}

impl fn Voice.hz() -> i32 {
    return self.pitch
}
```

### sealed-005 ほかのモジュールで値を受け渡し、配列に入れ、比較する
- 主根拠：`[sealed.allowed]`
- 補助根拠：`[expr.equality]`
- 結果：正常終了 7

ほかのモジュールでも、値の全体の代入と受け渡し、配列の要素の全体の読み書き、`==`・`!=` は、通常の構造体と同じく書ける。

```suz
use lib

fn pick(a: lib.Voice, b: lib.Voice, first: bool) -> lib.Voice {
    if first { return a }
    return b
}

fn main() -> u8 {
    fix a = lib.DEFAULT
    var b = lib.voice(220)
    fix voices = new #[a, b]
    voices#[0] = b
    b = pick(voices.[0], a, false)
    if b != a { return 1 }
    if voices.[0] == voices.[1] { return 7 }
    return 2
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }

fn voice(pitch: i32) -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn voice(pitch: i32) -> Voice {
    return Voice { pitch: pitch }
}
```

### sealed-006 ほかのモジュールで表示する
- 主根拠：`[sealed.allowed]`
- 補助根拠：`[symbol.interpolation]`、`[generic.needs-shape]`
- 結果：正常終了

テンプレートへの埋め込みと、`@needs T: ${}` を持つ型引数への適用は、通常の構造体と同じ条件で書ける。

```suz
use lib

@needs T: ${}
fn show[T](value: T) -> void {
    log info "shown ${value}"
}

fn main() -> u8 {
    fix v = lib.DEFAULT
    log info "${v}"
    show(v)
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

**標準エラー：**

```text
info sealed-006.suz:10: Voice { pitch: 440 }
info sealed-006.suz:5: shown Voice { pitch: 440 }
```

### sealed-007 すでにある値を外側の構造体のフィールドに渡す
- 主根拠：`[sealed.allowed]`
- 結果：正常終了 3

すでにある値を、ほかの構造体のリテラルのフィールドの初期値に渡せる。外側の構造体のフィールドから、値の全体も読める。

```suz
use lib

struct Envelope {
    voice: lib.Voice,
    gain: i32,
}

fn main() -> u8 {
    fix e = Envelope { voice: lib.DEFAULT, gain: 3 }
    fix copy = e.voice
    log info "${e}"
    if copy != lib.DEFAULT { return 1 }
    return e.gain as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

**標準エラー：**

```text
info sealed-007.suz:11: Envelope { voice: Voice { pitch: 440 }, gain: 3 }
```

### sealed-008 型引数を持つsealed struct
- 主根拠：`[sealed.decl]`
- 補助根拠：`[sealed.self-module]`、`[generic.struct]`
- 結果：正常終了 9

`sealed struct` は型引数と `@needs` を持てる。型引数を持つ関数をほかのモジュールで具体化しても、本体のフィールドの参照は、宣言したモジュールの操作である。

```suz
use lib

fn main() -> u8 {
    fix b = lib.boxed(9 as i32)
    log info "${b}"
    return lib.unboxed(b) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
@needs T: ${}
sealed struct Box[T] {
    value: T,
}

@needs T: ${}
fn boxed[T](value: T) -> Box[T]
@needs T: ${}
fn unboxed[T](box: Box[T]) -> T
```

**ファイル `lib.suz`：**

```suz
impl fn boxed[T](value: T) -> Box[T] {
    return Box[T] { value: value }
}

impl fn unboxed[T](box: Box[T]) -> T {
    return box.value
}
```

**標準エラー：**

```text
info sealed-008.suz:5: Box[i32] { value: 9 }
```

### sealed-009 契約に書いたフィールドの参照は宣言したモジュールの操作とする
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[contract.expects]`、`[contract.ensures]`
- 結果：正常終了 2

`.sif` の契約に書いたフィールドの参照は、ほかのモジュールの呼び出しを検査するときも、宣言したモジュールの操作である。

```suz
use lib

fn main() -> u8 {
    fix c = lib.counter()
    return lib.count_of(c) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Counter {
    count: i32,
}

@ensures(0 <= return.count < 10)
fn counter() -> Counter
@expects(0 <= c.count < 10)
fn count_of(c: Counter) -> i32
```

**ファイル `lib.suz`：**

```suz
impl fn counter() -> Counter {
    return Counter { count: 2 }
}

impl fn count_of(c: Counter) -> i32 {
    return c.count
}
```

### sealed-010 エントリのsifのsealed structをエントリのsuzで扱う
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[module.entry]`
- 結果：正常終了 7

エントリの `.sif` に宣言した `sealed struct` は、エントリの `.suz` で、通常の構造体と同じく扱える。

```suz
impl fn token() -> Token {
    return Token { id: 7 }
}

fn main() -> u8 {
    return token().id as u8 or 0
}
```

**ファイル `sealed-010.sif`：**

```suz
sealed struct Token {
    id: i32,
}

fn token() -> Token
```

### sealed-011 ほかのモジュールからの構築を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:13

構造体リテラルによる構築は、宣言したモジュールの中に限る。

```suz
use lib

fn main() -> u8 {
    fix v = lib.Voice { pitch: 440 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-012 省略形の構造体リテラルも拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[struct.shorthand]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:13

フィールドの省略形で書いた構造体リテラルも、構築である。

```suz
use lib

fn main() -> u8 {
    fix pitch: i32 = 440
    fix v = lib.Voice { pitch }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-013 フィールドの参照を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:24

ほかのモジュールからは、フィールドを名前で参照できない。主位置はフィールド名である。

```suz
use lib

fn main() -> u8 {
    return lib.DEFAULT.pitch as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-014 フィールドへの代入を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:5

ほかのモジュールからは、フィールドへ代入できない。

```suz
use lib

fn main() -> u8 {
    var v = lib.DEFAULT
    v#pitch = 880
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-015 フィールドへの複合代入を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:5

複合代入も、フィールドへの代入である。

```suz
use lib

fn main() -> u8 {
    var v = lib.DEFAULT
    v#pitch += 1
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-016 with式を拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[struct.with]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:25

`with` 式は、フィールドを差し替えた値を作る。主位置は `with` である。

```suz
use lib

fn main() -> u8 {
    fix v = lib.DEFAULT with { pitch: 880 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-017 SoA配列の列の取り出しを拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[array.soa-column]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:24

SoA配列がフィールドごとに要素を置くことは、フィールドの公開を意味しない。

```suz
use lib

fn main() -> u8 {
    fix table = new soa #[lib.DEFAULT; 2]
    fix column = table.pitch
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-018 配列の要素を経由したフィールドの参照を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 6:23

配列の要素の全体は読めるが、要素のフィールドは参照できない。

```suz
use lib

fn main() -> u8 {
    fix voices = new #[lib.DEFAULT; 2]
    fix first = voices.[0]
    return voices.[1].pitch as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-019 配列の要素を経由したフィールドへの代入を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 6:5

配列の要素の全体は書けるが、要素のフィールドへは代入できない。主位置は代入先の式の先頭である。

```suz
use lib

fn main() -> u8 {
    fix voices = new #[lib.DEFAULT; 2]
    voices#[0] = lib.DEFAULT
    voices.[1]#pitch = 1
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-020 symbolからの変換を拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[symbol.cast-struct]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:15

`symbol` からの `as` は、入力の文字列から値を作るので、構築と同じく封じる。主位置は `as` である。

```suz
use lib

fn main() -> u8 {
    fix s: symbol = "Voice { pitch: 1 }"
    fix v = s as lib.Voice or lib.DEFAULT
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-021 textからの変換を拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[symbol.cast-struct]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:34

`text` からの `as` も、`symbol` からの `as` と同じく封じる。

```suz
use lib

fn main() -> u8 {
    fix v = "Voice { pitch: 1 }" as lib.Voice or lib.DEFAULT
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-022 フィールドに格納した関数値の呼び出しを拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:14

フィールドに格納した関数値の呼び出しは、フィールドの参照を含む。

```suz
use lib

fn main() -> u8 {
    fix h = lib.hook()
    return h.callback() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
fnshape Callback() -> i32

sealed struct Hook {
    callback: static fn Callback,
}

fn hook() -> Hook
```

**ファイル `lib.suz`：**

```suz
fn seven() -> i32 {
    return 7
}

impl fn hook() -> Hook {
    return Hook { callback: fn seven }
}
```

### sealed-023 定数式の中のフィールドの参照を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 3:30

検査は、式を書いた場所によらない。ほかのモジュールの定数式でも行う。

```suz
use lib

fix PITCH: i32 = lib.DEFAULT.pitch

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-024 契約の中のフィールドの参照を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 3:12

ほかのモジュールの関数の契約に、フィールドの参照を書けない。

```suz
use lib

@expects(v.pitch > 0)
fn check(v: lib.Voice) -> u8 {
    return 0
}

fn main() -> u8 {
    return check(lib.DEFAULT)
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-025 除外されるlogの中でも検査する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[log.filter]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:30

既定のレベルで除外される `log debug` の本文でも、フィールドの参照を検査する。

```suz
use lib

fn main() -> u8 {
    log debug "${lib.DEFAULT.pitch}"
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-026 外側の構造体を経由したフィールドの参照を拒否する
- 主根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 10:20

通常の構造体のフィールドから値の全体は読めるが、その値のフィールドは参照できない。

```suz
use lib

struct Envelope {
    voice: lib.Voice,
    gain: i32,
}

fn main() -> u8 {
    fix e = Envelope { voice: lib.DEFAULT, gain: 3 }
    return e.voice.pitch as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-027 sealed structを含む構造体へのtextからの変換を拒否する
- 主根拠：`[sealed.nested-cast]`
- 結果：コンパイルエラー `[sealed.nested-cast]` 10:63

自分のモジュールで宣言した通常の構造体でも、ほかのモジュールの `sealed struct` をフィールドに含めば、`symbol`・`text` から変換できない。

```suz
use lib

struct Envelope {
    voice: lib.Voice,
    gain: i32,
}

fn main() -> u8 {
    fix none = Envelope { voice: lib.DEFAULT, gain: 0 }
    fix e = "Envelope { voice: Voice { pitch: 1 }, gain: 1 }" as Envelope or none
    return e.gain as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-028 入れ子の深いsealed structもたどる
- 主根拠：`[sealed.nested-cast]`
- 結果：コンパイルエラー `[sealed.nested-cast]` 15:15

変換先の構造体のフィールドの型は、入れ子の構造体のフィールドまでたどる。

```suz
use lib

struct Envelope {
    voice: lib.Voice,
}

struct Track {
    envelope: Envelope,
    gain: i32,
}

fn main() -> u8 {
    fix none = Track { envelope: Envelope { voice: lib.DEFAULT }, gain: 0 }
    fix s: symbol = "Track { envelope: Envelope { voice: Voice { pitch: 1 } }, gain: 1 }"
    fix t = s as Track or none
    return t.gain as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-029 型引数を持つsealed structの構築を拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[generic.struct]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:13

型引数を持つ `sealed struct` も、ほかのモジュールからは構築できない。

```suz
use lib

fn main() -> u8 {
    fix b = lib.Box[i32] { value: 1 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Box[T] {
    value: T,
}
```

### sealed-030 useの別名でも権限は変わらない
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:13

`use` の別名を付けても、宣言したモジュールの外であることは変わらない。

```suz
use lib as mine

fn main() -> u8 {
    fix v = mine.Voice { pitch: 1 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

### sealed-031 エントリ以外のモジュールからの参照も拒否する
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[sealed.hidden]`
- 結果：コンパイルエラー `[sealed.hidden]` wallet.suz:4:24

権限は、操作を書いたモジュールで決まる。エントリでないモジュールも、ほかのモジュールの `sealed struct` のフィールドを参照できない。

```suz
use wallet

fn main() -> u8 {
    return wallet.peek() as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 440 }
```

**ファイル `wallet.sif`：**

```suz
fn peek() -> i32
```

**ファイル `wallet.suz`：**

```suz
use lib

impl fn peek() -> i32 {
    return lib.DEFAULT.pitch
}
```

### sealed-032 suzに書いたsealed structを拒否する
- 主根拠：`[sealed.decl]`
- 結果：コンパイルエラー `[sealed.decl]` 1:1

`sealed struct` は `.sif` にだけ書ける。`.sif` を持たないプログラムでも同じである。

```suz
sealed struct Voice {
    pitch: i32,
}

fn main() -> u8 {
    return 0
}
```

### sealed-033 モジュールのsuzに書いたsealed structを拒否する
- 主根拠：`[sealed.decl]`
- 結果：コンパイルエラー `[sealed.decl]` lib.suz:1:1

モジュールの `.suz` の非公開の構造体にも、`sealed` を付けられない。

```suz
use lib

fn main() -> u8 {
    return lib.zero()
}
```

**ファイル `lib.sif`：**

```suz
fn zero() -> u8
```

**ファイル `lib.suz`：**

```suz
sealed struct Hidden {
    x: i32,
}

impl fn zero() -> u8 {
    return 0
}
```

### sealed-034 sealedの次がstructでない宣言を拒否する
- 主根拠：`[sealed.decl]`
- 結果：コンパイルエラー `[sealed.decl]` lib.sif:1:8

`sealed` は構造体の宣言にだけ付く。主位置は `sealed` の次のトークンである。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed enum Wave {
    Sine,
}
```

### sealed-035 比較できないフィールドを持つsealed structの比較
- 主根拠：`[sealed.allowed]`
- 結果：コンパイルエラー `[fn.value-compare]` 5:10

`sealed` であることで、比較の条件は緩まない。関数値をフィールドに含む構造体は比較できない。

```suz
use lib

fn main() -> u8 {
    fix h = lib.hook()
    if h == h { return 1 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fnshape Callback() -> i32

sealed struct Hook {
    callback: static fn Callback,
}

fn hook() -> Hook
```

**ファイル `lib.suz`：**

```suz
fn seven() -> i32 {
    return 7
}

impl fn hook() -> Hook {
    return Hook { callback: fn seven }
}
```

### sealed-036 表示できないフィールドを持つsealed structの表示
- 主根拠：`[sealed.allowed]`
- 結果：コンパイルエラー `[symbol.interpolation]` 5:17

`sealed` であることで、表示の条件は緩まない。関数値をフィールドに含む構造体は表示できない。

```suz
use lib

fn main() -> u8 {
    fix h = lib.hook()
    log info "${h}"
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fnshape Callback() -> i32

sealed struct Hook {
    callback: static fn Callback,
}

fn hook() -> Hook
```

**ファイル `lib.suz`：**

```suz
fn seven() -> i32 {
    return 7
}

impl fn hook() -> Hook {
    return Hook { callback: fn seven }
}
```

### sealed-037 宣言にないフィールドの参照も、sealed structの外の操作として拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[struct.access]`、`[diagnostic.priority]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:15

フィールドの参照は、フィールドの名前が宣言にあるかによらず [sealed.hidden] とし、[struct.access] より先に報告する。

```suz
use lib

fn main() -> u8 {
    fix v = lib.make()
    fix x = v.nothere
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

sealed struct Outer {
    voice: Voice,
}

fn make() -> Voice
fn outer() -> Outer
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}

impl fn outer() -> Outer {
    return Outer { voice: make() }
}
```

### sealed-038 宣言にないフィールドへの代入も、sealed structの外の操作として拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[struct.access]`、`[diagnostic.priority]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:5

フィールドへの代入は、フィールドの名前が宣言にあるかによらず [sealed.hidden] とする。主位置は代入先の式の先頭である。

```suz
use lib

fn main() -> u8 {
    var v = lib.make()
    v#nothere = 1
    v = lib.make()
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

sealed struct Outer {
    voice: Voice,
}

fn make() -> Voice
fn outer() -> Outer
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}

impl fn outer() -> Outer {
    return Outer { voice: make() }
}
```

### sealed-039 with式の宣言にないフィールドも、sealed structの外の操作として拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[struct.with-fields]`、`[diagnostic.priority]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:15

`with` 式は、フィールドの名前が宣言にあるかによらず [sealed.hidden] とし、主位置は `with` である。

```suz
use lib

fn main() -> u8 {
    fix v = lib.make()
    fix x = v with { nothere: 1 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

sealed struct Outer {
    voice: Voice,
}

fn make() -> Voice
fn outer() -> Outer
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}

impl fn outer() -> Outer {
    return Outer { voice: make() }
}
```

### sealed-040 フィールドの過不足のある構造体リテラルも、構築として拒否する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[struct.literal]`、`[diagnostic.priority]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:13

構造体リテラルによる構築は、フィールドの過不足を調べる前に [sealed.hidden] で報告する。主位置は構造体リテラルの先頭である。

```suz
use lib

fn main() -> u8 {
    fix v = lib.make()
    fix x = lib.Voice { pitch: 1, extra: 2 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

sealed struct Outer {
    voice: Voice,
}

fn make() -> Voice
fn outer() -> Outer
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}

impl fn outer() -> Outer {
    return Outer { voice: make() }
}
```

### sealed-041 入れ子のsealed structを含むsealed structへの変換は、変換先の違反とする
- 主根拠：`[sealed.nested-cast]`
- 補助根拠：`[sealed.hidden]`、`[diagnostic.priority]`
- 結果：コンパイルエラー `[sealed.hidden]` 5:51

変換先そのものが [sealed.hidden] に当たれば、フィールドの `sealed struct` の [sealed.nested-cast] ではなく、変換先の [sealed.hidden] を報告する。主位置はどちらも `as` である。

```suz
use lib

fn main() -> u8 {
    fix v = lib.make()
    fix x = "Outer { voice: Voice { pitch: 1 } }" as lib.Outer or lib.outer()
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

sealed struct Outer {
    voice: Voice,
}

fn make() -> Voice
fn outer() -> Outer
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}

impl fn outer() -> Outer {
    return Outer { voice: make() }
}
```

### sealed-042 sealedで終わるモジュールのsifを拒否する
- 主根拠：`[sealed.decl]`
- 補助根拠：`[module.files]`
- 結果：コンパイルエラー `[sealed.decl]` lib.sif:2:7

モジュールのファイルが `sealed` で終わる場合も、[module.files] の [syntax.grammar] ではなく [sealed.decl] とする。主位置は `sealed` の直後で、エントリの単一のファイルと同じである。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fix ZERO: u8 = 0
sealed
```

### sealed-043 sealed structで終わるモジュールのsuzを拒否する
- 主根拠：`[sealed.decl]`
- 補助根拠：`[module.files]`
- 結果：コンパイルエラー `[sealed.decl]` lib.suz:5:1

モジュールの `.suz` が `sealed struct` で終わる場合も、`.suz` に書いた `sealed struct` として、`sealed` を主位置とする。

```suz
use lib

fn main() -> u8 {
    return lib.zero()
}
```

**ファイル `lib.sif`：**

```suz
fn zero() -> u8
```

**ファイル `lib.suz`：**

```suz
impl fn zero() -> u8 {
    return 0
}

sealed struct
```

### sealed-044 宣言したモジュールの中でsealed structを表示する
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[symbol.interpolation]`
- 結果：正常終了 7

宣言したモジュールの中では、値の表示とフィールドの参照を書ける。

```suz
use lib

fn main() -> u8 {
    return lib.shown()
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn shown() -> u8
```

**ファイル `lib.suz`：**

```suz
impl fn shown() -> u8 {
    fix v = Voice { pitch: 1 }
    var r: u8 = 1
    arena {
        fix s: text = textbuf "${v} ${v.pitch}"
        if s == "Voice { pitch: 1 } 1" { r = 7 }
    }
    return r
}
```

### sealed-045 宣言したモジュールのsifの定数式で、textからsealed structへ変換する
- 主根拠：`[sealed.self-module]`
- 補助根拠：`[symbol.cast-struct]`
- 結果：正常終了 9

宣言したモジュールの `.sif` の定数式では、`symbol`・`text` からの `as` を書ける。`or` の側（`pitch: 1`）と変換の結果（`pitch: 9`）を別の値にし、変換の結果を終了コードで確かめる。

```suz
use lib

fn main() -> u8 {
    return lib.A4.pitch_of()
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: u8,
}

fix A4: Voice = "Voice { pitch: 9 }" as Voice or Voice { pitch: 1 }

fn Voice.pitch_of() -> u8
```

**ファイル `lib.suz`：**

```suz
impl fn Voice.pitch_of() -> u8 {
    return self.pitch
}
```

### sealed-046 比較できないフィールドを持つsealed structの!=を拒否する
- 主根拠：`[sealed.allowed]`
- 補助根拠：`[expr.equality]`
- 結果：コンパイルエラー `[fn.value-compare]` 5:10

`sealed` であることで、比較の条件は緩まない。`!=` も、`==` と同じく、すべてのフィールドを比較できる場合に限る。

```suz
use lib

fn main() -> u8 {
    fix h = lib.hook()
    if h != h { return 1 }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
fnshape Callback() -> i32

sealed struct Hook {
    callback: static fn Callback,
}

fn hook() -> Hook
```

**ファイル `lib.suz`：**

```suz
fn seven() -> i32 {
    return 7
}

impl fn hook() -> Hook {
    return Hook { callback: fn seven }
}
```

### sealed-047 宣言したモジュールの中で、構築・代入・with・変換を書く
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[sealed.self-module]`
- 結果：正常終了 12

[sealed.hidden] が封じる操作は、宣言したモジュールの中では、通常の構造体と同じく書ける。

```suz
use lib

fn main() -> u8 {
    return lib.tuned()
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn tuned() -> u8
```

**ファイル `lib.suz`：**

```suz
impl fn tuned() -> u8 {
    var v = Voice { pitch: 1 }
    v#pitch += 2
    fix w = v with { pitch: v.pitch + 1 }
    fix u = "Voice { pitch: 5 }" as Voice or w
    return (v.pitch + w.pitch + u.pitch) as u8 or 0
}
```

### sealed-048 sealed structを含む構造体へ、宣言したモジュールの中で変換する
- 主根拠：`[sealed.nested-cast]`
- 補助根拠：`[sealed.self-module]`
- 結果：正常終了 8

`sealed struct` をフィールドに含む構造体への変換は、その `sealed struct` を宣言したモジュールの中では書ける。`sealed struct` を含まない構造体への変換は、ほかのモジュールでも書ける。

```suz
use lib

struct Plain {
    n: i32,
}

fn main() -> u8 {
    fix p = "Plain { n: 2 }" as Plain or Plain { n: 0 }
    return (lib.inner() + p.n) as u8 or 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn inner() -> i32
```

**ファイル `lib.suz`：**

```suz
struct Envelope {
    voice: Voice,
}

impl fn inner() -> i32 {
    fix e = "Envelope { voice: Voice { pitch: 6 } }" as Envelope or Envelope { voice: Voice { pitch: 0 } }
    return e.voice.pitch
}
```

### sealed-049 fixの束縛を通したフィールドへの代入は、代入できない束縛の規則を先に報告する
- 主根拠：`[diagnostic.priority]`
- 補助根拠：`[sealed.hidden]`、`[var.fix-assign]`
- 結果：コンパイルエラー `[var.fix-assign]` 5:5

ほかのモジュールから、`fix` の束縛を通して `sealed struct` のフィールドに代入する形は、[sealed.hidden] と [var.fix-assign] の両方に当たり、主位置も同じ（`v`）である。代入できない束縛の規則を先に報告する。

```suz
use lib

fn main() -> u8 {
    fix v = lib.make()
    v#pitch = 1
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-050 sealedとstructの間で改行すると拒否する
- 主根拠：`[sealed.decl]`
- 結果：コンパイルエラー `[sealed.decl]` lib.sif:1:7

`sealed` と `struct` は同じ行に続けて書く。間に改行がある形は、閉じた宣言でも拒否し、主位置は `sealed` の直後である。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed
struct Voice {
    pitch: i32,
}
```

### sealed-051 読み取り専用の配列の要素を通したフィールドへの代入は、sealed.hiddenを先に報告する
- 主根拠：`[sealed.hidden]`
- 補助根拠：`[diagnostic.selection]`、`[array.readonly]`
- 結果：コンパイルエラー `[sealed.hidden]` 4:5

読み取り専用の配列の要素を通して、ほかのモジュールの `sealed struct` のフィールドに代入する形は、[array.readonly] にも当たる。[array.readonly] の主位置（`.`）より、[sealed.hidden] の主位置（代入先の先頭の `vs`）が前にあるので、[sealed.hidden] を報告する。

```suz
use lib

fn reset(vs: .[lib.Voice]) -> void {
    vs.[0]#pitch = 1
}

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 1 }
fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-052 トップレベルのfixを通したフィールドへの代入は、const.declを先に報告する
- 主根拠：`[diagnostic.priority]`
- 補助根拠：`[sealed.hidden]`、`[const.decl]`
- 結果：コンパイルエラー `[const.decl]` 4:5

ほかのモジュールの `.sif` の `fix` を通して `sealed struct` のフィールドに代入する形は、[sealed.hidden] と [const.decl] の両方に当たり、主位置も同じ（`lib`）である。代入できない束縛の規則を先に報告する。

```suz
use lib

fn main() -> u8 {
    lib.DEFAULT#pitch = 1
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 1 }
fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-053 クロージャの値の捕捉を通したフィールドへの代入は、closure.capture-valueを先に報告する
- 主根拠：`[diagnostic.priority]`
- 補助根拠：`[sealed.hidden]`、`[closure.capture-value]`
- 結果：コンパイルエラー `[closure.capture-value]` 7:28

値で捕らえた束縛を通して `sealed struct` のフィールドに代入する形は、[sealed.hidden] と [closure.capture-value] の両方に当たり、主位置も同じ（`v`）である。代入できない束縛の規則を先に報告する。

```suz
use lib

fnshape Act() -> void
fn run(g: fn Act) -> void { g() }
fn main() -> u8 {
    fix v = lib.make()
    run(fn [v]() -> void { v#pitch = 1 })
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 1 }
fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-054 読み取り専用のポインタを通したフィールドへの代入は、arena.ptr-operationsを先に報告する
- 主根拠：`[diagnostic.priority]`
- 補助根拠：`[sealed.hidden]`、`[arena.ptr-operations]`
- 結果：コンパイルエラー `[arena.ptr-operations]` 4:5

`ref` のポインタを通して `sealed struct` のフィールドに代入する形は、[sealed.hidden] と [arena.ptr-operations] の両方に当たり、主位置も同じ（`p`）である。書き込めない参照の規則を先に報告する。

```suz
use lib

fn reset(p: ref lib.Voice) -> void {
    p#pitch = 1
}

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 1 }
fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-055 sealedの後ろに行コメントを書いて改行すると、sealedの直後で拒否する
- 主根拠：`[sealed.decl]`
- 結果：コンパイルエラー `[sealed.decl]` lib.sif:1:7

`sealed` の後で改行する形の主位置は、後ろの空白・行コメントを含めず、`sealed` の直後である。

```suz
use lib

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed // c
struct Voice {
    pitch: i32,
}
```

### sealed-056 spawnの本体で外の配列の要素を通したフィールドへの代入は、parallel.writeを報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[sealed.hidden]`、`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 7:26

`spawn` の本体で、外の配列の要素を通して `sealed struct` のフィールドに代入する形は、[sealed.hidden] と、親の実体の書き換えの [parallel.write]（主位置は `=`）の両方に当たる。`parallel` の中の違反は [parallel.selection] の検査の順で選ぶ。親の実体の書き換えは本体の検査より先に判定するので、[parallel.write] を報告する。[sealed.hidden] は本体の検査で見つかる。

```suz
use lib

fn main() -> u8 {
    fix vs = new #[lib.make()]
    parallel {
        spawn {
            vs.[0]#pitch = 2
        }
    }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fix DEFAULT: Voice = Voice { pitch: 1 }
fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-057 別のspawnが読む束縛を通したフィールドへの代入は、parallel.writeを報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[sealed.hidden]`、`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 10:13

別の `spawn` が読む外の束縛 `v` を通して `sealed struct` のフィールドに代入する形は、[parallel.write] と [sealed.hidden] の両方に当たり、主位置はどちらも代入先の先頭 `v` である。子どうしの衝突は本体の検査より先に判定するので（[parallel.selection]）、[parallel.write] を報告する。

```suz
use lib

fn main() -> u8 {
    var v = lib.make()
    parallel {
        spawn {
            fix a = v
        }
        spawn {
            v#pitch = 2
        }
    }
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```

### sealed-058 参照の仮引数を通したフィールドへの代入は、parallel.writeを報告する
- 主根拠：`[parallel.selection]`
- 補助根拠：`[sealed.hidden]`、`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 6:13

`spawn` が 1 つだけでも、`mut` の参照の仮引数 `p` を通した代入は、親の実体の書き換えとして [parallel.write] に当たる。親の実体の書き換えは本体の検査より先に判定するので（[parallel.selection]）、[parallel.write] を報告する。

```suz
use lib

fn g(p: mut lib.Voice) -> u8 {
    parallel {
        spawn {
            p#pitch = 2
        }
    }
    return 0
}

fn main() -> u8 {
    return 0
}
```

**ファイル `lib.sif`：**

```suz
sealed struct Voice {
    pitch: i32,
}

fn make() -> Voice
```

**ファイル `lib.suz`：**

```suz
impl fn make() -> Voice {
    return Voice { pitch: 1 }
}
```
