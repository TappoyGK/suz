//! 列挙型添字・値域制限型添字の配列を実行結果と生成C・拒否例で検査する。
use crate::test_util::compile_and_run_c23;

#[test]
fn enum_indexed_arrays_cover_init_access_lifetime_and_rejections() {
    // 1回評価・共有参照・フィールド更新・nil許容・定数配列の実行検証。
    let valid = r#"
enum Wave: u8 { Saw, Square, Triangle }
struct Boxed { value: i32 }
fn make_ref(calls: mut i32) -> mut Boxed {
    #calls = .calls + 1 or 0
    return new Boxed { value: 10 }
}
fn main() -> u8 {
    fix calls = new (0 as i32)
    fix refs: #[mut Boxed; Wave] = new #[make_ref(calls); Wave]
    if .calls != 1 { return 1 }
    refs.[Wave.Saw]#value = 42
    if refs.[Wave.Triangle].value != 42 { return 2 }

    fix items: #[Boxed; Wave] = new #[Boxed { value: 1 }; Wave]
    items.[Wave.Square]#value = 99
    if items.[Wave.Saw].value != 1 || items.[Wave.Square].value != 99 { return 3 }

    fix maybe: .[Boxed; Wave]? = items
    let present = maybe {
        if present.[Wave.Square].value != 99 { return 5 }
    } else {
        return 4
    }

    fix empty_ref: #[i32; Wave]? = nil
    let p = empty_ref {
        return 6
    } else {
        return 0
    }
}
"#;
    let output = compile_and_run_c23(valid, "enum-arrays.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // 各種拒否ケース。
    for (code, rule) in [
        // 整数添字・0..<len a 添字・別列挙型添字
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[1; Wave]\nfix v = a.[0] or 0\nreturn 0\n}",
            "array.enum-index",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[1; Wave]\nfor i in 0..<len a { fix v = a.[i] or 0 }\nreturn 0\n}",
            "array.enum-index",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix a = .[1; Wave]\nfix v = a.[Other.A]\nreturn 0\n}",
            "array.enum-index",
        ),
        // 異種キー・整数キー・キーなし初期化 (.[0; 2], .[])
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix a = .[Wave.Saw: 1, Other.B: 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[0: 1, 1: 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a: .[i32; Wave] = .[0; 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a: .[i32; Wave] = .[]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 要求型と異なる列挙型
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix a: .[i32; Wave] = .[0; Other]\nreturn 0\n}",
            "array.enum-init",
        ),
        // error 型や未定義型名・キー混在
        (
            "error Err { A, B }\nfn main() -> u8 {\nfix a: .[i32; Err] = .[0; Err]\nreturn 0\n}",
            "array.enum-dimension",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = new #[0; Wav]\nreturn 0\n}",
            "array.enum-dimension",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix a = .[[1, Wave.Saw: 2]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 寿命エスケープ拒否
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nvar out: #[i64; Wave]? = nil\narena {\nfix inner = new #[0; Wave]\nout = inner\n}\nreturn 0\n}",
            "arena.store",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn multidimensional_enum_indexed_arrays_cover_runtime_and_rejections() {
    let source = r#"
enum Wave: u8 { Sine, Saw }
enum Ch: u8 { Left, Right }
struct Frame { l: i32, r: i32 }

fix TOP_1D: .[i32; Ch] = .[5; Ch]
fix TOP_CH_3: .[i32; Ch, _] = .[0; Ch, 3]
fix TOP_3_CH: .[i32; _, Ch] = .[7; 3, Ch]
fix TOP_WAVE_CH: .[i32; Wave, Ch] = .[9; Wave, Ch]
fix TOP_INFER = .[4; Ch, 3]
fix TOP_SOA_1D: soa .[Frame; Ch] = soa .[Frame { l: 1, r: 2 }; Ch]
fix TOP_SOA_2D: soa .[Frame; Ch, _] = soa .[Frame { l: 3, r: 4 }; Ch, 3]

fn pick_wave(c: mut i32) -> Wave {
    #c = .c + 1 or 0
    return Wave.Saw
}

fn main() -> u8 {
    // トップレベルの定数反復初期化（1次元・多次元・型注釈省略・SoA）
    if len TOP_1D != 2 || TOP_1D.[Ch.Right] != 5 { return 11 }
    if len TOP_CH_3 != 2 || len TOP_CH_3.[Ch.Left] != 3 || TOP_CH_3.[Ch.Right].[2] != 0 { return 12 }
    if len TOP_3_CH != 3 || TOP_3_CH.[2].[Ch.Left] != 7 { return 13 }
    if len TOP_WAVE_CH != 2 || TOP_WAVE_CH.[Wave.Saw].[Ch.Right] != 9 { return 14 }
    if len TOP_INFER != 2 || len TOP_INFER.[Ch.Left] != 3 || TOP_INFER.[Ch.Left].[1] != 4 { return 15 }
    if len TOP_SOA_1D != 2 || TOP_SOA_1D.[Ch.Left].r != 2 { return 16 }
    if len TOP_SOA_2D != 2 || len TOP_SOA_2D.[Ch.Right] != 3 || TOP_SOA_2D.[Ch.Right].[2].l != 3 { return 17 }

    // 1次元配列の配列（.[...] は独立した定数配列の値式）
    fix jagged: #[.[i32]; Wave] = new #[
        Wave.Sine: .[1, 2, 3],
        Wave.Saw:  .[4],
    ]
    if len jagged.[Wave.Sine] != 3 || len jagged.[Wave.Saw] != 1 { return 1 }

    // 3次元混在（Wave, _, Ch）と反復・部分配列切り出し
    fix cube: #[i32; Wave, _, Ch] = new #[0; Wave, 2, Ch]
    cube.[Wave.Sine].[0]#[Ch.Left] = 11
    cube.[Wave.Saw].[1]#[Ch.Right] = 22
    fix saw_plane: #[i32; _, Ch] = cube.[Wave.Saw]
    fix sliced: #[i32; _, Ch] = saw_plane.[1:2] or return 2
    if sliced.[0].[Ch.Right] != 22 { return 3 }

    // 列挙型添字式の副作用は維持される
    fix calls = new (0 as i32)
    if cube.[pick_wave(calls)].[1].[Ch.Right] != 22 || .calls != 1 { return 4 }

    // 外側が0、内側が列挙型（len == 0、反復0回、範囲外はor）
    fix empty_outer = new #[0; 0, Ch]
    var outer_iters: len_t = 0
    for i, row in empty_outer {
        outer_iters = outer_iters + 1
    }
    if len empty_outer != 0 || outer_iters != 0 { return 6 }
    fix miss = empty_outer.[0].[Ch.Left] or 77
    if miss != 77 { return 7 }

    // 定数 SoA 多次元列挙配列
    fix csoa: soa .[Frame; Wave, Ch] = soa .[
        Wave.Saw:  [Ch.Right: Frame { l: 4, r: 40 }, Ch.Left: Frame { l: 3, r: 30 }],
        Wave.Sine: [Ch.Left: Frame { l: 1, r: 10 }, Ch.Right: Frame { l: 2, r: 20 }],
    ]
    fix rcol: .[i32; Wave, Ch] = csoa.r
    if rcol.[Wave.Sine].[Ch.Right] != 20 || rcol.[Wave.Saw].[Ch.Left] != 30 { return 8 }

    // 2変数反復（外側が整数長、内側が列挙型）
    var acc: i32 = 0
    for i, row in saw_plane {
        acc = acc + row.[Ch.Right]
    }
    if acc != 22 { return 10 }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "multi-enum-array.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 拒否ケース
    for (code, rule) in [
        // 内側の行の長さが不一致
        (
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\nfix a = new #[Wave.Sine: [1, 2], Wave.Saw: [1]]\nreturn 0\n}",
            "array.enumeration",
        ),
        // 内側の行にセミコロン
        (
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\nfix a = new #[Wave.Sine: [0; 2], Wave.Saw: [0; 2]]\nreturn 0\n}",
            "array.enumeration",
        ),
        // 同じ深さで異なる列挙型
        (
            "enum Wave: u8 { Sine, Saw }\nenum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[[Wave.Sine: 1, Wave.Saw: 2], [Ch.Left: 3, Ch.Right: 4]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 内側の行で列挙子が欠落（長さが違っても欠落として array.enum-init）
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[[Ch.Left: 1, Ch.Right: 2], [Ch.Left: 3]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 全行で同じ列挙子が欠落
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[[Ch.Left: 1], [Ch.Left: 2]]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 同じ角括弧内でキー付きとキーなしを混在
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[Ch.Left: 1, 2]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 要求型と次元順が異なる
        (
            "enum Wave: u8 { Sine, Saw }\nfn main() -> u8 {\nfix a: #[i32; Wave, _] = new #[0; 2, Wave]\nreturn 0\n}",
            "array.enum-init",
        ),
        // 内側の列挙型次元に整数添字
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a = new #[0; 2, Ch]\nfix x = a.[0].[0]\nreturn 0\n}",
            "array.enum-index",
        ),
        // nil 許容の列挙型多次元配列に直接 len
        (
            "enum Ch: u8 { Left, Right }\nfn main() -> u8 {\nfix a: #[i32; Ch, _]? = nil\nfix n = len a\nreturn 0\n}",
            "len.targets",
        ),
        // 保証のない整数次元を含む len buf.[i] は or を要求する
        (
            "enum Ch: u8 { Left, Right }\nfn f(buf: .[i32; _, Ch], i: len_t) -> len_t {\nreturn len buf.[i]\n}\nfn main() -> u8 { return 0 }",
            "array.access-handler",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn range_indexed_array_semantics_and_edge_cases() {
    let source = r#"
range Solo: u8 = 5..=5
range Month: u8 = 1..<13
range Step: i8 = -1..=1
range HighU64: u64 = 18446744073709551614..<18446744073709551616
range LowI64: i64 = -9223372036854775808..=-9223372036854775807

fix DAYS: .[u8; Month] = .[31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
fix PLAIN: .[i32] = .[100, 200, 300]

fn bump(c: mut i32, v: i32) -> i32 {
    #c = .c + 1 or 0
    return v
}

fn make_days(c: mut i32) -> .[u8; Month] {
    #c = .c + 10 or 0
    return DAYS
}

fn write_next_or_first(a: #[i32; Month], m: Month, c: mut i32) -> void {
    a#[m + 1 or 1] = bump(c, 99)
}

fn runtime_read_plain(m: Month) -> i32 {
    return PLAIN.[m] or -1
}

fn main() -> u8 {
    // 1要素の値域制限型
    fix solo: #[i32; Solo] = new #[42]
    if len solo != 1 || solo.[5] != 42 { return 1 }
    solo#[5] = 99
    if solo.[5] != 99 { return 2 }

    // len の対象式評価・副作用の維持
    fix c = new (0 as i32)
    if len make_days(c) != 12 || .c != 10 { return 3 }

    // 添字位置の算術式 + or 代替値（配列アクセス自体は境界検査不要）
    fix table: #[i32; Month] = new #[0; Month]
    write_next_or_first(table, 12, c)
    if .c != 11 || table.[1] != 99 { return 4 }
    write_next_or_first(table, 11, c)
    if .c != 12 || table.[12] != 99 { return 5 }

    // 長さ次元配列を値域制限型の値で添字するときは 0 始まり（下限を引かない）
    fix m1: Month = 1
    if (PLAIN.[m1] or -1) != 200 || runtime_read_plain(m1) != 200 { return 6 }

    // 負の下限の for/rev で負の値がそのまま保たれる（非負扱いされない）
    fix step_vals: .[i32; Step] = .[10, 20, 30]
    var neg_seen: i32 = 0
    for s, v in step_vals {
        if s < 0 {
            neg_seen = v
        }
    }
    if neg_seen != 10 { return 7 }

    // 浮動小数点 sum の 8 レーン割り当ては走査順の 0 始まり（Month=1 がレーン 0）
    fix f_range: .[f32; Month] = .[
        1.0e7, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0,
        1.0, 0.25, 0.5, 0.75,
    ]
    fix f_plain: .[f32] = .[
        1.0e7, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0,
        1.0, 0.25, 0.5, 0.75,
    ]
    fix s_range: f32 = sum[m: Month => f_range.[m]]
    fix s_plain: f32 = sum[i: 12 => f_plain.[i]]
    if s_range != s_plain { return 8 }

    // u64::MAX / i64::MIN 付近の実行時添字・一括初期化・for
    fix hi: #[i32; HighU64] = new #[k: HighU64 => k - 18446744073709551614]
    if hi.[18446744073709551614] != 0 || hi.[18446744073709551615] != 1 { return 9 }
    var hi_sum: i32 = 0
    for k, v in hi {
        if k == 18446744073709551615 {
            hi_sum = hi_sum + v + 10 or return 10
        }
    }
    if hi_sum != 11 { return 11 }

    fix lo = new #[k: LowI64 => ifexpr k == -9223372036854775808 { 1 as i32 } else { 2 as i32 }]
    if lo.[-9223372036854775808] != 1 || lo.[-9223372036854775807] != 2 { return 12 }
    var lo_rev: i32 = 0
    rev k, v in lo {
        lo_rev = lo_rev * 10 + v or return 13
    }
    if lo_rev != 21 { return 14 }

    return 0
}
"#;
    let output = compile_and_run_c23(source, "range_indexed_semantics.suz");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn range_indexed_array_rejections() {
    let cases: &[(&str, &str)] = &[
        // 1. 要素数が len_t 上限超（型注釈）
        (
            "range Huge: u64 = 0..=18446744073709551615\nfn f(a: .[u8; Huge]) -> void {}\nfn main() -> u8 { return 0 }\n",
            "array.layout",
        ),
        // 2. 他次元が長さ 0 でも len_t 上限超は拒否
        (
            "range Huge: i64 = -2147483648..=2147483647\nfn main() -> u8 {\n    fix a = new #[0 as u8; 0, Huge]\n    return 0\n}\n",
            "array.layout",
        ),
        // 3. 一括配列生成の軸指定でも len_t 上限超は拒否
        (
            "range Huge: u64 = 0..=2147483648\nfn main() -> u8 {\n    fix a = new #[r: Huge => 0 as u8]\n    return 0\n}\n",
            "array.layout",
        ),
        // 4. 反復初期化で整数長は拒否
        (
            "range Month: u8 = 1..=12\nfn main() -> u8 {\n    fix a: .[u8; Month] = .[0; 12]\n    return 0\n}\n",
            "array.enum-init",
        ),
        // 5. 位置列挙の要素数不一致
        (
            "range Month: u8 = 1..=12\nfn main() -> u8 {\n    fix a: .[u8; Month] = .[1, 2, 3]\n    return 0\n}\n",
            "array.enum-init",
        ),
        // 6. 整数キー付き構文は拒否
        (
            "range Step: i8 = -1..=1\nfn main() -> u8 {\n    fix a: .[i32; Step] = .[0: 1, 1: 2, 2: 3]\n    return 0\n}\n",
            "array.enum-init",
        ),
        // 7. 既存の長さ次元配列参照から値域制限型添字配列への暗黙変換は拒否
        (
            "range Step: i8 = -1..=1\nfn main() -> u8 {\n    fix p: .[i32] = .[1, 2, 3]\n    fix r: .[i32; Step] = p\n    return 0\n}\n",
            "type.expected",
        ),
        // 8. 通常整数による添字は拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: .[u8; Month], i: u8) -> u8 { return a.[i] }\nfn main() -> u8 { return 0 }\n",
            "type.expected",
        ),
        // 9. 範囲外リテラル添字は拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: .[u8; Month]) -> u8 { return a.[0] }\nfn main() -> u8 { return 0 }\n",
            "lit.range",
        ),
        // 10. スライス a.[:] は拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: .[u8; Month]) -> .[u8; Month] { return a.[:] }\nfn main() -> u8 { return 0 }\n",
            "array.enum-index",
        ),
        // 11. 一括切り出し書き込みは拒否
        (
            "range Month: u8 = 1..=12\nfn f(a: #[u8; Month]) -> void { a#[0:2] = 0 }\nfn main() -> u8 { return 0 }\n",
            "array.enum-index",
        ),
        // 12. 別の値域制限型同士の一括演算混在は拒否
        (
            "range StepA: i8 = -1..=1\nrange StepB: i8 = -1..=1\nfn f(a: #[i32; StepA], b: .[i32; StepB]) -> void { a#[] = b }\nfn main() -> u8 { return 0 }\n",
            "array.bulk",
        ),
    ];

    for (idx, (src, expected_rule)) in cases.iter().enumerate() {
        let err = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Default).unwrap_err();
        assert_eq!(
            err.rule(),
            *expected_rule,
            "case #{idx} expected [{expected_rule}], got: {err:?}"
        );
    }

    // 要素数上限超の診断位置は宣言ではなく「添字の型として書いた寸法の位置」を指す
    let dim_loc_cases: &[(&str, usize, usize)] = &[
        (
            "range Rr: i64 = -9223372036854775808..=9223372036854775807\nfn main() -> u8 {\n    fix a: #[u8; Rr]? = nil\n    return 0\n}\n",
            3,
            18,
        ),
        (
            "range Huge: u64 = 0..=18446744073709551615\nfn f(a: .[u8; Huge]) -> void {}\nfn main() -> u8 { return 0 }\n",
            2,
            15,
        ),
        (
            "range Huge: u64 = 0..=18446744073709551615\nfix A: .[u8; Huge]? = nil\nfn main() -> u8 { return 0 }\n",
            2,
            14,
        ),
    ];
    for (idx, (src, line, col)) in dim_loc_cases.iter().enumerate() {
        let err = suz::check_source(src.as_bytes(), suz::ArithmeticMode::Default).unwrap_err();
        assert_eq!(err.rule(), "array.layout", "dim_loc #{idx}: {err:?}");
        assert_eq!(
            (err.line, err.column),
            (*line, *col),
            "dim_loc #{idx} expected {line}:{col}, got {}:{} ({err:?})",
            err.line,
            err.column
        );
    }

    // 一括書き込みで別の値域制限型を混ぜた診断文は index-typed を使う
    let mix_err = suz::check_source(
        b"range Ma: u8 = 1..=3\nrange Mb: u8 = 1..=3\nfn main() -> u8 {\n    fix a = new #[0; Ma]\n    fix b = new #[0; Mb]\n    a#[] = b\n    return 0\n}\n",
        suz::ArithmeticMode::Default,
    )
    .unwrap_err();
    assert_eq!(mix_err.rule(), "array.bulk");
    assert!(
        mix_err.message().contains("index-typed") && !mix_err.message().contains("enum-indexed"),
        "expected index-typed in message, got: {}",
        mix_err.message()
    );

    // 13. 不要な or に対する [array.redundant-handler] 警告
    let redundant_or = r#"
range Month: u8 = 1..=12
fn f(a: .[u8; Month], m: Month) -> u8 {
    return a.[m] or 0
}
fn main() -> u8 { return 0 }
"#;
    let warnings =
        suz::check_source(redundant_or.as_bytes(), suz::ArithmeticMode::Default).unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.rule() == "array.redundant-handler"),
        "expected [array.redundant-handler], got: {warnings:?}"
    );
}

#[test]
fn range_indexed_array_generated_c_omits_lengths_and_bounds_checks() {
    let source = r#"
range Month: u8 = 1..=12
range LowI64: i64 = -9223372036854775808..=-9223372036854775807

fn read_month(a: .[i32; Month], m: Month) -> i32 {
    return a.[m]
}

fn read_low(a: .[i32; LowI64], k: LowI64) -> i32 {
    return a.[k]
}

fn read_mixed(a: .[i32; _, Month], i: len_t, m: Month) -> i32 {
    return a.[i].[m] or 0
}

fn main() -> u8 {
    fix m = new #[0 as i32; Month]
    fix l = new #[0 as i32; LowI64]
    fix x = new #[0 as i32; 2, Month]
    fix r = read_month(m, 1) + read_low(l, -9223372036854775808) + read_mixed(x, 0, 12) or 0
    if r != 0 { return 1 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).unwrap();
    // 値域制限型のみの配列記述子に lengths フィールドを持たせない
    assert!(
        c.contains("typedef struct { const void *data; } suz_readonly_array_"),
        "expected range-only array descriptor without lengths field in:\n{c}"
    );
    // 長さ次元 + 値域制限型次元の記述子は lengths[1] のみ
    assert!(
        c.contains("int32_t lengths[1];"),
        "expected mixed [_, Month] array descriptor with lengths[1] in:\n{c}"
    );
    // 非ゼロ下限のオフセットは符号なし64ビット減算で正確に計算する
    assert!(
        c.contains("UINT64_C(1)"),
        "expected exact unsigned offset subtraction for Month in:\n{c}"
    );
    assert!(
        c.contains("UINT64_C(9223372036854775808)"),
        "expected exact unsigned offset subtraction for LowI64 (INT64_MIN) in:\n{c}"
    );
}
