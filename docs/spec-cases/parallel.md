# 構造化並行

[目次と書式](../spec-cases.md)

### parallel-001 子が外の別々のvarへ書き、完了後に親が読む
- 主根拠：`[parallel.decl]`
- 補助根拠：`[parallel.write]`
- 結果：正常終了 16

`parallel` は、すべての `spawn` の完了を待ってから次の文へ進む。

```suz
fn work(n: i32) -> i32 {
    var total: i32 = 0
    for i in 0..<n { total = total + i }
    return total
}
fn main() -> u8 {
    fix n: i32 = 4
    var a: i32 = 0
    var b: i32 = 0
    parallel {
        spawn { a = work(n) }
        spawn { b = work(n + 1) }
    }
    return (a + b) as u8 or 0
}
```

### parallel-002 parallelを入れ子にする
- 主根拠：`[parallel.decl]`
- 結果：正常終了 7

孫の書き込みは子の完了までに、子の書き込みは `parallel` の完了までに親から見える。

```suz
fn main() -> u8 {
    var a: i32 = 0
    var b: i32 = 0
    var c: i32 = 0
    parallel {
        spawn { a = 1 }
        spawn {
            parallel {
                spawn { b = 2 }
                spawn { c = 4 }
            }
        }
    }
    return (a + b + c) as u8 or 0
}
```

### parallel-003 値ブロックの中にparallelを書く
- 主根拠：`[parallel.place]`
- 結果：コンパイルエラー `[parallel.place]` 3:9

```suz
fn main() -> u8 {
    fix x: u8 = expr {
        parallel { spawn { log info "x" } }
        0
    }
    return x
}
```

### parallel-004 deferの本体にparallelを書く
- 主根拠：`[parallel.place]`
- 補助根拠：`[defer.decl]`
- 結果：コンパイルエラー `[parallel.place]` 2:13

```suz
fn main() -> u8 {
    defer { parallel { spawn { log info "x" } } }
    return 0
}
```

### parallel-005 parallelの本体にspawn以外の文を書く
- 主根拠：`[parallel.decl]`
- 結果：コンパイルエラー `[parallel.decl]` 3:9

```suz
fn main() -> u8 {
    parallel {
        log info "x"
    }
    return 0
}
```

### parallel-006 parallelの外にspawnを書く
- 主根拠：`[parallel.decl]`
- 結果：コンパイルエラー `[parallel.decl]` 2:5

```suz
fn main() -> u8 {
    spawn { log info "x" }
    return 0
}
```

### parallel-007 spawnの本体からreturnで抜ける
- 主根拠：`[parallel.escape]`
- 結果：コンパイルエラー `[parallel.escape]` 3:17

```suz
fn main() -> u8 {
    parallel {
        spawn { return 1 }
    }
    return 0
}
```

### parallel-008 spawnの外のループをbreakで終える
- 主根拠：`[parallel.escape]`
- 結果：コンパイルエラー `[parallel.escape]` 4:33

```suz
fn main() -> u8 {
    for i in 0..<3 {
        parallel {
            spawn { if i == 1 { break } }
        }
    }
    return 0
}
```

### parallel-009 spawnの本体からor returnで抜ける
- 主根拠：`[parallel.escape]`
- 結果：コンパイルエラー `[parallel.escape]` 4:34

```suz
fn main() -> u8 {
    var x: u8 = 0
    parallel {
        spawn { x = 300 as u8 or return 1 }
    }
    return x
}
```

### parallel-010 spawnの本体の中で開いたループをbreakで終える
- 主根拠：`[parallel.escape]`
- 結果：正常終了 6

```suz
fn main() -> u8 {
    var total: i32 = 0
    parallel {
        spawn {
            for i in 0..<10 {
                if i == 4 { break }
                total = total + i
            }
        }
    }
    return total as u8 or 0
}
```

### parallel-011 読み取り専用の参照として配列を共有する
- 主根拠：`[parallel.share]`
- 補助根拠：`[parallel.order]`
- 結果：正常終了 10

書き換え可能な配列 `a` は、子の中では読み取り専用の参照として扱う。親で分かった長さは、子の添字の証明に使える。

```suz
fn sum(a: .[i32; n]) -> i32 {
    var s: i32 = 0
    for i in 0..<n { s = s + a.[i] }
    return s
}
fn main() -> u8 {
    arena {
        fix a = new #[1 as i32, 2 as i32, 3 as i32]
        var x: i32 = 0
        var y: i32 = 0
        parallel {
            spawn { x = sum(a) }
            spawn { y = a.[0] + a.[2] }
        }
        return (x + y) as u8 or 0
    }
}
```

### parallel-012 共有した配列を書き換え可能な仮引数へ渡す
- 主根拠：`[parallel.share]`
- 補助根拠：`[type.expected]`
- 結果：コンパイルエラー `[type.expected]` 6:25

子の中の `a` は読み取り専用の参照 `.[i32]` である。

```suz
fn set(a: #[i32]) -> void { a#[0] = 9 }
fn main() -> u8 {
    arena {
        fix a = new #[1 as i32, 2 as i32]
        parallel {
            spawn { set(a) }
        }
    }
    return 0
}
```

### parallel-013 参照の先のフィールドから書き換え可能な参照に届く値を共有する
- 主根拠：`[parallel.share]`
- 結果：コンパイルエラー `[parallel.share]` 7:29

```suz
struct Holder { p: mut i32 }
fn main() -> u8 {
    arena {
        fix target: mut i32 = new (1 as i32)
        fix h: ref Holder = new Holder { p: target }
        parallel {
            spawn { fix q = h.p }
        }
    }
    return 0
}
```

### parallel-014 書き換え可能な参照を要素に持つ配列を共有する
- 主根拠：`[parallel.share]`
- 結果：コンパイルエラー `[parallel.share]` 6:29

```suz
fn main() -> u8 {
    arena {
        fix x: mut i32 = new (1 as i32)
        fix rows: .[mut i32] = new #[x]
        parallel {
            spawn { fix r = rows }
        }
    }
    return 0
}
```

### parallel-015 型引数の値を共有する
- 主根拠：`[parallel.share]`
- 結果：コンパイルエラー `[parallel.share]` 5:21

```suz
fn both[T](x: T) -> u8 {
    var copy: u8 = 0
    parallel {
        spawn {
            fix y = x
            copy = 1
        }
    }
    return copy
}
fn main() -> u8 { return both(1 as i32) }
```

### parallel-016 ある子が書くvarを別の子が読む
- 主根拠：`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 6:21

```suz
fn main() -> u8 {
    var a: i32 = 0
    var b: i32 = 0
    parallel {
        spawn { a = 1 }
        spawn { b = a + 1 }
    }
    return 0
}
```

### parallel-017 2つの子が同じ構造体の別のフィールドへ書く
- 主根拠：`[parallel.write]`
- 補助根拠：`[assign.target]`
- 結果：コンパイルエラー `[parallel.write]` 6:17

判定は変数単位で、別のフィールドへの書き込みも同じ変数への書き込みとして扱う。

```suz
struct Pair { x: i32, y: i32 }
fn main() -> u8 {
    var p = Pair { x: 0, y: 0 }
    parallel {
        spawn { p#x = 1 }
        spawn { p#y = 2 }
    }
    return 0
}
```

### parallel-018 クロージャの参照キャプチャーで外のvarへ書く
- 主根拠：`[parallel.write]`
- 補助根拠：`[closure.capture-list]`
- 結果：コンパイルエラー `[parallel.write]` 7:25

```suz
fnshape Step() -> void
fn call(f: fn Step) -> void { f() }
fn main() -> u8 {
    var n: i32 = 0
    parallel {
        spawn { call(fn [var n]() -> void { n = 1 }) }
        spawn { fix m = n }
    }
    return 0
}
```

### parallel-019 共有した配列の要素を書き換える
- 主根拠：`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 5:27

```suz
fn main() -> u8 {
    arena {
        fix a = new #[1 as i32, 2 as i32]
        parallel {
            spawn { a#[0] = 5 }
        }
    }
    return 0
}
```

### parallel-020 代入する外のvarの以前の参照を読む
- 主根拠：`[parallel.write]`
- 補助根拠：`[parallel.share]`
- 結果：コンパイルエラー `[parallel.write]` 7:21

書き換え可能な参照を保持する `a` へ代入する子では、`a` を代入の左辺以外に書けない。

```suz
fn set(a: #[i32]) -> void { a#[0] = 9 }
fn main() -> u8 {
    arena {
        var a = new #[1 as i32, 2 as i32]
        parallel {
            spawn {
                set(a)
                a = new #[3 as i32]
            }
        }
    }
    return 0
}
```

### parallel-076 代入する外のvarの以前の参照を通して書き換える
- 主根拠：`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 6:23

外の `var` に新しい参照を代入する子でも、代入の前にその変数が指していた親の実体は、書き換えられない。

```suz
fn main() -> u8 {
    arena {
        var a = new #[1 as i32, 2 as i32]
        parallel {
            spawn {
                a#[0] = 9
                a = new #[3 as i32]
            }
        }
    }
    return 0
}
```

### parallel-021 子で作ったtextを外のvarへ代入する
- 主根拠：`[parallel.arena]`
- 結果：正常終了

子の中で確保した実体は、`parallel` を囲む作業領域の終了まで使える。

```suz
fn main() -> u8 {
    var first: text = ""
    var second: text = ""
    parallel {
        spawn {
            var t: text = textbuf "a"
            t <- "b"
            first = t
        }
        spawn { second = textbuf "c${1 + 2}" }
    }
    log info "${first}${second}"
    return 0
}
```

**標準エラー：**

```text
info parallel-021.suz:12: abc3
```

### parallel-022 完了後に子で作ったtextへ追記する
- 主根拠：`[parallel.arena]`
- 補助根拠：`[text.append-arena]`
- 結果：正常終了

完了後、子の実体は親の現在の作業領域の実体として扱う。

```suz
fn main() -> u8 {
    var first: text = textbuf ""
    parallel {
        spawn { first = textbuf "ab" }
    }
    first <- "c"
    log info "${first}"
    return 0
}
```

**標準エラー：**

```text
info parallel-022.suz:7: abc
```

### parallel-023 外で作ったtextへ子の中で追記する
- 主根拠：`[parallel.arena]`
- 補助根拠：`[text.append-arena]`
- 結果：コンパイルエラー `[text.append-arena]` 4:19

```suz
fn main() -> u8 {
    var s: text = textbuf "a"
    parallel {
        spawn { s <- "b" }
    }
    return 0
}
```

### parallel-024 子の中で開いたarenaの実体を外のvarへ代入する
- 主根拠：`[parallel.arena]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 6:17

```suz
fn main() -> u8 {
    var keep: text = textbuf ""
    parallel {
        spawn {
            arena {
                keep = textbuf "x"
            }
        }
    }
    return 0
}
```

### parallel-025 記述順で最初の子のエラーで失敗する
- 主根拠：`[parallel.fail]`
- 補助根拠：`[err.fail]`
- 結果：正常終了 1

どちらの子も失敗する。完了後、記述順で最初の `spawn` のエラー（`Job.Slow`）で `run` が失敗する。

```suz
error Job { Slow, Broken }
fn check(n: i32) -> void or Job {
    if n > 10 { fail Job.Broken }
    if n > 5 { fail Job.Slow }
}
fn run(x: i32, y: i32) -> u8 or Job {
    parallel {
        spawn { check(x) or fail }
        spawn { check(y) or fail }
    }
    return 0
}
fn main() -> u8 {
    return run(7, 20) or error {
        Job.Slow => 1
        Job.Broken => 2
    }
}
```

### parallel-026 兄弟の失敗では成功した子のerrdeferを実行しない
- 主根拠：`[parallel.fail]`
- 補助根拠：`[defer.exit]`
- 結果：正常終了 3

成功した子の書き込みは巻き戻さず、親の `errdefer` から見える。

```suz
error Job { Broken }
fn run() -> u8 or Job {
    var done: i32 = 0
    errdefer { log info "parent done=${done}" }
    parallel {
        spawn {
            errdefer { log info "child" }
            done = 5
        }
        spawn { fail Job.Broken }
    }
    return 0
}
fn main() -> u8 {
    return run() or 3
}
```

**標準エラー：**

```text
info parallel-026.suz:4: parent done=5
```

### parallel-075 失敗した子が途中まで書いた値を親の後始末が読む
- 主根拠：`[parallel.fail]`
- 補助根拠：`[parallel.order]`・`[defer.exit]`
- 結果：正常終了 3

失敗した子が、失敗する前に外の `var` へ書いた値は、巻き戻さない。親の `errdefer` は、失敗した子の途中までの書き込みと、成功した子の書き込みを読む。

```suz
error Job { Broken }
fn stop() -> void or Job { fail Job.Broken }
fn run() -> u8 or Job {
    var first: i32 = 0
    var second: i32 = 0
    var other: i32 = 0
    errdefer { log info "parent first=${first} second=${second} other=${other}" }
    parallel {
        spawn {
            first = 1
            stop() or fail
            second = 2
        }
        spawn { other = 7 }
    }
    return 0
}
fn main() -> u8 {
    return run() or 3
}
```

**標準エラー：**

```text
info parallel-075.suz:7: parent first=1 second=0 other=7
```

### parallel-027 子の中でsymbolを作る
- 主根拠：`[parallel.order]`
- 補助根拠：`[symbol.intern]`
- 結果：正常終了

同じ内容のsymbolは、どの子で作っても同じ値になる。

```suz
fn main() -> u8 {
    var a: symbol = "x" as symbol
    var b: symbol = "x" as symbol
    parallel {
        spawn { a = "same${1}" as symbol }
        spawn { b = "same${1}" as symbol }
    }
    if a == b { return 0 }
    return 1
}
```

### parallel-028 外のmutの参照先のフィールドへ子が書く
- 主根拠：`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 5:17

`p` は `fix` だが、`p#value` は `p` が指す実体の書き換えである。

```suz
struct Node { value: i32 }
fn main() -> u8 {
    fix p: mut Node = new Node { value: 0 }
    parallel {
        spawn { p#value = 7 }
    }
    return p.value as u8 or 0
}
```

### parallel-029 構造体のフィールドの参照を通して子が書く
- 主根拠：`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 6:17

`o` は値の構造体だが、左辺は `inner` の参照を通って届く場所である。

```suz
struct Inner { value: i32 }
struct Outer { inner: mut Inner }
fn main() -> u8 {
    fix o = Outer { inner: new Inner { value: 0 } }
    parallel {
        spawn { o.inner#value = 7 }
    }
    return o.inner.value as u8 or 0
}
```

### parallel-030 staticでないfnの値を子と共有する
- 主根拠：`[parallel.share]`
- 結果：コンパイルエラー `[parallel.share]` 5:21

```suz
fnshape Calc(i32) -> i32
fn twice(f: fn Calc) -> i32 {
    var r: i32 = 0
    parallel {
        spawn { r = f(1) }
    }
    return r
}
fn main() -> u8 {
    fix base: i32 = 3
    return twice(fn [base](n: i32) -> i32 { return n + base }) as u8 or 0
}
```

### parallel-031 子の中から外のループへcontinueする
- 主根拠：`[parallel.escape]`
- 結果：コンパイルエラー `[parallel.escape]` 6:29

```suz
fn main() -> u8 {
    var n: i32 = 0
    for i in 0..<3 {
        parallel {
            spawn {
                if i == 1 { continue }
                n = n + 1
            }
        }
    }
    return n as u8 or 0
}
```

### parallel-032 子の中から外のor errorの腕をrecoverで終える
- 主根拠：`[parallel.escape]`
- 補助根拠：`[err.recover]`
- 結果：コンパイルエラー `[parallel.escape]` 10:25

```suz
error Job { Broken }
fn check(n: i32) -> i32 or Job {
    if n > 5 { fail Job.Broken }
    return n
}
fn main() -> u8 {
    fix v = check(7) or error {
        Job.Broken => {
            parallel {
                spawn { recover 1 }
            }
            recover 2
        }
    }
    return v as u8 or 0
}
```

### parallel-033 ifexprの中にparallelを書く
- 主根拠：`[parallel.place]`
- 結果：コンパイルエラー `[parallel.place]` 4:9

```suz
fn main() -> u8 {
    var a: i32 = 0
    fix x: u8 = ifexpr a == 0 {
        parallel {
            spawn { a = 1 }
        }
        1
    } else { 2 }
    return x
}
```

### parallel-034 子で作った配列を外のvarへ代入する
- 主根拠：`[parallel.arena]`
- 結果：正常終了 3

子の確保は `parallel` を囲む作業領域の寿命を持ち、完了後に親から使える。

```suz
fn main() -> u8 {
    var made: .[i32] = new #[0 as i32; 0]
    parallel {
        spawn { made = new #[1 as i32, 2 as i32, 3 as i32] }
    }
    return len made as u8 or 0
}
```

### parallel-035 入れ子の子の失敗を外側の子の失敗として集める
- 主根拠：`[parallel.fail]`
- 結果：正常終了 7

内側の `parallel` の失敗は、それを書いた外側の子の失敗になり、さらに外の `parallel` から `fail` する。

```suz
error Job { Inner }
fn check(n: i32) -> void or Job {
    if n > 5 { fail Job.Inner }
}
fn run() -> u8 or Job {
    var a: i32 = 0
    parallel {
        spawn {
            parallel {
                spawn { a = 1 }
                spawn { check(9) or fail }
            }
        }
    }
    return 0
}
fn main() -> u8 {
    return run() or error {
        Job.Inner => 7
    }
}
```

### parallel-036 spawnのないparallel
- 主根拠：`[parallel.decl]`
- 結果：コンパイルエラー `[parallel.decl]` 3:5

```suz
fn main() -> u8 {
    parallel {
    }
    return 0
}
```

### parallel-037 spawnの末尾にallowを書く
- 主根拠：`[parallel.decl]`
- 補助根拠：`[allow.contains-block]`
- 結果：コンパイルエラー `[allow.contains-block]` 3:32

```suz
fn main() -> u8 {
    parallel {
        spawn { log info "x" } allow [arith.wrap: example]
    }
    return 0
}
```

### parallel-038 書き込む配列と読む配列の非重複を契約で受け取る
- 主根拠：`[parallel.for]`
- 補助根拠：`[array.disjoint-proof]`
- 結果：正常終了 36

`@expects(disjoint(dst, src))` が呼び出し側で証明され、本体では対象と `src` の非重複に使える。

```suz
@expects(disjoint(dst, src))
@expects(len dst == len src)
fn apply_gain(dst: #[i32], src: .[i32], gain: i32) -> void {
    parallel for i, x in dst {
        dst#[i] = src.[i] * gain + x
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32]
    fix b = new #[4 as i32, 5 as i32, 6 as i32]
    if len a == len b {
        apply_gain(a, b, 2)
    }
    return (a.[0] + a.[1] + a.[2]) as u8 or 0
}
```

### parallel-039 非重複を証明できない仮引数を読む
- 主根拠：`[parallel.for-disjoint]`
- 結果：コンパイルエラー `[parallel.for-disjoint]` 3:19

```suz
fn scale(dst: #[i32], src: .[i32]) -> void {
    parallel for i, x in dst {
        dst#[i] = src.[i] or 0
    }
}
fn main() -> u8 { return 0 }
```

### parallel-040 if not disjointで抜けた後に並行で書く
- 主根拠：`[parallel.for-disjoint]`
- 補助根拠：`[array.disjoint]`
- 結果：正常終了 1

同じ配列を渡すと `disjoint` は偽になり、ループの前に戻る。

```suz
fn scale(dst: #[i32], src: .[i32]) -> void {
    if not disjoint(dst, src) { return }
    parallel for i, x in dst {
        dst#[i] = (src.[i] or 0) + x
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    scale(a, a)
    return a.[0] as u8 or 0
}
```

### parallel-041 同じ配列の重ならない切り出し
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for]`
- 結果：正常終了 10

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32, 4 as i32]
    if len a < 4 { return 0 }
    fix low = a.[0:2]
    fix high: .[i32] = a.[2:4]
    parallel for i, x in low {
        low#[i] = x + high.[i]
    }
    return (a.[0] + a.[1]) as u8 or 0
}
```

### parallel-042 同じ配列の重なる切り出し
- 主根拠：`[parallel.for-disjoint]`
- 補助根拠：`[array.disjoint-proof]`
- 結果：コンパイルエラー `[parallel.for-disjoint]` 7:24

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32, 4 as i32]
    if len a < 4 { return 0 }
    fix low = a.[0:3]
    fix high: .[i32] = a.[2:4]
    parallel for i, x in low {
        low#[i] = x + (high.[i] or 0)
    }
    return 0
}
```

### parallel-043 担当外の添字へ書く
- 主根拠：`[parallel.for-owned]`
- 結果：コンパイルエラー `[parallel.for-owned]` 4:9

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32]
    parallel for i, x in a {
        a#[i + 1] = x
    }
    return 0
}
```

### parallel-044 外のvarへ代入する
- 主根拠：`[parallel.for-write]`
- 結果：コンパイルエラー `[parallel.for-write]` 5:9

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32]
    var total: i32 = 0
    parallel for x in a {
        total = total + x
    }
    return 0
}
```

### parallel-045 parallel forからbreakする
- 主根拠：`[parallel.for-escape]`
- 結果：コンパイルエラー `[parallel.for-escape]` 5:25

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32]
    for k in 0..<2 {
        parallel for x in a {
            if x == 2 { break }
        }
    }
    return 0
}
```

### parallel-079 continueで終えた反復のdeferを実行する
- 主根拠：`[parallel.for-escape]`
- 補助根拠：`[defer.exit]`
- 結果：正常終了 40

`continue` は、その反復だけを成功として終える。`continue` で終えた反復でも、末尾まで実行した反復でも、反復の `defer` を実行する。3つの要素は 12・12・16 になる。

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32]
    parallel for i, x in a {
        defer { a#[i] = a.[i] + 10 }
        if x == 2 { continue }
        a#[i] = x * 2
    }
    return (a.[0] + a.[1] + a.[2]) as u8 or 0
}
```

### parallel-046 すべての反復を実行し、反復順で最初のエラーを選ぶ
- 主根拠：`[parallel.for-fail]`
- 結果：正常終了 2

位置1の `Job.Big` と位置3の `Job.Odd` が失敗し、位置1のエラーを選ぶ。成功した位置0・2は書き込まれる。

```suz
error Job { Odd, Big }
fn check(values: #[i32]) -> void or Job {
    parallel for i, x in values {
        if x > 4 { fail Job.Big }
        if x % 2 == 1 { fail Job.Odd }
        values#[i] = x * 10
    }
}
fn run(a: #[i32]) -> u8 {
    check(a) or error {
        Job.Odd => { return 1 }
        Job.Big => { return 2 }
    }
    return 0
}
fn main() -> u8 {
    fix a = new #[2 as i32, 5 as i32, 4 as i32, 3 as i32]
    fix code = run(a)
    if a.[0] != 20 || a.[2] != 40 { return 9 }
    return code
}
```

### parallel-047 最初の次元が0なら実行せず、3×0では3回実行する
- 主根拠：`[parallel.for]`
- 結果：正常終了 3

```suz
error Grid { Third }
fn visit(grid: .[i32; _, _], empty: .[i32]) -> void or Grid {
    parallel for i, row in grid {
        if i == 2 && len row == 0 { fail Grid.Third }
    }
    parallel for x in empty {
        fail Grid.Third
    }
}
fn main() -> u8 {
    fix none = new #[0 as i32; 0]
    visit(new #[0 as i32; 0, 0], none) or error {
        Grid.Third => { return 9 }
    }
    visit(new #[0 as i32; 3, 0], none) or error {
        Grid.Third => { return 3 }
    }
    return 0
}
```

### parallel-048 多次元の担当行を関数に渡す
- 主根拠：`[parallel.for]`
- 補助根拠：`[parallel.for-owned]`
- 結果：正常終了 23

```suz
fn fill(row: #[i32], v: i32) -> void {
    for j, x in row { row#[j] = v + j as i32 }
}
fn main() -> u8 {
    fix grid = new #[0 as i32; 3, 4]
    parallel for i, row in grid {
        fill(row, i as i32 * 10)
    }
    fix last = grid.[2]
    return last.[3] as u8 or 0
}
```

### parallel-049 disjointの実行時の判定
- 主根拠：`[array.disjoint]`
- 結果：正常終了 127

別々の `new`・定数配列・型の違う配列・端が接する切り出し・空の配列同士は真、同じ配列と重なる切り出しは偽になる。

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix b = .[1 as i32, 2 as i32]
    fix c = new #[0 as i32; 2]
    fix d = a
    fix e = new #[0 as f64; 2]
    var n: u8 = 0
    if disjoint(a, b) { n = n + 1 }
    if disjoint(a, c) { n = n + 2 }
    if not disjoint(a, d) { n = n + 4 }
    if disjoint(a.[0:1], a.[1:2]) { n = n + 8 }
    if not disjoint(a.[0:2], a.[1:2]) { n = n + 16 }
    if disjoint(a, e) { n = n + 32 }
    fix z = new #[0 as i32; 0]
    if disjoint(z, z) { n = n + 64 }
    return n
}
```

### parallel-050 nil許容の配列をdisjointに渡す
- 主根拠：`[array.disjoint]`
- 結果：コンパイルエラー `[array.disjoint]` 4:17

```suz
fn main() -> u8 {
    fix a: #[i32]? = nil
    fix b = new #[1 as i32]
    if disjoint(a, b) { return 1 }
    return 0
}
```

### parallel-051 構造体を通して配列を読む
- 主根拠：`[parallel.for-input]`
- 結果：コンパイルエラー `[parallel.for-input]` 6:22

```suz
struct Pack { data: .[i32] }
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix p = Pack { data: new #[3 as i32, 4 as i32] }
    parallel for i, x in a {
        a#[i] = x + (p.data.[i] or 0)
    }
    return 0
}
```

### parallel-052 soaの配列のフィールドを並行で書く
- 主根拠：`[parallel.for]`
- 結果：正常終了 5

```suz
struct Vec { x: f64, y: f64 }
fn main() -> u8 {
    fix ps = new soa #[Vec { x: 1.0, y: 2.0 }; 3]
    parallel for i, p in ps {
        ps.[i]#x = p.x + p.y + i as f64
    }
    return ps.[2].x as u8 or 0
}
```

### parallel-053 列挙型の添字の配列を並行で書く
- 主根拠：`[parallel.for]`
- 補助根拠：`[parallel.for-fail]`
- 結果：正常終了 6

```suz
enum Wave: u8 { Saw, Square, Triangle }
error Bad { Odd }
fn check(levels: #[i32; Wave]) -> void or Bad {
    parallel for w, level in levels {
        if level % 2 == 1 { fail Bad.Odd }
        levels#[w] = level * 10
    }
}
fn main() -> u8 {
    fix levels: #[i32; Wave] = new #[Wave.Saw: 2, Wave.Square: 4, Wave.Triangle: 6]
    check(levels) or error {
        Bad.Odd => { return 1 }
    }
    return (levels.[Wave.Triangle] / 10) as u8 or 0
}
```

### parallel-054 列挙型の添字では宣言順で最初のエラーを選ぶ
- 主根拠：`[parallel.for-fail]`
- 補助根拠：`[array.enum-iteration]`
- 結果：正常終了 2

`Square` と `Triangle` の反復が失敗し、宣言順で先の `Square` のエラーを選ぶ。

```suz
enum Wave: u8 { Saw, Square, Triangle }
error Bad { Saw, Square, Triangle }
fn check(levels: #[i32; Wave]) -> void or Bad {
    parallel for w, level in levels {
        if level < 0 {
            match w {
                Wave.Saw => { fail Bad.Saw }
                Wave.Square => { fail Bad.Square }
                Wave.Triangle => { fail Bad.Triangle }
            }
        }
        levels#[w] = level * 10
    }
}
fn main() -> u8 {
    fix levels: #[i32; Wave] = new #[Wave.Saw: 2, Wave.Square: -1, Wave.Triangle: -1]
    check(levels) or error {
        Bad.Saw => { return 1 }
        Bad.Square => { return 2 }
        Bad.Triangle => { return 3 }
    }
    return 0
}
```

### parallel-055 失敗した反復のerrdeferだけを実行する
- 主根拠：`[parallel.for-fail]`
- 補助根拠：`[defer.exit]`
- 結果：正常終了 159

失敗した反復だけが要素を -1 にし、成功した反復の書き込みは残る。

```suz
error Bad { Odd }
fn mark(a: #[i32]) -> void or Bad {
    parallel for i, x in a {
        errdefer { a#[i] = -1 }
        if x % 2 == 1 { fail Bad.Odd }
        a#[i] = x * 10
    }
}
fn main() -> u8 {
    fix a = new #[2 as i32, 3 as i32, 4 as i32]
    var failed: i32 = 0
    mark(a) or error {
        Bad.Odd => { failed = 100 }
    }
    return (failed + a.[0] + a.[1] + a.[2]) as u8 or 0
}
```

### parallel-056 定数配列は書き込む配列と重ならない
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 3

```suz
fn main() -> u8 {
    fix table = .[1 as i32, 2 as i32, 3 as i32]
    fix a = new #[0 as i32; 3]
    parallel for i, x in a {
        a#[i] = x + table.[i]
    }
    return a.[2] as u8 or 0
}
```

### parallel-057 soaの別の葉の列は重ならない
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 3

```suz
struct Vec { x: f64, y: f64 }
fn main() -> u8 {
    fix ps = new soa #[Vec { x: 1.0, y: 2.0 }; 3]
    fix xs = ps.x
    fix ys = ps.y
    parallel for i, x in xs {
        xs#[i] = x + ys.[i]
    }
    return (ps.[0].x) as u8 or 0
}
```

### parallel-058 葉の要素型の違う配列は重ならない
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 20

```suz
fn scale(dst: #[i32], weights: .[f64]) -> void {
    parallel for i, x in dst {
        dst#[i] = x * ((weights.[i] or 1.0) as i32 or 0)
    }
}
fn main() -> u8 {
    fix a = new #[3 as i32, 4 as i32]
    fix w = new #[2.0, 5.0]
    scale(a, w)
    return a.[1] as u8 or 0
}
```

### parallel-059 disjointの条件は対称に使う
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 22

`disjoint(src, dst)` から `dst` と `src` の非重複が分かる。

```suz
@expects(disjoint(src, dst))
fn add(dst: #[i32], src: .[i32]) -> void {
    parallel for i, x in dst {
        dst#[i] = x + (src.[i] or 0)
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix b = new #[10 as i32, 20 as i32]
    add(a, b)
    return a.[1] as u8 or 0
}
```

### parallel-060 条件は元の配列の切り出しに引き継ぐ
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 22

```suz
@expects(disjoint(dst, src))
fn add(dst: #[i32], src: .[i32]) -> void {
    if len src < 2 { return }
    fix head = src.[0:2]
    parallel for i, x in dst {
        dst#[i] = x + (head.[i] or 0)
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix b = new #[10 as i32, 20 as i32, 30 as i32]
    add(a, b)
    return a.[1] as u8 or 0
}
```

### parallel-077 条件は元のsoaの配列の列に引き継ぐ
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`・`[array.soa-column]`
- 結果：正常終了 22

`dst` と `src` の非重複から、`src` から取り出した列 `xs` と `dst` の非重複が分かる。列の要素型は `dst` と同じ `i32` なので、要素型の違いでは証明できない形である。

```suz
struct Particle {
    x: i32,
    v: i32,
}
@expects(disjoint(dst, src))
fn add(dst: #[i32], src: soa .[Particle]) -> void {
    fix xs = src.x
    parallel for i, x in dst {
        dst#[i] = x + (xs.[i] or 0)
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix p = new soa #[Particle { x: 10, v: 0 }, Particle { x: 20, v: 0 }]
    add(a, p)
    return a.[1] as u8 or 0
}
```

### parallel-078 条件は元の多次元の配列の行に引き継ぐ
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 42

`dst` と `src` の非重複から、`src` から取り出した行（部分配列）`row` と `dst` の非重複が分かる。

```suz
@expects(disjoint(dst, src))
fn add(dst: #[i32], src: .[i32; _, _]) -> void {
    if len src < 2 { return }
    fix row = src.[1]
    parallel for i, x in dst {
        dst#[i] = x + (row.[i] or 0)
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix m = new #[[10 as i32, 20 as i32], [30 as i32, 40 as i32]]
    add(a, m)
    return a.[1] as u8 or 0
}
```

### parallel-061 if disjointの真の枝で並行に書く
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：正常終了 22

```suz
fn add(dst: #[i32], src: .[i32]) -> void {
    if disjoint(dst, src) {
        parallel for i, x in dst {
            dst#[i] = x + (src.[i] or 0)
        }
    }
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix b = new #[10 as i32, 20 as i32]
    add(a, b)
    return a.[1] as u8 or 0
}
```

### parallel-062 varを付け替えると条件を忘れる
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：コンパイルエラー `[parallel.for-disjoint]` 6:24

```suz
fn add(dst: #[i32], first: .[i32], second: .[i32]) -> void {
    var src = first
    if not disjoint(dst, src) { return }
    src = second
    parallel for i, x in dst {
        dst#[i] = x + (src.[i] or 0)
    }
}
fn main() -> u8 { return 0 }
```

### parallel-063 フィールドを書き換えると条件を忘れる
- 主根拠：`[array.disjoint-proof]`
- 補助根拠：`[parallel.for-disjoint]`
- 結果：コンパイルエラー `[parallel.for-disjoint]` 7:24

```suz
struct Pair { src: .[i32] }
fn add(dst: #[i32], pair: mut Pair, other: .[i32]) -> void {
    if not disjoint(dst, pair.src) { return }
    pair#src = other
    fix src = pair.src
    parallel for i, x in dst {
        dst#[i] = x + (src.[i] or 0)
    }
}
fn main() -> u8 { return 0 }
```

### parallel-064 refを通して配列を読む
- 主根拠：`[parallel.for-input]`
- 結果：コンパイルエラー `[parallel.for-input]` 3:24

```suz
fn add(dst: #[i32], src: ref .[i32]) -> void {
    parallel for i, x in dst {
        dst#[i] = x + (src.[i] or 0)
    }
}
fn main() -> u8 { return 0 }
```

### parallel-065 soaの同じ葉の列の別名は重なる
- 主根拠：`[array.disjoint]`
- 結果：正常終了

```suz
struct Vec { x: f64, y: f64 }
fn main() -> u8 {
    fix ps = new soa #[Vec { x: 1.0, y: 2.0 }; 3]
    fix first = ps.x
    fix second = ps.x
    if disjoint(first, second) { return 1 }
    if not disjoint(ps.x, ps.y) { return 2 }
    return 0
}
```

### parallel-066 parallel forからreturnする
- 主根拠：`[parallel.for-escape]`
- 結果：コンパイルエラー `[parallel.for-escape]` 4:20

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    parallel for i, x in a {
        if x > 1 { return 1 }
        a#[i] = x
    }
    return 0
}
```

### parallel-067 parallel forからor returnで抜ける
- 主根拠：`[parallel.for-escape]`
- 結果：コンパイルエラー `[parallel.for-escape]` 9:29

```suz
error Bad { Odd }
fn check(n: i32) -> i32 or Bad {
    if n % 2 == 1 { fail Bad.Odd }
    return n
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    parallel for i, x in a {
        a#[i] = check(x) or return 1
    }
    return 0
}
```

### parallel-068 parallel forから外のor errorの腕をrecoverで終える
- 主根拠：`[parallel.for-escape]`
- 補助根拠：`[err.recover]`
- 結果：コンパイルエラー `[parallel.for-escape]` 11:28

```suz
error Bad { Odd }
fn check(n: i32) -> i32 or Bad {
    if n % 2 == 1 { fail Bad.Odd }
    return n
}
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32]
    fix v = check(1) or error {
        Bad.Odd => {
            parallel for i, x in a {
                if x > 1 { recover 1 }
            }
            recover 2
        }
    }
    return v as u8 or 0
}
```

### parallel-069 書き換え可能な参照を要素に持つ配列
- 主根拠：`[parallel.for-element]`
- 結果：コンパイルエラー `[parallel.for-element]` 4:26

```suz
struct Node { value: i32 }
fn main() -> u8 {
    fix nodes = new #[new Node { value: 1 }, new Node { value: 2 }]
    parallel for i, n in nodes {
        n#value = 3
    }
    return 0
}
```

### parallel-070 disjointに配列でない値を渡す
- 主根拠：`[array.disjoint]`
- 結果：コンパイルエラー `[array.disjoint]` 4:20

```suz
fn main() -> u8 {
    fix a = new #[1 as i32]
    fix n: i32 = 3
    if disjoint(a, n) { return 1 }
    return 0
}
```

### parallel-071 構造体を通した配列の読み取りと共有の型の違反が重なる
- 主根拠：`[parallel.share]`
- 補助根拠：`[parallel.for-input]`・`[diagnostic.priority]`
- 結果：コンパイルエラー `[parallel.share]` 6:17

同じ位置で [parallel.for-input] にも当たり、[diagnostic.priority] で [parallel.share] を選ぶ。

```suz
struct Game { a: #[i32] }
fn main() -> u8 {
    fix g = Game { a: new #[1 as i32, 2 as i32] }
    fix b = new #[1 as i32, 2 as i32]
    parallel for i, x in b {
        b#[i] = g.a.[i] or 0
    }
    return 0
}
```

### parallel-072 局所の名前でない対象へ書く
- 主根拠：`[parallel.for-owned]`
- 補助根拠：`[parallel.write]`
- 結果：コンパイルエラー `[parallel.write]` 5:17

対象へ書くには、先に `fix a = g.a` で名前に取り出す。

```suz
struct Game { a: #[i32] }
fn main() -> u8 {
    fix g = Game { a: new #[1 as i32, 2 as i32] }
    parallel for i, x in g.a {
        g.a#[i] = x + 1
    }
    return 0
}
```

### parallel-073 添字のない形でlenを書く
- 主根拠：`[parallel.for-owned]`
- 結果：正常終了

```suz
fn main() -> u8 {
    fix a = new #[1 as i32, 2 as i32, 3 as i32]
    parallel for x in a {
        fix n = len a
    }
    return 0
}
```

### parallel-074 textを2つの変数で並行に反復する
- 主根拠：`[parallel.for]`
- 補助根拠：`[for.pair-target]`
- 結果：コンパイルエラー `[parallel.for]` 3:14

配列でない対象は、[for.pair-target] より先に `for` の位置で拒否する。

```suz
fn main() -> u8 {
    fix s = "ab"
    parallel for i, x in s { }
    return 0
}
```
