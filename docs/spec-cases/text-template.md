# symbolとtext（テンプレート・追記・textbuf・寿命）

[目次と書式](../spec-cases.md)

### text-069 直接のtext引数は各呼び出しでtextbufを省略できる
- 主根拠：`[text.argument-template]`
- 補助根拠：`[arith.exact-use]`
- 結果：正常終了

丸括弧付きのテンプレートも対象とする。返されたtextは呼び出し後も現在の作業領域で利用できる。

```suz
fn keep(s: text) -> text { return s }
struct Label { value: text }
fn Label.echo(s: text) -> text { return s }
fn Label#save(s: text) -> void { self#value = s }
fnshape Keep(text) -> text
fn apply(f: fn Keep, n: i32) -> text { return f("n=${n}") }
fn main() -> u8 {
    fix n: i32 = 7
    fix saved = keep((("n=${n}")))
    if saved != "n=7" { return 1 }
    var label = Label { value: "" }
    if label.echo("n=${n}") != saved { return 2 }
    label#save("n=${n}")
    if label.value != saved { return 3 }
    fix f: static fn Keep = fn keep
    if f("n=${n}") != saved { return 4 }
    if apply(fn [](s: text) -> text { return s }, n) != saved { return 5 }
    fix wide: i32 = 2147483647
    if keep("${wide + 1}") != "2147483648" { return 6 }
    return 0
}
```

### text-070 text引数でも分岐の腕にはtextbufを書く
- 主根拠：`[text.argument-template]`
- 補助根拠：`[symbol.template]`
- 結果：コンパイルエラー `[symbol.template]` 4:32

```suz
fn keep(s: text) -> text { return s }
fn main() -> u8 {
    fix n: i32 = 7
    fix s = keep(ifexpr true { "n=${n}" } else { "" })
    return 0
}
```

### text-071 確定した型引数がtextなら直接テンプレートを渡せる
- 主根拠：`[text.argument-template]`
- 補助根拠：`[generic.inference]`
- 結果：正常終了

```suz
fn keep[T](s: T) -> T { return s }
fn first[T](a: T, b: T) -> T { return a }
struct Box[T] { value: T }
fn Box[T].echo(s: T) -> T { return s }
fn Box[T]#save(s: T) -> void { self#value = s }
fn main() -> u8 {
    fix n: i32 = 7
    fix t: text = "known"
    if keep[text]("${n}") != "7" { return 1 }
    if first("${n}", t) != "7" { return 2 }
    if first(t, "${n}") != t { return 3 }
    var box = Box[text] { value: "" }
    if box.echo("${n}") != "7" { return 4 }
    box#save("${n}")
    if box.value != "7" { return 5 }
    fix f = fn keep[text]
    if f("${n}") != "7" { return 6 }
    return 0
}
```

### text-072 実行時テンプレートだけから未確定の型引数をtextにしない
- 主根拠：`[text.argument-template]`
- 補助根拠：`[generic.inference]`
- 結果：コンパイルエラー `[generic.inference]` 4:13

```suz
fn keep[T](s: T) -> T { return s }
fn main() -> u8 {
    fix n: i32 = 7
    fix s = keep("${n}")
    return 0
}
```

### text-073 省略形でも内側の作業領域から外側へ保存できない
- 主根拠：`[text.argument-template]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 5:13

```suz
fn keep(s: text) -> text { return s }
fn main() -> u8 {
    fix n: i32 = 7
    var saved: text = ""
    arena { saved = keep("${n}") }
    return 0
}
```

### text-074 反復ごとに回収しない省略形の確保を警告する
- 主根拠：`[text.argument-template]`
- 補助根拠：`[arena.loop-allocation]`
- 結果：正常終了 / 警告：`[arena.loop-allocation]` 4:31

```suz
fn take(s: text) -> void {}
fn main() -> u8 {
    arena {
        for n in 0..<2 { take("${n}") }
    }
    return 0
}
```

### text-075 各反復の内側の作業領域へ組み立てれば警告しない
- 主根拠：`[text.argument-template]`
- 補助根拠：`[arena.loop-allocation]`
- 結果：正常終了

```suz
fn take(s: text) -> void {}
fn main() -> u8 {
    for n in 0..<2 { arena { take("${n}") } }
    return 0
}
```

### text-076 呼び出し先を保持してから引数と埋め込みを左から評価する
- 主根拠：`[text.argument-template]`
- 補助根拠：`[fn.value-evaluation]`、`[fn.call]`
- 結果：正常終了

```suz
fnshape Take(text, i32) -> bool
struct State { target: static fn Take, trace: i32 }
fn original(s: text, n: i32) -> bool { return s == "23" && n == 4 }
fn changed(s: text, n: i32) -> bool { return false }
fn pick(p: mut State) -> static fn Take {
    p#trace = 1
    return p.target
}
fn next(p: mut State, n: i32) -> i32 {
    p#target = fn changed
    p#trace = p.trace * 10 + n
    return n
}
fn main() -> u8 {
    fix p = new State { target: fn original, trace: 0 }
    if not pick(p)("${next(p, 2)}${next(p, 3)}", next(p, 4)) { return 1 }
    if p.trace != 1234 { return 2 }
    return 0
}
```

### text-077 埋め込みの失敗後は後続引数と本体を評価しない
- 主根拠：`[text.argument-template]`
- 補助根拠：`[text.buffer-failure]`
- 結果：パニック `[rt.div-zero]` 1:40

```suz
fn divide(zero: i32) -> i32 { return 1 / zero }
fn later() -> i32 {
    log info "later"
    return 2
}
fn take(s: text, n: i32) -> void { log info "body" }
fn main() -> u8 {
    take("${divide(0)}${later()}", later())
    return 0
}
```

### text-078 定数テンプレートとsymbol要求を省略形の確保へ変えない
- 主根拠：`[text.argument-template]`
- 補助根拠：`[symbol.template]`
- 結果：正常終了

```suz
fn keep(s: text) -> text { return s }
fn intern(s: symbol) -> symbol { return s }
fn main() -> u8 {
    var saved: text = ""
    arena { saved = keep("n=${1 + 2}") }
    if saved != "n=3" { return 1 }
    fix n: i32 = 3
    fix s = intern("n=${n}")
    if s != saved { return 2 }
    return 0
}
```

### text-079 演算子のオペランドは直接の実引数に含めない
- 主根拠：`[text.argument-template]`
- 補助根拠：`[symbol.template]`
- 結果：コンパイルエラー `[symbol.template]` 5:35

```suz
struct Label { value: text }
fn Label.+(s: text) -> text { return s }
fn main() -> u8 {
    fix n: i32 = 7
    fix s = Label { value: "" } + "${n}"
    return 0
}
```

### text-024 symbol生成でも埋め込みを左から右へ1回ずつ評価する
- 主根拠：`[symbol.interpolation]`
- 結果：正常終了

```suz
fn piece(value: u8) -> symbol {
    log info "${value}"
    return "${value}"
}
fn main() -> u8 {
    fix value: symbol = "${piece(1)}:${piece(2)}"
    if value == "1:2" { return 0 }
    return 1
}
```

**標準エラー：**

```text
info text-024.suz:2: 1
info text-024.suz:2: 2
```

### text-025 symbolをログへ埋め込む
- 主根拠：`[log.fragments]`
- 結果：正常終了

```suz
fn main() -> u8 {
    fix message = "Hello"
    log info "${message}"
    fix count = 1
    log info "count: ${count}"
    return 0
}
```

**標準エラー：**

```text
info text-025.suz:3: Hello
info text-025.suz:5: count: 1
```

### text-037 関数から返るtextの利用期間を内側の作業領域から延ばさない
- 主根拠：`[arena.return-lifetime]`
- 結果：コンパイルエラー `[arena.return-lifetime]` 3:20

```suz
fn identity(t: text) -> text { return t }
fn invalid(t: text) -> text {
    arena { return identity(t) }
}
fn main() -> u8 { return 0 }
```

### text-038 c_bytesへ変えても戻り値の利用期間は延びない
- 主根拠：`[arena.return-lifetime]`
- 結果：コンパイルエラー `[arena.return-lifetime]` 5:20

```suz
fn bytes(t: text) -> *const void {
    trusted { return c_bytes t }
}
fn invalid(t: text) -> *const void {
    arena { return bytes(t) }
}
fn main() -> u8 { return 0 }
```

### text-039 静的な文字列の参照は内側の関数呼び出しで短命にならない
- 主根拠：`[arena.return-lifetime]`
- 結果：正常終了

```suz
struct Message { body: text }
fn identity(t: text) -> text { return t }
fn bytes(t: text) -> *const void {
    trusted { return c_bytes t }
}
fn main() -> u8 {
    var saved = Message { body: "" }
    trusted {
        var p = c_bytes ""
        arena {
            saved#body = identity("static")
            p = bytes(saved.body)
        }
    }
    if saved.body == "static" { return 0 }
    return 1
}
```

### text-040 symbolを要求する場所だけで実行時テンプレートをインターン化する
- 主根拠：`[symbol.template]`
- 結果：正常終了

```suz
struct Label { name: symbol }
fn echo(s: symbol) -> symbol { return s }
fn make(n: u8) -> symbol { return "${n}" }
fn main() -> u8 {
    fix n: u8 = 3
    var s: symbol = "${n}"
    s = "${n}x"
    fix item = Label { name: "${n}" }
    fix changed = item with { name: "${n}x" }
    fix items: #[symbol] = new #["${n}", "${n}x"]
    fix choice: symbol = ifexpr true { "${n}" } else { "${n}x" }
    fix selected: symbol = matchexpr true { true => "${n}"
false => "${n}x" }
    if s != "3x" || changed.name != s || items.[1] != s { return 1 }
    if choice != echo("${n}") || selected != make(n) { return 2 }
    fix joined = ifexpr true { "static" } else { s }
    if joined != "static" { return 3 }
    match choice { "3" => {}
_ => { return 4 } }
    return 0
}
```

### text-041 型指定なしの実行時テンプレートにはtextbufが必要
- 主根拠：`[symbol.template]`
- 結果：コンパイルエラー `[symbol.template]` 4:13

```suz
fn main() -> u8 {
    fix n: u8 = 1
    fix s: symbol = "name"
    fix t = "${n}"
    return 0
}
```

### text-042 asの変換先はテンプレートの要求型にならない
- 主根拠：`[symbol.template]`
- 結果：コンパイルエラー `[symbol.template]` 4:13

```suz
fn main() -> u8 {
    fix n: u8 = 1
    fix s: symbol = "name"
    fix t = "${n}" as symbol
    return 0
}
```

### text-045 textbuf内の入れ子テンプレートにも生成先が必要
- 主根拠：`[symbol.template]`
- 結果：コンパイルエラー `[symbol.template]` 4:24

```suz
fn main() -> u8 {
    fix n: u8 = 1
    fix s: symbol = "name"
    fix t = textbuf "${"${n}"}"
    return 0
}
```

### text-047 作業領域のtextを外側へ保存しない
- 主根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 3:13

```suz
fn main() -> u8 {
    var saved: text = ""
    arena { saved = textbuf "inner" }
    return 0
}
```

### text-048 切り出してもtextの寿命は延びない
- 主根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 3:13

```suz
fn main() -> u8 {
    var saved: text = ""
    arena { saved = (textbuf "inner").[1:] or "" }
    return 0
}
```

### text-051 c_bytesもtextの実体の寿命に従う
- 主根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 4:17

```suz
fn main() -> u8 {
    trusted {
        var saved = c_bytes ""
        arena { saved = c_bytes textbuf "inner" }
    }
    return 0
}
```

### text-052 反復ごとに回収しないtextbufの確保を警告する
- 主根拠：`[arena.loop-allocation]`
- 結果：正常終了 / 警告：`[arena.loop-allocation]` 2:30

```suz
fn main() -> u8 {
    for i in 0..<2 { fix t = textbuf "${i}" }
    return 0
}
```

### text-053 追記しても取得済みの別名と切り出しの内容を変えない
- 主根拠：`[text.append-storage]`
- 結果：正常終了

```suz
fn main() -> u8 {
    var a = textbuf[32] "あb"
    var b = a
    fix old = a
    b <- " B"
    a <- " A"
    if a != "あb A" || b != "あb B" || old != "あb" { return 1 }
    var suffix = b.[1:] or b
    suffix <- suffix
    if suffix != "b Bb B" || b != "あb B" { return 2 }
    var empty = textbuf ""
    empty <- "x"
    empty <- empty
    empty <- ""
    if empty != "xx" { return 3 }
    return 0
}
```

### text-054 関数を通る現在の作業領域の前提を実引数で満たす
- 主根拠：`[text.append-arena]`
- 結果：正常終了

```suz
struct Message { body: text }
fn append(t: text) -> text {
    var result = t
    result <- "!"
    return result
}
fn forward(t: text) -> text { return append(t) }
fnshape Transform(text) -> text
fn apply(f: fn Transform, t: text) -> text { return f(t) }
fn repeat(t: text, n: i32) -> text {
    if n == 0 { return t }
    return repeat(append(t), n - 1)
}
fn change(p: mut Message) -> void { p#body <- "?" }
fn main() -> u8 {
    fix t = textbuf "Hello"
    fix p = new Message { body: forward(t) }
    change(p)
    if apply(fn forward, t) != "Hello!" || repeat(t, 2) != "Hello!!" { return 3 }
    if p.body != "Hello!?" || t != "Hello" { return 1 }
    arena {
        var copied = textbuf t
        copied <- " inner"
        if copied != "Hello inner" { return 2 }
    }
    return 0
}
```

### text-055 追記先を一度評価し旧値を保存してから埋め込みを評価する
- 主根拠：`[text.append]`
- 結果：正常終了

```suz
struct Message { body: text, n: i32 }
fn target(p: mut Message) -> mut Message {
    p#n += 1
    return p
}
fn part(p: mut Message) -> i32 {
    p#n += 1
    p#body <- "x"
    return p.n
}
fn main() -> u8 {
    fix p = new Message { body: textbuf[32] "A", n: 0 }
    target(p)#body <- ("${part(p)}:${part(p)}")
    if p.n != 3 || p.body != "A2:3" { return 1 }
    var item = Message { body: textbuf "B", n: 0 }
    item#body <- "C"
    fix value = new textbuf "D"
    #value <- "E"
    if item.body != "BC" || .value != "DE" { return 2 }
    fix texts = new #[textbuf "F"]
    texts#[0] <- "G"
    if texts.[0] != "FG" { return 3 }
    return 0
}
```

### text-056 静的なtextには空文字列も追記できない
- 主根拠：`[text.append-arena]`
- 結果：コンパイルエラー `[text.append-arena]` 3:7

```suz
fn main() -> u8 {
    var t = "static"
    t <- ""
    return 0
}
```

### text-057 外側の実体は内側で宣言した変数にコピーしても追記できない
- 主根拠：`[text.append-arena]`
- 結果：コンパイルエラー `[text.append-arena]` 5:15

```suz
fn main() -> u8 {
    fix t = textbuf "outer"
    arena {
        var local = t
        local <- "x"
    }
    return 0
}
```

### text-058 追記する関数へ静的なtextを渡せない
- 主根拠：`[text.append-arena]`
- 結果：コンパイルエラー `[text.append-arena]` 8:18

```suz
fn append(t: text) -> text {
    var result = t
    result <- "!"
    return result
}
fn forward(t: text) -> text { return append(t) }
fn main() -> u8 {
    fix result = forward("static")
    return 0
}
```

### text-059 symbolから借りたtextには追記できない
- 主根拠：`[text.append-arena]`
- 結果：コンパイルエラー `[text.append-arena]` 4:7

```suz
fn main() -> u8 {
    fix s: symbol = "symbol"
    var t: text = s
    t <- "x"
    return 0
}
```

### text-060 分岐の一方が静的textなら現在の作業領域にあると判定しない
- 主根拠：`[text.append-arena]`
- 結果：コンパイルエラー `[text.append-arena]` 7:7

```suz
fn choose(t: text, yes: bool) -> text {
    if yes { return t }
    return "static"
}
fn main() -> u8 {
    var t = choose(textbuf "arena", true)
    t <- "x"
    return 0
}
```

### text-061 symbolを追記先にできない
- 主根拠：`[text.append]`
- 結果：コンパイルエラー `[text.append]` 3:7

```suz
fn main() -> u8 {
    var s: symbol = "symbol"
    s <- "x"
    return 0
}
```

### text-062 追記の左辺は書き込み可能でなければならない
- 主根拠：`[var.fix-assign]`
- 結果：コンパイルエラー `[var.fix-assign]` 3:5

```suz
fn main() -> u8 {
    fix t = textbuf "fixed"
    t <- "x"
    return 0
}
```

### text-063 追記の右辺の失敗時は更新せず関数から戻る
- 主根拠：`[text.append]`
- 結果：正常終了

```suz
struct Message { body: text }
fn update(p: mut Message, t: text, end: i32) -> i32 {
    p#body <- t.[:end] or return 7
    return 0
}
fn main() -> u8 {
    fix p = new Message { body: textbuf "A" }
    if update(p, "BC", 9) != 7 || p.body != "A" { return 1 }
    if update(p, "BC", 1) != 0 || p.body != "AB" { return 2 }
    return 0
}
```

### text-064 反復の外へ残らない追記による確保を警告する
- 主根拠：`[arena.loop-allocation]`
- 結果：正常終了 / 警告：`[arena.loop-allocation]` 5:11

```suz
fn main() -> u8 {
    fix base = textbuf "A"
    for i in 0..<2 {
        var t = base
        t <- "${i}"
    }
    for i in 0..<2 {
        arena {
            var t = textbuf "A"
            t <- "${i}"
        }
    }
    return 0
}
```

### text-066 空白のないx<-1は比較ではなく追記として読む
- 主根拠：`[text.append]`
- 補助根拠：`[src.longest-match]`
- 結果：コンパイルエラー `[text.append]` 3:9

```suz
fn main() -> u8 {
    fix x: i32 = 0
    if x<-1 { return 1 }
    return 0
}
```

### text-080 構造体と配列をログに表示する
- 主根拠：`[symbol.value-format]`
- 補助根拠：`[symbol.interpolation]`・`[array.enum-type]`・`[array.soa-type]`
- 結果：正常終了

多次元配列は内側の次元を角括弧だけで囲む。添字の型の次元は、列挙子の宣言順・値域の最小値から順に表示する。SoA配列も論理的な要素の並びで、配列参照を要素に持つ配列は各要素を`.[...]`で表示する。

```suz
struct Point { x: i32, y: i32 }
enum Wave: u8 { Sine, Saw }
range Lane: i8 = -1..=1
fn main() -> u8 {
    arena {
        fix p = Point { x: 1, y: -2 }
        fix grid = new #[0; 2, 3]
        fix waves: #[i32; Wave] = new #[Wave.Sine: 1, Wave.Saw: 2]
        fix lanes: #[i32; Lane] = new #[-1, 0, 1]
        fix packed: soa #[Point] = new soa #[Point { x: 1, y: 2 }; 2]
        fix rows: .[.[i32]] = .[.[1], .[2, 3]]
        fix empty: .[i32] = .[]
        fix missing: .[i32]? = nil
        log info "${p} ${grid}"
        log info "${waves} ${lanes} ${packed}"
        log info "${rows} ${empty} ${missing}"
    }
    return 0
}
```

**標準エラー：**

```text
info text-080.suz:14: Point { x: 1, y: -2 } .[[0, 0, 0], [0, 0, 0]]
info text-080.suz:15: .[1, 2] .[-1, 0, 1] .[Point { x: 1, y: 2 }, Point { x: 1, y: 2 }]
info text-080.suz:16: .[.[1], .[2, 3]] .[] nil
```

### text-081 入れ子の中の文字列・文字・列挙型を区切れる形で表示する
- 主根拠：`[symbol.value-format]`
- 補助根拠：`[symbol.escape]`・`[char.literal]`・`[error.ops]`
- 結果：正常終了

入れ子の中のtext・symbolは二重引用符で囲んでエスケープし、charは文字リテラル、列挙型・エラー型は型名を付けて表示する。最上位の埋め込みの表示は変わらない。

```suz
enum Wave: u8 { Sine, Saw }
error ReadError { Missing }
struct Tag { name: text, key: symbol, mark: char, kana: char, wave: Wave, failure: ReadError }
fn main() -> u8 {
    fix tag = Tag { name: "a\"b\\c\n\${x}", key: "k" as symbol, mark: \a, kana: \あ, wave: Wave.Saw, failure: ReadError.Missing }
    log info "${tag}"
    log info "${tag.name} ${tag.wave}"
    return 0
}
```

**標準エラー：**

```text
info text-081.suz:6: Tag { name: "a\"b\\c\n\${x}", key: "k", mark: \a, kana: \u{3042}, wave: Wave.Saw, failure: ReadError.Missing }
info text-081.suz:7: a"b\c
${x} Saw
```

### text-082 symbol・textbuf・追記でも同じ形式で表示する
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[symbol.value-format]`・`[text.buffer]`・`[text.append]`
- 結果：正常終了

型引数を持つ構造体は、型引数を付けた型名で表示する。`Box[Box[i32]]`は同じ型へ戻らないため表示できる。

```suz
struct Point { x: i32, y: i32 }
struct Box[T] { value: T }
fn main() -> u8 {
    arena {
        fix p = Point { x: 1, y: 2 }
        fix nested = Box[Box[i32]] { value: Box[i32] { value: 3 } }
        fix key: symbol = "${p}"
        fix built = textbuf "${nested}"
        var line = textbuf "a="
        fix pair = new .[p, p]
        line <- "${pair}"
        log info "${key} ${built} ${line}"
        if len built != 46 { return 1 }
    }
    return 0
}
```

**標準エラー：**

```text
info text-082.suz:12: Point { x: 1, y: 2 } Box[Box[i32]] { value: Box[i32] { value: 3 } } a=.[Point { x: 1, y: 2 }, Point { x: 1, y: 2 }]
```

### text-083 配列の埋め込みは要素を複製しない
- 主根拠：`[symbol.display-snapshot]`
- 補助根拠：`[log.evaluation]`・`[array.value]`
- 結果：正常終了

最初の`${a}`は参照と寸法だけを保持するため、後の埋め込みの評価が変えた要素を表示する。

```suz
fn change(a: #[i32]) -> i32 {
    a#[0] = 9
    return 0
}
fn main() -> u8 {
    arena {
        fix a: #[i32] = new #[1, 2]
        log info "${a} ${change(a)} ${a}"
    }
    return 0
}
```

**標準エラー：**

```text
info text-083.suz:8: .[9, 2] 0 .[9, 2]
```

### text-084 ポインタのフィールドを持つ構造体は表示できない
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[arena.ptr-operations]`
- 結果：コンパイルエラー `[symbol.interpolation]` 6:21

主診断位置は埋め込みの式で、表示できないフィールドの宣言を関連診断で示す。

```suz
struct Cell { v: i32 }
struct Holder { n: i32, cell: mut Cell }
fn main() -> u8 {
    arena {
        fix h = Holder { n: 1, cell: new Cell { v: 2 } }
        log info "${h}"
    }
    return 0
}
```

### text-085 同じ型へ戻る構造体は表示できない
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[log.filter]`
- 結果：コンパイルエラー `[symbol.interpolation]` 4:18

値がnilでも表示可能型としない。既定の設定で除外される`log debug`でも、型は検査する。関連診断は同じ型へ戻るフィールドの宣言を示す。

```suz
struct Node { value: i32, children: #[Node]? }
fn main() -> u8 {
    fix leaf = Node { value: 1, children: nil }
    log debug "${leaf}"
    return 0
}
```

### text-086 ログに構造体を埋め込む
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[symbol.value-format]`
- 結果：正常終了

すべてのフィールドが表示可能型の構造体は、型名とフィールドを表示する。

```suz
struct Point { x: i32 }
fn main() -> u8 {
    fix p = Point { x: 1 }
    log info "${p}"
    return 0
}
```

**標準エラー：**

```text
info text-086.suz:4: Point { x: 1 }
```

### text-087 配列参照をログのテンプレートに埋め込む
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[array.readonly]`・`[symbol.value-format]`
- 結果：正常終了

要素型が表示可能型の配列参照は、全要素を表示する。

```suz
fn main() -> u8 {
    fix a: .[i32] = .[1]
    log info "v=${a}"
    return 0
}
```

**標準エラー：**

```text
info text-087.suz:3: v=.[1]
```

### text-088 panicに構造体と配列を埋め込む
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[panic.stmt]`・`[symbol.value-format]`
- 結果：正常終了 101

```suz
struct Pt { x: i32 }
fn main() -> u8 {
    fix p = Pt { x: 4 }
    fix a: .[i32] = .[1, 2]
    panic "p=${p} a=${a}"
}
```

**標準エラー：**

```text
panic text-088.suz:5:5: p=Pt { x: 4 } a=.[1, 2]
```

### text-089 or panicに構造体と配列を埋め込む
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[err.or-panic]`・`[symbol.value-format]`
- 結果：正常終了 101

```suz
struct Pt { x: i32 }
error Fault { Bad }
fn risky() -> i32 or Fault { fail Fault.Bad }
fn main() -> u8 {
    fix p = Pt { x: 5 }
    fix a: .[i32] = .[1, 2]
    fix v = risky() or panic "p=${p} a=${a}"
    return 0
}
```

**標準エラー：**

```text
panic text-089.suz:7:24: p=Pt { x: 5 } a=.[1, 2]
```

### text-090 入れ子のtextのNULと制御文字をエスケープする
- 主根拠：`[symbol.value-format]`
- 結果：正常終了

```suz
struct Note { body: text }
fn main() -> u8 {
    fix n = Note { body: "a\0b\u{1}" }
    log info "${n}"
    return 0
}
```

**標準エラー：**

```text
info text-090.suz:4: Note { body: "a\0b\u{1}" }
```

### text-091 関数値のフィールドを持つ構造体は表示できない
- 主根拠：`[symbol.interpolation]`
- 結果：コンパイルエラー `[symbol.interpolation]` 6:17

関連診断は表示できないフィールドの宣言を示す。

```suz
fnshape Act() -> void
struct Hook { run: static fn Act }
fn idle() -> void {}
fn main() -> u8 {
    fix hook = Hook { run: fn idle }
    log info "${hook}"
    return 0
}
```

### text-092 C固有型のフィールドを持つ構造体は表示できない
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[ffi.c-integer]`
- 結果：コンパイルエラー `[symbol.interpolation]` 4:17

```suz
struct Holder { n: _int }
fn main() -> u8 {
    fix h = Holder { n: 1 }
    log info "${h}"
    return 0
}
```

### text-093 *const voidのフィールドを持つ構造体は表示できない
- 主根拠：`[symbol.interpolation]`
- 結果：コンパイルエラー `[symbol.interpolation]` 2:42

値を作らなくても、埋め込みの式の型で拒否する。

```suz
struct Holder { p: *const void }
fn show(h: Holder) -> void { log info "${h}" }
fn main() -> u8 { return 0 }
```

### text-094 トップレベルの定数配列をtextbufに埋め込む
- 主根拠：`[symbol.interpolation]`
- 補助根拠：`[text.buffer]`・`[symbol.value-format]`
- 結果：正常終了

v0.3.11 の array-022 では拒否していた入力である。

```suz
fix VALUES: .[i32] = .[1, 2]
fn main() -> u8 {
    fix message = textbuf "v=${VALUES}"
    log info "${message}"
    return 0
}
```

**標準エラー：**

```text
info text-094.suz:4: v=.[1, 2]
```
