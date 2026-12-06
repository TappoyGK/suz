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

