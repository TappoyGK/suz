//! SoA 配列の一括書き込みの重なり検査省略と `_Static_assert` 重複排除を確かめる。

use crate::test_util::compile_and_run_c23;

#[test]
fn soa_bulk_write_distinct_columns_and_static_assert_dedup() {
    // 1. 同一不変 SoA の異なる葉列（平坦・入れ子・マスク付き）は重なり検査なしで restrict ループ 1 本。
    for (name, source) in [
        (
            "flat_distinct",
            r#"
struct Pt { x: f32, y: f32, z: f32 }
fn step(p: soa #[Pt; n], dt: f32) -> void {
    p.x#[] += p.y * dt
}
fn main() -> u8 {
    fix p = new soa #[Pt { x: 1.0, y: 2.0, z: 3.0 }; 4]
    step(p, 0.5)
    if p.[0].x == 2.0 { return 0 }
    return 1
}
"#,
        ),
        (
            "nested_distinct",
            r#"
struct Vec2 { x: f32, y: f32 }
struct Body { pos: Vec2, mass: f32 }
fn step(p: soa #[Body; n], dt: f32) -> void {
    p.pos.x#[] += p.pos.y * dt
}
fn main() -> u8 {
    fix p = new soa #[Body { pos: Vec2 { x: 1.0, y: 2.0 }, mass: 1.0 }; 4]
    step(p, 0.5)
    if p.[0].pos.x == 2.0 { return 0 }
    return 1
}
"#,
        ),
        (
            "masked_distinct",
            r#"
struct Pt { x: f32, y: f32, z: f32 }
fn step(p: soa #[Pt; n], dt: f32) -> void {
    p.x#[p.z > 0.0] += p.y * dt
}
fn main() -> u8 {
    fix p = new soa #[Pt { x: 1.0, y: 2.0, z: 3.0 }; 4]
    step(p, 0.5)
    if p.[0].x == 2.0 { return 0 }
    return 1
}
"#,
        ),
    ] {
        let c = suz::compile(source.as_bytes()).unwrap();
        assert!(
            !c.contains("suz_bulk_dst_lo_") && !c.contains("suz_bulk_dst_hi_"),
            "{name}: expected no runtime overlap check:\n{c}"
        );
        assert_eq!(
            c.matches("for (size_t suz_bulk_i_").count(),
            1,
            "{name}: expected a single restrict loop:\n{c}"
        );
        let out = compile_and_run_c23(source, &format!("soa_distinct_{name}.suz"));
        assert_eq!(out.status.code(), Some(0), "{name}: {out:?}");
    }

    // 2. 同じ列・別名・別仮引数・切り出し入力は実行時の重なり検査を残す。
    for (name, source) in [
        (
            "same_column",
            r#"
struct Pt { x: f32, y: f32 }
fn step(p: soa #[Pt; n], dt: f32) -> void { p.x#[] += p.x * dt }
fn main() -> u8 { fix p = new soa #[Pt { x: 1.0, y: 2.0 }; 4]
    step(p, 0.5)
    return 0 }
"#,
        ),
        (
            "local_alias",
            r#"
struct Pt { x: f32, y: f32 }
fn step(p: soa #[Pt; n], dt: f32) -> void {
    fix r = p
    p.x#[] += r.y * dt
}
fn main() -> u8 { fix p = new soa #[Pt { x: 1.0, y: 2.0 }; 4]
    step(p, 0.5)
    return 0 }
"#,
        ),
        (
            "two_params_same_soa",
            r#"
struct Pt { x: f32, y: f32 }
fn step(p: soa #[Pt; n], q: soa .[Pt; n], dt: f32) -> void { p.x#[] += q.y * dt }
fn main() -> u8 { fix p = new soa #[Pt { x: 1.0, y: 2.0 }; 4]
    step(p, p, 0.5)
    return 0 }
"#,
        ),
        (
            "sliced_input",
            r#"
struct Pt { x: f32, y: f32 }
fn step(p: soa #[Pt; n], dt: f32) -> void {
    if n >= 2 {
        p.x#[0:2] += p.y.[0:2] * dt
    }
}
fn main() -> u8 { fix p = new soa #[Pt { x: 1.0, y: 2.0 }; 4]
    step(p, 0.5)
    return 0 }
"#,
        ),
    ] {
        let c = suz::compile(source.as_bytes()).unwrap();
        assert!(
            c.contains("suz_bulk_dst_lo_"),
            "{name}: expected runtime overlap check to remain:\n{c}"
        );
    }

    // 3. SoA の確保と定数配列で _Static_assert を葉の型ごとに 1 回だけ出力する。
    let assert_source = r#"
struct Pt { x: f32, y: f32, z: f32 }
fix CONST_PTS: soa .[Pt] = soa .[Pt { x: 0.0, y: 0.0, z: 0.0 }; 8]
fn read_y(a: soa .[Pt], i: len_t) -> f32 {
    return a.y.[i] or 0.0
}
fn main() -> u8 {
    fix p = new soa #[Pt { x: 1.0, y: 2.0, z: 3.0 }; 8]
    fix v = p.[0].x + read_y(CONST_PTS, 0)
    return ifexpr v > 0.0 { 1 } else { 0 }
}
"#;
    let c_assert = suz::compile(assert_source.as_bytes()).unwrap();
    let assert_text = r#"_Static_assert(UINT64_C(8) <= SIZE_MAX / sizeof(float), "array byte size overflows size_t [array.layout]");"#;
    assert_eq!(
        c_assert.matches(assert_text).count(),
        2,
        "expected one _Static_assert per unique leaf type for constant and dynamic SoA:\n{c_assert}"
    );
}
