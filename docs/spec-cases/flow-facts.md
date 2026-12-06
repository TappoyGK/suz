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

