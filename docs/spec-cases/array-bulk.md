# 配列（一括書き込み・演算・マスク）

[目次と書式](../spec-cases.md)

### array-071 1次元配列の一括書き込み・切り出し・複合代入・要素演算と重なり
- 主根拠：`[array.bulk]`
- 補助根拠：`[array.write]`・`[expr.as-sat]`・`[expr.arithmetic-handler]`
- 結果：正常終了

```suz
fn mix(out: #[f32; n], a: .[f32; n], b: .[f32; n], k: len_t) -> void {
    out#[] = a * 0.5 + b
    if k <= n {
        out#[0:k] += a.[0:k]
    }
}

fn main() -> u8 {
    fix out: #[f32] = new #[0.0; 4]
    fix a: .[f32] = .[2.0, 4.0, 6.0, 8.0]
    fix b: .[f32] = .[1.0, 1.0, 1.0, 1.0]
    mix(out, a, b, 2)
    if out.[0] != 4.0 || out.[1] != 7.0 || out.[2] != 4.0 || out.[3] != 5.0 { return 1 }

    // 飽和変換とスカラー埋め
    fix pcm = new #[0 as i16; 3]
    fix wave: .[f32] = .[-2.0, 0.5, 2.0]
    pcm#[] = (wave * 32767.0) as| i16 or 0
    if pcm.[0] != -32768 || pcm.[1] != 16383 || pcm.[2] != 32767 { return 2 }
    out#[] = 0.0
    if out.[0] != 0.0 || out.[3] != 0.0 { return 3 }

    // 完全一致とずれた重なり（添字順のループと同じ意味）
    fix s = new #[1, 2, 3, 4]
    s#[] = s * 2
    if s.[0] != 2 || s.[1] != 4 || s.[2] != 6 || s.[3] != 8 { return 4 }
    fix shift = new #[1, 2, 3, 4]
    shift#[1:4] = shift.[0:3]
    if shift.[0] != 1 || shift.[1] != 1 || shift.[2] != 1 || shift.[3] != 1 { return 5 }

    // 要素ごとの or 代替値
    fix num = new #[10, 20, 30]
    fix den = new #[2, 0, 5]
    fix quo = new #[0; 3]
    quo#[] = num / den or -1
    if quo.[0] != 5 || quo.[1] != -1 || quo.[2] != 6 { return 6 }
    return 0
}
```

### array-082 列挙型添字配列の一括書き込み・複合代入・マスク付き書き込み
- 主根拠：`[array.bulk]`
- 補助根拠：`[array.enum-type]`・`[array.enum-index]`
- 結果：正常終了

```suz
enum Wave: u8 { Saw, Square, Triangle }

fn mix_waves(out: #[f32; Wave], a: .[f32; Wave], b: .[f32; Wave]) -> void {
    out#[] = a * 0.5 + b
    out#[a > 2.0] += 10.0
}

fn main() -> u8 {
    fix out: #[f32; Wave] = new #[0.0; Wave]
    fix a: .[f32; Wave] = .[Wave.Saw: 2.0, Wave.Square: 4.0, Wave.Triangle: 6.0]
    fix b: .[f32; Wave] = .[Wave.Saw: 1.0, Wave.Square: 1.0, Wave.Triangle: 1.0]
    mix_waves(out, a, b)
    if out.[Wave.Saw] != 2.0 || out.[Wave.Square] != 13.0 || out.[Wave.Triangle] != 14.0 { return 1 }
    return 0
}
```

### array-083 列挙型添字配列と整数添字配列を一括書き込みに混在できない
- 主根拠：`[array.bulk]`
- 補助根拠：`[array.enum-type]`
- 結果：コンパイルエラー `[array.bulk]` 6:14

```suz
enum Wave: u8 { Saw, Square }

fn main() -> u8 {
    fix out: #[f32; Wave] = new #[0.0; Wave]
    fix xs: .[f32] = .[1.0, 2.0]
    out#[] = xs
    return 0
}
```

### array-087 列挙型添字配列への切り出し一括書き込みは拒否される
- 主根拠：`[array.bulk]`
- 補助根拠：`[array.enum-index]`
- 結果：コンパイルエラー `[array.enum-index]` 5:15

```suz
enum Wave: u8 { Saw, Square }

fn main() -> u8 {
    fix out: #[f32; Wave] = new #[0.0; Wave]
    out#[0:1] = 1.0
    return 0
}
```

### array-088 nil許容の配列参照への一括書き込みは拒否される
- 主根拠：`[array.bulk]`
- 補助根拠：`[array.value]`
- 結果：コンパイルエラー `[array.value]` 3:5

```suz
fn main() -> u8 {
    fix out: #[i32]? = new #[0; 2]
    out#[] = 1
    return 0
}
```

### array-089 一括書き込みで追記演算子<-は使えない
- 主根拠：`[array.bulk]`
- 補助根拠：`[array.write]`
- 結果：コンパイルエラー `[array.bulk]` 3:12

```suz
fn main() -> u8 {
    fix out = new #[0; 2]
    out#[] <- 1
    return 0
}
```

### array-121 多次元配列の軸束縛と無添字の一括書き込み・転置・自己転置・固定添字・列挙型次元
- 主根拠：`[array.bulk-axes]`
- 補助根拠：`[array.bulk]`・`[array.bulk-eval]`・`[array.enum-type]`
- 結果：正常終了

```suz
enum Wave: u8 { Saw, Square }
enum Ch: u8 { Left, Right }

fn main() -> u8 {
    // 縦・横のブロードキャストと複合代入
    fix a: .[f32; _, _] = .[[2.0, 4.0, 6.0], [8.0, 10.0, 12.0]]
    fix b: .[f32] = .[1.0, 2.0]
    fix c: .[f32] = .[10.0, 20.0, 30.0]
    fix out = new #[0.0 as f32; 2, 3]
    out#[y, x] = a.[y, x] * 0.5 + b.[y]
    if out.[0].[0] != 2.0 || out.[0].[2] != 4.0 || out.[1].[0] != 6.0 || out.[1].[2] != 8.0 { return 1 }
    out#[y, x] += c.[x]
    if out.[0].[0] != 12.0 || out.[1].[2] != 38.0 { return 2 }

    // 転置と自己転置（[[1, 2], [3, 4]] -> [[1, 3], [3, 4]]）
    fix src: .[i64; _, _] = .[[1, 2, 3], [4, 5, 6]]
    fix tr = new #[0; 3, 2]
    tr#[x, y] = src.[y, x]
    if tr.[0].[1] != 4 || tr.[2].[0] != 3 || tr.[2].[1] != 6 { return 3 }
    fix sq = new #[[1, 2], [3, 4]]
    sq#[x, y] = sq.[y, x]
    if sq.[0].[0] != 1 || sq.[0].[1] != 3 || sq.[1].[0] != 3 || sq.[1].[1] != 4 { return 4 }

    // 固定添字（整数・列挙型）と列挙型の次元を含む多次元配列
    fix frames: .[i64; _, _, _] = .[[[1, 2], [3, 4]], [[10, 20], [30, 40]]]
    fix picked = new #[0; 2, 2]
    fix t: len_t = 1
    picked#[y, x] = frames.[t, y, x]
    if picked.[0].[0] != 10 || picked.[1].[1] != 40 { return 5 }

    fix buf = new #[1.0 as f32; Wave, 2]
    fix gains: .[f32; Wave] = .[Wave.Saw: 2.0, Wave.Square: 3.0]
    buf#[w, i] = buf.[w, i] * gains.[w]
    if buf.[Wave.Saw].[1] != 2.0 || buf.[Wave.Square].[0] != 3.0 { return 6 }

    fix samples = new #[0 as i32; 2, 2, Ch]
    samples.[0].[1]#[Ch.Left] = 7
    fix left = new #[0 as i32; 2, 2]
    left#[y, x] = samples.[y, x, Ch.Left]
    if left.[0].[1] != 7 || left.[1].[0] != 0 { return 7 }

    // 軸を書かない多次元一括書き込みと最初の次元の切り出し
    fix g = new #[[1, 2], [3, 4]]
    fix h = new #[[10, 20], [30, 40]]
    g#[] += h
    if g.[0].[0] != 11 || g.[1].[1] != 44 { return 8 }
    g#[0:1] = 99
    if g.[0].[0] != 99 || g.[0].[1] != 99 || g.[1].[0] != 33 { return 9 }
    return 0
}
```

### array-124 軸束縛の左辺で既存の名前と重複する軸変数は拒否される
- 主根拠：`[array.bulk-axes]`
- 補助根拠：`[decl.shadowing]`
- 結果：コンパイルエラー `[decl.shadowing]` 5:10

```suz
fn main() -> u8 {
    fix out = new #[0; 2, 2]
    fix a = new #[1; 2, 2]
    fix y: len_t = 0
    out#[y, x] = a.[y, x]
    return 0
}
```

### array-125 軸束縛の添字に軸変数を使う算術式は拒否される
- 主根拠：`[array.bulk-axes]`
- 結果：コンパイルエラー `[array.index]` 4:21

```suz
fn main() -> u8 {
    fix out = new #[0; 2, 2]
    fix a = new #[1; 2, 2]
    out#[y, x] = a.[y + 1, x]
    return 0
}
```

### array-126 軸束縛の一括書き込み文の外でカンマ区切りの添字は使えない
- 主根拠：`[array.bulk-axes]`
- 結果：コンパイルエラー `[array.index]` 3:14

```suz
fn main() -> u8 {
    fix g = new #[[1, 2], [3, 4]]
    fix v = g.[0, 1] or 0
    return 0
}
```

### array-079 構造体要素の配列への演算子メソッド適用と添字順の呼び出し順序
- 主根拠：`[array.bulk-ops]`
- 補助根拠：`[operator.method]`・`[operator.arith-boundary]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }

fn Vec2.+(other: Vec2) -> Vec2 {
    log info "add ${self.x}"
    return Vec2 { x: self.x + other.x, y: self.y + other.y }
}

fn Vec2.*(scale: f32) -> Vec2 {
    return Vec2 { x: self.x * scale, y: self.y * scale }
}

fn main() -> u8 {
    fix ps = new #[Vec2 { x: 1.0, y: 2.0 }, Vec2 { x: 3.0, y: 4.0 }]
    fix vs = new #[Vec2 { x: 10.0, y: 20.0 }, Vec2 { x: 30.0, y: 40.0 }]
    ps#[] = ps + vs * 0.5
    if ps.[0].x != 6.0 || ps.[0].y != 12.0 || ps.[1].x != 18.0 || ps.[1].y != 24.0 { return 1 }
    ps#[] += vs
    if ps.[0].x != 16.0 || ps.[1].x != 48.0 { return 2 }
    return 0
}
```

**標準エラー：**

```text
info array-079.suz:4: add 1.0
info array-079.suz:4: add 3.0
info array-079.suz:4: add 6.0
info array-079.suz:4: add 18.0
```

### array-081 演算子メソッドの定義がない構造体要素の配列の一括演算は拒否される
- 主根拠：`[array.bulk-ops]`
- 補助根拠：`[operator.overload]`
- 結果：コンパイルエラー `[operator.overload]` 7:16

```suz
struct Plain { v: i32 }

fn main() -> u8 {
    fix a = new #[Plain { v: 1 }; 2]
    fix b = new #[Plain { v: 2 }; 2]
    fix out = new #[Plain { v: 0 }; 2]
    out#[] = a + b
    return 0
}
```

### array-091 or付きリテラル式と飽和演算を組み合わせた一括書き込み
- 主根拠：`[array.bulk-ops]`
- 補助根拠：`[array.bulk-handler]`・`[expr.sat]`
- 結果：正常終了

```suz
fn apply(out: #[i32; n], c: .[i32; n]) -> void {
    out#[] = (3 * 5 or 1) +| c
    out#[] = c +| (3 * 2147483647 or 1)
}

fn main() -> u8 {
    fix out: #[i32] = new #[0; 2]
    fix c: .[i32] = .[10, 20]
    apply(out, c)
    if out.[0] != 11 || out.[1] != 21 { return 1 }
    return 0
}
```

### array-076 マスク付き一括書き込みとマスク付き複合代入は偽の位置を評価・更新しない
- 主根拠：`[array.bulk-mask]`
- 補助根拠：`[array.slice]`・`[expr.arithmetic-handler]`
- 結果：正常終了

```suz
fn fallback(calls: mut i64) -> i64 {
    #calls = .calls + 1
    return -1
}

fn clear_positive(out: #[f32], a: .[f32], s: len_t, e: len_t) -> void {
    fix part = out.[s:e] or return
    fix input = a.[s:e] or return
    part#[input > 0.0] = 0.0
}

fn main() -> u8 {
    // 偽の位置では除算を実行せず out を保持する
    fix a = new #[10, 20, 30, 40]
    fix b = new #[2, 0, 5, 0]
    fix out = new #[99, 99, 99, 99]
    out#[b != 0] = a / b
    if out.[0] != 5 || out.[1] != 99 || out.[2] != 6 || out.[3] != 99 { return 1 }

    // 偽の位置では or 代替値を評価しない
    fix calls = new 0
    fix c = new #[1, 0, 1]
    fix d = new #[0, 0, 2]
    fix r = new #[7, 7, 7]
    r#[c != 0] = a.[0:3] / d or fallback(calls)
    if r.[0] != -1 || r.[1] != 7 || r.[2] != 15 || .calls != 1 { return 2 }

    // 比較連鎖と論理演算 & | ^ ~ とマスク付き複合代入
    fix x: #[f32] = new #[0.5, 1.5, -0.5, 0.25]
    fix y: .[f32] = .[0.2, 0.2, 0.2, 0.8]
    x#[0.0 < x < 1.0] += 10.0
    if x.[0] != 10.5 || x.[1] != 1.5 || x.[2] != -0.5 || x.[3] != 10.25 { return 3 }
    x#[(x > 5.0) & ~(y > 0.5)] = 1.0
    if x.[0] != 1.0 || x.[3] != 10.25 { return 4 }

    // 切り出しを束縛してからのマスク付き書き込み
    fix buf: #[f32] = new #[1.0, -2.0, 3.0, 4.0]
    fix ref_in: .[f32] = .[1.0, -2.0, 3.0, 4.0]
    clear_positive(buf, ref_in, 1, 4)
    if buf.[0] != 1.0 || buf.[1] != -2.0 || buf.[2] != 0.0 || buf.[3] != 0.0 { return 5 }
    return 0
}
```

### array-077 マスク条件の位置以外では配列参照の比較はコンパイルエラーになる
- 主根拠：`[array.bulk-mask]`
- 補助根拠：`[array.value]`・`[expr.equality]`
- 結果：コンパイルエラー `[array.value]` 4:16

```suz
fn main() -> u8 {
    fix a = new #[1, 2]
    fix b = new #[1, 2]
    fix eq = a == b
    return 0
}
```

### array-109 マスク条件にnotを含む配列比較はarray.valueで拒否される
- 主根拠：`[array.bulk-mask]`
- 補助根拠：`[array.value]`
- 結果：コンパイルエラー `[array.value]` 4:17

```suz
fn main() -> u8 {
    fix a = new #[1, 2]
    fix out = new #[0; 2]
    out#[not (a > 1)] = 1
    return 0
}
```

### array-078 切り出しとマスクを直接連結した書き込みはコンパイルエラーになる
- 主根拠：`[array.bulk-mask]`
- 結果：コンパイルエラー `[array.bulk-mask]` 4:8

```suz
fn main() -> u8 {
    fix out = new #[1, 2, 3, 4]
    fix a = new #[1, 0, 1]
    out.[0:3]#[a > 0] = 0
    return 0
}
```

### array-080 演算子メソッドが途中で失敗すると失敗より前の呼び出し順だけが観測される
- 主根拠：`[array.bulk-eval]`
- 補助根拠：`[operator.arith-boundary]`・`[rt.div-zero]`
- 結果：パニック `[rt.div-zero]` 5:29

```suz
struct Item { v: i64 }

fn Item./(other: Item) -> Item {
    log info "div ${self.v}/${other.v}"
    return Item { v: self.v / other.v }
}

fn main() -> u8 {
    fix a = new #[Item { v: 10 }, Item { v: 20 }, Item { v: 30 }]
    fix b = new #[Item { v: 2 }, Item { v: 0 }, Item { v: 5 }]
    fix out = new #[Item { v: 0 }; 3]
    out#[] = a / b
    return 0
}
```

**パニック前の標準エラー：**

```text
info array-080.suz:4: div 10/2
info array-080.suz:4: div 20/0
```

### array-084 ブロードキャストスカラーの1回評価とマスク内の比較連鎖の短絡
- 主根拠：`[array.bulk-eval]`
- 補助根拠：`[array.bulk-mask]`
- 結果：正常終了

```suz
fn count(n: mut i64) -> i64 {
    #n = .n + 1
    return 10
}

fn main() -> u8 {
    // 長さ0の配列でもブロードキャストスカラーは1回評価される
    fix c1 = new 0
    fix empty = new #[0; 0]
    empty#[] = count(c1)
    if .c1 != 1 { return 1 }

    // 全位置でマスクが偽でもブロードキャストスカラーは1回評価される
    fix c2 = new 0
    fix out = new #[1, 2]
    fix m = new #[0, 0]
    out#[m > 0] = count(c2)
    if .c2 != 1 || out.[0] != 1 || out.[1] != 2 { return 2 }

    // マスク内の比較連鎖は左が偽なら右の比較を短絡する
    fix a = new #[0, 5]
    fix b = new #[0, 2]
    fix dst = new #[0, 0]
    dst#[0 < a < (10 / b)] = 1
    if dst.[0] != 0 || dst.[1] != 0 { return 3 }
    return 0
}
```

### array-085 一括書き込みの複合代入はスカラー評価後に各位置の現在値を読む
- 主根拠：`[array.bulk-eval]`
- 補助根拠：`[assign.eval-order]`・`[array.write]`
- 結果：正常終了

```suz
fn bump(x: #[i64]) -> i64 {
    x#[0] = 100
    return 5
}

fn main() -> u8 {
    fix out = new #[1, 2, 3]
    fix alias = out
    out#[] += bump(alias)
    if out.[0] != 105 || out.[1] != 7 || out.[2] != 8 { return 1 }
    return 0
}
```

### array-072 一括書き込みの長さ不一致は要素へ書き込む前にパニックする
- 主根拠：`[array.bulk-bounds]`
- 補助根拠：`[rt.array-bounds]`
- 結果：パニック `[rt.array-bounds]` 4:14

```suz
fn main() -> u8 {
    fix out = new #[0; 3]
    fix src = new #[1, 2]
    out#[] = src
    return 0
}
```

### array-073 一括書き込みの左辺切り出しの範囲外は要素へ書き込む前にパニックする
- 主根拠：`[array.bulk-bounds]`
- 補助根拠：`[rt.array-bounds]`
- 結果：パニック `[rt.array-bounds]` 4:15

```suz
fn main() -> u8 {
    fix out = new #[0; 3]
    fix src = new #[1, 2, 3, 4]
    out#[1:5] = src
    return 0
}
```

### array-122 空形状の多次元配列一括書き込みで形状不一致はパニックする
- 主根拠：`[array.bulk-bounds]`
- 補助根拠：`[array.bulk]`・`[rt.array-bounds]`
- 結果：パニック `[rt.array-bounds]` 4:14

```suz
fn main() -> u8 {
    fix out = new #[0; 0, 2]
    fix src = new #[0; 0, 3]
    out#[] = src
    return 0
}
```

### array-123 軸束縛一括書き込みの固定添字が範囲外なら書き込み前にパニックする
- 主根拠：`[array.bulk-bounds]`
- 補助根拠：`[array.bulk-axes]`・`[rt.array-bounds]`
- 結果：パニック `[rt.array-bounds]` 5:26

```suz
fn main() -> u8 {
    fix frames = new #[1; 2, 2, 2]
    fix out = new #[0; 2, 2]
    fix t: len_t = 2
    out#[y, x] = frames.[t, y, x]
    return 0
}
```

### array-074 一括書き込みの要素式で失敗しうるasにorを省略できない
- 主根拠：`[array.bulk-handler]`
- 補助根拠：`[expr.cast-handler]`
- 結果：コンパイルエラー `[expr.cast-handler]` 4:18

```suz
fn main() -> u8 {
    fix out = new #[0 as u8; 2]
    fix src = new #[10, 20]
    out#[] = src as u8
    return 0
}
```

### array-075 一括書き込みの要素式でor returnは使えない
- 主根拠：`[array.bulk-handler]`
- 結果：コンパイルエラー `[array.bulk-handler]` 5:23

```suz
fn main() -> u8 {
    fix out = new #[0; 2]
    fix a = new #[10, 20]
    fix b = new #[2, 0]
    out#[] = a / b or return 1
    return 0
}
```

### array-127 一括演算による新しい配列の生成（軸なし・軸指定・明示長・列挙型次元・条件付きパディング・SoA・読み取り専用変換）
- 主根拠：`[array.bulk-new]`
- 補助根拠：`[array.bulk-axes]`・`[array.bounds-proof]`・`[array.readonly-conversion]`
- 結果：正常終了

```suz
enum Wave: u8 { Saw, Square }
struct Pt { x: i32, y: i32 }

fn gain_of(w: Wave) -> f32 {
    return matchexpr w {
        Wave.Saw => 2.0
        Wave.Square => 3.0
    }
}

fn main() -> u8 {
    // 軸なしの一括生成と読み取り専用への暗黙変換
    fix a: .[f32] = .[2.0, 4.0, 6.0]
    fix b: .[f32] = .[1.0, 1.0, 1.0]
    fix scaled = new #[=> a * 0.5 + b]
    if (scaled.[0] or -1.0) != 2.0 || (scaled.[2] or -1.0) != 4.0 { return 1 }
    fix ro: .[f32] = new #[=> a * 0.5]
    if (ro.[1] or -1.0) != 2.0 { return 2 }

    // 1次元軸・多次元ブロードキャスト・転置
    fix windowed = new #[i => a.[i] * (i as f32)]
    if (windowed.[0] or -1.0) != 0.0 || (windowed.[1] or -1.0) != 4.0 || (windowed.[2] or -1.0) != 12.0 { return 3 }
    fix m: .[i64; _, _] = .[[1, 2, 3], [4, 5, 6]]
    fix tr = new .[x, y => m.[y, x]]
    if (tr.[0].[1] or -1) != 4 || (tr.[2].[0] or -1) != 3 || (tr.[2].[1] or -1) != 6 { return 4 }

    // 明示長・列挙型次元・条件付きパディング（or 不要）
    fix n: len_t = 4
    fix table = new #[y: 2, x: 3 => (y * 3 + x) as i32]
    if (table.[0].[2] or -1) != 2 || (table.[1].[1] or -1) != 4 { return 5 }
    fix gains = new #[w: Wave => gain_of(w)]
    if gains.[Wave.Saw] != 2.0 || gains.[Wave.Square] != 3.0 { return 6 }
    fix padded = new #[i: n => ifexpr i < len a { a.[i] } else { 0.0 }]
    if (padded.[2] or -1.0) != 6.0 || (padded.[3] or -1.0) != 0.0 { return 7 }

    // SoA 配列の一括生成
    fix pts = new soa #[i: 3 => Pt { x: i as i32, y: (i * 2) as i32 }]
    fix p2 = pts.[2] or Pt { x: -1, y: -1 }
    if p2.x != 2 || p2.y != 4 { return 8 }
    return 0
}
```

### array-128 一括配列生成の形状不一致は確保前にパニックする
- 主根拠：`[array.bulk-new]`
- 補助根拠：`[array.bulk-bounds]`・`[rt.array-bounds]`
- 結果：パニック `[rt.array-bounds]` 4:26

```suz
fn main() -> u8 {
    fix a = new #[1, 2]
    fix b = new #[1, 2, 3]
    fix c = new #[=> a + b]
    return 0
}
```

### array-129 newを付けない定数配列の形の一括生成は拒否される
- 主根拠：`[array.bulk-new]`
- 補助根拠：`[array.bulk]`
- 結果：コンパイルエラー `[array.bulk]` 3:14

```suz
fn main() -> u8 {
    fix a = .[1.0, 2.0]
    fix b = .[=> a * 0.5]
    return 0
}
```

### array-130 軸なしの一括配列生成に配列参照がない場合は拒否される
- 主根拠：`[array.bulk-new]`
- 補助根拠：`[array.bulk]`
- 結果：コンパイルエラー `[array.bulk]` 2:18

```suz
fn main() -> u8 {
    fix a = new #[=> 0.0]
    return 0
}
```

### array-131 明示長も準備評価アクセスもない軸は長さが決まらず拒否される
- 主根拠：`[array.bulk-new]`
- 補助根拠：`[array.bulk]`
- 結果：コンパイルエラー `[array.bulk]` 4:19

```suz
fn main() -> u8 {
    fix a = .[1.0, 2.0]
    fix flag = true
    fix b = new #[i => ifexpr flag { a.[i] or 0.0 } else { 0.0 }]
    return 0
}
```

### array-132 配列リダクション（軸なし・軸指定・正確な和・短絡・空配列・入れ子）
- 主根拠：`[array.reduction]`
- 補助根拠：`[arith.exact]`・`[arith.store]`・`[array.bulk-new]`
- 結果：正常終了

```suz
fn bump(counter: mut i64, x: i64) -> bool {
    #counter = .counter + 1
    return x > 0
}

fn main() -> u8 {
    // 整数 sum は正確な和として外側の算術式へ渡される
    fix bytes: .[u8] = .[200, 200, 200]
    fix avg: u8 = sum[=> bytes] / len bytes
    if avg != 200 { return 1 }

    // 軸なしの内積・all・any
    fix a: .[f64] = .[1.0, 2.0, 3.0]
    fix b: .[f64] = .[4.0, 5.0, 6.0]
    if sum[=> a * b] != 32.0 { return 2 }
    if all[=> a == b] { return 3 }
    if not any[=> a * 2.0 == .[2.0, 4.0, 6.0]] { return 4 }

    // 空配列の単位元と min/max の or ハンドラ
    fix empty_i = new #[0; 0]
    if sum[=> empty_i] != 0 { return 5 }
    if not all[i: 0 => i > 0] { return 6 }
    if any[i: 0 => i == 0] { return 7 }
    fix empty_f: #[f64] = new #[0.0; 0]
    if (max[=> empty_f] or -1.0) != -1.0 { return 8 }

    // all/any は結果が確定した時点で走査を止める
    fix c = new 0
    fix xs = .[1, -2, 3, 4]
    if all[i => bump(c, xs.[i])] { return 9 }
    if .c != 2 { return 10 }

    // 多次元と入れ子（外側の軸長を明示する）
    fix m = .[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]
    fix rows = new #[y: len m => sum[x => m.[y, x]]]
    if (rows.[0] or 0.0) != 6.0 || (rows.[1] or 0.0) != 15.0 { return 11 }
    fix max_row = max[y: len m => sum[x => m.[y, x]]]
    if max_row != 15.0 { return 12 }
    return 0
}
```

### array-133 浮動小数点リダクションの8レーン固定加算木とNaN・符号付きゼロ
- 主根拠：`[array.reduction]`
- 補助根拠：`[runtime.array-reduction]`
- 結果：正常終了

```suz
fn min_or_zero(a: .[f64]) -> f64 {
    return min[=> a] or 0.0
}

fn main() -> u8 {
    // 8レーン手順では L0=1.0e20, L1=1.0, L2=-1.0e20 となり、添字順の 0.0 ではなく 1.0 になる
    fix xs: .[f32] = .[1.0e20, 1.0, -1.0e20]
    if sum[=> xs] != 1.0 { return 1 }

    // min/max の NaN 伝播（空配列用 or は NaN では実行しない）
    fix with_nan = new #[1.0, nan, 2.0]
    fix mn = min_or_zero(with_nan)
    if mn == mn { return 2 }

    // 集約の比較に限り -0.0 < +0.0 として扱う
    fix zeros = .[0.0, -0.0]
    fix zmin = min[=> zeros]
    fix zmax = max[=> zeros]
    if (1.0 / zmin) > 0.0 { return 3 }
    if (1.0 / zmax) < 0.0 { return 4 }
    return 0
}
```

### array-134 リダクション名と通常の汎用関数呼び出しは構文上で区別される
- 主根拠：`[array.reduction]`
- 補助根拠：`[generic.call]`
- 結果：正常終了

```suz
fn sum[T](x: T) -> T {
    return x
}

fn main() -> u8 {
    fix a = sum[i64](42)
    fix b = sum[=> .[10, 20, 12]]
    if a != 42 || b != 42 { return 1 }
    return 0
}
```

### array-135 空になりうる配列に対するmin・maxでorを省くと拒否される
- 主根拠：`[array.reduction]`
- 補助根拠：`[array.access-handler]`
- 結果：コンパイルエラー `[array.access-handler]` 2:12

```suz
fn peak(buf: .[f64]) -> f64 {
    return max[=> buf]
}

fn main() -> u8 {
    return 0
}
```

### array-137 軸指定のmin・maxで空になりうる軸にorを省くと拒否される
- 主根拠：`[array.reduction]`
- 補助根拠：`[array.access-handler]`
- 結果：コンパイルエラー `[array.access-handler]` 2:12

```suz
fn peak_axis(n: len_t) -> len_t {
    return max[i: n => i]
}

fn main() -> u8 {
    return 0
}
```

### array-136 入れ子のリダクションの内側アクセスから外側の軸長は推論できず拒否される
- 主根拠：`[array.reduction]`
- 補助根拠：`[array.bulk-new]`・`[array.bulk]`
- 結果：コンパイルエラー `[array.bulk]` 3:21

```suz
fn main() -> u8 {
    fix m = .[[1.0, 2.0], [3.0, 4.0]]
    fix bad = new #[y => sum[x => m.[y, x]]]
    return 0
}
```

### array-090 一括書き込みの要素算術に対する診断設定の比較
- 主根拠：`[diagnostic.arithmetic-target]`
- 補助根拠：`[array.bulk-handler]`
- 結果（通常）：正常終了
- 結果（警告）：正常終了 / 警告：`[diagnostic.arithmetic]` 4:16
- 結果（強制）：コンパイルエラー `[diagnostic.arithmetic]` 4:16

```suz
fn main() -> u8 {
    fix a = new #[1, 2]
    fix out = new #[0; 2]
    out#[] = a + 1
    if out.[0] != 2 || out.[1] != 3 { return 1 }
    return 0
}
```
