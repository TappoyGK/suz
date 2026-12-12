# 事実と証明の共通規則

整数の値取得・区間・合流・失効と配列寸法を、契約と添字の両方で検証する。

### flow-185 非負と有限の除外定数を加えた順序によらず端点を縮める
- 主根拠：`[facts.model]`
- 結果：正常終了

```suz
@expects(a >= 0 && a != 1 && a != 0)
@ensures(return >= 2)
fn first(a: i64) -> i64 { return a }
@expects(a != 0 && a >= 0 && a != 1)
@ensures(return >= 2)
fn second(a: i64) -> i64 { return a }
fn main() -> u8 {
    if first(2) != 2 || second(3) != 3 { return 1 }
    return 0
}
```

### flow-186 算術途中値は切り詰めず相殺後の値を格納する
- 主根拠：`[facts.transfer]`
- 結果：正常終了

```suz
@ensures(return == a)
fn same(a: i64) -> i64 { return -a + a + a }
@ensures(return == 0)
fn zero(a: i64) -> i64 { return -a + a }
fn main() -> u8 {
    fix smallest: i64 = -9223372036854775808
    if same(smallest) != smallest || zero(smallest) != 0 { return 1 }
    return 0
}
```

### flow-187 ビットマスクと算術右シフトの区間を束縛と契約に引き継ぐ
- 主根拠：`[facts.transfer]`
- 結果：正常終了

```suz
@ensures(return >= 0 && return <= 15)
fn mask(a: i64) -> i64 { fix b = a & 15
    return b }
@ensures(return >= -4 && return <= 3)
fn shift(a: i8) -> i8 { fix b = a >> 5
    return b }
@ensures(return >= 0 && return <= 7)
fn logical(a: i8) -> i8 { return a >>> 5 }
fn main() -> u8 {
    if mask(-1) != 15 || shift(-128) != -4 || logical(-1) != 7 { return 1 }
    return 0
}
```

### flow-188 変数同士の積も各変数の区間から添字を保証する
- 主根拠：`[facts.transfer]`
- 結果：正常終了

```suz
@expects(0 <= i && i <= 3 && 0 <= j && j <= 2)
fn read(i: i32, j: i32) -> i32 {
    fix a = new .[7 as i32; 10]
    fix k = i * j
    return a.[k]
}
fn main() -> u8 { if read(3, 2) != 7 { return 1 }
    return 0 }
```

### flow-189 積の推定区間が必要な添字範囲を超える場合は拒否する
- 主根拠：`[facts.transfer]`
- 結果：コンパイルエラー `[array.access-handler]` 4:13

```suz
@expects(0 <= i && i <= 3 && 0 <= j && j <= 5)
fn read(i: i32, j: i32) -> i32 {
    fix a = new .[7 as i32; 10]
    return a.[i * j]
}
fn main() -> u8 { return 0 }
```

### flow-217 除算と剰余を添字と切り出しへ直接書いても区間を保証する
- 主根拠：`[facts.transfer]`
- 結果：正常終了

```suz
fn from_len(y: len_t) -> i64 {
    fix hues = .[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
    if y < 32 { return hues.[y / 2] }
    return 0
}
fn from_unsigned(y: u64) -> i64 {
    fix hues = new .[7 as i64; 16]
    if y < 32 { return hues.[y / 2] }
    return 0
}
fn modulo(b: u64) -> i64 { fix hues = new .[7 as i64; 16]
    return hues.[b % 16] }
fn signed(b: i64) -> i64 { fix hues = new .[7 as i64; 16]
    if b >= 0 { return hues.[b % 16] }
    return 0 }
fn sliced(y: len_t) -> len_t { fix hues = new .[7 as i64; 16]
    if y < 32 { return len hues.[:y / 2] }
    return 0 }
fn main() -> u8 {
    if from_len(31) != 16 || from_unsigned(31) != 7 || modulo(31) != 7 || signed(31) != 7 || sliced(31) != 15 { return 1 }
    return 0
}
```

### flow-218 除算の上限が添字の最大値を超える場合は拒否する
- 主根拠：`[facts.transfer]`
- 結果：コンパイルエラー `[array.access-handler]` 3:28

```suz
fn f(y: len_t) -> i64 {
    fix hues = new .[7 as i64; 16]
    if y < 33 { return hues.[y / 2] }
    return 0
}
fn main() -> u8 { return 0 }
```

### flow-219 符号付き剰余の負の結果を添字として保証しない
- 主根拠：`[facts.transfer]`
- 結果：コンパイルエラー `[array.access-handler]` 3:16

```suz
fn f(b: i64) -> i64 {
    fix hues = new .[7 as i64; 16]
    return hues.[b % 16]
}
fn main() -> u8 { return 0 }
```

### flow-220 定数名と構造体の定数フィールドを整数定数式の範囲に使う
- 主根拠：`[facts.transfer]`
- 結果：正常終了

```suz
fix W: i32 = 24
range Col: i8 = 0..<24
range Nib: u8 = 0..=15
struct Cfg { w: i32 }
fix CFG: Cfg = Cfg { w: 15 }
fn h(s: u64) -> Col { return (s % W) as Col }
fn f(b: u64) -> Nib { return (b % CFG.w) as Nib }
fn composed(b: u64) -> Nib { return (b % (CFG.w + 1)) as Nib }
fn main() -> u8 {
    if h(47) != 23 || f(29) != 14 || composed(31) != 15 { return 1 }
    return 0
}
```

### flow-221 定数式を使っても変換先の範囲を超える可能性があれば拒否する
- 主根拠：`[facts.transfer]`
- 結果：コンパイルエラー `[expr.cast-handler]` 4:42

```suz
range Nib: u8 = 0..=15
struct Cfg { w: i32 }
fix CFG: Cfg = Cfg { w: 17 }
fn f(b: u64) -> Nib { return (b % CFG.w) as Nib }
fn main() -> u8 { return 0 }
```

### flow-222 切り出しの終端の区間が配列長を超える場合は拒否する
- 主根拠：`[facts.transfer]`
- 結果：コンパイルエラー `[array.access-handler]` 3:32

```suz
fn f(y: len_t) -> len_t {
    fix hues = new .[7 as i64; 16]
    if y < 35 { return len hues.[:y / 2] }
    return 0
}
fn main() -> u8 { return 0 }
```

### flow-193 代入と複合代入は取得した旧値と更新後の値を分ける
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
@ensures(return == a + 2)
fn next(a: i32) -> i32 { var x = a
    x = x + 1
    x += 1
    return x }
fn main() -> u8 { if next(3) != 5 { return 1 }
    return 0 }
```

### flow-194 再代入で以前の正数条件を使わない
- 主根拠：`[facts.values]`
- 結果：コンパイルエラー `[contract.ensures]` 4:16

```suz
@ensures(return > 0)
fn changed(a: i32) -> i32 { var x = a
    if x > 0 { x = 0
        return x }
    return 1 }
fn main() -> u8 { return 0 }
```

### flow-204 後続引数の更新は先に取得した整数値を変えない
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
@ensures(return == a)
fn first(a: i32, b: i32) -> i32 { return a }
@ensures(return == a)
fn call(a: i32) -> i32 {
    var x = a
    return first(x, expr { x = 0
        x })
}
fn main() -> u8 { if call(7) != 7 { return 1 }
    return 0 }
```

### flow-208 関数本体の定数返却から未宣言の事後条件を推測しない
- 主根拠：`[facts.values]`
- 結果：コンパイルエラー `[contract.ensures]` 3:30

```suz
fn positive() -> i32 { return 1 }
@ensures(return > 0)
fn forward() -> i32 { return positive() }
fn main() -> u8 { return 0 }
```

### flow-191 ifexprの格納成功後の区間を直接returnと束縛後で共用する
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
@ensures(return >= 0)
fn direct(a: i64) -> i64 { return ifexpr a < 0 { -a } else { a } }
@ensures(return >= 0)
fn bound(a: i64) -> i64 { fix r = ifexpr a < 0 { -a } else { a }
    return r }
fn main() -> u8 { if direct(-3) != 3 || bound(4) != 4 { return 1 }
    return 0 }
```

### flow-192 ifexprは腕内の別々の局所変数を介した共通関係を保つ
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
@expects(n > 0 && i >= 0)
@ensures(return >= 0 && return < n)
fn clamp(i: i64, n: i64) -> i64 {
    return ifexpr i < n { fix x = i
        x } else { fix y = n - 1
        y }
}
fn main() -> u8 { if clamp(9, 3) != 2 || clamp(1, 3) != 1 { return 1 }
    return 0 }
```

### flow-196 orの代替値は成功側の区間と合流する
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
@ensures(return >= 0)
fn absolute(a: i64) -> i64 { return ifexpr a < 0 { -a or 0 } else { a } }
fn main() -> u8 { if absolute(-9223372036854775808) != 0 { return 1 }
    return 0 }
```

### flow-197 負の代替値へ成功側の正数条件を持ち越さない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[contract.ensures]` 2:37

```suz
@ensures(return >= 0)
fn absolute(a: i64) -> i64 { return ifexpr a < 0 { -a or -1 } else { a } }
fn main() -> u8 { return 0 }
```

### flow-202 事実上到達不能なifexprの腕は値の合流から除く
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
@expects(a >= 0)
@ensures(return >= 0)
fn reachable(a: i32) -> i32 { return ifexpr a < 0 { -1 } else { a } }
fn main() -> u8 { if reachable(3) != 3 { return 1 }
    return 0 }
```

### flow-203 matchexprのパターンと入れ子の結果区間を合流する
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
@ensures(return >= 0 && return <= 2)
fn classify(a: i32) -> i32 {
    return matchexpr a {
        0 => 0
        1..=2 => a
        _ => ifexpr a < 0 { 1 } else { 2 }
    }
}
fn main() -> u8 { if classify(-10) != 1 || classify(2) != 2 { return 1 }
    return 0 }
```

### flow-206 宣言した事後条件とorの代替値の共通範囲だけを残す
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
error Missing { Value }
@ensures(return >= 1)
fn positive(fail_now: bool) -> i32 or Missing {
    if fail_now { fail Missing.Value }
    return 1
}
@ensures(return >= 0)
fn handled(flag: bool) -> i32 { return positive(flag) or 0 }
fn main() -> u8 { if handled(true) != 0 || handled(false) != 1 { return 1 }
    return 0 }
```

### flow-207 負の代替値に呼び出しの正数保証を移さない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[contract.ensures]` 9:27

```suz
error Missing { Value }
@ensures(return >= 1)
fn positive(fail_now: bool) -> i32 or Missing {
    if fail_now { fail Missing.Value }
    return 1
}
@ensures(return >= 0)
fn handled(flag: bool) -> i32 {
    return positive(flag) or -1
}
fn main() -> u8 { return 0 }
```

### flow-209 一方の腕だけの除外条件を合流後へ持ち越さない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[contract.ensures]` 3:12

```suz
@ensures(return > 0)
fn choose(a: i32, flag: bool) -> i32 {
    return ifexpr flag && a > 0 { a } else { 0 }
}
fn main() -> u8 { return 0 }
```

### flow-210 到達不能な腕も名前を検査する
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[decl.local-scope]` 2:51

```suz
@expects(a >= 0)
fn invalid(a: i32) -> i32 { return ifexpr a < 0 { missing } else { a } }
fn main() -> u8 { return 0 }
```

### flow-214 別名を介した腕の区間を他の腕へ持ち越さない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[contract.ensures]` 5:12

```suz
@ensures(return >= 0)
fn choose(a: i32) -> i32 {
    var x = a
    x = a
    return ifexpr a >= 0 { x } else { x }
}
fn main() -> u8 { return 0 }
```

### flow-215 orの各経路での更新後の変数と結果の関係を合流する
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
error Missing { Value }
@ensures(return == a)
fn attempt(a: i32, fail_now: bool) -> i32 or Missing {
    if fail_now { fail Missing.Value }
    return a
}
@expects(a == b)
fn equal(a: i32, b: i32) -> void {}
fn choose(a: i32, fail_now: bool) -> i32 {
    var x = a
    fix result = attempt(x, fail_now) or expr { x = 0
        x }
    equal(result, x)
    return result
}
fn main() -> u8 {
    if choose(7, false) != 7 || choose(7, true) != 0 { return 1 }
    return 0
}
```

### flow-216 orの片方でだけ成立する更新後の値との等式は拒否する
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[contract.expects]` 13:5

```suz
error Missing { Value }
@ensures(return == a)
fn attempt(a: i32, fail_now: bool) -> i32 or Missing {
    if fail_now { fail Missing.Value }
    return a
}
@expects(a == b)
fn equal(a: i32, b: i32) -> void {}
fn choose(a: i32, fail_now: bool) -> i32 {
    var x = a
    fix result = attempt(x, fail_now) or expr { x = 0
        1 }
    equal(result, x)
    return result
}
fn main() -> u8 {
    if choose(7, false) != 7 || choose(7, true) != 0 { return 1 }
    return 0
}
```

### flow-198 構造体配列フィールドの寸法をコピーとwithへ引き継ぐ
- 主根拠：`[facts.field-dimensions]`
- 結果：正常終了

```suz
struct Grid { cells: .[i32], other: i32 }
@expects(i < len self.cells)
fn Grid.at(i: len_t) -> i32 { return self.cells.[i] }
fn main() -> u8 {
    fix g = Grid { cells: new .[7 as i32; 8], other: 0 }
    fix copy = g with { other: 1 }
    if copy.at(3) != 7 || copy.cells.[3] != 7 { return 1 }
    return 0
}
```

### flow-199 varの構造体初期値から寸法を自動では記憶しない
- 主根拠：`[facts.field-dimensions]`
- 結果：コンパイルエラー `[array.access-handler]` 5:24

```suz
struct Grid { cells: .[i32] }
fn main() -> u8 {
    var g = Grid { cells: new .[7 as i32; 8] }
    g = Grid { cells: new .[7 as i32; 8] }
    fix value = g.cells.[3]
    return 0
}
```

### flow-205 後続フィールドの更新は取得済みの配列寸法を変えない
- 主根拠：`[facts.field-dimensions]`
- 結果：正常終了

```suz
struct Grid { cells: .[i32], other: i32 }
fn main() -> u8 {
    var original = Grid { cells: new .[7 as i32; 8], other: 0 }
    if len original.cells == 8 {
        fix copy = Grid {
            cells: original.cells,
            other: expr {
            original#cells = .[]
                1
            },
        }
        if copy.cells.[7] != 7 || len original.cells != 0 { return 1 }
    }
    return 0
}
```

### flow-212 withで差し替えたフィールドは新しい参照の寸法を使う
- 主根拠：`[facts.field-dimensions]`
- 結果：正常終了

```suz
struct Grid { cells: .[i32] }
fn main() -> u8 {
    fix first = Grid { cells: new .[1 as i32; 8] }
    fix second = first with { cells: new .[2 as i32; 3] }
    if len second.cells != 3 || second.cells.[2] != 2 { return 1 }
    if first.cells.[7] != 1 { return 2 }
    return 0
}
```

### flow-200 列挙型部分配列の残る寸法を反復と契約で共用する
- 主根拠：`[facts.enum-dimensions]`
- 結果：正常終了

```suz
enum Half: u8 { Top, Bottom }
@ensures(return == w)
fn width(m: .[i32; Half, w], row: Half) -> len_t { return len m.[row] }
@expects(i < len m.[row])
fn at(m: .[i32; Half, w], row: Half, i: len_t) -> i32 { return m.[row].[i] }
fn total(m: .[i32; Half, w]) -> i32 {
    var row = Half.Top
    row = Half.Bottom
    fix bottom = m.[row]
    var s: i32 = 0
    for c, x in m.[Half.Top] { s += x + bottom.[c] }
    return s
}
fn main() -> u8 {
    fix m: .[i32; Half, w] = new .[1 as i32; Half, 3]
    if width(m, Half.Bottom) != 3 || at(m, Half.Top, 2) != 1 || total(m) != 6 { return 1 }
    return 0
}
```

### flow-201 整数添字で選ぶ未知寸法の部分配列には追加の項規則を適用しない
- 主根拠：`[facts.enum-dimensions]`
- 結果：コンパイルエラー `[array.access-handler]` 4:43

```suz
fn read(m: .[i32; h, w], row: len_t) -> i32 {
    if row < h {
        var s: i32 = 0
        for c, x in m.[row] { s += m.[row].[c] }
        return s
    }
    return 0
}
fn main() -> u8 { return 0 }
```

### flow-211 列挙型添字の副作用でも先に取得した矩形配列の寸法を保つ
- 主根拠：`[facts.enum-dimensions]`
- 結果：正常終了

```suz
enum Half: u8 { Top, Bottom }
fn main() -> u8 {
    var matrix: .[i32; Half, _] = new .[7 as i32; Half, 3]
    if len matrix.[Half.Top] == 3 {
        fix selected = matrix.[expr {
            matrix = new .[0 as i32; Half, 1]
            Half.Bottom
        }]
        if selected.[2] != 7 { return 1 }
        if len matrix.[Half.Top] != 1 { return 2 }
    }
    return 0
}
```

### flow-213 列挙型の複数軸選択を構造体フィールドと契約でも対応づける
- 主根拠：`[facts.enum-dimensions]`
- 結果：正常終了

```suz
enum Side: u8 { Left, Right }
struct Cube { cells: .[i32; Side, Side, _] }
@ensures(return == w)
fn width(m: .[i32; Side, Side, w], a: Side, b: Side) -> len_t {
    return len m.[a].[b]
}
@expects(i < len m.[a].[b])
fn at(m: .[i32; Side, Side, w], a: Side, b: Side, i: len_t) -> i32 {
    return m.[a].[b].[i]
}
fn main() -> u8 {
    fix cube = Cube { cells: new .[9 as i32; Side, Side, 3] }
    fix row = cube.cells.[Side.Right].[Side.Left]
    if row.[2] != 9 || width(cube.cells, Side.Left, Side.Right) != 3 { return 1 }
    if at(cube.cells, Side.Left, Side.Right, 2) != 9 { return 2 }
    return 0
}
```

### flow-195 直接returnする呼び出し結果に事後条件を引き継ぐ
- 主根拠：`[contract.ensures-propagate]`
- 結果：正常終了

```suz
@ensures(return >= 0)
fn positive() -> i64 { return 1 }
@ensures(return >= 0)
fn forward() -> i64 { return positive() }
fn main() -> u8 { if forward() != 1 { return 1 }
    return 0 }
```

### flow-190 積の関係式だけでは変数の区間を狭めない
- 主根拠：`[contract.proof-diagnostic]`
- 結果：コンパイルエラー `[array.access-handler]` 3:49

```suz
fn read(i: i32, j: i32) -> i32 {
    fix a = new .[7 as i32; 10]
    if 0 <= i && 0 <= j && i * j < 10 { return a.[i * j] }
    return 0
}
fn main() -> u8 { return 0 }
```

### flow-270 値の構造体のフィールドの条件で添字の範囲を証明する
- 主根拠：`[facts.model]`
- 結果：正常終了

```suz
struct Counter { n: i32 }
fix T: .[u8] = .[7, 8, 9, 10]
fn pick(c: Counter) -> u8 {
    if 0 <= c.n < 4 { return T.[c.n] }
    return 0
}
fn main() -> u8 {
    if pick(Counter { n: 2 }) != 9 { return 1 }
    if pick(Counter { n: 4 }) != 0 { return 2 }
    return 0
}
```

### flow-271 フィールドの条件を確かめずに添字に使わない
- 主根拠：`[facts.model]`
- 結果：コンパイルエラー `[array.access-handler]` 4:27

```suz
struct Counter { n: i32 }
fix T: .[u8] = .[7, 8, 9, 10]
fn pick(c: Counter) -> u8 {
    if 0 <= c.n { return T.[c.n] }
    return 0
}
fn main() -> u8 { return pick(Counter { n: 1 }) }
```

### flow-272 入れ子の値のフィールドの経路を項にする
- 主根拠：`[facts.model]`
- 結果：正常終了

```suz
struct Inner { n: u8 }
struct Outer { a: Inner, b: Inner }
fn pick(o: Outer, t: .[u8]) -> u8 {
    if o.a.n < len t && o.b.n < len t { return t.[o.a.n] + t.[o.b.n] }
    return 0
}
fn main() -> u8 {
    fix t: .[u8] = .[1, 2, 3]
    if pick(Outer { a: Inner { n: 0 }, b: Inner { n: 2 } }, t) != 4 { return 1 }
    return 0
}
```

### flow-273 配列の要素のフィールドは項にしない
- 主根拠：`[facts.model]`
- 結果：コンパイルエラー `[array.access-handler]` 3:54

```suz
struct Counter { n: i32 }
fn pick(cs: .[Counter], t: .[u8]) -> u8 {
    if len cs > 0 && 0 <= cs.[0].n < len t { return t.[cs.[0].n] }
    return 0
}
fn main() -> u8 { return 0 }
```

### flow-274 値のフィールドへの代入の後で、代入した値を使う
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
struct Counter { n: i32, k: i32 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    var c = Counter { n: 0, k: 1 }
    c#n = 3
    if t.[c.n] + t.[c.k] != 10 { return 1 }
    c#n = c.n - 1
    if t.[c.n] != 5 { return 2 }
    return 0
}
```

### flow-275 構造体リテラル・with・コピーのフィールドの値を引き継ぐ
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
struct Counter { n: i32, k: i32 }
fn three() -> i32 { return 3 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    var c = Counter { n: 1, k: 2 }
    fix d = c
    fix e = c with { k: 0 }
    c#n = three()
    c#k = three()
    if t.[d.n] + t.[d.k] + t.[e.n] + t.[e.k] != 20 { return 1 }
    return 0
}
```

### flow-276 確保した構造体の参照の先のフィールドを使う
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
struct Box { v: i32 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix b = new Box { v: 1 }
    b#v = b.v + 1
    if t.[b.v] != 5 { return 1 }
    return 0
}
```

### flow-277 取得したフィールドの値の範囲は、参照の先の書き換えの後も残る
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
struct Box { v: i32 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix b = new Box { v: 2 }
    fix n = b.v
    b#v = 9
    if t.[n] != 5 { return 1 }
    return 0
}
```

### flow-278 参照を何段たどった経路にも書き込んだ値を覚える
- 主根拠：`[facts.values]`
- 結果：正常終了

```suz
struct Box { v: i32 }
struct Node { next: mut Box }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix n = new Node { next: new Box { v: 0 } }
    n.next#v = 3
    if t.[n.next.v] != 5 { return 1 }
    return 0
}
```

### flow-279 兄弟のフィールドへの代入では条件を忘れない
- 主根拠：`[facts.conditions]`
- 結果：正常終了

```suz
struct Counter { n: i32, k: i32 }
fn get() -> i32 { return 2 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    var c = Counter { n: get(), k: 0 }
    if 0 <= c.n < 4 {
        c#k = 9
        if t.[c.n] != 5 { return 1 }
    }
    return 0
}
```

### flow-280 フィールドへの代入で、そのフィールドの条件を忘れる
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 8:17

```suz
struct Counter { n: i32, k: i32 }
fn get() -> i32 { return 2 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    var c = Counter { n: get(), k: 0 }
    if 0 <= c.n < 4 {
        c#n = get()
        return t.[c.n]
    }
    return 0
}
```

### flow-281 更新メソッドの呼び出しで受け手のフィールドの条件を忘れる
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 7:13

```suz
struct Counter { n: i32 }
fn Counter#bump() -> void { self#n = self.n + 1 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    var c = Counter { n: 1 }
    c#bump()
    return t.[c.n]
}
```

### flow-282 別名の参照を通した書き込みで、共有先の条件を忘れる
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 8:17

```suz
struct Box { v: i32 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix a = new Box { v: 1 }
    fix b = a
    if 0 <= a.v < 4 {
        b#v = 7
        return t.[a.v]
    }
    return 0
}
```

### flow-283 呼び出しで共有先の条件を忘れる
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 7:13

```suz
struct Box { v: i32 }
fn look(b: ref Box) -> void { }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix b = new Box { v: 2 }
    look(b)
    return t.[b.v]
}
```

### flow-284 ループで書き換えるフィールドの条件はループの先頭で忘れる
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 6:13

```suz
struct Counter { n: i32 }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    var c = Counter { n: 1 }
    for i in 0..<3 {
        if t.[c.n] != 5 { return 1 }
        c#n = c.n + 1
    }
    return 0
}
```

### flow-285 共有先の条件はクロージャへ引き継がない
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 7:44

```suz
struct Box { v: i32 }
fnshape Act() -> u8
fn run(f: fn Act) -> u8 { return f() }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix b = new Box { v: 2 }
    return run(fn [b, t]() -> u8 { return t.[b.v] })
}
```

### flow-286 途中の参照の付け替えで、その先の経路の条件を忘れる
- 主根拠：`[facts.conditions]`
- 結果：コンパイルエラー `[array.access-handler]` 8:13

```suz
struct Box { v: i32 }
struct Node { next: mut Box }
fn main() -> u8 {
    fix t = new .[5 as u8; 4]
    fix n = new Node { next: new Box { v: 1 } }
    n.next#v = 2
    n#next = new Box { v: 9 }
    return t.[n.next.v]
}
```

### flow-293 ifexpr・matchexpr の構造体の結果のフィールドの条件を合流する
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
struct Counter { n: i32 }
fn pick(x: bool, y: i32) -> u8 {
    fix t = new .[5 as u8; 4]
    fix c = ifexpr x { Counter { n: 1 } } else { Counter { n: 3 } }
    fix d = matchexpr y {
        0 => Counter { n: 0 }
        1 => c
        _ => c with { n: 2 }
    }
    return t.[c.n] + t.[d.n] + t.[(ifexpr x { c } else { d }).n]
}
fn main() -> u8 {
    if pick(true, 1) != 15 || pick(false, 7) != 15 { return 1 }
    return 0
}
```

### flow-294 いずれかの腕のフィールドが範囲の外なら合流後に証明しない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[array.access-handler]` 5:13

```suz
struct Counter { n: i32 }
fn pick(x: bool) -> u8 {
    fix t = new .[5 as u8; 4]
    fix c = ifexpr x { Counter { n: 1 } } else { Counter { n: 4 } }
    return t.[c.n]
}
fn main() -> u8 { return pick(true) - 5 }
```

### flow-295 or の成功側の事後条件と代替値の構造体のフィールドを合流する
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
struct Counter { n: i32 }
error Missing { Value }
@ensures(return.n == 2)
fn make(f: bool) -> Counter or Missing {
    if f { fail Missing.Value }
    return Counter { n: 2 }
}
fn pick(x: bool) -> u8 {
    fix t = new .[5 as u8; 4]
    fix c = make(x) or Counter { n: 0 }
    return t.[c.n]
}
fn main() -> u8 {
    if pick(true) != 5 || pick(false) != 5 { return 1 }
    return 0
}
```

### flow-296 or の代替値のフィールドが範囲の外なら合流後に証明しない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[array.access-handler]` 11:13

```suz
struct Counter { n: i32 }
error Missing { Value }
@ensures(return.n == 2)
fn make(f: bool) -> Counter or Missing {
    if f { fail Missing.Value }
    return Counter { n: 2 }
}
fn pick(x: bool) -> u8 {
    fix t = new .[5 as u8; 4]
    fix c = make(x) or Counter { n: 4 }
    return t.[c.n]
}
fn main() -> u8 { return pick(false) - 5 }
```

### flow-297 腕で写した構造体の値は、元の束縛の書き換えの後も合流した条件を保つ
- 主根拠：`[facts.join]`
- 結果：正常終了

```suz
struct Counter { n: i32 }
fn pick(x: bool) -> u8 {
    fix t = new .[5 as u8; 4]
    var a = Counter { n: 1 }
    fix c = ifexpr x {
        expr {
            a#n = 3
            a
        }
    } else { Counter { n: 2 } }
    a#n = 9
    return t.[c.n]
}
fn main() -> u8 {
    if pick(true) != 5 || pick(false) != 5 { return 1 }
    return 0
}
```

### flow-298 値ブロックの腕で範囲の外へ書き換えた値は合流後に証明しない
- 主根拠：`[facts.join]`
- 結果：コンパイルエラー `[array.access-handler]` 11:13

```suz
struct Counter { n: i32 }
fn pick(x: bool) -> u8 {
    fix t = new .[5 as u8; 4]
    var a = Counter { n: 1 }
    fix c = ifexpr x {
        expr {
            a#n = 7
            a
        }
    } else { Counter { n: 2 } }
    return t.[c.n]
}
fn main() -> u8 { return pick(false) - 5 }
```
