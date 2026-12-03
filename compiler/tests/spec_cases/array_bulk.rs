//! 配列の一括書き込み（1次元・マスク付き・多次元軸束縛）を実行結果と生成C・拒否例で検査する。
use crate::test_util::compile_and_run_c23;

#[test]
fn bulk_write_step1_covers_ops_aliases_evaluation_order_and_restrict() {
    let source = r#"
fn scale(log_count: mut i64) -> f32 {
    #log_count = .log_count + 1
    return 0.5
}

fn fallback(calls: mut i64) -> i64 {
    #calls = .calls + 1
    return -1
}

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

    // スカラーは長さ0でも1回だけ評価される
    fix calls = new 0
    fix empty: #[f32] = new #[0.0; 0]
    empty#[] = scale(calls)
    if .calls != 1 { return 2 }

    // 要素ごとの or 代替値は失敗した要素でのみ評価される
    fix fb_calls = new 0
    fix num = new #[10, 20, 30]
    fix den = new #[2, 0, 5]
    fix quo = new #[0; 3]
    quo#[] = num / den or fallback(fb_calls)
    if quo.[0] != 5 || quo.[1] != -1 || quo.[2] != 6 || .fb_calls != 1 { return 3 }

    // ラップ演算・飽和演算・as%・as|
    fix u = new #[250 as u8, 10 as u8]
    fix v = new #[20 as u8, 30 as u8]
    fix w = new #[0 as u8; 2]
    w#[] = u +% v
    if w.[0] != 14 || w.[1] != 40 { return 4 }
    w#[] = u +| v
    if w.[0] != 255 || w.[1] != 40 { return 5 }

    // 完全一致とずれた重なり
    fix same = new #[1, 2, 3, 4]
    same#[] = same * 3
    if same.[0] != 3 || same.[1] != 6 || same.[2] != 9 || same.[3] != 12 { return 6 }
    fix shift = new #[1, 2, 3, 4]
    shift#[1:4] = shift.[0:3]
    if shift.[0] != 1 || shift.[1] != 1 || shift.[2] != 1 || shift.[3] != 1 { return 7 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).expect("STEP 1 bulk write compiles");
    // 非重複分岐では restrict を使用し、完全一致分岐では独立 restrict ポインタを作らない
    assert!(
        c.contains("*restrict suz_bulk_dst_"),
        "missing restrict dst:\n{c}"
    );
    assert!(
        c.contains("*restrict suz_bulk_in_"),
        "missing restrict in:\n{c}"
    );
    // 共通寸法名 n を持つ mix では長さ不一致パニックを生成しない
    let mix_only = r#"
fn mix(out: #[f32; n], a: .[f32; n], b: .[f32; n]) -> void {
    out#[] = a * 0.5 + b
}
fn main() -> u8 {
    fix out: #[f32] = new #[0.0; 4]
    fix a: .[f32] = .[1.0, 2.0, 3.0, 4.0]
    fix b: .[f32] = .[1.0, 1.0, 1.0, 1.0]
    mix(out, a, b)
    return 0
}
"#;
    let mix_c = suz::compile(mix_only.as_bytes()).expect("mix_only compiles");
    assert!(
        !mix_c.contains("array bulk length mismatch"),
        "expected static length proof in mix:\n{mix_c}"
    );
    let output = compile_and_run_c23(source, "bulk_write_step1.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 拒否ケース
    for (code, rule) in [
        (
            "fn main() -> u8 {\nfix out = new #[0 as u8; 2]\nfix src = new #[1, 2]\nout#[] = src as u8\nreturn 0\n}",
            "expr.cast-handler",
        ),
        (
            "fn main() -> u8 {\nfix out = new #[0; 2]\nfix a = new #[1, 2]\nfix b = new #[1, 0]\nout#[] = a / b or return 1\nreturn 0\n}",
            "array.bulk-handler",
        ),
        (
            "fn main() -> u8 {\nfix out: .[i32] = .[1, 2]\nout#[] = 0\nreturn 0\n}",
            "array.readonly",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn bulk_write_step2_covers_masks_and_masked_compound_assignments() {
    let source = r#"
fn fallback(calls: mut i64) -> i64 {
    #calls = .calls + 1
    return -1
}

fn main() -> u8 {
    fix a = new #[10, 20, 30, 40]
    fix b = new #[2, 0, 5, 0]
    fix out = new #[99, 99, 99, 99]
    out#[b != 0] = a / b
    if out.[0] != 5 || out.[1] != 99 || out.[2] != 6 || out.[3] != 99 { return 1 }

    // マスク付き複合代入：偽の位置は読み書きせず、0除算も起きない
    fix m = new #[1, 0, 1]
    fix div = new #[2, 0, 5]
    fix acc = new #[10, 20, 30]
    acc#[m != 0] /= div
    if acc.[0] != 5 || acc.[1] != 20 || acc.[2] != 6 { return 2 }

    // 偽の位置では or 代替値を評価しない
    fix calls = new 0
    fix out2 = new #[0, 0, 0]
    out2#[m != 0] = acc / div or fallback(calls)
    if out2.[0] != 2 || out2.[1] != 0 || out2.[2] != 1 || .calls != 0 { return 3 }

    // | と ^ のマスク組み合わせ
    fix p = new #[1, 2, 3, 4]
    fix dst = new #[0, 0, 0, 0]
    dst#[(p == 1) | (p == 4)] = 10
    dst#[(p <= 2) ^ (p >= 2)] += 5
    if dst.[0] != 15 || dst.[1] != 0 || dst.[2] != 5 || dst.[3] != 15 { return 4 }
    return 0
}
"#;
    let output = compile_and_run_c23(source, "bulk_write_step2.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn bulk_write_step3_covers_operator_methods_and_enum_arrays() {
    let enum_source = r#"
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
"#;
    let c = suz::compile(enum_source.as_bytes()).expect("enum bulk write compiles");
    // 同じ列挙型の配列同士では実行時の長さ検査を生成しない
    assert!(
        !c.contains("array bulk length mismatch"),
        "expected no runtime length check for enum-indexed bulk write:\n{c}"
    );
    let output = compile_and_run_c23(enum_source, "bulk_write_step3_enum.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // 混在・切り出し・未定義演算子メソッドの拒否
    for (code, rule) in [
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix out: #[f32; Wave] = new #[0.0; Wave]\nfix xs: .[f32] = .[1.0, 2.0]\nout#[] = xs\nreturn 0\n}",
            "array.bulk",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix out: #[f32] = new #[0.0; 2]\nfix w: .[f32; Wave] = .[Wave.Saw: 1.0, Wave.Square: 2.0]\nout#[] = w\nreturn 0\n}",
            "array.bulk",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nenum Other: u8 { A, B }\nfn main() -> u8 {\nfix out: #[f32; Wave] = new #[0.0; Wave]\nfix o: .[f32; Other] = .[Other.A: 1.0, Other.B: 2.0]\nout#[] = o\nreturn 0\n}",
            "array.bulk",
        ),
        (
            "enum Wave: u8 { Saw, Square }\nfn main() -> u8 {\nfix out: #[f32; Wave] = new #[0.0; Wave]\nout#[0:1] = 1.0\nreturn 0\n}",
            "array.enum-index",
        ),
        (
            "struct Plain { v: i32 }\nfn main() -> u8 {\nfix a = new #[Plain { v: 1 }; 2]\nfix b = new #[Plain { v: 2 }; 2]\nfix out = new #[Plain { v: 0 }; 2]\nout#[] = a + b\nreturn 0\n}",
            "operator.overload",
        ),
    ] {
        let err = suz::compile(code.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{code}\n{err}");
    }
}

#[test]
fn bulk_write_review_fixes_cover_or_literals_and_partial_same_restrict() {
    // 指摘4: or付きリテラル式と飽和演算の組み合わせ
    // 指摘9: out#[] = out * 0.5 + b で out を書き込み先ポインタへ統合し b に restrict を付ける
    let source = r#"
fn apply(out: #[i32; n], c: .[i32; n]) -> void {
    out#[] = (3 * 5 or 1) +| c
    out#[] = c +| (3 * 2147483647 or 1)
}

fn mix_inplace(out: #[f32; n], b: .[f32; n]) -> void {
    out#[] = out * 0.5 + b
}

fn main() -> u8 {
    fix out: #[i32] = new #[0; 2]
    fix c: .[i32] = .[10, 20]
    apply(out, c)
    if out.[0] != 11 || out.[1] != 21 { return 1 }

    fix buf: #[f32] = new #[2.0, 4.0]
    fix add: .[f32] = .[1.0, 3.0]
    mix_inplace(buf, add)
    if buf.[0] != 2.0 || buf.[1] != 5.0 { return 2 }
    return 0
}
"#;
    let c = suz::compile(source.as_bytes()).expect("review fix cases compile");
    // mix_inplace では out を書き込み先ポインタに統合し、b だけ restrict 入力にする（else if の第3分岐は出ない）
    assert!(
        c.contains("*restrict suz_bulk_dst_"),
        "missing restrict dst:\n{c}"
    );
    assert!(
        c.contains("*restrict suz_bulk_in_"),
        "missing restrict in:\n{c}"
    );
    assert!(!c.contains("else if ("), "unexpected 3rd branch:\n{c}");
    let output = compile_and_run_c23(source, "bulk_write_review_fixes.suz");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn bulk_write_round2_fixes_omit_restrict_with_operator_methods_and_dedup_inputs() {
    // 指摘1: 演算子メソッドを含む一括書き込みでは書き込み先にも restrict を付けない（C23 §6.7.3.1）
    let method_alias = r#"
struct Cell { v: i64, all: #[Cell]? }
fn Cell.+(k: i64) -> Cell {
    let a = self.all {
        if len a == 2 {
            a#[1] = Cell { v: 100, all: nil }
        }
    }
    return Cell { v: self.v + k, all: nil }
}
fn main() -> u8 {
    fix cells = new #[Cell { v: 1, all: nil }, Cell { v: 2, all: nil }]
    cells.[0]#all = cells
    cells#[] = cells + 1
    if cells.[0].v != 2 || cells.[1].v != 101 { return 1 }
    return 0
}
"#;
    let c_method = suz::compile(method_alias.as_bytes()).expect("Cell.+ bulk write compiles");
    assert!(
        !c_method.contains("*restrict suz_bulk_dst_"),
        "operator method bulk write must not put restrict on dst:\n{c_method}"
    );
    let out_method = compile_and_run_c23(method_alias, "bulk_write_round2_method.suz");
    assert_eq!(
        out_method.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out_method.stderr)
    );

    // 指摘8: 同じ不変ローカル入力の重複排除（a, b を2回ずつ使っても raw ポインタは2本だけ）
    let dedup_source = r#"
fn calc(out: #[f32; n], a: .[f32; n], b: .[f32; n]) -> void {
    out#[] = a * b + a - b * 0.5 + out
}
fn main() -> u8 {
    fix out: #[f32] = new #[1.0, 2.0]
    fix a: .[f32] = .[2.0, 3.0]
    fix b: .[f32] = .[4.0, 6.0]
    calc(out, a, b)
    if out.[0] != 9.0 || out.[1] != 20.0 { return 1 }
    return 0
}
"#;
    let c_dedup = suz::compile(dedup_source.as_bytes()).expect("dedup bulk write compiles");
    let raw_in_decls = c_dedup.matches("*const suz_bulk_in_raw_").count();
    assert_eq!(
        raw_in_decls, 2,
        "expected deduplicated raw input pointers (2), got {raw_in_decls}:\n{c_dedup}"
    );
    let out_dedup = compile_and_run_c23(dedup_source, "bulk_write_round2_dedup.suz");
    assert_eq!(
        out_dedup.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out_dedup.stderr)
    );
}

#[test]
fn masked_bulk_write_uses_branchless_select_only_for_pure_infallible_forms() {
    // 失敗も副作用もないスカラー要素の形（f32・f64・i32ラップ・飽和・ビット演算・失敗しないas・SoA列）は
    // 最適化ビルド向け（__OPTIMIZE__）に条件分岐のない選択書き込みを、-O0向けに条件付き書き込みを出力する。
    let pure_source = r#"
struct Vec2 { x: f32, y: f32 }
struct Particle { pos: Vec2, vel: Vec2, life: f32 }

fn step_f32(d: #[f32; n], v: .[f32; n], life: .[f32; n], dt: f32) -> void {
    d#[life > 0.0] += v * dt
}

fn step_f64(d: #[f64; n], v: .[f64; n], life: .[f64; n], dt: f64) -> void {
    d#[life > 0.0] += v * dt
}

fn step_i32_wrap(d: #[i32; n], v: .[i32; n], k: .[i32; n]) -> void {
    d#[k > 0] = d +% v
}

fn step_i32_sat_and_cast(out: #[f64; n], a: .[i32; n], b: .[i32; n], k: .[i32; n]) -> void {
    out#[k > 0] = ((a +| b) & 255) as f64
}

fn step_soa(particles: soa #[Particle; n], dt: f32) -> void {
    particles.pos.x#[particles.life > 0.0] += particles.vel.x * dt
}

fn main() -> u8 {
    fix d32: #[f32] = new #[1.0, 2.0, 3.0, 4.0]
    fix v32: .[f32] = .[10.0, 20.0, 30.0, 40.0]
    fix l32: .[f32] = .[1.0, 0.0, 1.0, -1.0]
    step_f32(d32, v32, l32, 0.5)
    if d32.[0] != 6.0 || d32.[1] != 2.0 || d32.[2] != 18.0 || d32.[3] != 4.0 { return 1 }

    fix d64: #[f64] = new #[1.0, 2.0, 3.0, 4.0]
    fix v64: .[f64] = .[10.0, 20.0, 30.0, 40.0]
    fix l64: .[f64] = .[1.0, 0.0, 1.0, -1.0]
    step_f64(d64, v64, l64, 0.5)
    if d64.[0] != 6.0 || d64.[1] != 2.0 || d64.[2] != 18.0 || d64.[3] != 4.0 { return 2 }

    fix di: #[i32] = new #[2147483647, 2, 3, 4]
    fix vi: .[i32] = .[1, 20, 30, 40]
    fix ki: .[i32] = .[1, 0, 2, -1]
    step_i32_wrap(di, vi, ki)
    if di.[0] != -2147483648 || di.[1] != 2 || di.[2] != 33 || di.[3] != 4 { return 3 }

    fix out64: #[f64] = new #[99.0, 99.0, 99.0, 99.0]
    step_i32_sat_and_cast(out64, di, vi, ki)
    if out64.[0] != 1.0 || out64.[1] != 99.0 || out64.[2] != 63.0 || out64.[3] != 99.0 { return 4 }

    fix ps: soa #[Particle] = new soa #[
        Particle { pos: Vec2 { x: 1.0, y: 0.0 }, vel: Vec2 { x: 2.0, y: 0.0 }, life: 1.0 },
        Particle { pos: Vec2 { x: 5.0, y: 0.0 }, vel: Vec2 { x: 4.0, y: 0.0 }, life: 0.0 },
    ]
    step_soa(ps, 0.5)
    if ps.pos.x.[0] != 2.0 || ps.pos.x.[1] != 5.0 { return 5 }

    // 重なりのある切り出し経路でも、偽の位置に現在値を書き戻すため後続の読み取りは変わらない。
    fix aliased: #[f32] = new #[10.0, 20.0, 30.0, 40.0]
    fix mask: .[f32] = .[1.0, 0.0, 1.0]
    fix dst = aliased.[1:4]
    fix src = aliased.[0:3]
    dst#[mask > 0.0] = src
    if aliased.[0] != 10.0 || aliased.[1] != 10.0 || aliased.[2] != 30.0 || aliased.[3] != 30.0 { return 6 }

    // 偽の位置に幅以上のシフト量・0除算/剰余・NaNからのas|があっても未定義動作や値の破壊が起きない。
    fix sh_out: #[i32] = new #[10, 20]
    fix sh_a: .[i32] = .[1, 3]
    fix sh_b: .[i32] = .[40, 2]
    fix sh_m: .[i32] = .[0, 1]
    sh_out#[sh_m > 0] = sh_a <<% sh_b
    if sh_out.[0] != 10 || sh_out.[1] != 12 { return 7 }

    fix f_out: #[f64] = new #[-0.0, 0.0 / 0.0, 5.0]
    fix f_num: .[f64] = .[1.0, 2.0, 6.0]
    fix f_den: .[f64] = .[0.0, 0.0, 2.0]
    fix f_m: .[i32] = .[0, 0, 1]
    f_out#[f_m > 0] = (f_num / f_den) + (f_num % f_den)
    if (1.0 / f_out.[0]) >= 0.0 || f_out.[1] == f_out.[1] || f_out.[2] != 3.0 { return 8 }

    fix sat_out: #[i32] = new #[42, 42]
    fix sat_in: .[f64] = .[0.0 / 0.0, 12.0]
    sat_out#[sh_m > 0] = sat_in as| i32
    if sat_out.[0] != 42 || sat_out.[1] != 12 { return 9 }

    // マスクが書き込み先を読む形とマスク論理演算の組み合わせ。
    fix self_d: #[f32] = new #[-1.0, 2.0, 10.0]
    self_d#[(self_d > 0.0) & ~(self_d > 5.0)] += 1.0
    if self_d.[0] != -1.0 || self_d.[1] != 3.0 || self_d.[2] != 10.0 { return 10 }

    return 0
}
"#;
    fn extract_loop_body(loop_tail: &str) -> &str {
        let Some(open) = loop_tail.find('{') else {
            return "";
        };
        let mut depth = 0usize;
        for (offset, ch) in loop_tail[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &loop_tail[open + 1..open + offset];
                    }
                }
                _ => {}
            }
        }
        &loop_tail[open + 1..]
    }
    let pure_c = suz::compile(pure_source.as_bytes()).expect("pure masked bulk writes compile");
    let loop_count = pure_c.matches("for (size_t suz_bulk_i_").count();
    assert!(
        loop_count > 0,
        "expected bulk loops in generated C:\n{pure_c}"
    );
    // すべてのマスク付き一括書き込みループで、__OPTIMIZE__側は分岐なし三項選択で書き込み、
    // #else側は条件付き書き込みになることを、一時変数名や字下げ・空白に頼らず構造で確認する。
    for block in pure_c.split("for (size_t suz_bulk_i_").skip(1) {
        let body = extract_loop_body(block);
        let Some(opt_rest) = body.split("#if defined(__OPTIMIZE__)").nth(1) else {
            panic!("expected #if defined(__OPTIMIZE__) branch in pure masked bulk loop:\n{body}");
        };
        let Some((opt_body, after_else)) = opt_rest.split_once("#else") else {
            panic!("expected #else branch in pure masked bulk loop:\n{body}");
        };
        let Some((unopt_body, _)) = after_else.split_once("#endif") else {
            panic!("expected #endif in pure masked bulk loop:\n{body}");
        };
        assert!(
            !opt_body.contains("if ("),
            "optimized masked bulk loop must not contain conditional store:\n{opt_body}"
        );
        assert!(
            opt_body.contains('?') && opt_body.contains("] ="),
            "optimized masked bulk loop must assign via ternary select:\n{opt_body}"
        );
        assert!(
            unopt_body.contains("if (") && unopt_body.contains("] ="),
            "unoptimized masked bulk loop must keep conditional store:\n{unopt_body}"
        );
    }
    let pure_out = compile_and_run_c23(pure_source, "masked_bulk_branchless_pure.suz");
    assert_eq!(
        pure_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&pure_out.stderr)
    );

    // 失敗しうる演算・or・失敗しうるas・演算子メソッド・失敗しうるマスク・非スカラー要素（構造体）は
    // 常に条件付き書き込み（if の中での書き込み）を維持する。
    for (name, source) in [
        (
            "checked_add",
            r#"
fn main() -> u8 {
    fix d: #[i32] = new #[2147483647, 1]
    fix v: .[i32] = .[1, 2]
    fix m: .[i32] = .[0, 1]
    d#[m > 0] = d + v
    if d.[0] != 2147483647 || d.[1] != 3 { return 1 }
    return 0
}
"#,
        ),
        (
            "int_div",
            r#"
fn main() -> u8 {
    fix out: #[i32] = new #[9, 9]
    fix a: .[i32] = .[10, 20]
    fix b: .[i32] = .[0, 4]
    out#[b != 0] = a / b
    if out.[0] != 9 || out.[1] != 5 { return 1 }
    return 0
}
"#,
        ),
        (
            "fallible_cast_or",
            r#"
fn bump(c: mut i64) -> i32 {
    #c = .c + 1
    return -1
}
fn main() -> u8 {
    fix calls = new 0
    fix out: #[i32] = new #[7, 7]
    fix x: .[f64] = .[1.0e20, 3.0]
    fix m: .[i32] = .[0, 1]
    out#[m > 0] = x as i32 or bump(calls)
    if out.[0] != 7 || out.[1] != 3 || .calls != 0 { return 1 }
    return 0
}
"#,
        ),
        (
            "operator_method",
            r#"
struct Boxed { v: i32 }
fn Boxed.+(other: Boxed) -> Boxed {
    return Boxed { v: self.v + other.v }
}
fn main() -> u8 {
    fix a = new #[Boxed { v: 2147483647 }, Boxed { v: 1 }]
    fix b = new #[Boxed { v: 1 }, Boxed { v: 2 }]
    fix m: .[i32] = .[0, 1]
    a#[m > 0] = a + b
    if a.[0].v != 2147483647 || a.[1].v != 3 { return 1 }
    return 0
}
"#,
        ),
        (
            "fallible_mask",
            r#"
fn main() -> u8 {
    fix a: .[i32] = .[0, 5]
    fix b: .[i32] = .[0, 2]
    fix dst: #[i32] = new #[9, 9]
    dst#[0 < a < (10 / b)] = 1
    if dst.[0] != 9 || dst.[1] != 9 { return 1 }
    return 0
}
"#,
        ),
        (
            "struct_element",
            r#"
struct Pt { x: f32, y: f32 }
fn main() -> u8 {
    fix out = new #[Pt { x: 1.0, y: 2.0 }, Pt { x: 3.0, y: 4.0 }]
    fix src: .[Pt] = .[Pt { x: 10.0, y: 20.0 }, Pt { x: 30.0, y: 40.0 }]
    fix m: .[i32] = .[0, 1]
    out#[m > 0] = src
    if out.[0].x != 1.0 || out.[1].x != 30.0 || out.[1].y != 40.0 { return 1 }
    return 0
}
"#,
        ),
    ] {
        let c = suz::compile(source.as_bytes()).expect(name);
        let loops: Vec<&str> = c.split("for (size_t suz_bulk_i_").skip(1).collect();
        assert!(!loops.is_empty(), "{name}: expected bulk loop:\n{c}");
        for loop_tail in loops {
            let body = extract_loop_body(loop_tail);
            assert!(
                !body.contains("#if defined(__OPTIMIZE__)"),
                "{name} must not emit branchless __OPTIMIZE__ path:\n{body}"
            );
            let Some((_, inside_if)) = body.split_once("if (") else {
                panic!("{name} must keep conditional if store inside bulk loop:\n{body}");
            };
            assert!(
                inside_if.contains("] ="),
                "{name} must perform the element store inside if:\n{body}"
            );
        }
        let out = compile_and_run_c23(source, &format!("masked_bulk_conditional_{name}.suz"));
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name} stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn nd_array_bulk_write_covers_axes_eval_order_conditionals_empty_soa_and_restrict() {
    // 1. 準備評価の回数・要素ごとの呼び出し回数・条件付きアクセス・境界証明・空形状 O(N+1)・SoA 混在
    let runtime_source = r#"
enum Wave: u8 { Saw, Square }
struct Pt { x: i32, y: i32 }

fn pick_frame(frames: .[i64; _, _, _], calls: #[i32]) -> .[i64; _, _, _] {
    calls#[0] += 1
    return frames
}

fn pick_t(t: len_t, calls: #[i32]) -> len_t {
    calls#[1] += 1
    return t
}

fn scale(calls: #[i32]) -> i64 {
    calls#[2] += 1
    return 10
}

fn gain_of(w: Wave) -> i32 {
    return matchexpr w {
        Wave.Saw => 2
        Wave.Square => 5
    }
}

fn copy_with_proven_cond(out: #[i64; h, w], same: .[i64; h, w], small: .[i64; _, _]) -> void {
    // same は共通寸法名 (h, w) のため条件付きアクセスでも or 不要
    // small は異なる形状でも条件付きアクセスのため事前形状検査せず or で処理
    out#[y, x] = ifexpr y == 0 { same.[y, x] } else { small.[y, x] or -1 }
}

fn main() -> u8 {
    // 評価回数: 準備評価対象（配列参照・固定添字）は 1 回、要素式内の scale() は要素ごと（2*3 = 6 回）
    fix calls = new #[0 as i32; 3]
    fix frames: .[i64; _, _, _] = .[[[1, 2, 3], [4, 5, 6]], [[10, 20, 30], [40, 50, 60]]]
    fix out = new #[0; 2, 3]
    out#[y, x] = pick_frame(frames, calls).[pick_t(1, calls), y, x] + scale(calls) + (y + x) as i64
    if calls.[0] != 1 || calls.[1] != 1 || calls.[2] != 6 { return 1 }
    if out.[0].[0] != 20 || out.[0].[2] != 42 || out.[1].[0] != 51 || out.[1].[2] != 73 { return 2 }

    // 空形状 (1000000000, 0) でも O(N + 1) で即終了し、要素式内の scale() は 0 回、準備評価は 1 回
    fix empty_calls = new #[0 as i32; 3]
    fix huge_empty = new #[0; 1000000000, 0]
    fix huge_src = new #[0; 1000000000, 0]
    huge_empty#[y, x] = huge_src.[y, x] + scale(empty_calls)
    if empty_calls.[2] != 0 { return 3 }
    huge_empty#[] = huge_src

    // 条件付きアクセス（分岐の腕・短絡評価・or 代替値）と [array.bounds-proof]
    fix dst = new #[0; 2, 2]
    fix same: .[i64; _, _] = .[[10, 20], [30, 40]]
    fix small: .[i64; _, _] = .[[99]]
    copy_with_proven_cond(dst, same, small)
    if dst.[0].[0] != 10 || dst.[0].[1] != 20 || dst.[1].[0] != -1 || dst.[1].[1] != -1 { return 4 }

    // && / || の右辺は準備評価しない（small は (1, 1) で dst (2, 2) と形状不一致だがパニックしない）
    fix cond_out = new #[false; 2, 2]
    cond_out#[y, x] = (y == 0 && x == 0) && ((small.[y, x] or 0) == 99)
    if not cond_out.[0].[0] || cond_out.[0].[1] || cond_out.[1].[0] || cond_out.[1].[1] { return 5 }

    // 軸変数を関数引数へ渡す（列挙型次元）
    fix wbuf = new #[0 as i32; Wave, 2]
    wbuf#[w, i] = gain_of(w) + i as i32
    if wbuf.[Wave.Saw].[0] != 2 || wbuf.[Wave.Saw].[1] != 3 || wbuf.[Wave.Square].[0] != 5 || wbuf.[Wave.Square].[1] != 6 { return 6 }

    // SoA 多次元配列と通常多次元配列の混在（無添字 & 軸束縛転置）
    fix soa_in = new soa #[Pt { x: 0, y: 0 }; 2, 3]
    soa_in.[0]#[1] = Pt { x: 10, y: 20 }
    soa_in.[1]#[2] = Pt { x: 30, y: 40 }
    fix normal_tr = new #[Pt { x: 0, y: 0 }; 3, 2]
    normal_tr#[x, y] = soa_in.[y, x]
    if normal_tr.[1].[0].x != 10 || normal_tr.[1].[0].y != 20 || normal_tr.[2].[1].x != 30 || normal_tr.[2].[1].y != 40 { return 7 }
    fix soa_out = new soa #[Pt { x: 0, y: 0 }; 3, 2]
    soa_out#[] = normal_tr
    if soa_out.[1].[0].x != 10 || soa_out.[2].[1].y != 40 { return 8 }

    // 自己転置（[[1, 2], [3, 4]] -> [[1, 3], [3, 4]]）
    fix sq = new #[[1, 2], [3, 4]]
    sq#[x, y] = sq.[y, x]
    if sq.[0].[0] != 1 || sq.[0].[1] != 3 || sq.[1].[0] != 3 || sq.[1].[1] != 4 { return 9 }
    return 0
}
"#;
    let out = compile_and_run_c23(runtime_source, "nd_array_bulk_runtime.suz");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. [runtime.array-bulk]: 非重複時は restrict を使い、呼び出しや条件付き読み出しを含む場合は restrict を付けない
    let c_disjoint = suz::compile(
        br#"
fn tr(dst: #[f32; _, _], src: .[f32; _, _]) -> void {
    dst#[x, y] = src.[y, x]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        c_disjoint.contains("*restrict suz_bulk_dst_"),
        "expected restrict fast path for disjoint transpose:\n{c_disjoint}"
    );
    assert!(
        c_disjoint.contains("suz_bulk_dst_lo_"),
        "expected runtime disjointness check for transpose:\n{c_disjoint}"
    );

    let c_same_dst = suz::compile(
        br#"
fn k(out: #[f32; h, w], a: .[f32; h, w]) -> void {
    out#[y, x] = a.[y, x] * 0.5 + out.[y, x]
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        c_same_dst.contains("suz_bulk_dst_0[suz_bulk_out_i_0] =")
            && c_same_dst.contains("+ (suz_bulk_dst_0[suz_bulk_out_i_0])"),
        "expected same-order self read to reuse suz_bulk_out_i_0:\n{c_same_dst}"
    );

    let c_with_call = suz::compile(
        br#"
fn f(x: f32) -> f32 { return x }
fn tr(dst: #[f32; _, _], src: .[f32; _, _]) -> void {
    dst#[x, y] = f(src.[y, x])
}
fn main() -> u8 { return 0 }
"#,
    )
    .unwrap();
    assert!(
        !c_with_call.contains("*restrict"),
        "must omit restrict when element expression contains a call:\n{c_with_call}"
    );

    // 3. [arena.loop-allocation]: 軸束縛の本体内の確保に警告が出る
    let alloc_warnings = suz::check_source(
        br#"
struct Boxed { v: i64 }
fn main() -> u8 {
    fix out = new #[0 as i64; 2, 2]
    out#[y, x] = (new Boxed { v: (y + x) as i64 }).v
    return 0
}
"#,
        suz::ArithmeticMode::Default,
    )
    .unwrap();
    assert!(
        alloc_warnings
            .iter()
            .any(|w| w.rule() == "arena.loop-allocation"),
        "expected arena.loop-allocation warning, got: {alloc_warnings:?}"
    );

    // 4. 空形状の軸束縛でも形状不一致・固定添字範囲外はパニックする
    for (name, src, expected_substr) in [
        (
            "empty_axis_mismatch",
            r#"
fn main() -> u8 {
    fix out = new #[0; 0, 2]
    fix src = new #[0; 0, 3]
    out#[y, x] = src.[y, x]
    return 0
}
"#,
            "[rt.array-bounds]",
        ),
        (
            "empty_fixed_oob",
            r#"
fn main() -> u8 {
    fix out = new #[0; 0, 2]
    fix frames = new #[0; 1, 0, 2]
    fix t: len_t = 1
    out#[y, x] = frames.[t, y, x]
    return 0
}
"#,
            "[rt.array-bounds]",
        ),
    ] {
        let out = compile_and_run_c23(src, &format!("{name}.suz"));
        assert_eq!(out.status.code(), Some(101), "{name}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected_substr), "{name}: {stderr}");
    }

    // 5. コンパイルエラー網羅
    for (name, src, rule) in [
        (
            "duplicate_axis",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n out#[i, i] = 1\n return 0 }",
            "decl.duplicate",
        ),
        (
            "shadow_local",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix y: len_t = 0\n out#[y, x] = 1\n return 0 }",
            "decl.shadowing",
        ),
        (
            "rank_mismatch_axes",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n out#[z, y, x] = 1\n return 0 }",
            "array.write",
        ),
        (
            "no_axis_in_multi_index",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix m = new #[1; 2, 2]\n out#[y, x] = m.[0, 1]\n return 0 }",
            "array.index",
        ),
        (
            "stencil_2d",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2, 2]\n out#[y, x] = a.[y + 1, x]\n return 0 }",
            "array.index",
        ),
        (
            "stencil_1d",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix b = new #[1; 2]\n out#[y, x] = b.[y + 1]\n return 0 }",
            "array.index",
        ),
        (
            "multi_index_outside",
            "fn main() -> u8 { fix m = new #[1; 2, 2]\n fix v = m.[0, 1] or 0\n return 0 }",
            "array.index",
        ),
        (
            "pre_eval_or_handler",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2, 2]\n out#[y, x] = a.[y, x] or 0\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "pre_eval_target_uses_axis",
            "fn get(i: len_t, a: .[i64]) -> .[i64] { return a }\nfn main() -> u8 { fix out = new #[0; 2, 2]\n fix b = new #[1; 2]\n out#[y, x] = get(y, b).[x]\n return 0 }",
            "array.index",
        ),
        (
            "or_return_in_axis_bulk",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2, 2]\n out#[y, x] = (10 / a.[y, x]) or return 1\n return 0 }",
            "array.bulk-handler",
        ),
        (
            "enum_length_mismatch",
            "enum Kind: u8 { A, B }\nfn main() -> u8 { fix out = new #[0; Kind, 2]\n fix a = new #[1; 2, 2]\n out#[e, x] = a.[e, x]\n return 0 }",
            "array.enum-index",
        ),
        (
            "unindexed_rank_mismatch",
            "fn main() -> u8 { fix out = new #[0; 2, 2]\n fix a = new #[1; 2]\n out#[] = a\n return 0 }",
            "array.bulk",
        ),
        (
            "unindexed_enum_slice",
            "enum Kind: u8 { A, B }\nfn main() -> u8 { fix out = new #[0; Kind, 2]\n out#[0:1] = 1\n return 0 }",
            "array.enum-index",
        ),
    ] {
        let err = suz::compile(src.as_bytes()).unwrap_err();
        assert_eq!(err.rule(), rule, "{name}: {err}");
    }
}
