# メソッドと演算子メソッド

[目次と書式](../spec-cases.md)

### flow-090 メソッドの受け手とselfのキャプチャー
- 主根拠：`[method.eval-order]`
- 結果：正常終了

```suz
struct Counter { value: i32 }
struct Holder { counter: Counter, pointer: mut Counter }
enum Mode: u8 { Off, On }
fnshape Read() -> i32
fnshape Action() -> void
fn read(f: fn Read) -> i32 { return f() }
fn act(f: fn Action) -> void { f() }
fn Counter.get() -> i32 { return self.value }
fn Counter.get_after(ignored: i32) -> i32 { return self.value }
fn Counter#add(n: int) -> void { self#value += n as i32 or 0 }
fn Counter.echo(n: int) -> int { return n }
fn Counter.echo_float(n: float) -> float { return n }
fn Counter.sum(n: int) -> int {
    if n == 0 { return 0 }
    return self.sum(n - 1) + n
}
fn Counter#reset() -> void { self = Counter { value: 0 } }
fn Counter#twice() -> void { self#add(1 as i16)
    self#add(1 as i16) }
fn Counter#capture() -> i32 {
    act(fn [var self]() -> void { self#twice() })
    return read(fn [self]() -> i32 { return self.get() })
}
fn Counter#observe_alias(other: mut Counter) -> i32 {
    self#value = 30
    return other.value
}
fn Holder.bump_pointer() -> void { self.pointer#add(1 as u8) }
fn Mode.enabled() -> bool { return self == Mode.On }
fn Mode#toggle() -> void { self = ifexpr self == Mode.On { Mode.Off } else { Mode.On } }
fn main() -> u8 {
    var count = Counter { value: 1 }
    count#add(2 as i16)
    if count.get() != 3 || count.echo(9 as u16) != 9 { return 1 }
    if count.echo(1 as u8) + count.echo(300 as u16) != 301 { return 13 }
    if count.echo_float(1.25 as f32) + count.echo_float(2.5 as f64) != 3.75 { return 14 }
    if count.sum(3 as u8) != 6 { return 15 }
    if count#capture() != 5 || count.value != 5 { return 2 }
    count#reset()
    if count.value != 0 { return 3 }
    var mode = Mode.Off
    mode#toggle()
    if not mode.enabled() { return 4 }
    if not Mode.On.enabled() { return 5 }
    if (Counter { value: 8 }).get() != 8 { return 6 }
    arena {
        fix first = new Counter { value: 10 }
        fix second = new Counter { value: 20 }
        var selected = first
        selected#add(expr { selected = second
            2 as i16 })
        if first.value != 12 || second.value != 20 { return 7 }
        if first.get_after(expr { first#value = 15
            0 }) != 12 { return 8 }
        if first#observe_alias(first) != 30 { return 9 }
        var holder = Holder { counter: Counter { value: 2 }, pointer: first }
        holder.counter#add(3 as i8)
        holder.bump_pointer()
        if holder.counter.value != 5 || first.value != 31 { return 10 }
        fix maybe: mut? Counter = first
        let p = maybe { p#reset() }
        if first.value != 0 { return 11 }
        selected = expr { selected#reset()
            first }
        if selected.get() != 0 || second.get() != 0 { return 12 }
    }
    return 0
}
```

### flow-091 Arenaメソッドと失敗処理
- 主根拠：`[method.arena]`
- 結果：正常終了

```suz
struct Node { next: mut? Node, value: i32 }
error Trouble { Empty }
fn Node#append(value: i32) -> mut Node {
    fix child = new Node { next: nil, value }
    self#next = child
    return child
}
fn Node.follow() -> mut? Node { return self.next }
fn Node.read() -> i32 or Trouble {
    if self.value == 0 { fail Trouble.Empty }
    return self.value
}
fn make() -> mut Node { return new Node { next: nil, value: 0 } }
fn main() -> u8 {
    arena {
        fix p = make()
        fix child = p#append(9)
        if (child.read() or 0) != 9 { return 1 }
        fix next = p.follow()
        let n = next { if n.value != 9 { return 2 } } else { return 3 }
        if (p.read() or 7) != 7 { return 4 }
        make()#append(4)
    }
    return 0
}
```

### method-001 読み取りメソッドと更新メソッド
- 主根拠：`[method.decl]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.length2() -> f32 { return self.x * self.x + self.y * self.y }
fn Vec2#add(other: Vec2) -> void { self#x += other.x
    self#y += other.y }
fn main() -> u8 {
    var p = Vec2 { x: 3.0, y: 4.0 }
    if p.length2() != 25.0 { return 1 }
    p#add(Vec2 { x: 1.0, y: 2.0 })
    if p.x != 4.0 || p.y != 6.0 { return 2 }
    return 0
}
```

### method-002 型名とメソッドの区切りを離さない
- 主根拠：`[method.decl]`
- 結果：コンパイルエラー `[method.decl]` 2:10

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2 .read() -> f32 { return self.x }
fn main() -> u8 {

    return 0
}
```

### method-003 i32にはメソッドを定義できない
- 主根拠：`[method.target-type]`
- 結果：コンパイルエラー `[method.target-type]` 1:4

```suz
fn i32.read() -> i32 { return 0 }
fn main() -> u8 {

    return 0
}
```

### method-004 Problemにはメソッドを定義できない
- 主根拠：`[method.target-type]`
- 結果：コンパイルエラー `[method.target-type]` 2:4

```suz
error Problem { Bad }
fn Problem.read() -> i32 { return 0 }
fn main() -> u8 {

    return 0
}
```

### method-036 値域制限型の読み取りメソッドと更新メソッド
- 主根拠：`[method.target-type]`
- 補助根拠：`[method.call]`・`[method.self-write]`・`[range.arith]`
- 結果：正常終了

値域制限型にも`.`・`#`メソッドを定義できる。`.`のselfは型の範囲を持つ不変の値、`#`のselfは呼び出し元の保存場所である。`mut T`・確認済みの`mut? T`の参照先も受け手にできる。

```suz
range Col: i8 = 0..<24
fn Col.next() -> Col {
    if self < 23 { return self + 1 }
    return 0
}
fn Col#advance() -> void {
    if self < 23 { self = self + 1 } else { self = 0 }
}
fn Col#bump_or_reset() -> void { self = self + 1 or 0 }
fn move_twice(c: mut Col) -> void {
    c#advance()
    c#advance()
}
fn move_if_present(c: mut? Col) -> void {
    let p = c { p#advance() }
}
fn main() -> u8 {
    fix last: Col = 23
    if last.next() != 0 { return 1 }
    var c: Col = 5
    c#advance()
    if c != 6 { return 2 }
    var top: Col = 23
    top#advance()
    if top != 0 { return 3 }
    var limit: Col = 23
    limit#bump_or_reset()
    if limit != 0 { return 4 }
    arena {
        fix p = new (22 as Col)
        move_twice(p)
        if .p != 0 { return 5 }
        move_if_present(p)
        if .p != 1 { return 6 }
    }
    return 0
}
```

### method-005 読み取りと更新で同じ名前を使わない
- 主根拠：`[method.name]`
- 結果：コンパイルエラー `[method.name]` 3:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.length2() -> f32 { return self.x * self.x + self.y * self.y }
fn Vec2#length2() -> void {}
fn main() -> u8 {

    return 0
}
```

### method-006 フィールド名とメソッド名を重ねない
- 主根拠：`[method.name]`
- 結果：コンパイルエラー `[method.name]` 2:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.x() -> f32 { return 0.0 }
fn main() -> u8 {

    return 0
}
```

### method-007 selfは変数名に使えない
- 主根拠：`[method.self-keyword]`
- 結果：コンパイルエラー `[src.ident]` 2:9

```suz
fn main() -> u8 {
    fix self = 1
    return 0
}
```

### method-008 メソッドの外にselfはない
- 主根拠：`[method.self-keyword]`
- 結果：コンパイルエラー `[method.self-keyword]` 2:13

```suz
fn main() -> u8 {
    fix x = self
    return 0
}
```

### method-009 読み取りメソッドではselfを書き換えない
- 主根拠：`[method.self-read]`
- 結果：コンパイルエラー `[fn.parameter]` 2:26

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.read() -> void { self#x = 1.0 }
fn main() -> u8 {

    return 0
}
```

### method-010 self全体への代入を呼び出し元へ反映する
- 主根拠：`[method.self-write]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2#reset() -> void { self = Vec2 { x: 0.0, y: 0.0 } }
fn main() -> u8 {
    var p = Vec2 { x: 1.0, y: 2.0 }
    p#reset()
    if p.x != 0.0 || p.y != 0.0 { return 1 }
    return 0
}
```

### method-037 値域制限型の更新メソッドで範囲外へ格納するとパニックする
- 主根拠：`[method.self-write]`
- 補助根拠：`[range.arith]`・`[expr.arithmetic-handler]`
- 結果：パニック `[rt.int-overflow]` 2:30

`#`メソッドのselfへの算術の格納にも、値域制限型の変数への格納と同じ規則を適用する。範囲外になりうるだけでは拒否せず、実際に範囲外になりorがなければパニックする。

```suz
range Col: i8 = 0..<24
fn Col#bump() -> void { self += 1 }
fn main() -> u8 {
    var c: Col = 23
    c#bump()
    return 0
}
```

### method-011 読み取りメソッドを#で呼べない
- 主根拠：`[method.call]`
- 結果：コンパイルエラー `[method.call]` 5:7

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.length2() -> f32 { return self.x * self.x + self.y * self.y }
fn main() -> u8 {
    var p = Vec2 { x: 1.0, y: 2.0 }
    p#length2()
    return 0
}
```

### method-012 受け手のフィールドはドットで辿る
- 主根拠：`[method.call]`
- 結果：コンパイルエラー `[method.call]` 7:6

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2#add(other: Vec2) -> void { self#x += other.x
    self#y += other.y }
struct Holder { pos: Vec2 }
fn main() -> u8 {
    var p = Holder { pos: Vec2 { x: 1.0, y: 2.0 } }
    p#pos#add(Vec2 { x: 1.0, y: 1.0 })
    return 0
}
```

### method-013 参照を受け手に更新する
- 主根拠：`[method.call]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2#add(other: Vec2) -> void { self#x += other.x
    self#y += other.y }
fn main() -> u8 {
    fix p = new Vec2 { x: 1.0, y: 2.0 }
    p#add(Vec2 { x: 3.0, y: 4.0 })
    if p.x != 4.0 { return 1 }
    return 0
}
```

### method-038 同じ範囲の別の値域制限型のメソッドは探さない
- 主根拠：`[method.call]`
- 補助根拠：`[range.widen]`
- 結果：コンパイルエラー `[method.call]` 6:15

メソッドは受け手の式の型そのものについて探す。範囲が同じでも、別の値域制限型や基底型のメソッドにはならない。

```suz
range Col: i8 = 0..<24
range Row: i8 = 0..<24
fn Col.next() -> Col { return ifexpr self < 23 { self + 1 } else { 0 } }
fn main() -> u8 {
    fix r: Row = 1
    fix n = r.next()
    return 0
}
```

### method-014 fixの値に更新メソッドを呼べない
- 主根拠：`[method.write-target]`
- 結果：コンパイルエラー `[method.write-target]` 6:5

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2#add(other: Vec2) -> void { self#x += other.x
    self#y += other.y }
fn main() -> u8 {
    fix p = Vec2 { x: 1.0, y: 2.0 }
    p#add(p)
    return 0
}
```

### method-039 fixの値域制限型に更新メソッドを呼べない
- 主根拠：`[method.write-target]`
- 結果：コンパイルエラー `[method.write-target]` 5:5

```suz
range Col: i8 = 0..<24
fn Col#advance() -> void { if self < 23 { self = self + 1 } else { self = 0 } }
fn main() -> u8 {
    fix c: Col = 1
    c#advance()
    return 0
}
```

### method-041 書き込み可能な配列の要素に更新メソッドを呼ぶ
- 主根拠：`[method.write-target]`
- 補助根拠：`[array.write]`・`[method.eval-order]`
- 結果：正常終了

書き込み可能な配列の要素とそのフィールドは、`.`でたどって`#`メソッドの受け手にできる。受け手の要素を確定してから実引数を評価する。

```suz
range Col: i8 = 0..<24
struct Cell { hits: i32, col: Col }
fn Cell#hit() -> void { self#hits += 1 }
fn Col#advance() -> void {
    if self < 23 { self = self + 1 } else { self = 0 }
}
fn Col#add(n: i8) -> void { self = self + n or 0 }
fn main() -> u8 {
    arena {
        fix slots: #[Col] = new #[1 as Col, 23]
        slots.[0]#advance()
        slots.[1]#advance()
        if slots.[0] != 2 || slots.[1] != 0 { return 1 }
        fix cells: #[Cell] = new #[Cell { hits: 0, col: 22 }; 2]
        cells.[1]#hit()
        cells.[1].col#advance()
        if cells.[1].hits != 1 || cells.[1].col != 23 || cells.[0].hits != 0 { return 2 }
        fix grid: #[Col; _, _] = new #[3 as Col; 2, 2]
        grid.[1].[0]#advance()
        if grid.[1].[0] != 4 || grid.[0].[0] != 3 { return 3 }
        var i: len_t = 0
        slots.[i]#add(expr { i = 1
            5 })
        if slots.[0] != 7 || slots.[1] != 0 { return 4 }
    }
    return 0
}
```

### method-042 範囲外の要素を受け手にすると、実引数の評価前にパニックする
- 主根拠：`[method.write-target]`
- 補助根拠：`[rt.array-bounds]`・`[method.eval-order]`
- 結果：パニック `[rt.array-bounds]` 7:49

```suz
range Col: i8 = 0..<24
fn Col#add(n: i8) -> void { self = self + n or 0 }
fn arg() -> i8 {
    log info "argument"
    return 1
}
fn bump(slots: #[Col], i: len_t) -> void { slots.[i]#add(arg()) }
fn main() -> u8 {
    arena {
        fix slots: #[Col] = new #[1 as Col, 2]
        bump(slots, 2)
    }
    return 0
}
```

### method-043 読み取り専用の配列の要素に更新メソッドを呼べない
- 主根拠：`[method.write-target]`
- 結果：コンパイルエラー `[method.write-target]` 6:14

```suz
range Col: i8 = 0..<24
fn Col#advance() -> void { if self < 23 { self = self + 1 } else { self = 0 } }
fn main() -> u8 {
    arena {
        fix slots: .[Col] = new .[1 as Col, 2]
        slots.[0]#advance()
    }
    return 0
}
```

### method-044 mutポインタの要素では参照先を受け手にする
- 主根拠：`[method.write-target]`
- 補助根拠：`[array.value]`・`[array.access-handler]`
- 結果：正常終了

要素や、要素からたどったフィールドがmutポインタなら、受け手は要素ではなく参照先である。読み取り専用の配列（`.[mut Cell]`）やSoA配列の要素からでも、参照先を更新できる。要素は読み出しとして扱うため、添字は範囲を証明できる形で書く。

```suz
struct Cell { v: i32 }
fn Cell#inc() -> void { self#v += 1 }
struct Holder { hits: i32, p: mut Cell }
fn bump(ro: .[mut Cell]) -> void {
    if len ro > 0 { ro.[0]#inc() }
}
fn main() -> u8 {
    fix a = new Cell { v: 1 }
    fix b = new Cell { v: 10 }
    fix ps: #[mut Cell] = new #[a, b]
    ps.[0]#inc()
    ps.[1]#inc()
    bump(ps)
    if a.v != 3 || b.v != 11 { return 1 }
    arena {
        fix hs: soa #[Holder] = new soa #[Holder { hits: 0, p: b }; 2]
        hs.[0].p#inc()
        if b.v != 12 { return 2 }
    }
    return 0
}
```

### method-045 SoA配列の要素を更新メソッドの受け手にしない
- 主根拠：`[method.write-target]`
- 補助根拠：`[array.soa-type]`
- 結果：コンパイルエラー `[method.write-target]` 9:14

SoA配列の要素は、構造体1個分の連続した保存場所を持たない。

```suz
struct Cell { hits: i32, col: i32 }
fn Cell#merge(all: soa #[Cell]) -> void {
    all.[0]#hits = 100
    self#hits += 1
}
fn main() -> u8 {
    arena {
        fix cells: soa #[Cell] = new soa #[Cell { hits: 0, col: 0 }; 2]
        cells.[0]#merge(cells)
    }
    return 0
}
```

### method-046 配列の要素をたどる途中に#を書かない
- 主根拠：`[method.call]`
- 結果：コンパイルエラー `[method.call]` 5:10

受け手の要素は`.`でたどり、`#`は呼び出すメソッドの直前にだけ置く。

```suz
range Col: i8 = 0..<24
fn Col#advance() -> void { if self < 23 { self = self + 1 } else { self = 0 } }
fn main() -> u8 {
    fix slots: #[Col] = new #[1 as Col, 2]
    slots#[0]#advance()
    return 0
}
```

### method-047 ref値域制限型に更新メソッドを呼べない
- 主根拠：`[method.write-target]`
- 結果：コンパイルエラー `[method.write-target]` 3:30

```suz
range Col: i8 = 0..<24
fn Col#advance() -> void { if self < 23 { self = self + 1 } else { self = 0 } }
fn bad(c: ref Col) -> void { c#advance() }
fn main() -> u8 {
    return 0
}
```

### method-048 値域制限型の一時値に更新メソッドを呼べない
- 主根拠：`[method.write-target]`
- 結果：コンパイルエラー `[method.write-target]` 4:5

```suz
range Col: i8 = 0..<24
fn Col#advance() -> void { if self < 23 { self = self + 1 } else { self = 0 } }
fn main() -> u8 {
    (3 as Col)#advance()
    return 0
}
```

### method-049 値域制限型のメソッドで@needsのメソッド要求を満たす
- 主根拠：`[generic.needs-shape]`
- 補助根拠：`[method.target-type]`
- 結果：正常終了

```suz
range Col: i8 = 0..<24
fn Col.next() -> Col { return ifexpr self < 23 { self + 1 } else { 0 } }
@needs T: .next() -> T
fn twice[T](x: T) -> T { return x.next().next() }
fn main() -> u8 {
    fix c: Col = 22
    if twice(c) != 0 { return 1 }
    return 0
}
```

### method-050 契約付きの値域制限型のメソッドで@needsを満たさない
- 主根拠：`[contract.needs]`
- 結果：コンパイルエラー `[contract.needs]` 8:13

```suz
range Col: i8 = 0..<24
@expects(self < 23)
fn Col.safe() -> Col { return self + 1 }
@needs T: .safe() -> T
fn g[T](x: T) -> T { return x.safe() }
fn main() -> u8 {
    fix c: Col = 4
    fix n = g(c)
    return 0
}
```

### method-016 更新メソッドの呼び出しはvarの更新に数える
- 主根拠：`[method.write-effects]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2#add(other: Vec2) -> void { self#x += other.x
    self#y += other.y }
fn main() -> u8 {
    var p = Vec2 { x: 0.0, y: 0.0 }
    p#add(Vec2 { x: 1.0, y: 2.0 })
    if p.y != 2.0 { return 1 }
    return 0
}
```

### method-017 読み取りselfを参照キャプチャーしない
- 主根拠：`[method.self-capture]`
- 結果：コンパイルエラー `[closure.capture-list]` 4:34

```suz
struct Vec2 { x: f32, y: f32 }
fnshape Action() -> void
fn run(f: fn Action) -> void { f() }
fn Vec2.read() -> void { run(fn [var self]() -> void {}) }
fn main() -> u8 {

    return 0
}
```

### method-018 メソッドを関数値にしない
- 主根拠：`[method.no-fn-value]`
- 結果：コンパイルエラー `[method.no-fn-value]` 4:20

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.length2() -> f32 { return self.x * self.x + self.y * self.y }
fn main() -> u8 {
    fix f = fn Vec2.length2
    return 0
}
```

### method-019 加算とスカラー倍の演算子メソッド
- 主根拠：`[operator.method]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.+(other: Vec2) -> Vec2 { return Vec2 { x: self.x + other.x, y: self.y + other.y } }
fn Vec2.*(scale: f32) -> Vec2 { return Vec2 { x: self.x * scale, y: self.y * scale } }
fn main() -> u8 {
    fix p = Vec2 { x: 2.0, y: 4.0 }
    fix q = p * 0.5 + p
    if q.x != 3.0 || q.y != 6.0 { return 1 }
    return 0
}
```

### method-020 比較メソッドの結果はbool
- 主根拠：`[operator.method]`
- 結果：コンパイルエラー `[operator.method]` 2:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.<(other: Vec2) -> i32 { return 0 }
fn main() -> u8 {

    return 0
}
```

### method-021 演算子メソッドに#を使わない
- 主根拠：`[operator.method]`
- 結果：コンパイルエラー `[operator.method]` 2:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2#+(other: Vec2) -> Vec2 { return self }
fn main() -> u8 {

    return 0
}
```

### method-040 値域制限型に演算子メソッドを定義しない
- 主根拠：`[operator.method]`
- 補助根拠：`[range.arith]`
- 結果：コンパイルエラー `[operator.method]` 2:8

値域制限型は組み込みの算術を持つため、演算子メソッドで意味を重ねない。

```suz
range Col: i8 = 0..<24
fn Col.+(other: Col) -> Col { return other }
fn main() -> u8 {

    return 0
}
```

### method-022 等値比較のメソッドを定義しない
- 主根拠：`[operator.no-equality]`
- 結果：コンパイルエラー `[operator.no-equality]` 2:9

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.==(other: Vec2) -> bool { return true }
fn main() -> u8 {

    return 0
}
```

### method-023 右辺の型で乗算を選ぶ
- 主根拠：`[operator.overload]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.*(scale: f32) -> Vec2 { return Vec2 { x: self.x * scale, y: self.y * scale } }
fn Vec2.*(other: Vec2) -> f32 { return self.x * other.x + self.y * other.y }
fn main() -> u8 {
    fix p = Vec2 { x: 2.0, y: 4.0 }
    fix q = p * 0.5
    if q.x != 1.0 || p * p != 20.0 { return 1 }
    return 0
}
```

### method-024 同じ右辺型の演算子を重複しない
- 主根拠：`[operator.overload]`
- 結果：コンパイルエラー `[operator.overload]` 3:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.*(scale: f32) -> Vec2 { return Vec2 { x: self.x * scale, y: self.y * scale } }
fn Vec2.*(scale: f32) -> Vec2 { return Vec2 { x: self.x * scale, y: self.y * scale } }
fn main() -> u8 {

    return 0
}
```

### method-025 同じ右辺型の演算子を重複しない
- 主根拠：`[operator.overload]`
- 結果：コンパイルエラー `[operator.overload]` 3:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.*(scale: f32) -> Vec2 { return Vec2 { x: self.x * scale, y: self.y * scale } }
fn Vec2.*(scale: f32) -> f32 { return self.x * scale }
fn main() -> u8 {

    return 0
}
```

### method-026 参照は演算子メソッドの受け手にしない
- 主根拠：`[operator.call]`
- 結果：コンパイルエラー `[expr.operator-types]` 5:15

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.+(other: Vec2) -> Vec2 { return Vec2 { x: self.x + other.x, y: self.y + other.y } }
fn main() -> u8 {
    fix p = new Vec2 { x: 1.0, y: 2.0 }
    fix q = p + Vec2 { x: 1.0, y: 2.0 }
    return 0
}
```

### method-027 単項マイナスのメソッド
- 主根拠：`[operator.unary]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.-() -> Vec2 { return Vec2 { x: -self.x, y: -self.y } }
fn main() -> u8 {
    fix p = Vec2 { x: 1.0, y: 2.0 }
    fix q = -p
    if q.x != -1.0 { return 1 }
    return 0
}
```

### method-028 notの結果はbool
- 主根拠：`[operator.unary]`
- 結果：コンパイルエラー `[operator.method]` 2:4

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.not() -> Vec2 { return self }
fn main() -> u8 {

    return 0
}
```

### method-029 <の定義から<=を補わない
- 主根拠：`[operator.independent]`
- 結果：コンパイルエラー `[operator.overload]` 5:15

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.<(other: Vec2) -> bool { return self.x < other.x }
fn main() -> u8 {
    fix p = Vec2 { x: 1.0, y: 2.0 }
    fix q = p <= p
    return 0
}
```

### method-030 <の定義から>を補わない
- 主根拠：`[operator.independent]`
- 結果：コンパイルエラー `[operator.overload]` 5:15

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.<(other: Vec2) -> bool { return self.x < other.x }
fn main() -> u8 {
    fix p = Vec2 { x: 1.0, y: 2.0 }
    fix q = p > p
    return 0
}
```

### method-031 比較連鎖の中央を1回だけ評価する
- 主根拠：`[operator.chain]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.<(other: Vec2) -> bool { return self.x < other.x }
fn middle(count: mut i32) -> Vec2 { #count += 1
    return Vec2 { x: 2.0, y: 0.0 } }
fn main() -> u8 {
    fix count = new (0 as i32)
    fix a = Vec2 { x: 1.0, y: 0.0 }
    fix c = Vec2 { x: 3.0, y: 0.0 }
    if not (a < middle(count) < c) || .count != 1 { return 1 }
    return 0
}
```

### method-032 成功する演算子メソッドにorを付けない
- 主根拠：`[operator.arith-boundary]`
- 結果：コンパイルエラー `[operator.arith-boundary]` 5:19

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.*(other: Vec2) -> i32 { return 1 }
fn main() -> u8 {
    fix p = Vec2 { x: 1.0, y: 2.0 }
    fix q = p * p or 0
    return 0
}
```

### method-051 失敗する演算子メソッドの呼び出しにorを付ける
- 主根拠：`[operator.fallible]`
- 補助根拠：`[operator.method]`・`[operator.unary]`・`[err.or-fallback]`・`[err.or-error]`
- 結果：正常終了

二項・単項の演算子メソッドは`-> 型 or エラー型`を持てる。代替値や値を返す`or error`の腕で回復した場合は、その値で外側の評価を続ける。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    log info "plus ${d}"
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
fn Pt.-(d: i32) -> Pt { return Pt { x: self.x - d } }
fn Pt.-() -> Pt or Off {
    if self.x == 0 { fail Off.Out }
    return Pt { x: -self.x }
}
fn later() -> i32 {
    log info "later"
    return 1
}
fn main() -> u8 {
    fix p = Pt { x: 5 }
    fix q = (p + 9 or Pt { x: 7 }) - later()
    if q.x != 6 { return 1 }
    fix r = p + 2 or error {
        Off.Out => Pt { x: 0 }
    }
    if r.x != 7 { return 2 }
    fix n = -(Pt { x: 0 }) or Pt { x: 3 }
    if n.x != 3 { return 3 }
    return 0
}
```

**標準エラー：**

```text
info method-051.suz:4: plus 9
info method-051.suz:14: later
info method-051.suz:4: plus 2
```

### method-052 外側のorは内側の失敗する演算子を扱わない
- 主根拠：`[operator.fallible]`
- 補助根拠：`[err.must-handle]`・`[expr.or-binding]`
- 結果：コンパイルエラー `[err.must-handle]` 9:15

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
fn main() -> u8 {
    fix p = Pt { x: 1 }
    fix q = p + 1 + 2 or p
    return 0
}
```

### method-053 脱出する失敗処理では後続を評価しない
- 主根拠：`[operator.fallible]`
- 補助根拠：`[err.or-return]`
- 結果：正常終了 2

途中で脱出する場合は束縛を分ける。`or return`で抜けると、後続の束縛の式は評価しない。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
fn later() -> i32 {
    log info "later"
    return 1
}
fn step(p: Pt) -> u8 {
    fix first = p + 9 or return 2
    fix second = first + later() or return 3
    return 0
}
fn main() -> u8 {
    return step(Pt { x: 5 })
}
```

### method-054 演算子のオペランドの中でor returnを使わない
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[operator.fallible]`
- 結果：コンパイルエラー `[expr.or-return-position]` 8:23

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
fn step(p: Pt) -> u8 {
    fix q = (p + 1 or return 1) + 2 or p
    return 0
}
fn main() -> u8 {
    return step(Pt { x: 1 })
}
```

### method-055 整数を返す演算子メソッドのエラーと外側の算術の失敗を分ける
- 主根拠：`[operator.arith-boundary]`
- 補助根拠：`[operator.fallible]`・`[expr.arithmetic-handler]`
- 結果：正常終了

内側の`or`は演算子メソッドのエラーを、外側の`or`は整数の格納の失敗を扱う。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.*(k: i32) -> i32 or Off {
    if k == 0 { fail Off.Out }
    return self.x * k
}
fn main() -> u8 {
    fix p = Pt { x: 5 }
    fix a: u8 = (p * 0 or 255) + 1 or 7
    fix b: u8 = (p * 2 or 255) + 1 or 7
    if a != 7 || b != 11 { return 1 }
    return 0
}
```

### method-056 比較の演算子メソッドは失敗する戻り値型を持てない
- 主根拠：`[operator.method]`
- 結果：コンパイルエラー `[operator.method]` 3:4

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.<(other: Pt) -> bool or Off { return self.x < other.x }
fn main() -> u8 {

    return 0
}
```

### method-033 演算子メソッドで複合代入する
- 主根拠：`[operator.compound]`
- 補助根拠：`[operator.method]`、`[operator.unary]`
- 結果：正常終了

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.+(other: Vec2) -> Vec2 { return Vec2 { x: self.x + other.x, y: self.y + other.y } }
fn Vec2.*(scale: f32) -> Vec2 { return Vec2 { x: self.x * scale, y: self.y * scale } }
struct Phase { raw: u8 }
fn Phase.+%(other: Phase) -> Phase { return Phase { raw: self.raw +% other.raw } }
fn Phase.-%() -> Phase { return Phase { raw: -%self.raw } }
fn main() -> u8 {
    var p = Vec2 { x: 1.0, y: 2.0 }
    p += Vec2 { x: 3.0, y: 4.0 }
    p *= 0.5
    var ph = Phase { raw: 250 }
    ph +%= Phase { raw: 10 }
    if p.x != 2.0 || p.y != 3.0 || ph.raw != 4 || (-%ph).raw != 252 { return 1 }
    return 0
}
```

### method-034 結果の型が違う演算子では複合代入しない
- 主根拠：`[operator.compound]`
- 結果：コンパイルエラー `[operator.compound]` 5:7

```suz
struct Vec2 { x: f32, y: f32 }
fn Vec2.*(other: Vec2) -> f32 { return 1.0 }
fn main() -> u8 {
    var p = Vec2 { x: 1.0, y: 2.0 }
    p *= p
    return 0
}
```

### method-057 失敗する演算子メソッドで複合代入しない
- 主根拠：`[operator.compound]`
- 補助根拠：`[operator.fallible]`
- 結果：コンパイルエラー `[operator.compound]` 9:7

右辺の`or`との区別を保つため、`p = p + 3 or Pt { x: 0 }`と書く。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
fn main() -> u8 {
    var p = Pt { x: 1 }
    p += 3
    return 0
}
```

### method-058 notの演算子メソッドは失敗する戻り値型を持てない
- 主根拠：`[operator.unary]`
- 補助根拠：`[operator.fallible]`
- 結果：コンパイルエラー `[operator.unary]` 3:4

```suz
error Off { Out }
struct Flag { on: bool }
fn Flag.not() -> bool or Off { return not self.on }
fn main() -> u8 {

    return 0
}
```

### method-059 lenの演算子メソッドは失敗する戻り値型を持てない
- 主根拠：`[operator.unary]`
- 補助根拠：`[operator.fallible]`
- 結果：コンパイルエラー `[operator.unary]` 3:4

```suz
error Off { Out }
struct Bag { count: len_t }
fn Bag.len() -> len_t or Off { return self.count }
fn main() -> u8 {

    return 0
}
```

### method-060 失敗する演算子メソッドの呼び出しにor ignoreを付けない
- 主根拠：`[operator.fallible]`
- 補助根拠：`[err.or-ignore]`
- 結果：コンパイルエラー `[err.or-ignore]` 9:15

演算子メソッドは値を返すため、`or ignore` は使えない。

```suz
error Off { Out }
struct Pt { x: i32 }
fn Pt.+(d: i32) -> Pt or Off {
    if self.x + d > 10 { fail Off.Out }
    return Pt { x: self.x + d }
}
fn main() -> u8 {
    fix p = Pt { x: 5 }
    fix q = p + 9 or ignore [unused]
    return 0
}
```

### method-035 飽和演算子メソッドと複合代入
- 主根拠：`[operator.method]`
- 補助根拠：`[operator.unary]`、`[operator.compound]`
- 結果：正常終了

```suz
struct Sample { v: i16 }
fn Sample.+|(other: Sample) -> Sample { return Sample { v: self.v +| other.v } }
fn Sample.-|() -> Sample { return Sample { v: -| self.v } }
fn main() -> u8 {
    var s = Sample { v: 30000 }
    s +|= Sample { v: 10000 }
    if s.v != 32767 || (-| Sample { v: -32768 }).v != 32767 { return 1 }
    return 0
}
```

### method-061 void の失敗するメソッドと関数値の呼び出し文に or return を付ける
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[err.or-return]`・`[method.call]`・`[fn.value-call]`
- 結果：正常終了

`.` と `#` のメソッド、構造体のフィールドの関数値、丸括弧で囲んだ呼び出しも、関数の呼び出しと同じく式文全体に `or return` を付けられる。失敗した `#` メソッドがそれまでに書き換えた受け手は、巻き戻さない。

```suz
error Fault { Bad }
struct Valve { n: i32 }
fn Valve.check(x: i32) -> void or Fault {
    if x < 0 { fail Fault.Bad }
}
fn Valve#tune(x: i32) -> void or Fault {
    self#n = x
    if x > 5 { fail Fault.Bad }
}
fnshape Act(i32) -> void or Fault
struct Hook { f: static fn Act }
fn act(x: i32) -> void or Fault {
    if x == 0 { fail Fault.Bad }
}
fn run(x: i32) -> i32 {
    var v = Valve { n: 0 }
    fix h = Hook { f: fn act }
    v.check(x) or return 2
    v#tune(x) or return 30 + v.n
    (h.f(x)) or return 5
    (v.check(x) or return 6)
    return v.n
}
fn main() -> u8 {
    log info "${run(1)} ${run(-1)} ${run(7)} ${run(0)}"
    return 0
}
```

**標準エラー：**

```text
info method-061.suz:25: 1 2 37 5
```

### method-062 void の失敗するメソッドの呼び出し文に or fail を付ける
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[err.or-fail]`・`[defer.exit]`・`[defer.errdefer]`
- 結果：正常終了

裸の `or fail` は呼び出し先のエラーを、`or fail 式` は変換したエラーを返す。失敗したメソッドの中の後始末を先に実行し、呼び出し元の `or fail` は失敗の退出なので、呼び出し元の `errdefer` と `defer` を逆順に実行する。

```suz
error Fault { Bad }
error Other { Lost }
struct Valve { n: i32 }
fn Valve#tune(x: i32) -> void or Fault {
    defer { log info "tune defer ${x}" }
    errdefer { log info "tune errdefer ${x}" }
    self#n = x
    if x > 5 { fail Fault.Bad }
}
fn pass(x: i32) -> void or Fault {
    var v = Valve { n: 0 }
    defer { log info "pass defer" }
    errdefer { log info "pass errdefer" }
    v#tune(x) or fail
    log info "pass after ${v.n}"
}
fn convert(x: i32) -> void or Other {
    var v = Valve { n: 0 }
    v#tune(x) or fail Other.Lost
}
fn main() -> u8 {
    pass(1) or ignore [checked]
    pass(9) or error { Fault.Bad => { log info "bad" } }
    convert(9) or error { Other.Lost => { log info "lost" } }
    return 0
}
```

**標準エラー：**

```text
info method-062.suz:5: tune defer 1
info method-062.suz:15: pass after 1
info method-062.suz:12: pass defer
info method-062.suz:6: tune errdefer 9
info method-062.suz:5: tune defer 9
info method-062.suz:13: pass errdefer
info method-062.suz:12: pass defer
info method-062.suz:23: bad
info method-062.suz:6: tune errdefer 9
info method-062.suz:5: tune defer 9
info method-062.suz:24: lost
```

### method-063 メソッドの呼び出し文の or error の腕で制御を移す
- 主根拠：`[err.or-error]`
- 補助根拠：`[expr.or-return-position]`
- 結果：正常終了

メソッドの呼び出しを式文全体に書けば、`or error` の腕で `continue`・`return` を使える。

```suz
error Fault { Bad, Worse }
struct Valve { n: i32 }
fn Valve.check(x: i32) -> void or Fault {
    if x < 0 { fail Fault.Bad }
    if x > 100 { fail Fault.Worse }
}
fn scan(x: i32) -> i32 {
    fix v = Valve { n: 0 }
    var skipped: i32 = 0
    for i in 0..<3 {
        v.check(x + i) or error {
            Fault.Bad => {
                skipped += 1
                continue
            }
            Fault.Worse => { return 90 + skipped }
        }
        return skipped
    }
    return 80 + skipped
}
fn main() -> u8 {
    log info "${scan(-1)} ${scan(-5)} ${scan(99)} ${scan(200)}"
    return 0
}
```

**標準エラー：**

```text
info method-063.suz:23: 1 83 0 90
```

### method-064 列挙型・値域制限型・汎用のメソッドの呼び出し文に or return を付ける
- 主根拠：`[expr.or-return-position]`
- 補助根拠：`[method.decl]`
- 結果：正常終了

```suz
error Fault { Bad }
enum Mode: u8 { Off, On }
fn Mode.need(x: i32) -> void or Fault {
    if x < 0 { fail Fault.Bad }
}
range Small: i32 = 0..<10
fn Small.need(x: i32) -> void or Fault {
    if x < 1 { fail Fault.Bad }
}
struct Box[T] { value: T }
fn Box[T].need(x: i32) -> void or Fault {
    if x < 2 { fail Fault.Bad }
}
fn kinds(x: i32) -> u8 {
    fix m = Mode.On
    m.need(x) or return 1
    fix s: Small = 3
    s.need(x) or return 2
    fix b = Box[i32] { value: 1 }
    b.need(x) or return 3
    return 0
}
fn main() -> u8 {
    if kinds(-1) != 1 || kinds(0) != 2 || kinds(1) != 3 || kinds(2) != 0 { return 1 }
    return 0
}
```

### method-065 値を返すメソッドの呼び出し文に or return を付けない
- 主根拠：`[expr.or-return-position]`
- 結果：コンパイルエラー `[expr.or-return-position]` 8:14

成功型が `void` でないメソッドの呼び出しを式文にして `or return` を付けた形は、関数の呼び出しと同じく拒否する。

```suz
error Fault { Bad }
struct Valve { n: i32 }
fn Valve.get(x: i32) -> i32 or Fault {
    if x < 0 { fail Fault.Bad }
    return x
}
fn run(v: Valve) -> i32 {
    v.get(1) or return 2
    return 0
}
fn main() -> u8 { return 0 }
```

### method-066 実引数の中のメソッドの呼び出しに or return を付けない
- 主根拠：`[expr.or-return-position]`
- 結果：コンパイルエラー `[expr.or-return-position]` 8:44

```suz
error Fault { Bad }
struct Valve { n: i32 }
fn Valve.get(x: i32) -> i32 or Fault {
    if x < 0 { fail Fault.Bad }
    return x
}
fn take(x: i32) -> i32 { return x }
fn run(v: Valve) -> i32 { take(v.get(1) or return 2)
    return 0
}
fn main() -> u8 { return 0 }
```

### method-067 return に渡す式のメソッドの呼び出しに or return を付けない
- 主根拠：`[expr.or-return-position]`
- 結果：コンパイルエラー `[expr.or-return-position]` 8:24

```suz
error Fault { Bad }
struct Valve { n: i32 }
fn Valve.get(x: i32) -> i32 or Fault {
    if x < 0 { fail Fault.Bad }
    return x
}
fn run(v: Valve) -> i32 {
    return v.get(1) or return 2
}
fn main() -> u8 { return 0 }
```

### method-068 ifexpr の中のメソッドの呼び出し文から or return で抜けない
- 主根拠：`[expr.jump-prohibited]`
- 補助根拠：`[expr.or-return-position]`
- 結果：コンパイルエラー `[expr.jump-prohibited]` 8:23

```suz
error Fault { Bad }
struct Valve { n: i32 }
fn Valve.check(x: i32) -> void or Fault {
    if x < 0 { fail Fault.Bad }
}
fn run(v: Valve, x: i32) -> i32 {
    fix a = ifexpr x > 0 {
        v.check(x) or return 1
        1
    } else { 2 }
    return a
}
fn main() -> u8 { return 0 }
```

### method-069 後始末の本体のメソッドの呼び出し文から or return で抜けない
- 主根拠：`[defer.escape]`
- 補助根拠：`[expr.or-return-position]`
- 結果：コンパイルエラー `[defer.escape]` 7:27

```suz
error Fault { Bad }
struct Valve { n: i32 }
fn Valve.check(x: i32) -> void or Fault {
    if x < 0 { fail Fault.Bad }
}
fn run(v: Valve, x: i32) -> i32 {
    defer { v.check(x) or return 3 }
    return 0
}
fn main() -> u8 { return 0 }
```

### method-070 メソッドの呼び出し文に or return を付けても @expects を証明する
- 主根拠：`[contract.expects]`
- 補助根拠：`[expr.or-return-position]`
- 結果：コンパイルエラー `[contract.expects]` 8:5

```suz
error Fault { Bad }
struct Valve { n: i32 }
@expects(0 <= x <= 100)
fn Valve.check(x: i32) -> void or Fault {
    if x == 0 { fail Fault.Bad }
}
fn run(v: Valve, x: i32) -> i32 {
    v.check(x) or return 1
    if x < 0 || x > 100 { return 2 }
    v.check(x) or return 3
    return 0
}
fn main() -> u8 { return 0 }
```
