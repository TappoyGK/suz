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
