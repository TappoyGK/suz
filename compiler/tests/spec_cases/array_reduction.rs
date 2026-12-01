//! 配列のリダクション（sum・min・max・all・any）を実行結果と生成C・拒否例で検査する。
use crate::test_util::compile_and_run_c23;

#[test]
fn array_reduction_covers_exact_int_8lane_float_nan_short_circuit_nesting_and_errors() {
    let runtime_source = r#"
enum Axis: u8 { A, B }
struct Vec2 { x: f64, y: f64 }

fn Vec2.*(other: Vec2) -> f64 {
    return self.x * other.x + self.y * other.y
}

fn ref_sum8_f32(a: .[f32]) -> f32 {
    var l0: f32 = 0.0
    var l1: f32 = 0.0
    var l2: f32 = 0.0
    var l3: f32 = 0.0
    var l4: f32 = 0.0
    var l5: f32 = 0.0
    var l6: f32 = 0.0
    var l7: f32 = 0.0
    var i: len_t = 0
    while i < len a {
        fix v = a.[i] or 0.0
        fix lane = i % 8
        if lane == 0 { l0 = l0 + v } elif lane == 1 { l1 = l1 + v } elif lane == 2 { l2 = l2 + v } elif lane == 3 { l3 = l3 + v } elif lane == 4 { l4 = l4 + v } elif lane == 5 { l5 = l5 + v } elif lane == 6 { l6 = l6 + v } else { l7 = l7 + v }
        i = i + 1
    }
    fix t0 = l0 + l4
    fix t1 = l1 + l5
    fix t2 = l2 + l6
    fix t3 = l3 + l7
    return (t0 + t2) + (t1 + t3)
}

fn ref_sum8_2d_f32(m: .[f32; _, _], rows: len_t, cols: len_t) -> f32 {
    var l0: f32 = 0.0
    var l1: f32 = 0.0
    var l2: f32 = 0.0
    var l3: f32 = 0.0
    var l4: f32 = 0.0
    var l5: f32 = 0.0
    var l6: f32 = 0.0
    var l7: f32 = 0.0
    var idx: len_t = 0
    var y: len_t = 0
    while y < rows {
        var x: len_t = 0
        while x < cols {
            fix v = m.[y].[x] or 0.0
            fix lane = idx % 8
            if lane == 0 { l0 = l0 + v } elif lane == 1 { l1 = l1 + v } elif lane == 2 { l2 = l2 + v } elif lane == 3 { l3 = l3 + v } elif lane == 4 { l4 = l4 + v } elif lane == 5 { l5 = l5 + v } elif lane == 6 { l6 = l6 + v } else { l7 = l7 + v }
            idx = idx + 1
            x = x + 1
        }
        y = y + 1
    }
    fix t0 = l0 + l4
    fix t1 = l1 + l5
    fix t2 = l2 + l6
    fix t3 = l3 + l7
    return (t0 + t2) + (t1 + t3)
}

fn record_f64(log_arr: #[i64], count: mut len_t, idx: len_t, val: f64) -> f64 {
    fix c = .count
    if c < len log_arr {
        log_arr#[c] = idx as i64
    }
    #count = c + 1
    return val
}

fn min_or_return_f64(buf: .[f64]) -> f64 {
    fix m = min[=> buf] or return -99.0
    return m
}

fn max_or_return_i64(buf: .[i64]) -> i64 {
    fix m = max[=> buf] or return -88
    return m
}

fn proven_nonempty_1d(buf: .[f64]) -> f64 {
    if len buf > 0 {
        return max[=> buf]
    }
    return -1.0
}

fn sum[T](x: T) -> T {
    return x
}

fn main() -> u8 {
    // 1. 整数正確な和（u8平均・128bit必要ケース・min/max正確な比較）
    fix bytes: .[u8] = .[200, 200, 200]
    fix avg: u8 = sum[=> bytes] / len bytes
    if avg != 200 { return 1 }

    fix big: .[i64] = .[5000000000000000000, 5000000000000000000]
    fix half: i64 = sum[=> big] / 2
    if half != 5000000000000000000 { return 2 }

    fix u8s: .[u8] = .[250, 200, 240]
    fix mn_plus: u16 = min[=> u8s + 20]
    fix mx_plus: u16 = max[=> u8s + 20]
    if mn_plus != 220 || mx_plus != 270 { return 3 }

    // 2. 浮動小数点 sum の 8 レーン固定加算木一致（長さ 0, 1, 3, 7, 8, 9, 15, 16, 17）
    fix lens: .[len_t] = .[0, 1, 3, 7, 8, 9, 15, 16, 17]
    for n in lens {
        fix arr = new #[i: n => ((i as f32) + 1.0) * 0.125 + (ifexpr i % 3 == 0 { 1.0e6 } else { -0.3 })]
        fix got = sum[=> arr]
        fix exp = ref_sum8_f32(arr)
        if got != exp { return 4 }
    }

    // 3. 多次元境界での 8 レーン一致（2x3, 2x10, 3x5）
    fix m23 = new #[y: 2, x: 3 => ((y * 3 + x) as f32) * 0.375 + 1.0e5]
    if sum[=> m23] != ref_sum8_2d_f32(m23, 2, 3) { return 5 }
    fix m210 = new #[y: 2, x: 10 => ((y * 10 + x) as f32) * 0.25 + (ifexpr (y + x) % 2 == 0 { 1.0e6 } else { -1.0e6 })]
    if sum[=> m210] != ref_sum8_2d_f32(m210, 2, 10) { return 6 }
    fix m35 = new #[y: 3, x: 5 => ((y * 5 + x) as f32) * 0.125]
    if sum[=> m35] != ref_sum8_2d_f32(m35, 3, 5) { return 7 }

    // 4. 副作用の評価順（8要素ブロック化しても走査順 0..9 を維持、min/maxはNaN後も継続）
    fix order = new #[0; 10]
    fix cnt = new (0 as len_t)
    fix s_side = sum[i: 10 => record_f64(order, cnt, i, (i as f64) + 1.0)]
    if s_side != 55.0 || .cnt != 10 { return 8 }
    var k: len_t = 0
    while k < 10 {
        if (order.[k] or -1) != (k as i64) { return 9 }
        k = k + 1
    }

    fix nan_cnt = new (0 as len_t)
    fix nan_vals = .[1.0, nan, 3.0, 4.0]
    fix mn_nan = min[i => record_f64(order, nan_cnt, i, nan_vals.[i])]
    if mn_nan == mn_nan || .nan_cnt != 4 { return 10 }

    // 5. all / any の短絡評価
    fix sc_cnt = new (0 as len_t)
    fix sc_vals = .[1.0, 2.0, 3.0, 4.0]
    fix has_two = any[i => record_f64(order, sc_cnt, i, sc_vals.[i]) == 2.0]
    if not has_two || .sc_cnt != 2 { return 11 }

    // 6. 空配列と or return、非空証明、列挙型全軸非空
    fix empty_f: .[f64] = new #[0.0; 0]
    if min_or_return_f64(empty_f) != -99.0 { return 12 }
    fix empty_i: .[i64] = new #[0; 0]
    if max_or_return_i64(empty_i) != -88 { return 13 }
    if proven_nonempty_1d(.[3.0, 7.0, 2.0]) != 7.0 { return 14 }
    if proven_nonempty_1d(empty_f) != -1.0 { return 15 }

    fix enum_arr = new #[10; Axis, Axis]
    enum_arr.[Axis.A]#[Axis.B] = 42
    if max[=> enum_arr] != 42 { return 16 }

    // 7. 空の巨大多次元 (1000000000, 0) で本体 0 回
    fix huge_empty = new #[0.0; 1000000000, 0]
    if sum[=> huge_empty] != 0.0 { return 17 }
    if not all[=> huge_empty == 1.0] { return 18 }
    if any[=> huge_empty == 0.0] { return 19 }

    // 8. 演算子メソッドの結果（数値）の集約
    fix v1 = .[Vec2 { x: 1.0, y: 2.0 }, Vec2 { x: 3.0, y: 4.0 }]
    fix v2 = .[Vec2 { x: 5.0, y: 6.0 }, Vec2 { x: 7.0, y: 8.0 }]
    if sum[=> v1 * v2] != 70.0 { return 20 }

    // 9. 通常変数名・汎用関数呼び出しとの非衝突・静的既知長 new #[...] の min/max（or 不要）
    fix min = 10
    fix max = 20
    fix all = true
    fix any = false
    if min + max != 30 || not all || any { return 21 }
    if sum[i64](99) != 99 { return 22 }
    fix known_new = new #[1.0, 2.0]
    if max[=> known_new] != 2.0 { return 23 }
    return 0
}
"#;
    let out = compile_and_run_c23(runtime_source, "array_reduction_runtime.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 生成 C の契約 [runtime.array-reduction] を確認（128bit ベクトル累積・8 要素ブロック加算・% 8 なし）
    let c_sum = suz::compile(
        br#"
fn f(a: .[f32]) -> f32 {
    return sum[=> a]
}
fn main() -> u8 { return 0 }
"#,
    )
    .expect("compile float sum");
    assert!(
        c_sum.contains("suz_f32x4"),
        "expected 128-bit vector type suz_f32x4 in C"
    );
    assert!(
        c_sum.contains("+ 8 <="),
        "expected 8-element block loop in C"
    );
    assert!(!c_sum.contains("% 8"), "must not use % 8 lane indexing");

    // 64 ビット整数の sum は要素式が失敗しないとき _BitInt(128) で累積し suz_exact_add を呼ばない
    let c_i64_sum = suz::compile(
        br#"
fn si(a: .[i64]) -> i64 {
    return sum[=> a] or 0
}
fn main() -> u8 { return 0 }
"#,
    )
    .expect("compile i64 sum");
    assert!(
        c_i64_sum.contains("signed _BitInt(128)"),
        "expected signed _BitInt(128) accumulator for i64 sum"
    );
    assert!(
        !c_i64_sum.contains("suz_exact_add"),
        "must not call suz_exact_add per element when element cannot fail"
    );

    // 3 重入れ子の浮動小数点 sum でも生成 C が指数爆発しない
    let c_nested3 = suz::compile(
        br#"
fn s3(a: .[f64; x, y, z]) -> f64 {
    return sum[i: x => sum[j: y => sum[k: z => a.[i, j, k]]]]
}
fn main() -> u8 { return 0 }
"#,
    )
    .expect("compile 3-level nested float sum");
    assert!(
        c_nested3.len() < 32_000,
        "3-level nested float sum generated unexpectedly large C: {} bytes",
        c_nested3.len()
    );

    // 非空保証済みの min/max に付いた冗長な or は警告 [array.redundant-handler]（コンパイルエラーではない）
    for src in [
        "fn main() -> u8 { fix a = .[1.0, 2.0]\n fix x = min[=> a] or 0.0\n return 0 }",
        "fn main() -> u8 { fix a = new #[1.0, 2.0]\n fix x = max[=> a] or 0.0\n return 0 }",
    ] {
        let warnings = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Default).unwrap();
        assert_eq!(warnings.len(), 1, "{src}: {warnings:?}");
        assert_eq!(warnings[0].rule(), "array.redundant-handler", "{src}");
    }

    // 拒否されるべきケース
    for (name, src, rule) in [
        (
            "min_missing_or_1d",
            "fn f(a: .[f64]) -> f64 { return min[=> a] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_axis_explicit",
            "fn f(n: len_t) -> len_t { return max[i: n => i] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_axis_inferred",
            "fn f(b: .[f64]) -> f64 { return max[i => b.[i]] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_2d_only_first_proven",
            "fn f(m: .[f64; _, _]) -> f64 { if len m > 0 { return max[=> m] }\n return 0.0 }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "max_missing_or_2d_partial_enum",
            "enum Kind: u8 { A, B }\nfn f(m: .[f64; Kind, _]) -> f64 { return max[=> m] }\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
        (
            "sum_f64_to_f32_type_mismatch",
            "fn main() -> u8 { fix a: .[f64] = .[16777217.0, 0.0]\n fix t: f32 = sum[=> a]\n return 0 }",
            "type.expected",
        ),
        (
            "sum_non_numeric_bool",
            "fn main() -> u8 { fix a = .[true, false]\n fix x = sum[=> a]\n return 0 }",
            "array.reduction",
        ),
        (
            "sum_non_numeric_struct",
            "struct Pt { x: i32 }\nfn main() -> u8 { fix a = .[Pt { x: 1 }]\n fix x = sum[=> a]\n return 0 }",
            "array.reduction",
        ),
        (
            "all_non_bool",
            "fn main() -> u8 { fix a = .[1, 2]\n fix x = all[=> a]\n return 0 }",
            "type.expected",
        ),
        (
            "unindexed_no_array",
            "fn main() -> u8 { fix x = sum[=> 1]\n return 0 }",
            "array.bulk",
        ),
        (
            "or_return_in_element",
            "fn main() -> u8 { fix a = .[1, 2]\n fix b = .[1, 0]\n fix x = sum[=> a / b or return 1]\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "sum_width_overflow_3d_i64",
            "fn f(a: .[i64; _, _, _]) -> i64 { return sum[=> a] or 0 }\nfn main() -> u8 { return 0 }",
            "arith.width",
        ),
        (
            "reduction_in_const",
            "fix C = sum[=> .[1, 2, 3]]\nfn main() -> u8 { return 0 }",
            "const.expression",
        ),
    ] {
        let err = suz::compile(src.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{name}: {err}");
    }

    // 空になりうる軸指定 sum[i: n => 1] は 0 を含み、10 / sum[i: n => 1] はゼロ除算検査が効く（or -1 で -1 を返す）
    let div_zero_src = r#"
fn f(n: len_t) -> i64 {
    return 10 / sum[i: n => 1] or -1
}
fn main() -> u8 {
    if f(0) != -1 { return 1 }
    if f(2) != 5 { return 2 }
    return 0
}
"#;
    let out = compile_and_run_c23(div_zero_src, "array_reduction_div_zero.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 段階2指摘2: 軸なしリダクションの後ろで証明済み条件を失わない
    let keep_facts_src = r#"
fn g1(a: .[i64]) -> i64 {
    if len a >= 1 { return max[=> a] + a.[0] }
    return 0
}
fn g2(a: .[i64]) -> i64 {
    if len a >= 1 { return max[=> a] + min[i => a.[i]] }
    return 0
}
fn g3(a: .[i64]) -> i64 {
    if len a >= 1 {
        fix x: i64 = sum[=> a] or 0
        return a.[0] + x
    }
    return 0
}
fn main() -> u8 {
    fix a = .[10, 20, 5]
    if g1(a) != 30 || g2(a) != 25 || g3(a) != 45 { return 1 }
    return 0
}
"#;
    let out = compile_and_run_c23(keep_facts_src, "array_reduction_keep_facts.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 段階2指摘3: 固定添字を含むリダクションが C コンパイル通り、範囲外で [rt.array-bounds] パニックする
    for (name, body) in [
        ("sum_fixed_oob", "fix r: i64 = sum[y => m.[y, 5]] or 0"),
        ("max_fixed_oob", "fix r: i64 = max[y => m.[y, 5]] or 0"),
        ("all_fixed_oob", "fix r: bool = all[y => m.[y, 5] > 0]"),
    ] {
        let src = format!(
            "fn g(m: .[i64; h, w]) -> void {{\n    {body}\n}}\nfn main() -> u8 {{\n    fix m = .[[1, 2], [3, 4]]\n    g(m)\n    return 0\n}}\n"
        );
        let out = compile_and_run_c23(&src, &format!("{name}.suz"));
        assert_ne!(out.status.code(), Some(0), "{name}: expected panic");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("[rt.array-bounds]"),
            "{name}: expected [rt.array-bounds], got: {stderr}"
        );
    }

    // 段階2指摘4: 集約に入らない要素式の算術（sum/all/new #[...]）が [diagnostic.arithmetic] の対象になる
    for (name, stmt) in [
        ("sum_elem_arith", "fix s = sum[i: n => g(a.[i] * 2)]"),
        ("all_elem_arith", "fix s = all[i: n => g(a.[i] * 2) > 0.0]"),
        (
            "bulk_init_elem_arith",
            "fix s = new #[i: n => g(a.[i] * 2)]",
        ),
    ] {
        let src = format!(
            "fn g(x: u8) -> f64 {{ return 1.0 }}\nfn f(a: .[u8], n: len_t) -> void {{\n    if n > len a {{ return }}\n    {stmt}\n}}\nfn main() -> u8 {{ return 0 }}\n"
        );
        let warnings = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.rule() == "diagnostic.arithmetic" && w.line == 4),
            "{name}: expected diagnostic.arithmetic warning on line 4, got: {warnings:?}"
        );
    }

    // 段階2指摘5: 冗長な or の警告に根拠条件の関連診断が付く
    let redundant_note_src = r#"
fn f(a: .[f64]) -> f64 {
    if len a > 0 {
        return max[=> a] or 0.0
    }
    return 0.0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(redundant_note_src.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].rule(), "array.redundant-handler");
    assert!(
        warnings[0]
            .related
            .iter()
            .any(|r| r.rule() == "array.bounds-proof" && r.line == 3),
        "expected related diagnostic on line 3, got: {:?}",
        warnings[0].related
    );

    // 段階3指摘1: 集約に入る要素式の算術はリダクション全体で1件だけ数え、or 処理済みなら0件
    let handled_nested_arith = r#"
fn f(a: .[u8], n: len_t) -> u8 {
    if n > len a { return 0 }
    fix s3: u8 = sum[i: n => sum[j: n => a.[j] + 1]] or 0
    fix s1: u8 = sum[=> a * 2] or 0
    fix m1: u8 = (max[i: n => a.[i] + 1] or 0) or 0
    return (s3 + s1 or 0) + m1 or 0
}
fn main() -> u8 { return f(.[200, 100], 2) }
"#;
    let warnings =
        suz::check_source(handled_nested_arith.as_bytes(), suz::ArithmeticMode::Deny).unwrap();
    assert!(
        warnings.is_empty(),
        "expected no arithmetic diagnostics when handled, got: {warnings:?}"
    );

    let unhandled_single_arith = r#"
fn f(a: .[u8]) -> u8 {
    fix s1: u8 = sum[=> a * 2]
    return s1
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(unhandled_single_arith.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
    assert_eq!(
        warnings.len(),
        1,
        "expected exactly 1 arithmetic warning for sum[=> a * 2], got: {warnings:?}"
    );
    assert_eq!(warnings[0].rule(), "diagnostic.arithmetic");

    // 段階3指摘2: 配列の列挙・反復初期化の要素と長さの算術も [diagnostic.arithmetic] の対象になる
    let array_init_arith = r#"
fn f(k: i64) -> i64 {
    fix p = new #[k * 2, 3]
    fix q = new #[k * 2; 2]
    return (p.[0] or 0) + (q.[0] or 0) or 0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(array_init_arith.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
    let lines: Vec<usize> = warnings
        .iter()
        .filter(|w| w.rule() == "diagnostic.arithmetic")
        .map(|w| w.line)
        .collect();
    assert_eq!(
        lines,
        vec![3, 4],
        "expected arithmetic warnings on lines 3 and 4, got: {warnings:?}"
    );

    // 段階4指摘1: min/max の代替値の中の算術も [diagnostic.arithmetic] の対象になる
    let reduction_fallback_arith = r#"
fn f(a: .[i64], k: i64) -> i64 {
    fix m = max[=> a] or k + 1
    return m
}
fn main() -> u8 { return 0 }
"#;
    let warnings = suz::check_source(
        reduction_fallback_arith.as_bytes(),
        suz::ArithmeticMode::Warn,
    )
    .unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.rule() == "diagnostic.arithmetic" && w.line == 3),
        "expected arithmetic warning on line 3 for max fallback k + 1, got: {warnings:?}"
    );

    // 段階4指摘2: 配列の添字・切り出しの代替値の中の算術も [diagnostic.arithmetic] の対象になる
    let array_fallback_arith = r#"
fn f(a: .[i64], k: i64) -> i64 {
    fix x = a.[0] or k + 1
    fix s = a.[0:1] or new #[k + 2]
    return (x + (s.[0] or 0)) or 0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(array_fallback_arith.as_bytes(), suz::ArithmeticMode::Warn).unwrap();
    let lines: Vec<usize> = warnings
        .iter()
        .filter(|w| w.rule() == "diagnostic.arithmetic")
        .map(|w| w.line)
        .collect();
    assert_eq!(
        lines,
        vec![3, 4],
        "expected arithmetic warnings on lines 3 and 4 for array fallbacks, got: {warnings:?}"
    );
}
