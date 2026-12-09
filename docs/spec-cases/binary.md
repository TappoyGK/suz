# バイナリ分解

[目次と書式](../spec-cases.md)

### binary-001 バイト列を形式と照合して値を束縛する
- 主根拠：`[binary.decl]`
- 補助根拠：`[binary.element]`・`[binary.format]`・`[binary.rest]`
- 結果：正常終了

先頭の2バイトを定数と照合し、4ビットずつのフィールド、ビッグエンディアンの長さ、その長さのペイロード、残りを順に読む。

```suz
fix PACKET: .[u8] = .[0x53, 0x5A, 0x12, 0x00, 0x03, 0x61, 0x62, 0x63, 0xFF]

fn main() -> u8 {
    let [0x53, 0x5A, version: u4, flags: u4, n: u16be, payload: bytes(n), ..rest] = PACKET {
        log info "${version} ${flags} ${n} ${len payload} ${payload.[0] or 0} ${len rest}"
    } else {
        log info "mismatch"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-001.suz:5: 1 2 3 3 97 1
```

### binary-002 不足・余剰・定数の不一致ではelse側を実行する
- 主根拠：`[binary.rest]`
- 補助根拠：`[binary.decl]`・`[binary.const]`
- 結果：正常終了

残余のないパターンは入力をちょうど読み切った場合だけ一致する。1バイトの不足と余剰、先頭の定数の不一致は、いずれも不一致である。

```suz
fix THREE: .[u8] = .[1, 2, 3]

fn main() -> u8 {
    let [a: u8, b: u16be, c: u8] = THREE {
        return 1
    } else {
        log info "short"
    }
    let [a: u8, b: u8] = THREE {
        return 2
    } else {
        log info "extra"
    }
    let [2, ..] = THREE {
        return 3
    } else {
        log info "constant"
    }
    let [a: u8, b: u16be] = THREE {
        log info "${a} ${b}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-002.suz:7: short
info binary-002.suz:12: extra
info binary-002.suz:17: constant
info binary-002.suz:20: 1 515
```

### binary-003 空の入力は空のパターンと残余に一致する
- 主根拠：`[binary.element]`
- 補助根拠：`[binary.rest]`
- 結果：正常終了 3

`[]` は長さ0の配列だけに一致し、`[..rest]` は空を含む任意の配列に一致する。`else` を省略した場合、不一致では何もしない。

```suz
fix DATA: .[u8] = .[1]

fn main() -> u8 {
    fix empty = DATA.[1:]
    var count: u8 = 0
    let [] = empty {
        count += 1
    }
    let [..rest] = empty {
        count += len rest as u8 or 0
        count += 1
    }
    let [] = DATA {
        count += 10
    }
    let [..] = DATA {
        count += 1
    }
    return count
}
```

### binary-004 ビットフィールドはバイト境界をまたぐ
- 主根拠：`[binary.format]`
- 補助根拠：`[binary.align]`
- 結果：正常終了

ビット順は上位ビットからである。バイト境界の外から始まる `u16` は `be`・`le` なしで書ける。

```suz
fix BITS: .[u8] = .[0b1010_1100, 0b0011_0111]
fix MIDDLE: .[u8] = .[0xAB, 0xCD, 0xEF]

fn main() -> u8 {
    let [a: u3, b: u10, c: u3] = BITS {
        log info "${a} ${b} ${c}"
    }
    let [a: u4, b: u16, c: u4] = MIDDLE {
        log info "${a} ${b} ${c}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-004.suz:6: 5 390 7
info binary-004.suz:9: 10 48350 15
```

### binary-005 符号付きの幅1と幅64を符号拡張する
- 主根拠：`[binary.format]`
- 結果：正常終了

`i1` の1は−1である。`i64be` と `u64le` は64ビットの全範囲を読む。

```suz
fix SIGNS: .[u8] = .[0b1000_0001, 0x80, 0, 0, 0, 0, 0, 0, 0]
fix ALL: .[u8] = .[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]

fn main() -> u8 {
    let [one: i1, zero: u7, low: i64be] = SIGNS {
        log info "${one} ${zero} ${low}"
    }
    let [high: u64le] = ALL {
        log info "${high}"
    }
    let [minus: i64le] = ALL {
        log info "${minus}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-005.suz:6: -1 1 -9223372036854775808
info binary-005.suz:9: 18446744073709551615
info binary-005.suz:12: -1
```

### binary-006 24ビットの整数を両方のバイト順で読む
- 主根拠：`[binary.format]`
- 結果：正常終了

`01 02 03` は `u24be` で66051、`u24le` で197121である。`i24le` は24ビットで符号を拡張する。

```suz
fix ORDER: .[u8] = .[1, 2, 3, 1, 2, 3]
fix SIGNED: .[u8] = .[0xFF, 0xFF, 0xFF, 0, 0, 0x80, 0xFF, 0xFF, 0x7F]

fn main() -> u8 {
    let [big: u24be, little: u24le] = ORDER {
        log info "${big} ${little}"
    }
    let [minus: i24le, low: i24le, high: i24le] = SIGNED {
        log info "${minus} ${low} ${high}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-006.suz:6: 66051 197121
info binary-006.suz:9: -1 -8388608 8388607
```

### binary-007 16から64ビットのすべての幅を読む
- 主根拠：`[binary.format]`
- 結果：正常終了

バイト順を付けた書式の幅は16・24・32・40・48・56・64ビットである。

```suz
fix DATA: .[u8] = .[
    1, 2,
    1, 2, 3, 4,
    1, 2, 3, 4, 5,
    1, 2, 3, 4, 5, 6,
    1, 2, 3, 4, 5, 6, 7,
]

fn main() -> u8 {
    let [a: u16le, b: u32be, c: u40le, d: i48be, e: u56le] = DATA {
        log info "${a} ${b} ${c} ${d} ${e}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-007.suz:11: 513 16909060 21542142465 1108152157446 1976943448883713
```

### binary-008 浮動小数点数の特殊値を復元する
- 主根拠：`[binary.format]`
- 結果：正常終了

浮動小数点の書式はビット列をそのまま復元する。`-0.0`・`±inf`・NaN も一致する。

```suz
fix FLOATS: .[u8] = .[
    0x80, 0, 0, 0,
    0, 0, 0x80, 0x7F,
    0, 0, 0, 0, 0, 0, 0xF0, 0xFF,
    0x7F, 0xF8, 0, 0, 0, 0, 0, 0,
]

fn main() -> u8 {
    let [zero: f32be, up: f32le, down: f64le, other: f64be] = FLOATS {
        log info "${zero} ${up} ${down} ${other != other}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-008.suz:10: -0.0 inf -inf true
```

### binary-009 名前付きの定数とASCII文字列と照合する
- 主根拠：`[binary.const]`
- 補助根拠：`[binary.element]`
- 結果：正常終了 2

大文字で始まる名前は定数である。文字列のNULも長さに含め、途中で打ち切らない。`_` は値を束縛せずに読み飛ばす。

```suz
fix TAG: u8 = 0b1010
fix HEADER: .[u8] = .[0x52, 0x49, 0x46, 0x46, 0, 0xA5, 1, 2]

fn main() -> u8 {
    let ["RIFF\0", TAG: u4, _: u4, _: bytes(1), last: u8] = HEADER {
        return last
    }
    return 0
}
```

### binary-010 長さ式に前の値を使う
- 主根拠：`[binary.length]`
- 補助根拠：`[arith.exact]`
- 結果：正常終了

長さ式は正確な算術で求める。`bytes(0)` は長さ0の参照に一致する。

```suz
fix CHUNK: .[u8] = .[10, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]

fn main() -> u8 {
    let [size: u8, empty: bytes(0), _: u16be, body: bytes(size - 8 + (size % 4)), tail: bytes(size / 5 * 2)] = CHUNK {
        log info "${size} ${len empty} ${len body} ${len tail}"
    }
    return 0
}
```

**標準エラー：**

```text
info binary-010.suz:5: 10 0 4 4
```

### binary-011 負の長さ・ゼロ除算・残りを超える長さは不一致になる
- 主根拠：`[binary.length]`
- 結果：正常終了

入力の値による誤りはパニックせず、不一致として `else` 側を実行する。

```suz
fn probe(data: .[u8]) -> u8 {
    var misses: u8 = 0
    let [a: u8, _: bytes(a - 2), ..] = data {} else {
        misses += 1
    }
    let [a: u8, _: bytes(4 / (a - 1)), ..] = data {} else {
        misses += 1
    }
    let [a: u8, _: bytes(a * 100), ..] = data {} else {
        misses += 1
    }
    return misses
}

fn main() -> u8 {
    fix data: .[u8] = .[1, 2, 3]
    log info "${probe(data)}"
    return 0
}
```

**標準エラー：**

```text
info binary-011.suz:17: 3
```

### binary-012 別名からの書き込みと束縛した値
- 主根拠：`[binary.alias]`
- 補助根拠：`[binary.bind]`
- 結果：正常終了

数値は照合時の値のコピーである。切り出しは対象の配列を指すため、範囲内への書き込みは切り出しから見える。

```suz
fn main() -> u8 {
    arena {
        fix buffer = new #[0 as u8; 4]
        buffer#[0] = 7
        let [head: u8, ..tail] = buffer {
            buffer#[0] = 9
            buffer#[1] = 5
            log info "${head} ${tail.[0] or 0} ${len tail}"
        }
    }
    return 0
}
```

**標準エラー：**

```text
info binary-012.suz:8: 7 5 3
```

### binary-013 束縛はelse側で使えない
- 主根拠：`[binary.bind]`
- 補助根拠：`[decl.local-scope]`
- 結果：コンパイルエラー `[decl.local-scope]` 7:16

束縛した名前は本体の中だけで有効である。

```suz
fix DATA: .[u8] = .[1]

fn main() -> u8 {
    let [value: u8] = DATA {
        return value
    } else {
        return value
    }
    return 0
}
```

### binary-014 同じ名前を2回束縛できない
- 主根拠：`[binary.bind]`
- 補助根拠：`[decl.shadowing]`
- 結果：コンパイルエラー `[decl.shadowing]` 4:17

同じパターンの中でもシャドーイング禁止を適用する。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [a: u8, a: u8, ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-015 短命な入力の切り出しを外へ返せない
- 主根拠：`[binary.alias]`
- 補助根拠：`[arena.store]`
- 結果：コンパイルエラー `[arena.store]` 5:20

切り出しは対象の配列の所属する作業領域と寿命を引き継ぐ。

```suz
fn leak() -> .[u8] {
    arena {
        fix buffer = new #[0 as u8; 4]
        let [_: u8, ..rest] = buffer {
            return rest
        }
    }
    return .[1 as u8]
}

fn main() -> u8 {
    return len leak() as u8 or 0
}
```

### binary-016 バイト境界の複数バイトにはバイト順が要る
- 主根拠：`[binary.format]`
- 結果：コンパイルエラー `[binary.format]` 4:13

バイト境界から始まる16ビット以上の8の倍数の幅は、`be`・`le` を書く。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [n: u16, ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-017 浮動小数点数にはバイト順が要る
- 主根拠：`[binary.format]`
- 結果：コンパイルエラー `[binary.format]` 4:13

`be`・`le` のない `f32`・`f64` は書けない。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [x: f32] = DATA {
        return 1
    }
    return 0
}
```

### binary-018 幅の範囲外の書式を拒否する
- 主根拠：`[binary.format]`
- 結果：コンパイルエラー `[binary.format]` 4:13

ビットフィールドの幅は1〜64である。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [x: u65, ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-019 バイト順の書式はバイト境界から始める
- 主根拠：`[binary.align]`
- 補助根拠：`[binary.format]`
- 結果：コンパイルエラー `[binary.align]` 4:17

`u4` の後はバイト境界ではない。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [a: u4, b: u16le, c: u4] = DATA {
        return 1
    }
    return 0
}
```

### binary-020 パターンの末尾はバイト境界にする
- 主根拠：`[binary.align]`
- 結果：コンパイルエラー `[binary.align]` 4:9

暗黙の詰め物は入れない。末尾の違反の主診断位置は `[` である。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [a: u4] = DATA {
        return 1
    }
    return 0
}
```

### binary-021 定数だけの長さ式のゼロ除算を拒否する
- 主根拠：`[binary.length]`
- 補助根拠：`[arith.div-zero-always]`
- 結果：コンパイルエラー `[arith.div-zero-always]` 4:21

定数だけの長さ式は通常の定数式として検査する。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [_: bytes(1 / 0), ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-022 長さ式に外側の変数を使えない
- 主根拠：`[binary.length]`
- 結果：コンパイルエラー `[binary.length]` 5:26

長さ式には、定数と同じパターンで前に束縛した整数の名前だけを使える。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    var count = 2
    let [a: u8, b: bytes(count), ..] = DATA {
        return a
    }
    count = 1
    return 0
}
```

### binary-023 書式の幅に収まらない定数を拒否する
- 主根拠：`[binary.const]`
- 結果：コンパイルエラー `[binary.const]` 4:10

定数は丸めない。`0b1000` は3ビットに収まらない。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [0b1000: u3, ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-024 1バイトに収まらない定数を拒否する
- 主根拠：`[binary.const]`
- 結果：コンパイルエラー `[binary.const]` 4:10

書式のない整数の定数は0〜255である。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [256, ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-025 ASCIIでない文字列を拒否する
- 主根拠：`[binary.const]`
- 結果：コンパイルエラー `[binary.const]` 4:10

文字列の全バイトがASCIIでなければならない。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let ["é", ..] = DATA {
        return 1
    }
    return 0
}
```

### binary-026 残余は末尾にだけ書ける
- 主根拠：`[binary.rest]`
- 結果：コンパイルエラー `[binary.rest]` 4:10

`..` はパターンの末尾に1回だけ書ける。

```suz
fix DATA: .[u8] = .[1, 2, 3, 4]

fn main() -> u8 {
    let [.., a: u8] = DATA {
        return 1
    }
    return 0
}
```

### binary-027 u8以外の配列は照合できない
- 主根拠：`[binary.target]`
- 結果：コンパイルエラー `[binary.target]` 3:23

対象は非nilの1次元の `.[u8]` または `#[u8]` である。

```suz
fn main() -> u8 {
    fix data: .[u16] = .[1]
    let [a: u8, ..] = data {
        return a
    }
    return 0
}
```

### binary-028 nil許容の配列は照合できない
- 主根拠：`[binary.target]`
- 補助根拠：`[arena.let]`
- 結果：コンパイルエラー `[binary.target]` 3:23

nil許容の配列は、`let` で非nilにしてから照合する。

```suz
fn main() -> u8 {
    fix data: .[u8]? = nil
    let [a: u8, ..] = data {
        return a
    }
    return 0
}
```

### binary-029 本体とelseの両方が戻れば関数の末尾へ進まない
- 主根拠：`[fn.flow-analysis]`
- 補助根拠：`[binary.decl]`
- 結果：正常終了 3

```suz
fix D: .[u8] = .[0x01, 0x02]
fn main() -> u8 {
    let [a: u8, b: u8] = D { return a + b } else { return 0 }
}
```

### binary-030 関数をまたいで短命な入力の切り出しを返せない
- 主根拠：`[binary.alias]`
- 補助根拠：`[arena.summary]`
- 結果：コンパイルエラー `[arena.store]` 11:16

残余を返す関数の結果は、引数の配列の作業領域と寿命を引き継ぐ。

```suz
fn rest(data: .[u8]) -> .[u8] {
    let [_: u8, ..tail] = data {
        return tail
    }
    return data
}

fn leak() -> .[u8] {
    arena {
        fix buffer = new #[0 as u8; 4]
        return rest(buffer)
    }
}

fn main() -> u8 {
    return len leak() as u8 or 0
}
```

### binary-031 対象の式の `or return` を拒否する
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[binary.decl]`
- 結果：コンパイルエラー `[expr.or-return-position]` 8:37

```suz
error Err { Bad }
fix D: .[u8] = .[1, 2, 3]
fn get(ok: bool) -> .[u8] or Err {
    if ok { return D }
    fail Err.Bad
}
fn main() -> u8 {
    let [a: u8, ..] = get(false) or return 4 {
        return a
    }
    return 0
}
```

### binary-032 値ブロックの中の分解の本体で制御移動を拒否する
- 主根拠：`[expr.jump-prohibited]`
- 補助根拠：`[binary.decl]`
- 結果：コンパイルエラー `[expr.jump-prohibited]` 11:28

```suz
error Err { Bad }
fix D: .[u8] = .[1, 2, 3]
fn get(ok: bool) -> .[u8] or Err {
    if ok { return D }
    fail Err.Bad
}
fn main() -> u8 {
    fix x: u8 = expr {
        var y: u8 = 0
        let [a: u8, ..] = D {
            y = a + 255 or return 9
        }
        y
    }
    log info "after ${x}"
    return x
}
```

### binary-033 分解の本体の式の一部分の `or fail` を拒否する
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[binary.decl]`
- 結果：コンパイルエラー `[expr.or-return-position]` 9:40

```suz
error Err { Bad }
fix D: .[u8] = .[1, 2, 3]
fn get(ok: bool) -> .[u8] or Err {
    if ok { return D }
    fail Err.Bad
}
fn g() -> u8 or Err {
    let [a: u8, ..] = D {
        fix x: u8 = 1 + (get(false) or fail).[0] or 0
        return x + a
    }
    return 0
}
fn main() -> u8 { return g() or 7 }
```

### binary-034 分解の `else` の式の一部分の `or return` を拒否する
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[binary.decl]`
- 結果：コンパイルエラー `[expr.or-return-position]` 11:37

```suz
error Err { Bad }
fix D: .[u8] = .[1, 2, 3]
fn get(ok: bool) -> .[u8] or Err {
    if ok { return D }
    fail Err.Bad
}
fn main() -> u8 {
    let [a: u8, ..] = D {
        return 0
    } else {
        fix x: u8 = 1 + (a + 200 or return 9)
        return x
    }
}
```
