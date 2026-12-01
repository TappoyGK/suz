//! 一括配列生成（new #[=> 式]・new #[軸 => 式]）を実行結果と生成C・拒否例で検査する。
use crate::test_util::compile_and_run_c23;

#[test]
fn bulk_array_init_covers_unindexed_axes_explicit_lengths_one_pass_and_errors() {
    // 1. 生成Cの1パス走査検証（memset なし、単一 suz_arena_alloc、restrict 付与）
    let c_unindexed = suz::compile(
        br#"
fn make_scaled(a: .[f32; n], b: .[f32; n]) -> #[f32] {
    return new #[=> a * 0.5 + b]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c_unindexed.contains("memset("),
        "unindexed bulk init must not zero-initialize:\n{c_unindexed}"
    );
    assert!(
        c_unindexed.contains("*restrict suz_bi_dst_")
            && c_unindexed.contains("*restrict suz_bi_in_"),
        "expected restrict pointers for freshly allocated bulk init:\n{c_unindexed}"
    );

    let c_axes = suz::compile(
        br#"
fn make_2d(a: .[f32; h, w], b: .[f32; h]) -> #[f32; _, _] {
    return new #[y, x => a.[y, x] * 0.5 + b.[y]]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c_axes.contains("memset("),
        "axis bulk init must not zero-initialize:\n{c_axes}"
    );
    assert!(
        c_axes.contains("*restrict suz_bi_dst_") && c_axes.contains("*restrict suz_bi_in_"),
        "expected restrict pointers for axis bulk init:\n{c_axes}"
    );

    // 2. 実行時動作（評価順・要素ごとの呼び出し/確保・空形状 O(N+1)・条件付きパディング・SoA・nilable/readonly変換）
    let runtime_src = r#"
enum Ch: u8 { Left, Right }
struct Node { x: i32 }
struct Pt { x: i32, y: i32 }

fn next_len(v: len_t, calls: #[i32]) -> len_t {
    calls#[0] += 1
    return v
}

fn make_item(calls: #[i32]) -> i32 {
    calls#[1] += 1
    return calls.[1] or 0
}

fn main() -> u8 {
    // 明示長は1回、要素式内の関数呼び出しは n 回
    fix calls = new #[0 as i32; 2]
    fix seq = new #[i: next_len(4, calls) => make_item(calls) + i as i32]
    if calls.[0] != 1 || calls.[1] != 4 { return 1 }
    if (seq.[0] or -1) != 1 || (seq.[3] or -1) != 7 { return 2 }

    // 要素ごとに new で別実体を確保
    fix nodes = new #[i: 3 => new Node { x: (i * 10) as i32 }]
    fix n0 = nodes.[0] or return 10
    n0#x = 99
    fix v0 = (nodes.[0] or new Node { x: -1 }).x
    fix v1 = (nodes.[1] or new Node { x: -1 }).x
    if v0 != 99 || v1 != 10 { return 3 }

    // 空形状 (1000000000, 0) でも O(N + 1) で即終了し要素式は 0 回
    fix empty_calls = new #[0 as i32; 2]
    fix huge = new #[y: 1000000000, x: 0 => make_item(empty_calls)]
    if empty_calls.[1] != 0 || len huge != 1000000000 { return 4 }

    // 固定添字（整数・列挙型）と nilable への暗黙変換
    fix samples = new #[0 as i32; 2, 2, Ch]
    samples.[1].[0]#[Ch.Right] = 42
    fix right: .[i32; _, _]? = new #[y, x => samples.[y, x, Ch.Right]]
    let r = right {
        if (r.[1].[0] or -1) != 42 || (r.[0].[0] or -1) != 0 { return 5 }
    } else {
        return 6
    }

    // SoA の軸なし一括生成（コピー）
    fix s1 = new soa #[i: 2 => Pt { x: (i + 1) as i32, y: (i + 10) as i32 }]
    fix s2 = new soa #[=> s1]
    fix p1 = s2.[1] or Pt { x: -1, y: -1 }
    if p1.x != 2 || p1.y != 11 { return 7 }

    // 丸括弧で囲んだ一括配列生成をその場で添字で読む（軸指定・軸なし・二項演算内）
    fix base = .[1, 2, 3]
    fix w1 = (new #[j => base.[j]]).[0] or 0
    fix w2 = (new #[=> base + 1]).[0] or 0
    fix w3 = 1 + ((new #[j => base.[j]]).[1] or 0)
    if w1 != 1 || w2 != 2 || w3 != 3 { return 8 }
    return 0
}
"#;
    let out = compile_and_run_c23(runtime_src, "bulk_array_init_runtime.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2b. クロージャによる軸変数の明示捕捉（受理）と未捕捉の拒否（[closure.scope]）
    let closure_capture_ok = r#"
fnshape Get() -> len_t
fn call(f: fn Get) -> len_t {
    return f()
}
fn main() -> u8 {
    fix a = .[1, 2, 3]
    fix r = new #[i => a.[i] + (call(fn [i]() -> len_t { return i }) as i64)]
    if (r.[2] or 0) != 5 { return 1 }
    return 0
}
"#;
    let out = compile_and_run_c23(closure_capture_ok, "bulk_init_closure_capture.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "closure capture stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let err = suz::compile(
        br#"
fnshape Get() -> len_t
fn call(f: fn Get) -> len_t {
    return f()
}
fn main() -> u8 {
    fix a = .[1, 2, 3]
    fix r = new #[i => a.[i] + (call(fn []() -> len_t { return i }) as i64)]
    return 0
}
"#,
    )
    .unwrap_err();
    assert_eq!(err.rule(), "closure.scope", "uncaptured axis: {err}");

    // 3. [arena.loop-allocation]: 配列要素に保存する new は警告なし、破棄する一時 new は警告あり
    let no_warn = suz::check_source(
        br#"
struct Node { x: i32 }
fn main() -> u8 {
    fix nodes = new #[i: 3 => new Node { x: i as i32 }]
    if len nodes != 3 { return 1 }
    return 0
}
"#,
        suz::ArithmeticMode::Default,
    )
    .unwrap();
    assert!(
        !no_warn.iter().any(|w| w.rule() == "arena.loop-allocation"),
        "stored node allocation must not trigger arena.loop-allocation: {no_warn:?}"
    );

    let with_warn = suz::check_source(
        br#"
struct Node { x: i32 }
fn main() -> u8 {
    fix vals = new #[i: 3 => (new Node { x: i as i32 }).x]
    if len vals != 3 { return 1 }
    return 0
}
"#,
        suz::ArithmeticMode::Default,
    )
    .unwrap();
    assert!(
        with_warn
            .iter()
            .any(|w| w.rule() == "arena.loop-allocation"),
        "discarded temp allocation must trigger arena.loop-allocation: {with_warn:?}"
    );

    // 4. 実行時パニック（確保前）
    for (name, src, expected) in [
        (
            "explicit_len_mismatch",
            "fn main() -> u8 {\n fix a = .[1, 2, 3]\n fix b = new #[i: 5 => a.[i]]\n return 0\n}",
            "[rt.array-bounds]",
        ),
        (
            "negative_explicit_len",
            "fn main() -> u8 {\n fix n: i32 = -1\n fix b = new #[i: n => 0]\n return 0\n}",
            "[rt.array-size]",
        ),
        (
            "empty_shape_mismatch",
            "fn main() -> u8 {\n fix a = new #[0; 0, 2]\n fix b = new #[0; 0, 3]\n fix c = new #[y, x => a.[y, x] + b.[y, x]]\n return 0\n}",
            "[rt.array-bounds]",
        ),
        (
            "fixed_index_oob",
            "fn main() -> u8 {\n fix f = new #[0; 2, 2, 2]\n fix t: len_t = 2\n fix c = new #[y, x => f.[t, y, x]]\n return 0\n}",
            "[rt.array-bounds]",
        ),
    ] {
        let out = compile_and_run_c23(src, &format!("bulk_init_{name}.suz"));
        assert_eq!(out.status.code(), Some(101), "{name}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{name}: {stderr}");
    }

    // 5. コンパイルエラー網羅
    for (name, src, rule) in [
        (
            "no_new",
            "fn main() -> u8 { fix a = .[1, 2]\n fix b = .[=> a]\n return 0 }",
            "array.bulk",
        ),
        (
            "no_array_ref",
            "fn main() -> u8 { fix a = new #[=> 1]\n return 0 }",
            "array.bulk",
        ),
        (
            "uninferrable_axis",
            "fn main() -> u8 { fix a = new #[i => i]\n return 0 }",
            "array.bulk",
        ),
        (
            "conditional_only_axis",
            "fn main() -> u8 { fix a = .[1, 2]\n fix b = new #[i => ifexpr true { a.[i] or 0 } else { 0 }]\n return 0 }",
            "array.bulk",
        ),
        (
            "duplicate_axis",
            "fn main() -> u8 { fix a = new #[i: 2, i: 2 => 0]\n return 0 }",
            "decl.duplicate",
        ),
        (
            "shadow_axis",
            "fn main() -> u8 { fix i: len_t = 0\n fix a = new #[i: 2 => 0]\n return 0 }",
            "decl.shadowing",
        ),
        (
            "trailing_comma",
            "fn main() -> u8 { fix a = new #[i: 2, => 0]\n return 0 }",
            "array.bulk",
        ),
        (
            "or_return_unindexed",
            "fn main() -> u8 { fix a = .[10, 20]\n fix b = .[2, 0]\n fix c = new #[=> a / b or return 1]\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "or_return_axes",
            "fn main() -> u8 { fix c = new #[i: 2 => (10 / i) or return 1]\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "void_element",
            "fn noop() -> void {}\nfn main() -> u8 { fix a = new #[i: 2 => noop()]\n return 0 }",
            "array.type",
        ),
        (
            "soa_non_struct",
            "fn main() -> u8 { fix a = new soa #[i: 2 => 1]\n return 0 }",
            "array.soa-type",
        ),
        (
            "layout_mismatch",
            "struct Pt { x: i32 }\nfn main() -> u8 { fix a: #[Pt] = new soa #[i: 2 => Pt { x: 0 }]\n return 0 }",
            "array.initializer-type",
        ),
        (
            "const_negative_explicit_len",
            "fn main() -> u8 { fix a = new #[i: -1 => 0]\n return 0 }",
            "array.layout",
        ),
        (
            "rank_mismatch",
            "fn main() -> u8 { fix a: #[i64; _, _] = new #[i: 2 => 0]\n return 0 }",
            "array.initializer-type",
        ),
    ] {
        let err = suz::compile(src.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{name}: {err}");
    }
}
