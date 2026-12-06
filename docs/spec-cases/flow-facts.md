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
- 主根拠：`[facts.model]`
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
- 主根拠：`[facts.model]`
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
- 主根拠：`[facts.model]`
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
- 主根拠：`[facts.model]`
- 結果：コンパイルエラー `[array.access-handler]` 4:13

```suz
@expects(0 <= i && i <= 3 && 0 <= j && j <= 5)
fn read(i: i32, j: i32) -> i32 {
    fix a = new .[7 as i32; 10]
    return a.[i * j]
}
fn main() -> u8 { return 0 }
```

### flow-190 積の関係式だけでは変数の区間を狭めない
- 主根拠：`[facts.model]`
- 結果：コンパイルエラー `[array.access-handler]` 3:49

```suz
fn read(i: i32, j: i32) -> i32 {
    fix a = new .[7 as i32; 10]
    if 0 <= i && 0 <= j && i * j < 10 { return a.[i * j] }
    return 0
}
fn main() -> u8 { return 0 }
```

### flow-191 ifexprの格納成功後の区間を直接returnと束縛後で共用する
- 主根拠：`[facts.model]`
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
- 主根拠：`[facts.model]`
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

### flow-193 代入と複合代入は取得した旧値と更新後の値を分ける
- 主根拠：`[facts.model]`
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
- 主根拠：`[facts.model]`
- 結果：コンパイルエラー `[contract.ensures]` 4:16

```suz
@ensures(return > 0)
fn changed(a: i32) -> i32 { var x = a
    if x > 0 { x = 0
        return x }
    return 1 }
fn main() -> u8 { return 0 }
```

### flow-195 直接returnする呼び出し結果に事後条件を引き継ぐ
- 主根拠：`[facts.model]`
- 結果：正常終了

```suz
@ensures(return >= 0)
fn positive() -> i64 { return 1 }
@ensures(return >= 0)
fn forward() -> i64 { return positive() }
fn main() -> u8 { if forward() != 1 { return 1 }
    return 0 }
```

### flow-196 orの代替値は成功側の区間と合流する
- 主根拠：`[facts.model]`
- 結果：正常終了

```suz
@ensures(return >= 0)
fn absolute(a: i64) -> i64 { return ifexpr a < 0 { -a or 0 } else { a } }
fn main() -> u8 { if absolute(-9223372036854775808) != 0 { return 1 }
    return 0 }
```

### flow-197 負の代替値へ成功側の正数条件を持ち越さない
- 主根拠：`[facts.model]`
- 結果：コンパイルエラー `[contract.ensures]` 2:37

```suz
@ensures(return >= 0)
fn absolute(a: i64) -> i64 { return ifexpr a < 0 { -a or -1 } else { a } }
fn main() -> u8 { return 0 }
```

### flow-202 事実上到達不能なifexprの腕は値の合流から除く
- 主根拠：`[facts.model]`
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

### flow-208 関数本体の定数返却から未宣言の事後条件を推測しない
- 主根拠：`[facts.values]`
- 結果：コンパイルエラー `[contract.ensures]` 3:30

```suz
fn positive() -> i32 { return 1 }
@ensures(return > 0)
fn forward() -> i32 { return positive() }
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

### flow-214 別名を介した腕の区間を他の腕へキャッシュしない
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
