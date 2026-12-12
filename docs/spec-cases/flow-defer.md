# 関数と制御（defer と errdefer）

[目次と書式](../spec-cases.md)

### flow-231 登録の逆順に実行する
- 主根拠：`[defer.order]`
- 補助根拠：`[defer.decl]`
- 結果：正常終了

`return` で抜けるとき、後に登録した後始末から実行する。本体の文の後、呼び出し元へ戻る前に実行する。

```suz
fn work() -> i32 {
    defer { log info "first" }
    defer { log info "second" }
    log info "body"
    return 1
}

fn main() -> u8 {
    fix value = work()
    log info "value=${value}"
    return 0
}
```

**標準エラー：**

```text
info flow-231.suz:4: body
info flow-231.suz:3: second
info flow-231.suz:2: first
info flow-231.suz:10: value=1
```

### flow-232 errdeferは失敗の退出だけで実行する
- 主根拠：`[defer.exit]`
- 補助根拠：`[defer.errdefer]`
- 結果：正常終了

成功した呼び出しでは `defer` だけ、`fail` で抜けた呼び出しでは `errdefer` と `defer` を逆順に実行する。

```suz
error OpenError {
    Missing,
}

fn open(name: text, ok: bool) -> i32 or OpenError {
    defer { log info "defer ${name}" }
    errdefer { log info "errdefer ${name}" }
    if not ok {
        fail OpenError.Missing
    }
    return 1
}

fn main() -> u8 {
    fix a = open("a", true) or 0
    fix b = open("b", false) or 0
    log info "a=${a} b=${b}"
    return 0
}
```

**標準エラー：**

```text
info flow-232.suz:6: defer a
info flow-232.suz:7: errdefer b
info flow-232.suz:6: defer b
info flow-232.suz:17: a=1 b=0
```

### flow-233 その場で処理した失敗ではerrdeferを実行しない
- 主根拠：`[defer.exit]`
- 補助根拠：`[err.or-fallback]`・`[err.recover]`・`[err.or-return]`
- 結果：正常終了

呼び出しの失敗を代替値・`recover`・`or return` で処理した場合は、成功または回復の退出であり、`errdefer` を実行しない。

```suz
error ReadError {
    Empty,
}

fn read() -> i32 or ReadError {
    fail ReadError.Empty
}

fn handled(mode: i64) -> i32 or ReadError {
    errdefer { log info "errdefer ${mode}" }
    defer { log info "defer ${mode}" }
    if mode == 0 {
        fix value = read() or 7
        return value
    }
    if mode == 1 {
        fix value = read() or error {
            _ => {
                recover 8
            }
        }
        return value
    }
    fix value = read() or return 9
    return value
}

fn main() -> u8 {
    for mode in 0..<3 {
        fix value = handled(mode) or 0
        log info "value=${value}"
    }
    return 0
}
```

**標準エラー：**

```text
info flow-233.suz:11: defer 0
info flow-233.suz:31: value=7
info flow-233.suz:11: defer 1
info flow-233.suz:31: value=8
info flow-233.suz:11: defer 2
info flow-233.suz:31: value=9
```

### flow-234 ループ本体の後始末は反復ごとに実行する
- 主根拠：`[defer.order]`
- 補助根拠：`[loop.break]`・`[loop.continue]`
- 結果：正常終了

末尾到達・`continue`・`break` のそれぞれで、その反復の後始末を実行する。関数の終了まで溜めない。

```suz
fn main() -> u8 {
    for i in 0..<4 {
        defer { log info "end ${i}" }
        if i == 1 {
            continue
        }
        if i == 2 {
            break
        }
        log info "body ${i}"
    }
    return 0
}
```

**標準エラー：**

```text
info flow-234.suz:10: body 0
info flow-234.suz:3: end 0
info flow-234.suz:3: end 1
info flow-234.suz:3: end 2
```

### flow-235 抜け終えたブロックと未登録の後始末は実行しない
- 主根拠：`[defer.exit]`
- 補助根拠：`[defer.order]`
- 結果：正常終了

内側のブロックは末尾到達で抜けたため、後の `fail` でもその `errdefer` は実行しない。`fail` より後に書いた `defer` は登録されていない。

```suz
error StepError {
    Late,
}

fn steps() -> void or StepError {
    {
        errdefer { log info "inner errdefer" }
        defer { log info "inner defer" }
    }
    defer { log info "outer defer" }
    fail StepError.Late
    defer { log info "unreached" }
}

fn main() -> u8 {
    steps() or error {
        StepError.Late => {
            log info "failed"
        }
    }
    return 0
}
```

**標準エラー：**

```text
info flow-235.suz:8: inner defer
info flow-235.suz:10: outer defer
info flow-235.suz:18: failed
```

### flow-236 returnの値は後始末の前に保持する
- 主根拠：`[defer.exit-value]`
- 補助根拠：`[defer.order]`
- 結果：正常終了

`return n` は値1を保持してから後始末を実行する。後始末で `n` を書き換えても、戻り値は変わらない。

```suz
fn count() -> i32 {
    var n: i32 = 1
    defer {
        n = 100
        log info "defer n=${n}"
    }
    return n
}

fn main() -> u8 {
    log info "count=${count()}"
    return 0
}
```

**標準エラー：**

```text
info flow-236.suz:5: defer n=100
info flow-236.suz:11: count=1
```

### flow-237 値ブロックの後始末は末尾の値の後に実行する
- 主根拠：`[defer.decl]`
- 補助根拠：`[defer.exit-value]`・`[block.value]`
- 結果：正常終了

値ブロックの末尾の式を評価した後、値ブロックを抜けるときに後始末を実行する。

```suz
fn main() -> u8 {
    var log_count: i32 = 0
    fix value = expr {
        defer {
            log_count += 1
            log info "block defer"
        }
        fix base = 20
        base + 1
    }
    log info "value=${value} count=${log_count}"
    return 0
}
```

**標準エラー：**

```text
info flow-237.suz:6: block defer
info flow-237.suz:11: value=21 count=1
```

### flow-238 作業領域を抜けるときは内側から順に実行する
- 主根拠：`[defer.arena]`
- 補助根拠：`[defer.order]`
- 結果：正常終了

`return` で2つの作業領域と関数を抜ける。内側の後始末、内側の回収、外側の後始末、外側の回収、関数の後始末の順に実行する。

```suz
fn main() -> u8 {
    defer { log info "function" }
    arena {
        defer { log info "outer arena" }
        arena {
            defer { log info "inner arena" }
            return 0
        }
    }
    return 1
}
```

**標準エラー：**

```text
info flow-238.suz:6: inner arena
info flow-238.suz:4: outer arena
info flow-238.suz:2: function
```

### flow-239 パニックでは後始末を実行しない
- 主根拠：`[defer.exit]`
- 補助根拠：`[rt.int-overflow]`
- 結果：パニック `[rt.int-overflow]` 4:18

整数演算のオーバーフローによるパニックでは、登録済みの後始末を実行せずに終了する。

```suz
fn bump(value: u8) -> u8 {
    defer { log info "not printed" }
    log info "before"
    return value + 1
}

fn main() -> u8 {
    fix result = bump(255)
    return 0
}
```

**パニック前の標準エラー：**

```text
info flow-239.suz:3: before
```

### flow-240 失敗しない関数のerrdeferを拒否する
- 主根拠：`[defer.errdefer]`
- 結果：コンパイルエラー `[defer.errdefer]` 2:5

エラー指定のない関数には `errdefer` を書けない。

```suz
fn close() -> void {
    errdefer { log info "never" }
}

fn main() -> u8 {
    close()
    return 0
}
```

### flow-241 値ブロックのerrdeferを拒否する
- 主根拠：`[defer.errdefer]`
- 補助根拠：`[block.value]`
- 結果：コンパイルエラー `[defer.errdefer]` 7:9

値ブロックからは外側へ失敗できないため、`errdefer` を書けない。

```suz
error ParseError {
    Bad,
}

fn parse() -> i32 or ParseError {
    fix value = expr {
        errdefer { log info "never" }
        1
    }
    return value
}

fn main() -> u8 {
    fix value = parse() or 0
    return 0
}
```

### flow-242 後始末の本体のerrdeferを拒否する
- 主根拠：`[defer.errdefer]`
- 補助根拠：`[defer.escape]`
- 結果：コンパイルエラー `[defer.errdefer]` 7:9

`defer` の本体の中には `errdefer` を書けない。

```suz
error ParseError {
    Bad,
}

fn parse() -> i32 or ParseError {
    defer {
        errdefer { log info "never" }
    }
    return 1
}

fn main() -> u8 {
    fix value = parse() or 0
    return 0
}
```

### flow-243 後始末の本体のreturnを拒否する
- 主根拠：`[defer.escape]`
- 結果：コンパイルエラー `[defer.escape]` 3:9

後始末の本体から関数を抜けることはできない。主位置は `return` のキーワードとする。

```suz
fn finish() -> i32 {
    defer {
        return 2
    }
    return 1
}

fn main() -> u8 {
    fix value = finish()
    return 0
}
```

### flow-244 後始末の本体から外側のループを抜けるbreakを拒否する
- 主根拠：`[defer.escape]`
- 補助根拠：`[loop.break]`
- 結果：コンパイルエラー `[defer.escape]` 5:17

本体の外で開いたループへの `break` は書けない。

```suz
fn main() -> u8 {
    for i in 0..<3 {
        defer {
            if i == 1 {
                break
            }
        }
    }
    return 0
}
```

### flow-245 後始末の本体のor failを拒否する
- 主根拠：`[defer.escape]`
- 補助根拠：`[err.or-fail]`
- 結果：コンパイルエラー `[defer.escape]` 11:20

`or fail` も本体の外へ抜ける制御移動である。

```suz
error CloseError {
    Busy,
}

fn close() -> void or CloseError {
    fail CloseError.Busy
}

fn work() -> void or CloseError {
    defer {
        close() or fail
    }
}

fn main() -> u8 {
    work() or ignore [not reached]
    return 0
}
```

### flow-246 後始末の本体から外側の腕を終えるrecoverを拒否する
- 主根拠：`[defer.escape]`
- 補助根拠：`[err.recover]`
- 結果：コンパイルエラー `[defer.escape]` 13:17

本体の外の `or error` の腕を、本体の中の `recover` で終えることはできない。

```suz
error ReadError {
    Empty,
}

fn read() -> i32 or ReadError {
    fail ReadError.Empty
}

fn main() -> u8 {
    fix value = read() or error {
        _ => {
            defer {
                recover 1
            }
            recover 2
        }
    }
    return 0
}
```

### flow-247 本体の中で完結する制御移動と入れ子のdeferを受理する
- 主根拠：`[defer.escape]`
- 補助根拠：`[loop.break]`・`[err.recover]`・`[defer.order]`
- 結果：正常終了

本体の中で開いたループの `break`、本体の中の `or error` の腕を終える `recover`、本体の中の `defer` は書ける。入れ子の `defer` は、外側の本体のブロックを抜けるときに実行する。

```suz
error ReadError {
    Empty,
}

fn read() -> i32 or ReadError {
    fail ReadError.Empty
}

fn main() -> u8 {
    defer {
        var total: i32 = 0
        for i in 0..<5 {
            if i == 3 {
                break
            }
            total += i
        }
        fix value = read() or error {
            _ => {
                recover total
            }
        }
        defer { log info "nested value=${value}" }
        log info "total=${total}"
    }
    return 0
}
```

**標準エラー：**

```text
info flow-247.suz:24: total=3
info flow-247.suz:23: nested value=3
```

### flow-248 ブロックのない後始末を拒否する
- 主根拠：`[defer.decl]`
- 結果：コンパイルエラー `[defer.decl]` 2:11

`defer` にはブロックの形だけを書ける。主位置はキーワードの次の字句とする。

```suz
fn main() -> u8 {
    defer log info "missing block"
    return 0
}
```

### flow-249 登録した位置のvarの条件を本体の証明に使わない
- 主根拠：`[defer.proof]`
- 補助根拠：`[array.bounds-proof]`・`[array.access-handler]`
- 結果：コンパイルエラー `[array.access-handler]` 4:35

`i < len values` は登録した位置で成り立つが、本体は後続の `i = 10` の後に動く。`var` の条件を使わないため、添字の範囲を証明できない。

```suz
fn show(values: .[i32]) -> void {
    var i: len_t = 0
    if i < len values {
        defer { log info "${values.[i]}" }
        i = 10
    }
}

fn main() -> u8 {
    show(new #[1, 2])
    return 0
}
```

### flow-250 登録した位置のfixの条件は本体の証明に使える
- 主根拠：`[defer.proof]`
- 補助根拠：`[array.bounds-proof]`
- 結果：正常終了

`fix` の束縛は書き換えられないため、登録した位置で確かめた条件を本体の添字の証明に使える。

```suz
fn show(values: .[i32]) -> void {
    fix i: len_t = 0
    if i < len values {
        defer { log info "${values.[i]}" }
    }
}

fn main() -> u8 {
    show(new #[1, 2])
    return 0
}
```

**標準エラー：**

```text
info flow-250.suz:4: 1
```

### flow-251 実行した後始末が書き換えうる変数の条件を忘れる
- 主根拠：`[defer.proof]`
- 補助根拠：`[array.bounds-proof]`・`[array.access-handler]`
- 結果：コンパイルエラー `[array.access-handler]` 7:27

内側のブロックを抜けるときに後始末が `i` を書き換えるため、ブロックの後では `i < len values` を使えない。

```suz
fn show(values: .[i32]) -> void {
    var i: len_t = 0
    if i < len values {
        {
            defer { i = 10 }
        }
        log info "${values.[i]}"
    }
}

fn main() -> u8 {
    show(new #[1, 2])
    return 0
}
```

### flow-252 @ensuresは保持した戻り値で証明する
- 主根拠：`[defer.proof]`
- 補助根拠：`[contract.ensures]`・`[defer.exit-value]`
- 結果：正常終了

後始末が `n` を書き換えても、`return` は保持した値5を指すため、`@ensures` を証明できる。

```suz
@ensures(0 <= return <= 10)
fn limited() -> i32 {
    var n: i32 = 5
    defer { n = 100 }
    return n
}

fn main() -> u8 {
    log info "limited=${limited()}"
    return 0
}
```

**標準エラー：**

```text
info flow-252.suz:9: limited=5
```

### flow-253 後始末の文の末尾にallowを書くと拒否する
- 主根拠：`[allow.contains-block]`
- 補助根拠：`[defer.decl]`
- 結果：コンパイルエラー `[allow.contains-block]` 2:31

`defer` はブロックを含む文であり、末尾の `allow` は書けない。

```suz
fn main() -> u8 {
    defer { log info "done" } allow [arith.wrap: example]
    return 0
}
```

### flow-254 ループ本体の後始末の確保に反復内確保の警告を出す
- 主根拠：`[defer.arena]`
- 補助根拠：`[arena.loop-allocation]`
- 結果：正常終了 / 警告：`[arena.loop-allocation]` 8:24

後始末の本体の確保にも、書いた位置で [arena.loop-allocation] を適用する。

```suz
struct Node {
    value: i64,
}

fn main() -> u8 {
    for i in 0..<3 {
        defer {
            fix node = new Node { value: i }
            log info "${node.value}"
        }
    }
    return 0
}
```

**標準エラー：**

```text
info flow-254.suz:9: 0
info flow-254.suz:9: 1
info flow-254.suz:9: 2
```

### flow-255 後始末で抜ける作業領域の実体を外側へ保存すると拒否する
- 主根拠：`[defer.arena]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 8:17

後始末は作業領域の回収より前に動くが、確保した実体はその作業領域とともに回収されるため、外側の変数へ保存できない。

```suz
struct Node {
    value: i64,
}

fn keep() -> void {
    var kept: mut? Node = nil
    arena {
        defer { kept = new Node { value: 1 } }
    }
}

fn main() -> u8 {
    keep()
    return 0
}
```

### flow-260 後始末の本体にtrustedを書ける
- 主根拠：`[defer.escape]`
- 補助根拠：`[ffi.trusted]`・`[defer.order]`
- 結果：正常終了

`defer`・`errdefer` の本体の中の `trusted` は、その中の C の呼び出しを許可する。

```suz
extern "stdlib.h" {
    fn abs(value: _int) -> _int
}

error StepError {
    Bad,
}

fn run() -> void or StepError {
    defer {
        trusted {
            log info "defer abs=${abs(-3) as i32 or 0}"
        }
    }
    errdefer {
        trusted {
            log info "errdefer abs=${abs(-4) as i32 or 0}"
        }
    }
    fail StepError.Bad
}

fn main() -> u8 {
    run() or ignore [後始末の出力だけを確かめる]
    return 0
}
```

**標準エラー：**

```text
info flow-260.suz:17: errdefer abs=4
info flow-260.suz:12: defer abs=3
```

### flow-261 外側のtrustedの中に書いた後始末の本体はtrustedの範囲にある
- 主根拠：`[defer.escape]`
- 補助根拠：`[ffi.trusted]`
- 結果：正常終了

`trusted` の範囲は、本体を書いた位置の字句スコープで決まる。`trusted` の中に書いた `defer` の本体は、`trusted` の範囲にあり、C の関数を呼べる。

```suz
extern "stdlib.h" {
    fn abs(value: _int) -> _int
}

fn main() -> u8 {
    trusted {
        defer {
            log info "abs=${abs(-4) as i32 or 0}"
        }
    }
    return 0
}
```

**標準エラー：**

```text
info flow-261.suz:8: abs=4
```

### flow-262 trustedの外に書いた後始末の本体のC呼び出しを拒否する
- 主根拠：`[defer.escape]`
- 補助根拠：`[ffi.trusted]`
- 結果：コンパイルエラー `[ffi.trusted]` 7:25

本体が動くのは、後に書いた `trusted` のブロックを抜けた後の、関数の出口である。`trusted` の範囲は書いた位置の字句スコープで決まり、本体の実行の位置では決まらないので、`trusted` の外に書いた本体の C の呼び出しは拒否する。

```suz
extern "stdlib.h" {
    fn abs(value: _int) -> _int
}

fn main() -> u8 {
    defer {
        log info "abs=${abs(-4) as i32 or 0}"
    }
    trusted {
        log info "body"
    }
    return 0
}
```

### flow-263 後始末の本体の文の末尾にallowを書ける
- 主根拠：`[defer.escape]`
- 補助根拠：`[allow.scope]`・`[arena.loop-allocation]`
- 結果：正常終了

`defer`・`errdefer` の本体の中の文には、末尾の `allow` を書ける。ループの本体の後始末の確保に出る [arena.loop-allocation] の警告を、その文の `allow` が抑える。

```suz
struct Node {
    value: i64,
}

error StepError {
    Bad,
}

fn run() -> void or StepError {
    for i in 0..<2 {
        defer {
            fix node = new Node { value: i } allow [arena.loop-allocation: 反復は2回に限る]
            log info "defer ${node.value}"
        }
        errdefer {
            fix node = new Node { value: i + 10 } allow [arena.loop-allocation: 反復は2回に限る]
            log info "errdefer ${node.value}"
        }
        if i == 1 {
            fail StepError.Bad
        }
    }
}

fn main() -> u8 {
    run() or ignore [後始末の出力だけを確かめる]
    return 0
}
```

**標準エラー：**

```text
info flow-263.suz:13: defer 0
info flow-263.suz:17: errdefer 11
info flow-263.suz:13: defer 1
```

### flow-264 外側のallowのブロックは中に書いた後始末の本体に効く
- 主根拠：`[defer.escape]`
- 補助根拠：`[allow.block]`・`[allow.scope]`・`[arena.loop-allocation]`
- 結果：正常終了

`allow` の範囲も、本体を書いた位置の字句スコープで決まる。`allow` のブロックの中に書いた `defer` の本体の警告を、そのブロックが抑える。

```suz
struct Node {
    value: i64,
}

fn main() -> u8 {
    for i in 0..<2 {
        allow [arena.loop-allocation: 反復は2回に限る] {
            defer {
                fix node = new Node { value: i }
                log info "defer ${node.value}"
            }
        }
    }
    return 0
}
```

**標準エラー：**

```text
info flow-264.suz:10: defer 0
info flow-264.suz:10: defer 1
```

### flow-265 allowのブロックの外に書いた後始末の本体には効かない
- 主根拠：`[defer.escape]`
- 補助根拠：`[allow.scope]`・`[allow.unused]`・`[arena.loop-allocation]`
- 結果：コンパイルエラー `[allow.unused]` 11:15

本体が動くのは、後に書いた `allow` のブロックを抜けた後である。`allow` の範囲は書いた位置の字句スコープで決まるので、ブロックの外に書いた本体の警告は抑えない。対象の警告がブロックの中に1つもないため、[allow.unused] で拒否する。

```suz
struct Node {
    value: i64,
}

fn main() -> u8 {
    for i in 0..<2 {
        defer {
            fix node = new Node { value: i }
            log info "defer ${node.value}"
        }
        allow [arena.loop-allocation: 後始末の本体はこのブロックの外にある] {
            log info "body ${i}"
        }
    }
    return 0
}
```

### flow-266 or returnの@ensuresは保持した戻り値で証明する
- 主根拠：`[defer.proof]`
- 補助根拠：`[contract.ensures]`・`[defer.exit-value]`・`[err.or-return]`
- 結果：正常終了

`or return n` は、後始末の前に `n` の値5を保持する。後始末が `n` を書き換えても、`@ensures` は保持した値で証明できる。

```suz
error StepError {
    Bad,
}

fn step(ok: bool) -> void or StepError {
    if not ok {
        fail StepError.Bad
    }
}

@ensures(0 <= return <= 10)
fn limited(ok: bool) -> i32 {
    var n: i32 = 5
    defer { n = 100 }
    step(ok) or return n
    return 7
}

fn main() -> u8 {
    log info "ok=${limited(true)} failed=${limited(false)}"
    return 0
}
```

**標準エラー：**

```text
info flow-266.suz:20: ok=7 failed=5
```

### flow-267 or returnの前に実行した後始末が書き換えた値では@ensuresを証明できない
- 主根拠：`[defer.proof]`
- 補助根拠：`[contract.ensures]`・`[err.or-return]`
- 結果：コンパイルエラー `[contract.ensures]` 17:24

内側のブロックを抜けるときに、後始末が `n` を書き換える。その後の `or return n` では `n == 5` を使えないので、`@ensures` を証明できない。

```suz
error StepError {
    Bad,
}

fn step(ok: bool) -> void or StepError {
    if not ok {
        fail StepError.Bad
    }
}

@ensures(0 <= return <= 10)
fn limited(ok: bool) -> i32 {
    var n: i32 = 5
    {
        defer { n = 100 }
    }
    step(ok) or return n
    return 7
}

fn main() -> u8 {
    log info "ok=${limited(true)} failed=${limited(false)}"
    return 0
}
```
