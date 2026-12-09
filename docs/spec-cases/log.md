# ログ

[目次と書式](../spec-cases.md)

### log-001 テンプレートを変数に保存
- 主根拠：`[symbol.template]`
- 結果：正常終了

テンプレートをtextの値として保存し、ログの本文式に渡す。

```suz
fn main() -> u8 {
    fix message = "hello"
    log info (message)
    return 0
}
```

**標準エラー：**

```text
info log-001.suz:3: hello
```

### log-002 テンプレートをソース上で複数行にする
- 主根拠：`[symbol.template-line]`
- 結果：コンパイルエラー `[symbol.template-line]` 2:20

開く二重引用符と閉じる二重引用符は同じ行に書く必要がある。

```suz
fn main() -> u8 {
    log info "first
second"
    return 0
}
```

### log-014 テンプレート本文にバッククォートとエスケープされた二重引用符を含める
- 主根拠：`[symbol.template-text]`
- 補助根拠：`[symbol.escape]`、`[log.output]`
- 結果：正常終了

```suz
fn main() -> u8 {
    log info "a`b`c \"q\""
    return 0
}
```

**標準エラー：**

```text
info log-014.suz:2: a`b`c "q"
```

### log-003 ログに構造体を埋め込む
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
info log-003.suz:4: Point { x: 1 }
```

### log-004 voidの戻り値は表示できない
- 主根拠：`[symbol.interpolation]`
- 結果：コンパイルエラー `[symbol.interpolation]` 4:17

関数呼び出しは認めるが、voidは表示可能な型ではない。

```suz
fn action() -> void {}

fn main() -> u8 {
    log info "${action()}"
    return 0
}
```

### log-005 計算した値をログに渡す
- 主根拠：`[log.evaluation]`
- 補助根拠：`[log.output]`
- 結果：正常終了

埋め込みのvalueを評価してinnerの行を完了した後、外側の接頭辞と本文を出力する。

```suz
fn value() -> u8 {
    log info "inner"
    return 3
}

fn main() -> u8 {
    log info "outer: ${value()}"
    return 0
}
```

**標準エラー：**

```text
info log-005.suz:2: inner
info log-005.suz:7: outer: 3
```

### log-006 埋め込みの評価中にパニックする
- 主根拠：`[log.evaluation]`
- 補助根拠：`[rt.div-zero]`、`[rt.panic]`
- 結果：パニック `[rt.div-zero]` 3:14

divideはinnerを出力した後、ゼロ除算でパニックする。外側の接頭辞も本文も出力しない。
標準エラーは次の行で始まり、その後にlog-006.suzの3行目の除算でゼロ除算が起きたことを示すパニック診断が続く。

```suz
fn divide(divisor: i32) -> i32 {
    log info "inner"
    return 1 / divisor
}

fn main() -> u8 {
    log info "outer: ${divide(0)}"
    return 0
}
```

**パニック前の標準エラー：**

```text
info log-006.suz:2: inner
```

### log-019 評価済みの整数とtextの範囲を保持する
- 主根拠：`[log.evaluation]`
- 補助根拠：`[text.append]`
- 結果：正常終了

後ろの埋め込みが値を変更しても、前の埋め込みは取得した整数と文字列範囲を表示する。

```suz
struct State { n: u8, message: text }
fn change(p: mut State) -> u8 {
    p#n += 1
    p#message <- "!"
    log info "inner"
    return p.n
}
fn main() -> u8 {
    fix p = new State { n: 1, message: textbuf[16] "a" }
    log info ("${p.n}:${p.message}:${change(p)}:${p.n}:${p.message}")
    return 0
}
```

**標準エラー：**

```text
info log-019.suz:5: inner
info log-019.suz:10: 1:a:2:2:a!
```

### log-031 panicの本文評価中の失敗
- 主根拠：`[log.evaluation]`
- 補助根拠：`[panic.runtime]`、`[rt.div-zero]`
- 結果：パニック `[rt.div-zero]` 2:15

理由を作る関数の失敗位置だけを表示し、外側のpanicの接頭辞は出力しない。

```suz
fn reason(zero: u8) -> text {
    fix n = 1 / zero
    return textbuf "${n}"
}
fn main() -> u8 {
    panic reason(0)
}
```

### log-032 or panicの埋め込み評価中の失敗
- 主根拠：`[log.evaluation]`
- 補助根拠：`[err.or-panic]`、`[rt.div-zero]`
- 結果：パニック `[rt.div-zero]` 4:15

失敗処理の理由を評価している途中で別の失敗に達した場合も、外側の未完成の理由は出力しない。

```suz
error Problem { Bad }
fn risky() -> u8 or Problem { fail Problem.Bad }
fn reason(zero: u8) -> text {
    fix n = 1 / zero
    return textbuf "${n}"
}
fn main() -> u8 {
    return risky() or panic "outer ${reason(0)}"
}
```

### log-007 定義されていないテンプレートのエスケープ
- 主根拠：`[symbol.escape]`
- 結果：コンパイルエラー `[symbol.escape]` 2:24

\qは定義されているエスケープに含まれない。

```suz
fn main() -> u8 {
    log info "invalid: \q"
    return 0
}
```

### log-008 ログのエスケープと本文のコメント記号
- 主根拠：`[symbol.escape]`
- 補助根拠：`[log.output]`、`[symbol.template-text]`
- 結果：正常終了

```suz
fn main() -> u8 {
    log info "literal: \${value} // text\nnext"
    return 0
}
```

**標準エラー：**

```text
info log-008.suz:2: literal: ${value} // text
next
```

### log-016 テンプレートのUnicodeエスケープ
- 主根拠：`[symbol.escape]`
- 結果：正常終了

```suz
fn main() -> u8 {
    fix s = "\u{41}\u{200B}\u{1F600}"
    if s != "A${\u{200B}}😀" { return 1 }
    return 0
}
```

### log-017 シングルクォートのエスケープはテンプレートで拒否する
- 主根拠：`[symbol.escape]`
- 結果：コンパイルエラー `[symbol.escape]` 2:24

```suz
fn main() -> u8 {
    log info "invalid: \'"
    return 0
}
```

### log-018 テンプレートのUnicodeエスケープの範囲外を拒否する
- 主根拠：`[symbol.escape]`
- 結果：コンパイルエラー `[symbol.escape]` 2:15

```suz
fn main() -> u8 {
    log info "\u{D800}"
    return 0
}
```

### log-009 bool・enum・整数のログ表示
- 主根拠：`[symbol.value-format]`
- 補助根拠：`[log.output]`
- 結果：正常終了

enumは型名を付けず列挙子名だけを表示する。整数の区切りのアンダースコアは表示しない。

```suz
enum Wave: u8 { Sine, Saw }

fn main() -> u8 {
    fix yes = true
    fix no = false
    fix count = 1_234
    fix negative = -7
    log info "${yes} ${no} ${Wave.Saw} ${count} ${negative}"
    return 0
}
```

**標準エラー：**

```text
info log-009.suz:8: true false Saw 1234 -7
```

### log-010 浮動小数点の通常表記と小さい値の指数表記
- 主根拠：`[symbol.float-format]`
- 補助根拠：`[symbol.value-format]`
- 結果：正常終了

整数に見える値にも小数点を付ける。絶対値が1e-6未満の0でない値は指数表記にする。

```suz
fn main() -> u8 {
    fix whole = 1.0
    fix fraction = 0.125
    fix tiny = 1.0e-8
    fix negative = -1.0e-8
    log info "${whole} ${fraction} ${tiny} ${negative}"
    return 0
}
```

**標準エラー：**

```text
info log-010.suz:6: 1.0 0.125 1.0e-8 -1.0e-8
```

### log-011 warnレベルと同名の変数
- 主根拠：`[log.level]`
- 結果：正常終了

logの直後ではwarnレベルを指定し、埋め込み式のwarnは変数を参照する。

```suz
fn main() -> u8 {
    fix warn: u8 = 7
    log warn "count: ${warn}"
    return 0
}
```

**標準エラー：**

```text
warn log-011.suz:3: count: 7
```

### log-012 4レベルとerror出力後の続行
- 主根拠：`[log.level]`
- 補助根拠：`[src.log-level-words]`、`[log.output]`
- 結果：正常終了 7

既定の最低レベルはinfoなのでdebugの行は出力しない。errorレベルの出力後もreturnへ進む。errorは既存の予約語であり、変数名には使わない。

```suz
fn main() -> u8 {
    fix debug = 1
    fix info = 2
    fix warn = 3
    log debug "${debug}"
    log info "${info}"
    log warn "${warn}"
    log error "failed"
    return 7
}
```

**標準エラー：**

```text
info log-012.suz:6: 2
warn log-012.suz:7: 3
error log-012.suz:8: failed
```

### log-033 除外したログでは本文と埋め込みを評価しない
- 主根拠：`[log.filter]`
- 結果：正常終了

既定の最低レベルinfoではdebugを除外する。評価されるとpanicする呼び出しも実行しない。

```suz
fn message() -> text { panic "unexpected body evaluation" }
fn value() -> u8 { panic "unexpected interpolation evaluation" }
fn main() -> u8 {
    log debug message()
    log debug "${value()}"
    return 0
}
```

### log-024 除外ログにも反復内確保の警告を適用する
- 主根拠：`[log.filter]`
- 補助根拠：`[arena.loop-allocation]`
- 結果：正常終了 / 警告：`[arena.loop-allocation]` 3:19

```suz
fn main() -> u8 {
    for i in 0..<2 {
        log debug textbuf "${i}"
    }
    return 0
}
```

### log-030 ログの本文式も省略できない
- 主根拠：`[log.syntax]`
- 結果：コンパイルエラー `[log.syntax]` 2:13

```suz
fn main() -> u8 {
    log info
    return 0
}
```

### log-020 通常の本文式と埋め込み式
- 主根拠：`[output.template]`
- 補助根拠：`[arith.exact-use]`
- 結果：正常終了

通常の本文式はtextを要求する。symbolは暗黙変換し、条件式の腕の実行時テンプレートはtextbufで組み立てる。

```suz
fn message(n: u8) -> text { return textbuf "n=${n}" }
fn main() -> u8 {
    fix n: u8 = 255
    fix p = new n
    fix nums: .[u8] = .[3, 4]
    log info "${.p + 1}:${len nums}:${nums.[0]}:${n as u16}:${textbuf "ok"}"
    log info message(7)
    fix saved: symbol = "literal: \${n}"
    log info saved
    log info ifexpr n == 255 { textbuf "next=${n + 1}" } else { "no" }
    return 0
}
```

**標準エラー：**

```text
info log-020.suz:6: 256:2:3:255:ok
info log-020.suz:7: n=7
info log-020.suz:9: literal: ${n}
info log-020.suz:10: next=256
```

### log-025 条件式の腕へ断片出力の特例を広げない
- 主根拠：`[output.template]`
- 補助根拠：`[symbol.template]`
- 結果：コンパイルエラー `[symbol.template]` 2:28

log-020のtextbufを使う本文と異なり、実行時テンプレートを通常のtext式として使えない。

```suz
fn show(n: u8) -> void {
    log info ifexpr true { "${n}" } else { "" }
}
fn main() -> u8 { return 0 }
```

### log-023 本文式から短命なtextを持ち出せない
- 主根拠：`[output.template]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 4:17

```suz
fn main() -> u8 {
    log info expr {
        var saved: text = ""
        arena { saved = textbuf "inner" }
        saved
    }
    return 0
}
```

### log-026 panicでも正確な整数を表示する
- 主根拠：`[arith.exact-use]`
- 補助根拠：`[panic.runtime]`
- 結果：正常終了 101

```suz
fn main() -> u8 {
    fix count: u8 = 255
    panic ("count: ${count + 1}")
}
```

**標準エラー：**

```text
panic log-026.suz:3:5: count: 256
```

### log-027 空のpanic理由も受理する
- 主根拠：`[panic.stmt]`
- 結果：正常終了 101

理由が空でも接頭辞・位置・改行を出力する。標準エラーのコロンの後ろには半角空白が1つある。

```suz
fn main() -> u8 {
    panic ""
}
```

**標準エラー：**

```text
panic log-027.suz:2:5: 
```

### log-028 丸括弧で囲んだtextをpanic理由にする
- 主根拠：`[panic.stmt]`
- 結果：正常終了 101

```suz
fn main() -> u8 {
    fix message = "stopped"
    panic (message)
}
```

**標準エラー：**

```text
panic log-028.suz:3:5: stopped
```

### log-029 裸のpanicは拒否する
- 主根拠：`[panic.stmt]`
- 結果：コンパイルエラー `[panic.stmt]` 2:10

log-027の空の理由と異なり、理由式そのものを省略できない。

```suz
fn main() -> u8 {
    panic
}
```

### log-021 関数呼び出しをor panicの本文にする
- 主根拠：`[err.or-panic]`
- 補助根拠：`[panic.stmt]`
- 結果：正常終了 101

```suz
error Problem { Bad }
fn risky() -> u8 or Problem { fail Problem.Bad }
fn reason() -> text { return "stopped" }
fn main() -> u8 {
    return risky() or panic (reason())
}
```

**標準エラー：**

```text
panic log-021.suz:5:23: stopped
```

### log-022 成功時にはor panicの本文を評価しない
- 主根拠：`[err.or-panic]`
- 補助根拠：`[expr.or-binding]`
- 結果：正常終了

```suz
error Problem { Bad }
fn risky(ok: bool) -> u8 or Problem {
    if ok { return 0 }
    fail Problem.Bad
}
fn reason() -> text { panic "unexpected evaluation" }
fn main() -> u8 {
    return risky(true) or panic reason().[0:] or "fallback"
}
```
